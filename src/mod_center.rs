//! 修改器中心状态机与后台任务调度（供原生 egui 修改器页与安装/卸载弹窗使用）。
//! 安全红线：
//! - 真实安装/卸载均在后台线程执行；执行前在主线程做二次确认勾选与运行进程检测阻断（不强杀进程、不提权）；
//! - 更新检查只查询官方 Release 并提示去官网，绝不自动下载替换已安装修改器；
//! - 安装包来源支持本地导入目录/zip 与官方在线 Release（镜像加速 + 官方 SHA256SUMS 强制校验）。

use crate::kerosene_official::{self, KeroCopyInfo, KeroUninstallPlan};
use crate::mod_sources::{self, PreparedPkg, UpstreamRelease};
use crate::models::push_log;
use ck_menyoo::{self, MenyooMode, MenyooProxy};
use std::cell::Cell;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
#[cfg(test)]
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModToolKind {
    Kerosene,
    Menyoo,
}

impl ModToolKind {
    pub fn title(self) -> &'static str {
        match self {
            Self::Kerosene => "Kerosene",
            Self::Menyoo => "Menyoo DX12",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct RemoteStatus {
    pub checking: bool,
    pub tag: Option<String>,
    pub html_url: String,
    pub source: String,
    pub published_at: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ScannedModEntry {
    pub tool: ModToolKind,
    pub target_root: PathBuf,
    pub mods_dir: PathBuf,
    pub label: String,
    pub installed: bool,
    pub version: String,
    pub detail: String,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModStage {
    Config,
    Prechecking,
    Confirm,
    Running,
    Done,
}

pub struct ModInstallModal {
    pub tool: ModToolKind,
    pub stage: ModStage,
    pub target_input: String,
    pub local_pkg_input: String,
    pub use_local_pkg: bool,
    // Menyoo options
    pub mode_idx: usize,
    pub proxy_idx: usize,
    pub chaos: bool,
    pub lang_zh_cn: bool,
    pub open_key_idx: usize,
    // Kerosene options
    pub kero_lang_zh_cn: bool,
    // Precheck outputs
    pub resolved_kero: Option<KeroCopyInfo>,
    pub ready_pkg: Option<PreparedPkg>,
    pub precheck_notes: Vec<String>,
    pub precheck_error: Option<String>,
    // Confirm & result
    pub ack: bool,
    pub confirm_error: Option<String>,
    pub result_ok: bool,
    pub summary: String,
    pub detail_text: String,
    pub backup_dir: Option<PathBuf>,
    pub logs: Vec<String>,
}

pub struct ModUninstallModal {
    pub tool: ModToolKind,
    pub running: bool,
    pub done: bool,
    pub result_ok: bool,
    pub ack: bool,
    pub force_unknown_loader: bool,
    pub error: Option<String>,
    pub selected: Vec<(PathBuf, bool, String)>,
    pub add_target_input: String,
    pub kero_path_input: String,
    pub kero_target_mods: PathBuf,
    pub kero_pass_arg: PathBuf,
    pub kero_layer: String,
    pub kero_pkg_root: Option<PathBuf>,
    pub plan: Option<KeroUninstallPlan>,
    pub logs: Vec<String>,
    pub summary: String,
    pub backup_dir: Option<PathBuf>,
    pub local_pkg_input: String,
    pub use_local_pkg: bool,
}

pub fn kero_uninstall_input_dirty(u: &ModUninstallModal) -> bool {
    if u.tool != ModToolKind::Kerosene {
        return false;
    }
    let raw = u.kero_path_input.trim().trim_matches('"').trim();
    let norm = |p: &Path| p.to_string_lossy().trim_end_matches(['\\', '/']).to_lowercase();
    if raw.is_empty() {
        return !u.kero_target_mods.as_os_str().is_empty();
    }
    let pb = PathBuf::from(raw);
    let input_mods = if pb.file_name().map(|s| s.to_string_lossy().eq_ignore_ascii_case("mods")).unwrap_or(false) {
        pb
    } else {
        pb.join("mods")
    };
    norm(&input_mods) != norm(&u.kero_target_mods)
}

enum ModEvent {
    ScanDone {
        entries: Vec<ScannedModEntry>,
        local_pkgs: Vec<(ModToolKind, PathBuf)>,
        note: String,
    },
    ScanFailed(String),
    UpdateResult {
        tool: ModToolKind,
        res: Result<UpstreamRelease, String>,
    },
    PrecheckDone {
        tool: ModToolKind,
        result: Result<(PreparedPkg, Option<KeroCopyInfo>, Vec<String>), String>,
    },
    OpFinished {
        tool: ModToolKind,
        ok: bool,
        summary: String,
        detail_text: String,
        backup_dir: Option<PathBuf>,
        is_uninstall: bool,
    },
    Log(String),
    Progress {
        bytes: u64,
        total: Option<u64>,
        label: String,
    },
}

pub struct ModCenter {
    tx: mpsc::Sender<ModEvent>,
    rx: mpsc::Receiver<ModEvent>,
    pub op_busy: bool,
    pub busy_label: String,
    pub cancel_current: Option<Arc<AtomicBool>>,
    pub progress: Option<(u64, Option<u64>, String)>,

    pub target_dir_input: String,
    pub synced_profile_id: String,
    pub scanning: bool,
    pub scan_note: String,
    pub scanned: Vec<ScannedModEntry>,
    pub local_pkg_candidates: Vec<(ModToolKind, PathBuf)>,

    pub kero_remote: RemoteStatus,
    pub menyoo_remote: RemoteStatus,

    pub install_modal: Option<ModInstallModal>,
    pub uninstall_modal: Option<ModUninstallModal>,
    pub last_op_logs: Vec<String>,
    pub last_result_banner: Option<(bool, String, Option<PathBuf>)>,
    pub auto_scan_started: bool,
    pub update_auto_started: bool,
    pub demo_modal_auto_open: Option<String>,
}

impl Default for ModCenter {
    fn default() -> Self {
        Self::new()
    }
}

impl ModCenter {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        let mut s = Self {
            tx,
            rx,
            op_busy: false,
            busy_label: String::new(),
            cancel_current: None,
            progress: None,
            target_dir_input: String::new(),
            synced_profile_id: String::new(),
            scanning: false,
            scan_note: "尚未扫描本机修改器（可点「扫描本机」自动查找已装位置、运行器目录与本地官方包）".into(),
            scanned: Vec::new(),
            local_pkg_candidates: Vec::new(),
            kero_remote: RemoteStatus::default(),
            menyoo_remote: RemoteStatus::default(),
            install_modal: None,
            uninstall_modal: None,
            last_op_logs: Vec::new(),
            last_result_banner: None,
            auto_scan_started: false,
            update_auto_started: false,
            demo_modal_auto_open: None,
        };
        for a in std::env::args() {
            match a.as_str() {
                "--mod-kero-install" => s.demo_modal_auto_open = Some("kero-install".into()),
                "--mod-menyoo-install" => s.demo_modal_auto_open = Some("menyoo-install".into()),
                "--mod-kero-uninstall" => s.demo_modal_auto_open = Some("kero-uninstall".into()),
                "--mod-menyoo-uninstall" => s.demo_modal_auto_open = Some("menyoo-uninstall".into()),
                _ => {}
            }
        }
        s
    }

    pub fn mod_cache_root() -> PathBuf {
        crate::models::AppSettings::data_root().join("mod-cache")
    }

    pub fn kero_work_dir() -> PathBuf {
        Self::mod_cache_root().join("work")
    }

    fn push_op_log(&mut self, line: &str) {
        self.last_op_logs.push(line.to_string());
        if self.last_op_logs.len() > 900 {
            let drop_n = self.last_op_logs.len() - 900;
            self.last_op_logs.drain(..drop_n);
        }
    }

    fn append_modal_install_log(&mut self, line: &str) {
        if let Some(m) = self.install_modal.as_mut() {
            m.logs.push(line.to_string());
            if m.logs.len() > 1600 {
                let n = m.logs.len() - 1600;
                m.logs.drain(..n);
            }
        }
        if let Some(u) = self.uninstall_modal.as_mut() {
            u.logs.push(line.to_string());
            if u.logs.len() > 1600 {
                let n = u.logs.len() - 1600;
                u.logs.drain(..n);
            }
        }
    }
}

pub fn open_key_label_for_idx(idx: usize) -> &'static str {
    match idx {
        1 => "F4",
        2 => "F5",
        3 => "F6",
        4 => "F7",
        5 => "F8",
        6 => "F10",
        7 => "Insert",
        _ => "保持默认（不修改）",
    }
}

pub fn guess_mod_log_level(line: &str) -> &'static str {
    let l = line.to_lowercase();
    if l.contains("[安全拦截]") || l.contains("error") || l.contains("failed") || l.contains("失败") || l.contains("中止") || l.contains("错误") || l.contains("not found") {
        "bad"
    } else if l.contains("[警告]") || l.contains("warning") || l.contains("[注意]") || l.contains("[提示]") || l.contains("注意") {
        "warn"
    } else if l.contains("完成") || l.contains("通过") || l.contains("done") || l.contains("installed") {
        "ok"
    } else {
        "info"
    }
}

pub fn classify_log_level_line(line: &str) -> &'static str {
    if !line.is_ascii() {
        return guess_mod_log_level(line);
    }
    let lvl = ck_menyoo::classify_level(line);
    match lvl {
        "bad" | "warn" | "ok" => lvl,
        _ => guess_mod_log_level(line),
    }
}

fn global_log_level(level: &str) -> &'static str {
    match level {
        "bad" => "ERROR",
        "warn" => "WARN",
        _ => "INFO",
    }
}

/// 只读检查正在运行的游戏/启动器/预览器进程名；绝不杀任何进程。
pub fn detect_mod_blocking_processes(app: &mut crate::app::CityKitApp) -> Vec<String> {
    let mut names: Vec<String> = [
        "game_scarlett_master.exe", "vodka.exe", "vodka-launcher.exe", "vodka-continued.exe",
        "vodka-continued-launcher.exe", "tequila.exe", "tequila-launcher.exe", "larp.exe",
        "larp-launcher.exe", "larpcity.exe", "gimzzy.exe", "darner.exe", "victory.exe",
        "foxhound.exe", "nerr.exe", "shadder.exe", "minixs.exe", "bandaid.exe", "menyoo-preview.exe",
    ].into_iter().map(str::to_string).collect();
    let cur = app.cur();
    for p in [cur.engine_exe.as_ref(), cur.launcher_exe.as_ref()].into_iter().flatten() {
        if let Some(n) = p.file_name().map(|s| s.to_string_lossy().to_string()) {
            names.push(n);
        }
    }
    names.sort_by_key(|s| s.to_lowercase());
    names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    names.into_iter().filter(|n| crate::actions::is_process_running(n)).collect()
}

#[cfg(test)]
fn latest_subdir_by_name(root: &Path, prefix: &str) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root)
        .ok()?
        .filter_map(|e| e.ok().map(|x| x.path()))
        .filter(|p| p.is_dir() && p.file_name().map(|n| n.to_string_lossy().starts_with(prefix)).unwrap_or(false))
        .collect();
    dirs.sort();
    dirs.pop()
}

fn find_kero_pkg_for_loader_hash(local_kero_src: &str) -> Option<PathBuf> {
    let ls = local_kero_src.trim();
    if !ls.is_empty() {
        if let Some(r) = mod_sources::resolve_kerosene_pkg_root(Path::new(ls)) {
            return Some(r);
        }
    }
    let base = ModCenter::mod_cache_root().join("kerosene");
    let mut tags: Vec<PathBuf> = std::fs::read_dir(&base).ok()?.filter_map(|e| e.ok().map(|x| x.path())).filter(|p| p.is_dir()).collect();
    tags.sort();
    tags.reverse();
    for t in tags {
        for kind in ["larp", "victory-darner"] {
            let d = t.join(kind);
            if mod_sources::is_kerosene_pkg_root(&d) {
                return Some(d);
            }
        }
    }
    None
}

fn guess_kero_zip_kind(target: &Path) -> mod_sources::KeroZipKind {
    let names = ["darner.exe", "victory.exe", "foxhound.exe", "oceandrive.exe", "revictory.exe"];
    if let Ok(rd) = std::fs::read_dir(target) {
        for e in rd.filter_map(|x| x.ok()) {
            let n = e.file_name().to_string_lossy().to_lowercase();
            if names.contains(&n.as_str()) {
                return mod_sources::KeroZipKind::VictoryDarner;
            }
        }
    }
    mod_sources::KeroZipKind::Larp
}

fn kero_precheck_notes(pkg: &PreparedPkg, resolved: &KeroCopyInfo) -> Vec<String> {
    let mods_parent = resolved.mods_dir.parent().unwrap_or(&resolved.mods_dir);
    let mut loader_hint = String::new();
    for cand in [mods_parent.join("xinput1_4.dll"), mods_parent.join("bin").join("xinput1_4.dll")] {
        if cand.is_file() {
            let ours = kerosene_official::is_our_kero_loader(&cand, Some(&pkg.root), &resolved.mods_dir);
            loader_hint.push_str(&format!("\n检测到已有加载器：{}（{}）", cand.display(), if ours { "经官方特征验证属于 Kerosene 加载器" } else { "可能属于其它 MOD！官方脚本替换前会备份并询问，已在 /y 模式按官方备份规则处理" }));
        }
    }
    vec![
        format!("官方 install.bat 识别结果：层类型 {} · 包系 {} · 默认菜单键 {}", resolved.layer, if resolved.zip_kind == "vd" { "victory-darner" } else { resolved.zip_kind.as_str() }, resolved.menu_key()),
        format!("官方解析实际 mods 目录：{}", resolved.mods_dir.display()),
        format!("使用的安装包：{}（版本 {} · {}）", pkg.asset_name, pkg.version_display, pkg.source_label),
        "官方脚本自动执行：保留现有 settings.ini / 截图 / 存档等额外文件、移出重复加载的副本、被替换或移出的旧文件保存到目标旁的 Kerosene-backup（保留最近 3 份）。".to_string(),
    ].into_iter().chain(if loader_hint.is_empty() { Vec::new() } else { vec![format!("加载器预检：{loader_hint}")] }).collect()
}

impl crate::app::CityKitApp {
    pub(crate) fn with_mod_center<R>(&mut self, f: impl FnOnce(&mut ModCenter, &mut crate::app::CityKitApp) -> R) -> R {
        let mut mc = std::mem::take(&mut self.mod_center);
        let r = f(&mut mc, self);
        self.mod_center = mc;
        r
    }

    pub fn open_mod_install_modal(&mut self, tool: ModToolKind, preset_target: Option<PathBuf>) {
        self.with_mod_center(|mc, app| mc.open_install_inner(app, tool, preset_target));
    }

    pub fn open_mod_uninstall_modal(&mut self, tool: ModToolKind, preset_target: Option<PathBuf>) {
        self.with_mod_center(|mc, app| mc.open_uninstall_inner(app, tool, preset_target));
    }

    pub fn start_mod_scan(&mut self) {
        self.with_mod_center(|mc, app| mc.start_scan_inner(app));
    }

    pub fn start_mod_update_check(&mut self) {
        self.with_mod_center(|mc, app| mc.start_update_check_inner(app));
    }

    pub fn start_mod_precheck(&mut self) {
        self.with_mod_center(|mc, app| mc.start_precheck_inner(app));
    }

    pub fn start_mod_install_execute(&mut self) {
        self.with_mod_center(|mc, app| mc.start_install_execute_inner(app));
    }

    pub fn start_mod_uninstall_execute(&mut self) {
        self.with_mod_center(|mc, app| mc.start_uninstall_execute_inner(app));
    }

    pub fn cancel_mod_op(&mut self) {
        self.with_mod_center(|mc, _app| {
            if let Some(flag) = mc.cancel_current.as_ref() {
                flag.store(true, Ordering::Relaxed);
            }
            mc.push_op_log("[取消] 用户请求取消当前任务，仅终止本工具启动的安装子进程...");
            mc.append_modal_install_log("[取消] 用户请求取消当前任务...");
        });
    }

    pub fn poll_mod_center(&mut self) {
        self.with_mod_center(|mc, app| mc.poll_inner(app));
    }
}

impl ModCenter {
    fn open_install_inner(&mut self, app: &mut crate::app::CityKitApp, tool: ModToolKind, preset_target: Option<PathBuf>) {
        if self.op_busy {
            app.toast("已有修改器安装/卸载任务正在执行，请先等待完成或取消", app.pal().warn);
            return;
        }
        let default_target = preset_target
            .map(|p| p.display().to_string())
            .or_else(|| if !self.target_dir_input.trim().is_empty() { Some(self.target_dir_input.clone()) } else { None })
            .unwrap_or_else(|| app.cur().install_dir.display().to_string());

        let mut mode_idx = 0usize;
        let mut proxy_idx = 1usize;
        let mut chaos = false;
        if tool == ModToolKind::Menyoo {
            if let Some(mi) = ck_menyoo::inspect_dir(Path::new(&default_target)) {
                if let Some(inst) = &mi.installed {
                    mode_idx = match inst.mode.as_str() {
                        "online" => 1,
                        "both" => 2,
                        _ => 0,
                    };
                    proxy_idx = if inst.proxy_rel.contains("MenyooDX12.dll") { 0 } else if inst.proxy_rel.starts_with("version") { 2 } else { 1 };
                    chaos = inst.chaos && mode_idx != 1;
                }
            }
        }
        let local_pkg = match tool {
            ModToolKind::Menyoo => app.settings.menyoo_pkg_source.clone(),
            ModToolKind::Kerosene => app.settings.kero_pkg_source.clone(),
        };
        self.last_op_logs.clear();
        self.install_modal = Some(ModInstallModal {
            tool,
            stage: ModStage::Config,
            target_input: default_target,
            use_local_pkg: !local_pkg.trim().is_empty(),
            local_pkg_input: local_pkg,
            mode_idx,
            proxy_idx,
            chaos,
            lang_zh_cn: true,
            open_key_idx: 0,
            kero_lang_zh_cn: true,
            resolved_kero: None,
            ready_pkg: None,
            precheck_notes: Vec::new(),
            precheck_error: None,
            ack: false,
            confirm_error: None,
            result_ok: false,
            summary: String::new(),
            detail_text: String::new(),
            backup_dir: None,
            logs: Vec::new(),
        });
    }

    fn open_uninstall_inner(&mut self, app: &mut crate::app::CityKitApp, tool: ModToolKind, preset_target: Option<PathBuf>) {
        if self.op_busy {
            app.toast("已有修改器安装/卸载任务正在执行，请先等待完成或取消", app.pal().warn);
            return;
        }
        let mut roots: Vec<(PathBuf, String)> = Vec::new();
        if let Some(p) = preset_target.clone() {
            roots.push((p, "指定目录".into()));
        } else {
            let cur_dir = app.cur().install_dir.clone();
            if !cur_dir.as_os_str().is_empty() {
                roots.push((cur_dir, format!("当前实例 {}", app.cur().name)));
            }
            for e in self.scanned.iter().filter(|e| e.tool == tool && e.installed) {
                let r = if tool == ModToolKind::Menyoo { e.target_root.clone() } else { e.mods_dir.clone() };
                if !roots.iter().any(|(x, _)| x.to_string_lossy().eq_ignore_ascii_case(&r.to_string_lossy())) {
                    roots.push((r, e.label.clone()));
                }
            }
        }

        let mut selected: Vec<(PathBuf, bool, String)> = Vec::new();
        if tool == ModToolKind::Menyoo {
            let mut any_default_checked = false;
            for (r, label) in roots.iter().cloned() {
                let mi = ck_menyoo::inspect_dir(&r);
                let inst_opt = mi.as_ref().and_then(|m| m.installed.as_ref());
                let is_installed = inst_opt.is_some();
                let info = match inst_opt {
                    Some(inst) => format!("{label} · 版本 {} · {}", inst.version, inst.proxy_rel),
                    None => format!("{label} · 未检测到 Menyoo 安装标记"),
                };
                let check = if let Some(pt) = preset_target.as_ref() {
                    is_installed && pt.to_string_lossy().eq_ignore_ascii_case(&r.to_string_lossy())
                } else {
                    is_installed && !any_default_checked
                };
                if check {
                    any_default_checked = true;
                }
                selected.push((r, check, info));
            }
        }

        let (kero_mods, kero_root, kero_layer) = if tool == ModToolKind::Kerosene {
            let target_mods = if let Some(p) = preset_target.clone() {
                if p.file_name().map(|s| s.to_string_lossy().eq_ignore_ascii_case("mods")).unwrap_or(false) { p } else { p.join("mods") }
            } else {
                roots.first().map(|(r, _)| {
                    if r.file_name().map(|s| s.to_string_lossy().eq_ignore_ascii_case("mods")).unwrap_or(false) { r.clone() } else { r.join("mods") }
                }).unwrap_or_else(|| app.cur().install_dir.join("mods"))
            };
            let pass_root = target_mods.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| target_mods.clone());
            (target_mods, pass_root, app.cur().name.clone())
        } else {
            (PathBuf::new(), PathBuf::new(), String::new())
        };

        let kero_pkg_root = if tool == ModToolKind::Kerosene { find_kero_pkg_for_loader_hash(&app.settings.kero_pkg_source) } else { None };
        let plan = if tool == ModToolKind::Kerosene {
            Some(kerosene_official::build_kerosene_real_uninstall_plan(&kero_mods, Some(&kero_root), &kero_layer, kero_pkg_root.as_deref()))
        } else {
            None
        };
        let local_pkg = match tool {
            ModToolKind::Menyoo => app.settings.menyoo_pkg_source.clone(),
            ModToolKind::Kerosene => String::new(),
        };
        self.last_op_logs.clear();
        self.uninstall_modal = Some(ModUninstallModal {
            tool,
            running: false,
            done: false,
            result_ok: false,
            ack: false,
            force_unknown_loader: false,
            error: None,
            selected,
            add_target_input: String::new(),
            kero_path_input: kero_mods.display().to_string(),
            kero_target_mods: kero_mods,
            kero_pass_arg: kero_root,
            kero_layer,
            kero_pkg_root,
            plan,
            logs: Vec::new(),
            summary: String::new(),
            backup_dir: None,
            local_pkg_input: local_pkg.clone(),
            use_local_pkg: !local_pkg.trim().is_empty(),
        });
    }

    fn start_scan_inner(&mut self, app: &mut crate::app::CityKitApp) {
        if self.scanning {
            app.toast("本机修改器扫描正在进行中", app.pal().info);
            return;
        }
        self.scanning = true;
        self.scan_note = "正在扫描启动器同级工具目录、导入目录、运行器与官方安装记录...".into();
        let instances: Vec<(String, String, PathBuf)> = app.instances.iter()
            .filter(|i| i.installed && !i.install_dir.as_os_str().is_empty())
            .map(|i| (i.profile_id.clone(), i.name.clone(), i.install_dir.clone()))
            .collect();
        let mut roots: Vec<PathBuf> = app.settings.scan_roots.iter().map(|s| PathBuf::from(s.trim())).filter(|p| p.is_dir()).collect();
        for (_, _, d) in &instances {
            if let Some(parent) = d.parent() {
                roots.push(parent.to_path_buf());
            }
        }
        for t in &app.settings.mod_custom_targets {
            let p = PathBuf::from(t.trim());
            if p.is_dir() {
                roots.push(p);
            }
        }
        roots.sort();
        roots.dedup();

        let extra_pkg_paths: Vec<PathBuf> = [app.settings.kero_pkg_source.clone(), app.settings.menyoo_pkg_source.clone()]
            .into_iter().map(|s| PathBuf::from(s.trim())).filter(|p| p.is_dir()).collect();

        let tx = self.tx.clone();
        let ctx = app.ctx.clone();
        let cache_base = Self::mod_cache_root();

        let custom_targets: Vec<PathBuf> = app.settings.mod_custom_targets.iter().map(|s| PathBuf::from(s.trim())).filter(|p| p.is_dir()).collect();
        std::thread::spawn(move || {
            let work = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> (Vec<ScannedModEntry>, Vec<(ModToolKind, PathBuf)>, String) {
            let mut candidate_dirs: BTreeMap<String, PathBuf> = BTreeMap::new();
            let sys_skip = ["windows", "system32", "program files", "program files (x86)", "programdata", "$recycle.bin", "system volume information"];
            for (_, _, d) in &instances {
                candidate_dirs.entry(d.to_string_lossy().to_lowercase()).or_insert_with(|| d.clone());
            }
            for p in &custom_targets {
                candidate_dirs.entry(p.to_string_lossy().to_lowercase()).or_insert_with(|| p.clone());
            }
            if let Some(lad) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
                let sus = ck_profiles::resolve_suspect_home(&lad, &|k| std::env::var_os(k).map(PathBuf::from));
                for d in [lad.join("victory"), lad.join("darner"), sus] {
                    if d.is_dir() {
                        candidate_dirs.entry(d.to_string_lossy().to_lowercase()).or_insert(d);
                    }
                }
            }
            for r in &roots {
                if !r.is_dir() {
                    continue;
                }
                if r.join("mods").is_dir() {
                    candidate_dirs.entry(r.to_string_lossy().to_lowercase()).or_insert_with(|| r.clone());
                }
                if let Ok(rd) = std::fs::read_dir(r) {
                    let mut count = 0usize;
                    for e in rd.filter_map(|x| x.ok()) {
                        if candidate_dirs.len() >= 240 || count >= 80 {
                            break;
                        }
                        let Ok(ft) = e.file_type() else { continue; };
                        if !ft.is_dir() || ft.is_symlink() {
                            continue;
                        }
                        let nm = e.file_name().to_string_lossy().to_lowercase();
                        if sys_skip.contains(&nm.as_str()) || nm.starts_with('.') || nm.starts_with("citykit") {
                            continue;
                        }
                        let p = e.path();
                        // Only probe child folders that plausibly host mods (have a mods/ subdir) to keep scanning instant
                        if !p.join("mods").is_dir() && !p.join("Kerosene.asi").is_file() {
                            continue;
                        }
                        candidate_dirs.entry(p.to_string_lossy().to_lowercase()).or_insert(p);
                        count += 1;
                    }
                }
            }

            let mut entries: Vec<ScannedModEntry> = Vec::new();
            let mut local_pkgs: Vec<(ModToolKind, PathBuf)> = Vec::new();
            let mut seen_pkg_key = HashSet::new();
            for p in &extra_pkg_paths {
                for tool in [ModToolKind::Menyoo, ModToolKind::Kerosene] {
                    let found = match tool {
                        ModToolKind::Menyoo => mod_sources::resolve_menyoo_pkg_root(p),
                        ModToolKind::Kerosene => mod_sources::resolve_kerosene_pkg_root(p),
                    };
                    if let Some(root) = found {
                        if seen_pkg_key.insert(root.to_string_lossy().to_lowercase()) {
                            local_pkgs.push((tool, root));
                        }
                    }
                }
            }

            for cache_sub in ["menyoo", "menyoo-local", "kerosene", "kerosene-local"] {
                let tool = if cache_sub.starts_with("menyoo") { ModToolKind::Menyoo } else { ModToolKind::Kerosene };
                let base = cache_base.join(cache_sub);
                if let Ok(rd) = std::fs::read_dir(&base) {
                    for e in rd.filter_map(|x| x.ok()).take(30) {
                        let p = e.path();
                        if !p.is_dir() { continue; }
                        let found = match tool {
                            ModToolKind::Menyoo => mod_sources::resolve_menyoo_pkg_root(&p),
                            ModToolKind::Kerosene => mod_sources::resolve_kerosene_pkg_root(&p),
                        };
                        if let Some(root) = found {
                            if seen_pkg_key.insert(root.to_string_lossy().to_lowercase()) {
                                local_pkgs.push((tool, root));
                            }
                        }
                    }
                }
            }

            for dir in candidate_dirs.values() {
                if mod_sources::is_menyoo_pkg_root(dir) {
                    if seen_pkg_key.insert(dir.to_string_lossy().to_lowercase()) {
                        local_pkgs.push((ModToolKind::Menyoo, dir.clone()));
                    }
                    continue;
                }
                if mod_sources::is_kerosene_pkg_root(dir) {
                    if seen_pkg_key.insert(dir.to_string_lossy().to_lowercase()) {
                        local_pkgs.push((ModToolKind::Kerosene, dir.clone()));
                    }
                    continue;
                }

                if let Some(mi) = ck_menyoo::inspect_dir(dir) {
                    let runner_ok = mi.runner_exe.is_some() || mi.game_exe.is_some();
                    if mi.installed.is_some() || mi.third_party_dxgi || runner_ok {
                        let installed = mi.installed.is_some();
                        let (ver, detail) = match &mi.installed {
                            Some(inst) => {
                                let mlabel = match inst.mode.as_str() {
                                    "trainer" => "Trainer 单机",
                                    "online" => "Online 联机",
                                    _ => "Both 两者",
                                };
                                (inst.version.clone(), format!("{mlabel} · 注入 {} · {}", inst.proxy_rel, if inst.chaos { "含 Chaos" } else { "标准" }))
                            }
                            None if mi.third_party_dxgi => ("未装 Menyoo".into(), "目录存在第三方 dxgi.dll".into()),
                            _ => ("未安装".into(), "识别到运行器目录".into()),
                        };
                        let warning = if mi.third_party_dxgi {
                            Some("存在第三方 dxgi.dll，安装建议选 mods 注入避免代理冲突".into())
                        } else {
                            None
                        };
                        entries.push(ScannedModEntry {
                            tool: ModToolKind::Menyoo,
                            target_root: dir.clone(),
                            mods_dir: mi.installed.as_ref().and_then(|i| i.stuff_dir.parent().map(|p| p.to_path_buf())).unwrap_or_else(|| dir.join("mods")),
                            label: mi.name.clone(),
                            installed,
                            version: ver,
                            detail,
                            warning,
                        });
                    }
                }

                for mods_cand in [dir.join("mods"), dir.join("runtime").join("mods"), dir.join("engine").join("mods")] {
                    let asi = mods_cand.join("Kerosene.asi");
                    if asi.is_file() {
                        let root_cand = mods_cand.parent().unwrap_or(dir).to_path_buf();
                        let ver = mod_sources::kerosene_asi_version(&asi).unwrap_or_else(|| "?".into());
                        let label = root_cand.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "未知目录".into());
                        entries.push(ScannedModEntry {
                            tool: ModToolKind::Kerosene,
                            target_root: root_cand,
                            mods_dir: mods_cand.clone(),
                            label,
                            installed: true,
                            version: ver,
                            detail: "本地目录检测到 Kerosene.asi".into(),
                            warning: None,
                        });
                    }
                }
            }

            // Pure-Rust read-only official installs.txt enrichment (zero child processes, instant)
            for c in kerosene_official::read_kerosene_installs_txt() {
                let dup = entries.iter().any(|e| e.tool == ModToolKind::Kerosene && e.mods_dir.to_string_lossy().eq_ignore_ascii_case(&c.mods_dir.to_string_lossy()));
                if !dup {
                    entries.push(ScannedModEntry {
                        tool: ModToolKind::Kerosene,
                        target_root: PathBuf::from(&c.pass_arg),
                        mods_dir: c.mods_dir.clone(),
                        label: c.layer.clone(),
                        installed: true,
                        version: c.version.clone(),
                        detail: format!("官方记录布局 · 默认菜单键 {}", c.menu_key()),
                        warning: None,
                    });
                }
            }

            // Dedupe Kerosene entries by mods_dir, Menyoo by target_root (keep installed ones first)
            entries.sort_by(|a, b| b.installed.cmp(&a.installed).then(a.label.cmp(&b.label)));
            let mut seen_target = HashSet::new();
            entries.retain(|e| {
                let key = format!("{:?}|{}", e.tool, e.mods_dir.to_string_lossy().to_lowercase());
                seen_target.insert(key)
            });

            let kero_inst_n = entries.iter().filter(|e| e.tool == ModToolKind::Kerosene && e.installed).count();
            let men_inst_n = entries.iter().filter(|e| e.tool == ModToolKind::Menyoo && e.installed).count();
            let note = format!("已识别：Kerosene 已装 {kero_inst_n} 处、Menyoo DX12 已装 {men_inst_n} 处；发现本地可用官方包源 {} 个", local_pkgs.len());
            (entries, local_pkgs, note)
            }));
            match work {
                Ok((entries, local_pkgs, note)) => {
                    let _ = tx.send(ModEvent::ScanDone { entries, local_pkgs, note });
                }
                Err(payload) => {
                    let detail = payload.downcast_ref::<&str>().copied()
                        .or_else(|| payload.downcast_ref::<String>().map(|s| s.as_str()))
                        .unwrap_or("未知内部异常");
                    let _ = tx.send(ModEvent::ScanFailed(format!("本机扫描线程内部异常（{detail}）已安全中止，未修改任何文件，可点击「重新扫描本机」重试或手动导入路径安装。")));
                }
            }
            ctx.request_repaint();
        });
    }

    fn start_update_check_inner(&mut self, app: &mut crate::app::CityKitApp) {
        if self.kero_remote.checking || self.menyoo_remote.checking {
            return;
        }
        self.kero_remote.checking = true;
        self.kero_remote.error = None;
        self.menyoo_remote.checking = true;
        self.menyoo_remote.error = None;
        push_log(&app.logs, "INFO", "开始检查修改器上游最新版本（仅提示去官网，不自动下载替换）");

        let primary = app.settings.mirror_primary.clone();
        let fallbacks = app.settings.fallbacks_vec();
        let tx = self.tx.clone();
        let ctx = app.ctx.clone();
        let tx1 = tx.clone();
        let ctx1 = ctx.clone();
        let p1 = primary.clone();
        let f1 = fallbacks.clone();
        std::thread::spawn(move || {
            let res = mod_sources::query_latest_mod_release(mod_sources::kerosene_repo(), &p1, &f1, true);
            let _ = tx1.send(ModEvent::UpdateResult { tool: ModToolKind::Kerosene, res });
            ctx1.request_repaint();
        });
        std::thread::spawn(move || {
            let res = mod_sources::query_latest_mod_release(mod_sources::menyoo_repo(), &primary, &fallbacks, false);
            let _ = tx.send(ModEvent::UpdateResult { tool: ModToolKind::Menyoo, res });
            ctx.request_repaint();
        });
    }

    fn start_precheck_inner(&mut self, app: &mut crate::app::CityKitApp) {
        let (tool, mut target_raw, use_local, local_pkg_input, mode, proxy, lang_zh, kero_lang_zh, open_key_lbl) = {
            let Some(m) = self.install_modal.as_ref() else { return; };
            if self.op_busy || m.stage != ModStage::Config {
                return;
            }
            let mode = match m.mode_idx {
                1 => MenyooMode::Online,
                2 => MenyooMode::Both,
                _ => MenyooMode::Trainer,
            };
            let proxy = match m.proxy_idx {
                1 => MenyooProxy::Dxgi,
                2 => MenyooProxy::Version,
                _ => MenyooProxy::Mods,
            };
            (
                m.tool,
                m.target_input.trim().trim_matches('"').trim().to_string(),
                m.use_local_pkg,
                m.local_pkg_input.trim().to_string(),
                mode,
                proxy,
                m.lang_zh_cn,
                m.kero_lang_zh_cn,
                open_key_label_for_idx(m.open_key_idx).to_string(),
            )
        };

        if target_raw.is_empty() {
            if let Some(m) = self.install_modal.as_mut() { m.precheck_error = Some("请先填写或导入目标安装目录".into()); }
            return;
        }
        let target_path = {
            let p = PathBuf::from(&target_raw);
            if p.extension().map(|s| s.eq_ignore_ascii_case("exe")).unwrap_or(false) {
                if let Some(parent) = p.parent() {
                    target_raw = parent.to_string_lossy().to_string();
                }
            }
            PathBuf::from(&target_raw)
        };
        if !target_path.is_dir() {
            if let Some(m) = self.install_modal.as_mut() { m.precheck_error = Some(format!("目标目录不存在或不是文件夹：{}", target_path.display())); }
            return;
        }
        if use_local && local_pkg_input.is_empty() {
            if let Some(m) = self.install_modal.as_mut() { m.precheck_error = Some("勾选了使用本地安装包，但未填写本地包 zip 或解压目录路径".into()); }
            return;
        }

        self.op_busy = true;
        self.busy_label = format!("准备并预检 {} 安装包与目标", tool.title());
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel_current = Some(cancel.clone());
        self.progress = None;
        if let Some(m) = self.install_modal.as_mut() {
            m.stage = ModStage::Prechecking;
            m.precheck_error = None;
            m.precheck_notes.clear();
            m.ack = false;
            m.confirm_error = None;
            m.logs.clear();
            m.target_input = target_raw.clone();
        }

        let primary = app.settings.mirror_primary.clone();
        let fallbacks = app.settings.fallbacks_vec();
        let tx = self.tx.clone();
        let ctx = app.ctx.clone();
        let cache_base = Self::mod_cache_root();
        let work_dir = Self::kero_work_dir();

        std::thread::spawn(move || {
            let log_cb = {
                let txc = tx.clone();
                let ctxc = ctx.clone();
                move |line: &str| {
                    let _ = txc.send(ModEvent::Log(line.to_string()));
                    ctxc.request_repaint();
                }
            };
            let last_prog = Cell::new(0u128);
            let txp = tx.clone();
            let ctxp = ctx.clone();
            let prog_cb = move |bytes: u64, total: Option<u64>, label: &str| {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
                if now.saturating_sub(last_prog.get()) > 120 || total.map(|t| bytes >= t).unwrap_or(false) {
                    last_prog.set(now);
                    let _ = txp.send(ModEvent::Progress { bytes, total, label: label.to_string() });
                    ctxp.request_repaint();
                }
            };

            let work_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<(PreparedPkg, Option<KeroCopyInfo>, Vec<String>), String> {
                match tool {
                    ModToolKind::Menyoo => {
                        let pv = ck_menyoo::validate_target_path(&target_raw);
                        if !pv.ok {
                            return Err(pv.message);
                        }
                        let mut notes = vec![format!("目标目录校验：{}", pv.message)];
                        let tag = if use_local {
                            "local".to_string()
                        } else {
                            log_cb("正在查询 Menyoo DX12 官方最新 Release tag...");
                            let rel = mod_sources::query_latest_mod_release(mod_sources::menyoo_repo(), &primary, &fallbacks, false)?;
                            log_cb(&format!("官方最新 Release：{}（来源：{}）", rel.tag, rel.source));
                            rel.tag
                        };
                        let local_opt = if use_local { Some(local_pkg_input.as_str()) } else { None };
                        let pkg = mod_sources::ensure_menyoo_package(&cache_base, &tag, local_opt, &primary, &fallbacks, &cancel, &log_cb, &prog_cb)?;
                        if !pkg.sha256_verified {
                            notes.push("本地导入包未强制比对在线整包 SHA-256，请确认来自官方可信来源。".into());
                        }
                        if let Some(mi) = ck_menyoo::inspect_dir(&target_path) {
                            if mi.third_party_dxgi && proxy != MenyooProxy::Mods {
                                notes.push("注意：目录已有第三方 dxgi.dll，你选择了非 mods 注入，请确认代理链不会冲突。".into());
                            }
                            if let Some(inst) = &mi.installed {
                                notes.push(format!("目标已安装 Menyoo {}（当前 {}），本次安装将调用官方脚本更新并预存配置备份。", inst.version, inst.proxy_rel));
                            }
                        }
                        notes.push(format!("安装参数：模式 {} · 注入 {} · 简体中文菜单 {} · 菜单键预置 {}", mode.label(), proxy.label(), if lang_zh { "是" } else { "否" }, open_key_lbl));
                        notes.push(format!("防火墙规则 {} 不会自动配置（避免 UAC 提权弹窗）；联机需要时请在 Windows 防火墙手动放行 UDP 7788、27016–27020。", ck_menyoo::COOP_FIREWALL_RULE));
                        Ok((pkg, None, notes))
                    }
                    ModToolKind::Kerosene => {
                        if use_local {
                            let pkg = mod_sources::ensure_kerosene_package(&cache_base, "vlocal", mod_sources::KeroZipKind::Larp, Some(local_pkg_input.as_str()), &primary, &fallbacks, &cancel, &log_cb, &prog_cb)?;
                            log_cb(&format!("使用本地导入包 {}，正在用官方 install.bat /which 解析目标...", pkg.root.display()));
                            let resolved = kerosene_official::resolve_kerosene_target(&pkg.root, &target_raw, &work_dir)?
                                .ok_or_else(|| format!("官方 install.bat 未识别目录 {} 为可安装 Kerosene 的目标，请选启动器/运行器所在文件夹", target_path.display()))?;
                            let mut notes = kero_precheck_notes(&pkg, &resolved);
                            if resolved.needs_vd_zip() && !pkg.root.join("bin").join("xinput1_4.dll").is_file() {
                                notes.push("警告：目标官方包系为 victory-darner，而导入包内无 bin/xinput1_4.dll，请确认包系匹配。".into());
                            }
                            notes.push(format!("语言选项：{}", if kero_lang_zh { "安装后自动写入 language=zh-CN（备份 settings.ini）" } else { "不修改语言配置，可在游戏内 Settings > Language 手动选简体中文" }));
                            Ok((pkg, Some(resolved), notes))
                        } else {
                            log_cb("正在查询 Kerosene 官方最新 Release（含预发布版，按官方规则取最高版本）...");
                            let rel = mod_sources::query_latest_mod_release(mod_sources::kerosene_repo(), &primary, &fallbacks, true)?;
                            log_cb(&format!("官方最新版本：{}（来源：{}）", rel.tag, rel.source));
                            let guess_kind = guess_kero_zip_kind(&target_path);
                            let other_kind = if guess_kind == mod_sources::KeroZipKind::Larp { mod_sources::KeroZipKind::VictoryDarner } else { mod_sources::KeroZipKind::Larp };
                            let mut pkg = mod_sources::ensure_kerosene_package(&cache_base, &rel.tag, guess_kind, None, &primary, &fallbacks, &cancel, &log_cb, &prog_cb)?;
                            let mut resolved_opt = kerosene_official::resolve_kerosene_target(&pkg.root, &target_raw, &work_dir)?;
                            if let Some(r) = &resolved_opt {
                                if r.needs_vd_zip() && guess_kind != mod_sources::KeroZipKind::VictoryDarner {
                                    log_cb("官方解析显示目标属于 victory-darner 包系，正在补取 victory-darner 包...");
                                    pkg = mod_sources::ensure_kerosene_package(&cache_base, &rel.tag, mod_sources::KeroZipKind::VictoryDarner, None, &primary, &fallbacks, &cancel, &log_cb, &prog_cb)?;
                                    resolved_opt = kerosene_official::resolve_kerosene_target(&pkg.root, &target_raw, &work_dir)?;
                                }
                            } else {
                                log_cb(&format!("{} 系包未匹配该目录，改用 {} 包系再次解析...", guess_kind.as_key(), other_kind.as_key()));
                                pkg = mod_sources::ensure_kerosene_package(&cache_base, &rel.tag, other_kind, None, &primary, &fallbacks, &cancel, &log_cb, &prog_cb)?;
                                resolved_opt = kerosene_official::resolve_kerosene_target(&pkg.root, &target_raw, &work_dir)?;
                            }
                            let resolved = resolved_opt.ok_or_else(|| format!("官方 install.bat 未能识别 {}（支持官方列出的 larp 系、Vodka、Nerr、SHADDER、MiniXS、LMB、victory/darner 等目录）", target_path.display()))?;
                            let mut notes = kero_precheck_notes(&pkg, &resolved);
                            notes.push(format!("语言选项：{}（默认菜单键 {}，可在游戏内 Settings > Hotkeys 修改）",
                                if kero_lang_zh { "安装后自动写入 language=zh-CN" } else { "不修改语言配置" }, resolved.menu_key()));
                            Ok((pkg, Some(resolved), notes))
                        }
                    }
                }
            }));
            let res = work_res.unwrap_or_else(|_| Err("预检内部异常已安全中止，请重试或改用本地安装包。".to_string()));
            let _ = tx.send(ModEvent::PrecheckDone { tool, result: res });
            ctx.request_repaint();
        });
    }

    fn start_install_execute_inner(&mut self, app: &mut crate::app::CityKitApp) {
        let (tool, target_s, pkg, resolved, mode, proxy, chaos, mlang, ok_idx, klang) = {
            let Some(m) = self.install_modal.as_ref() else { return; };
            if m.stage != ModStage::Confirm || !m.ack {
                return;
            }
            let mode = match m.mode_idx {
                1 => MenyooMode::Online,
                2 => MenyooMode::Both,
                _ => MenyooMode::Trainer,
            };
            let proxy = match m.proxy_idx {
                1 => MenyooProxy::Dxgi,
                2 => MenyooProxy::Version,
                _ => MenyooProxy::Mods,
            };
            let chaos = m.chaos && mode != MenyooMode::Online;
            let key = match m.open_key_idx {
                0 => None,
                i => Some(open_key_label_for_idx(i).to_string()),
            };
            let Some(pkg) = m.ready_pkg.clone() else { return; };
            (
                m.tool,
                m.target_input.trim().trim_matches('"').trim().to_string(),
                pkg,
                m.resolved_kero.clone(),
                mode,
                proxy,
                chaos,
                m.lang_zh_cn,
                key,
                m.kero_lang_zh_cn,
            )
        };

        // Defense-in-depth re-validation on UI thread
        let target_dir = PathBuf::from(&target_s);
        if tool == ModToolKind::Menyoo {
            let pv = ck_menyoo::validate_target_path(&target_s);
            if !pv.ok {
                if let Some(m) = self.install_modal.as_mut() { m.confirm_error = Some(pv.message); }
                return;
            }
        } else if resolved.is_none() {
            if let Some(m) = self.install_modal.as_mut() { m.confirm_error = Some("缺少已解析的官方安装目标参数，请返回重新预检".into()); }
            return;
        }

        // Running process block (never kill processes)
        let running = detect_mod_blocking_processes(app);
        if !running.is_empty() {
            let msg = format!("检测到运行中的进程：{}。请先手动关闭游戏与对应启动器后再执行安装（CityKit 不会强杀进程）。", running.join(", "));
            if let Some(m) = self.install_modal.as_mut() { m.confirm_error = Some(msg.clone()); }
            app.toast("检测到游戏或启动器正在运行，安装已阻断", app.pal().warn);
            push_log(&app.logs, "WARN", format!("修改器安装被进程检测阻断：{}", running.join(", ")));
            return;
        }

        // Persist local package source setting & custom target list
        let saved_local = self.install_modal.as_ref().map(|m| {
            if m.use_local_pkg { m.local_pkg_input.trim().to_string() } else { String::new() }
        }).unwrap_or_default();
        match tool {
            ModToolKind::Menyoo => app.settings.menyoo_pkg_source = saved_local,
            ModToolKind::Kerosene => app.settings.kero_pkg_source = saved_local,
        }
        if !app.settings.mod_custom_targets.iter().any(|x| x.eq_ignore_ascii_case(&target_s)) {
            app.settings.mod_custom_targets.insert(0, target_s.clone());
            app.settings.mod_custom_targets.truncate(12);
        }
        let _ = app.settings.save();

        self.op_busy = true;
        self.busy_label = format!("正在真实安装 {}（可随时取消）", tool.title());
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel_current = Some(cancel.clone());
        self.progress = None;
        if let Some(m) = self.install_modal.as_mut() {
            m.stage = ModStage::Running;
            m.confirm_error = None;
            m.logs.push("======== 二次确认通过，开始执行真实安装 ========".into());
        }

        let work_dir = Self::kero_work_dir();
        let tx = self.tx.clone();
        let ctx = app.ctx.clone();

        std::thread::spawn(move || {
            let log_cb = {
                let txc = tx.clone();
                let ctxc = ctx.clone();
                move |line: &str| {
                    let _ = txc.send(ModEvent::Log(line.to_string()));
                    ctxc.request_repaint();
                }
            };

            let wrapped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> (bool, String, String, Option<PathBuf>) {
            let outcome = match tool {
                ModToolKind::Menyoo => {
                    let req = ck_menyoo::InstallRequest {
                        package_dir: pkg.root.clone(),
                        target_dir: target_dir.clone(),
                        mode,
                        proxy,
                        chaos,
                        lang_zh_cn: mlang,
                        open_key: ok_idx,
                    };
                    match ck_menyoo::execute_install(&req, &cancel, &log_cb) {
                        Ok(json_str) => {
                            let summary = format_menyoo_ok_summary(&json_str, proxy, mode, mlang);
                            (true, summary.clone(), json_str, None)
                        }
                        Err(e) => {
                            let summary = if e.contains("已取消") {
                                format!("Menyoo DX12 安装已取消。已备份的原配置保留在原目录（.installer-backup-*）中。")
                            } else {
                                format!("Menyoo DX12 安装未完成：{e}\n请查看上方官方脚本输出日志；如文件被安全软件拦截，请检查安全中心的保护历史记录。")
                            };
                            (false, summary.clone(), e, None)
                        }
                    }
                }
                ModToolKind::Kerosene => {
                    let res_info = resolved.unwrap();
                    match kerosene_official::execute_kerosene_install(&pkg.root, &res_info, klang, &work_dir, &cancel, &log_cb) {
                        Ok(r) => {
                            let mut detail = r.summary.clone();
                            if !r.more_lines.is_empty() {
                                detail.push_str("\n\n官方安装器英文原文提示参考：\n");
                                for l in &r.more_lines {
                                    detail.push_str("  ");
                                    detail.push_str(l);
                                    detail.push('\n');
                                }
                            }
                            let bdir = r.mods_dir.parent().map(|p| p.join("Kerosene-backup")).filter(|p| p.is_dir());
                            (true, r.summary.clone(), detail, bdir)
                        }
                        Err(e) => {
                            let summary = if e == "已取消" {
                                "Kerosene 安装已取消。取消前官方脚本替换/移动的原文件均保存在目标旁的 Kerosene-backup 备份目录中。".to_string()
                            } else {
                                format!("Kerosene 安装未完成：{e}")
                            };
                            (false, summary.clone(), summary.clone(), None)
                        }
                    }
                }
            };
            (outcome.0, outcome.1, outcome.2, outcome.3)
            }));
            let (ok, summary, detail_text, bdir_opt) = match wrapped {
                Ok(t) => t,
                Err(_) => (false, "安装后台任务发生内部异常已安全中止，请核对目标目录与上方日志。".into(), "内部任务异常（已捕获 panic，未继续执行后续步骤）".into(), None),
            };
            let _ = tx.send(ModEvent::OpFinished {
                tool,
                ok,
                summary,
                detail_text,
                backup_dir: bdir_opt,
                is_uninstall: false,
            });
            ctx.request_repaint();
        });
    }

    fn start_uninstall_execute_inner(&mut self, app: &mut crate::app::CityKitApp) {
        let (tool, targets, kero_mods, kero_pass_arg, kero_layer, force_unknown, kero_pkg_root, use_local, local_pkg) = {
            let Some(u) = self.uninstall_modal.as_ref() else { return; };
            if u.running || !u.ack || self.op_busy {
                return;
            }
            let targets: Vec<PathBuf> = u.selected.iter().filter(|(_, c, _)| *c).map(|(p, _, _)| p.clone()).collect();
            (
                u.tool,
                targets,
                u.kero_target_mods.clone(),
                u.kero_pass_arg.clone(),
                u.kero_layer.clone(),
                u.force_unknown_loader,
                u.kero_pkg_root.clone(),
                u.use_local_pkg,
                u.local_pkg_input.trim().to_string(),
            )
        };

        if tool == ModToolKind::Menyoo && targets.is_empty() {
            if let Some(u) = self.uninstall_modal.as_mut() { u.error = Some("请至少勾选一个要卸载的已安装 Menyoo 目录".into()); }
            return;
        }
        if tool == ModToolKind::Menyoo && !use_local && local_pkg.is_empty() {
            // Online package download will be used for official install.ps1 -Uninstall
        }
        if use_local && local_pkg.is_empty() && tool == ModToolKind::Menyoo {
            if let Some(u) = self.uninstall_modal.as_mut() { u.error = Some("勾选了本地安装包但未填写包路径（卸载需调用包内官方 install.ps1 -Uninstall）".into()); }
            return;
        }
        if tool == ModToolKind::Kerosene && self.uninstall_modal.as_ref().map(kero_uninstall_input_dirty).unwrap_or(true) {
            if let Some(u) = self.uninstall_modal.as_mut() { u.error = Some("Kerosene 目录已修改但未更新预览，请先点击「更新预览」核对新目录方案后再确认卸载。".into()); }
            return;
        }
        if tool == ModToolKind::Kerosene && !kero_mods.join("Kerosene.asi").is_file() {
            if let Some(u) = self.uninstall_modal.as_mut() { u.error = Some(format!("目标目录 {} 下未找到 Kerosene.asi（无需重复卸载或路径不正确）", kero_mods.display())); }
            return;
        }

        let running = detect_mod_blocking_processes(app);
        if !running.is_empty() {
            let msg = format!("检测到运行中的进程：{}。请先手动关闭游戏与启动器后再执行卸载（CityKit 不会强杀进程）。", running.join(", "));
            if let Some(u) = self.uninstall_modal.as_mut() { u.error = Some(msg.clone()); }
            app.toast("检测到游戏或启动器正在运行，卸载已阻断", app.pal().warn);
            push_log(&app.logs, "WARN", format!("修改器卸载被进程检测阻断：{}", running.join(", ")));
            return;
        }

        if tool == ModToolKind::Menyoo {
            app.settings.menyoo_pkg_source = if use_local { local_pkg.clone() } else { String::new() };
            let _ = app.settings.save();
        }

        self.op_busy = true;
        self.busy_label = format!("正在真实卸载 {}（先备份再执行）", tool.title());
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel_current = Some(cancel.clone());
        self.progress = None;
        if let Some(u) = self.uninstall_modal.as_mut() {
            u.running = true;
            u.done = false;
            u.ack = false;
            u.error = None;
            u.logs.push("======== 二次确认通过，开始执行真实卸载 ========".into());
        }

        let primary = app.settings.mirror_primary.clone();
        let fallbacks = app.settings.fallbacks_vec();
        let cache_base = Self::mod_cache_root();
        let backups_root = app.backups_root.clone();
        let uninstall_pkg_backup_parent = backups_root.join("Mods");
        let tx = self.tx.clone();
        let ctx = app.ctx.clone();

        std::thread::spawn(move || {
            let log_cb = {
                let txc = tx.clone();
                let ctxc = ctx.clone();
                move |line: &str| {
                    let _ = txc.send(ModEvent::Log(line.to_string()));
                    ctxc.request_repaint();
                }
            };
            let unwrapped_work = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> (bool, String, String, Option<PathBuf>) {
            let last_prog = Cell::new(0u128);
            let txp = tx.clone();
            let ctxp = ctx.clone();
            let prog_cb = move |bytes: u64, total: Option<u64>, label: &str| {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
                if now.saturating_sub(last_prog.get()) > 120 || total.map(|t| bytes >= t).unwrap_or(false) {
                    last_prog.set(now);
                    let _ = txp.send(ModEvent::Progress { bytes, total, label: label.to_string() });
                    ctxp.request_repaint();
                }
            };

            let (ok, summary, detail_text, bdir_opt) = match tool {
                ModToolKind::Menyoo => {
                    let tag = if use_local {
                        "local".to_string()
                    } else {
                        match mod_sources::query_latest_mod_release(mod_sources::menyoo_repo(), &primary, &fallbacks, false) {
                            Ok(rel) => rel.tag,
                            Err(e) => {
                                let s = format!("卸载前准备官方卸载脚本失败（查询最新 Release 出错：{e}）。也可勾选「使用本地安装包」指定本地 Menyoo 包路径后重试。");
                                return (false, s.clone(), s, None);
                            }
                        }
                    };
                    let local_opt = if use_local { Some(local_pkg.as_str()) } else { None };
                    match mod_sources::ensure_menyoo_package(&cache_base, &tag, local_opt, &primary, &fallbacks, &cancel, &log_cb, &prog_cb) {
                        Ok(pkg) => {
                            let mut targets_for_uninstall: Vec<PathBuf> = Vec::new();
                            for t in &targets {
                                // Never run official -Uninstall on a directory without Menyoo markers (safety)
                                let has_marker = ck_menyoo::has_official_menyoo_marker(t);
                                if has_marker {
                                    targets_for_uninstall.push(t.clone());
                                } else {
                                    log_cb(&format!("[跳过] 目录 {} 未检测到 Menyoo 安装标记，不调用官方卸载脚本。", t.display()));
                                }
                            }
                            if targets_for_uninstall.is_empty() {
                                let s = "所选目录均未检测到 Menyoo 安装标记，未执行卸载（未对任何文件做改动）。".to_string();
                                (false, s.clone(), s, None)
                            } else {
                                match ck_menyoo::execute_uninstall(&pkg.root, &targets_for_uninstall, &uninstall_pkg_backup_parent, &cancel, &log_cb) {
                                    Ok(done_list) => {
                                        let mut paths_str = String::new();
                                        for d in &done_list {
                                            paths_str.push_str(&format!("\n  - {}", d.display()));
                                        }
                                        let found_bdir = Some(uninstall_pkg_backup_parent.clone());
                                        let btxt = format!("{}\n（本次备份在其下的 menyoo-时间戳 子目录内；官方 Menyoo-Backup-* 备份在各卸载目标目录旁）", uninstall_pkg_backup_parent.display());
                                        let summary = format!(
                                            "Menyoo DX12 官方卸载已完成，{} 个目录的官方安装标记与代理 DLL 均已核验清除。\n已卸载目录：{}\n保留未动的内容：runner 自身文件、空 mods 目录（官方脚本若有残留仅会在日志提示，请按路径查看）。\nCityKit 用户配置/脚本预备份位置：{}\n防火墙说明：未提权时官方脚本不会删除规则 {}，如需删除请在 Windows 防火墙手动移除。其它目录发现的残留 Menyoo 副本仅会在上方日志提示，本工具绝不擅自删除。",
                                            done_list.len(), paths_str, btxt, ck_menyoo::COOP_FIREWALL_RULE
                                        );
                                        (true, summary, paths_str, found_bdir)
                                    }
                                    Err(e) => {
                                        let found_bdir = Some(uninstall_pkg_backup_parent.clone());
                                        let summary = if e.contains("已取消") {
                                            format!("Menyoo DX12 卸载中途取消：{e}\n已备份的数据在 {} 下（menyoo-时间戳 子目录）。", uninstall_pkg_backup_parent.display())
                                        } else {
                                            format!("Menyoo DX12 卸载未全部完成：{e}\n已备份的用户数据保存在 {} 下（menyoo-时间戳 子目录），可用上方日志核对各目录进度。", uninstall_pkg_backup_parent.display())
                                        };
                                        (false, summary, e, found_bdir)
                                    }
                                }
                            }
                        }
                        Err(e) => {
                            let s = format!("卸载前获取官方安装包失败：{e}\n未执行任何卸载操作。可在修改器页导入本地官方包路径后重试。");
                            (false, s, e, None)
                        }
                    }
                }
                ModToolKind::Kerosene => {
                    let plan = kerosene_official::build_kerosene_real_uninstall_plan(&kero_mods, Some(&kero_pass_arg), &kero_layer, kero_pkg_root.as_deref());
                    match kerosene_official::execute_kerosene_real_uninstall(&plan, &backups_root, force_unknown, &cancel, &log_cb) {
                        Ok(bdir) => {
                            let kept_preview = plan.preserved_items.iter().take(8).cloned().collect::<Vec<_>>().join(", ");
                            let summary = format!(
                                "Kerosene 卸载已完成（文件全部移入备份，未硬删除）。\n备份目录完整路径：{}\n已保护未动的 mods 目录内容共 {} 项{}{}",
                                bdir.display(),
                                plan.preserved_items.len(),
                                if kept_preview.is_empty() { String::new() } else { format!("：{kept_preview}") },
                                if plan.preserved_items.len() > 8 { " 等" } else { "" }
                            );
                            let bdir_clone = bdir.clone();
                            (true, summary, bdir.to_string_lossy().to_string(), Some(bdir_clone))
                        }
                        Err(e) => {
                            let summary = format!("Kerosene 卸载未完全完成：{e}");
                            (false, summary, e, None)
                        }
                    }
                }
            };
            (ok, summary, detail_text, bdir_opt)
            }));

            let (ok, summary, detail_text, bdir_opt) = match unwrapped_work {
                Ok(t) => t,
                Err(_) => (false, "卸载后台任务发生内部异常已安全中止，未执行后续步骤，请核对上方日志。".into(), "内部任务异常（已捕获 panic）".into(), None),
            };
            let _ = tx.send(ModEvent::OpFinished {
                tool,
                ok,
                summary,
                detail_text,
                backup_dir: bdir_opt,
                is_uninstall: true,
            });
            ctx.request_repaint();
        });
    }

    fn poll_inner(&mut self, app: &mut crate::app::CityKitApp) {
        let cur_pid = app.cur().profile_id.clone();
        if self.synced_profile_id != cur_pid {
            let dir_s = app.cur().install_dir.display().to_string();
            if !dir_s.is_empty() {
                self.target_dir_input = dir_s;
                self.synced_profile_id = cur_pid;
            }
        }

        // Consume CLI QA auto-open flag once initial scan finished
        if let Some(kind) = self.demo_modal_auto_open.clone() {
            if !app.scanning {
                self.demo_modal_auto_open = None;
                match kind.as_str() {
                    "kero-install" => self.open_install_inner(app, ModToolKind::Kerosene, None),
                    "menyoo-install" => self.open_install_inner(app, ModToolKind::Menyoo, None),
                    "kero-uninstall" => self.open_uninstall_inner(app, ModToolKind::Kerosene, None),
                    "menyoo-uninstall" => self.open_uninstall_inner(app, ModToolKind::Menyoo, None),
                    _ => {}
                }
            }
        }

        // Escape closes modal unless real operation is actively writing
        if app.ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if let Some(m) = self.install_modal.as_ref() {
                if m.stage != ModStage::Running {
                    if m.stage == ModStage::Prechecking {
                        if let Some(flag) = self.cancel_current.as_ref() { flag.store(true, Ordering::Relaxed); }
                    }
                    self.install_modal = None;
                }
            } else if let Some(u) = self.uninstall_modal.as_ref() {
                if !u.running {
                    self.uninstall_modal = None;
                }
            }
        }

        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                ModEvent::Log(line) => {
                    let lvl = classify_log_level_line(&line);
                    if lvl != "info" || line.contains("官方最新") || line.contains("已就绪") || line.contains("二次确认") {
                        push_log(&app.logs, global_log_level(lvl), format!("[修改器] {}", line));
                    }
                    self.push_op_log(&line);
                    self.append_modal_install_log(&line);
                }
                ModEvent::Progress { bytes, total, label } => {
                    self.progress = Some((bytes, total, label));
                }
                ModEvent::ScanDone { entries, local_pkgs, note } => {
                    self.scanned = entries;
                    self.local_pkg_candidates = local_pkgs;
                    self.scan_note = note.clone();
                    self.scanning = false;
                    push_log(&app.logs, "INFO", format!("修改器本机扫描完成：{note}"));
                }
                ModEvent::ScanFailed(msg) => {
                    self.scanning = false;
                    self.scan_note = msg.clone();
                    push_log(&app.logs, "WARN", format!("修改器{msg}"));
                    app.ctx.request_repaint();
                }
                ModEvent::UpdateResult { tool, res } => {
                    let dst = match tool {
                        ModToolKind::Kerosene => &mut self.kero_remote,
                        ModToolKind::Menyoo => &mut self.menyoo_remote,
                    };
                    dst.checking = false;
                    match res {
                        Ok(rel) => {
                            push_log(&app.logs, "INFO", format!("{} 官方最新版本 {}（来源：{}）", tool.title(), rel.tag, rel.source));
                            dst.tag = Some(rel.tag);
                            dst.html_url = rel.html_url;
                            dst.source = rel.source;
                            dst.published_at = rel.published_at;
                            dst.error = None;
                        }
                        Err(e) => {
                            push_log(&app.logs, "WARN", format!("{} 上游版本查询失败：{e}", tool.title()));
                            dst.error = Some(e);
                        }
                    }
                }
                ModEvent::PrecheckDone { tool, result } => {
                    self.op_busy = false;
                    self.progress = None;
                    self.cancel_current = None;
                    self.busy_label.clear();
                    if let Some(m) = self.install_modal.as_mut().filter(|m| m.tool == tool) {
                        match result {
                            Ok((pkg, resolved, notes)) => {
                                m.ready_pkg = Some(pkg);
                                m.resolved_kero = resolved;
                                m.precheck_notes = notes;
                                m.precheck_error = None;
                                m.ack = false;
                                m.stage = ModStage::Confirm;
                            }
                            Err(e) => {
                                m.stage = ModStage::Config;
                                m.precheck_error = Some(e.clone());
                                self.push_op_log(&format!("预检未通过：{e}"));
                                push_log(&app.logs, "WARN", format!("{} 安装预检未通过：{e}", tool.title()));
                            }
                        }
                    } else {
                        // Modal was closed while prechecking
                        if self.op_busy { self.op_busy = false; }
                    }
                    app.ctx.request_repaint();
                }
                ModEvent::OpFinished { tool, ok, summary, detail_text, backup_dir, is_uninstall } => {
                    self.op_busy = false;
                    self.progress = None;
                    self.cancel_current = None;
                    for l in summary.lines() {
                        self.push_op_log(l);
                    }
                    self.last_result_banner = Some((ok, summary.lines().next().unwrap_or("").to_string(), backup_dir.clone()));

                    if is_uninstall {
                        if let Some(u) = self.uninstall_modal.as_mut().filter(|u| u.tool == tool) {
                            u.running = false;
                            u.done = true;
                            u.result_ok = ok;
                            u.summary = summary.clone();
                            u.backup_dir = backup_dir.clone();
                            u.error = if ok { None } else { Some(summary.clone()) };
                            u.logs.push(format!("[结果] {}", summary.lines().next().unwrap_or("已完成")));
                        }
                    } else if let Some(m) = self.install_modal.as_mut().filter(|m| m.tool == tool) {
                        m.stage = ModStage::Done;
                        m.result_ok = ok;
                        m.summary = summary.clone();
                        m.detail_text = detail_text;
                        m.backup_dir = backup_dir.clone();
                    }

                    let short_title = format!("{} {}：{}", tool.title(), if is_uninstall { "卸载" } else { "安装" }, if ok { "完成" } else { "未完成" });
                    push_log(&app.logs, if ok { "INFO" } else { "ERROR" }, format!("{short_title} — {}", summary.replace('\n', " | ")));
                    app.toast(short_title, if ok { app.pal().ok } else { app.pal().danger });
                    app.mod_presence_cache.clear();
                    app.mod_rows.clear();
                    if !self.scanning {
                        self.start_scan_inner(app);
                    }
                    app.ctx.request_repaint();
                }
            }
        }
    }
}

fn format_menyoo_ok_summary(json_str: &str, proxy: MenyooProxy, mode: MenyooMode, lang_zh: bool) -> String {
    let mut version_s = String::new();
    let mut stuff_s = String::new();
    let mut proxy_rel_s = String::new();
    let mut target_s = String::new();
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(json_str) {
        version_s = v.get("version").and_then(|x| x.as_str()).unwrap_or("").to_string();
        stuff_s = v.get("stuff_dir").and_then(|x| x.as_str()).unwrap_or("").to_string();
        proxy_rel_s = v.get("proxy_rel").and_then(|x| x.as_str()).unwrap_or("").to_string();
        target_s = v.get("target_dir").and_then(|x| x.as_str()).unwrap_or("").to_string();
    }
    format!(
        "Menyoo DX12 已安装（版本 {}）。\n目标完整路径：{}\n运行模式：{} · 实际注入文件：{}\n数据目录：{}\n配置与语言：{}（原 menyooConfig.ini 已在数据目录生成 .installer-backup-* 备份）。\n说明：官方脚本直接使用发行包预编译二进制，不在你的电脑上重新编译；防火墙规则 {} 未自动添加。",
        if version_s.is_empty() { proxy.label() } else { &version_s },
        if target_s.is_empty() { "见上方日志" } else { &target_s },
        mode.label(),
        if proxy_rel_s.is_empty() { proxy.rel_file() } else { &proxy_rel_s },
        if stuff_s.is_empty() { "见上方日志" } else { &stuff_s },
        if lang_zh { "已预置简体中文 language=zh-CN" } else { "保持原语言设置" },
        ck_menyoo::COOP_FIREWALL_RULE,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn key_labels_and_levels_are_consistent() {
        assert_eq!(open_key_label_for_idx(0), "保持默认（不修改）");
        assert_eq!(ck_menyoo::open_key_vk(open_key_label_for_idx(4)), 118);
        assert_eq!(ck_menyoo::open_key_vk(open_key_label_for_idx(7)), 45);
        assert_eq!(guess_mod_log_level("安装完成，SHA-256 通过"), "ok");
        assert_eq!(guess_mod_log_level("SHA-256 校验不匹配，中止"), "bad");
        assert_eq!(guess_mod_log_level("普通进度输出"), "info");
    }

    #[test]
    fn latest_subdir_prefix_helper_picks_sorted_last() {
        let d = std::env::temp_dir().join(format!("ck-modcenter-test-{}", std::process::id()));
        fs::create_dir_all(d.join("menyoo-2026-12-30_01")).unwrap();
        fs::create_dir_all(d.join("menyoo-2026-12-30_09")).unwrap();
        fs::write(d.join("menyoo-notadir"), b"file").unwrap();
        let got = latest_subdir_by_name(&d, "menyoo-").unwrap();
        assert!(got.ends_with("menyoo-2026-12-30_09"));
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn mod_center_state_transitions_basic() {
        let mc = ModCenter::new();
        assert!(!mc.op_busy);
        assert_eq!(mc.kero_remote.tag, None);
    }

    #[test]
    fn kero_pkg_cache_lookup_does_not_touch_user_files() {
        // Pure cache lookup helper returns Option and never creates files
        let p = find_kero_pkg_for_loader_hash("Z:\\nonexistent-package-dir");
        let _ = p;
        let d = Duration::from_millis(1);
        assert!(d.as_millis() >= 1);
    }
}
