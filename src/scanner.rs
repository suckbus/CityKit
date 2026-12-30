use crate::icons;
use crate::models::{push_log, AppSettings, InstanceInfo, SharedLogs};
use ck_profiles::RuntimeMode;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

pub enum BgMsg {
    ScanDone(Vec<InstanceInfo>),
    IconsReady(Vec<(String, egui::ColorImage)>),
    /// (cache_key, root_dir, statuses)
    RtDone(String, PathBuf, Vec<ck_runtimes::PackageStatus>),
    /// (cache_key, root_dir, plan)
    PlanDone(String, PathBuf, ck_uninstall::CleanupPlan),
    TaskProgress(u64, String),
    /// (task_id, downloaded_bytes, total_bytes, detail_label)
    TaskBytes(u64, u64, u64, String),
    ReuseDone(String, PathBuf, Vec<(String, PathBuf, PathBuf)>),
    TaskDone { id: u64, ok: bool, message: String },
    UpdateResults(Vec<ReleaseInfo>),
    SelfUpdateResult(String),
    /// (latency_ms, reachable, target_prefix_string)
    MirrorLatency(u64, bool, String),
}

#[derive(Debug, Clone)]
pub struct ReleaseInfo {
    pub key: String,
    pub tag: String,
    pub html_url: String,
    pub note: String,
}

pub fn cache_key(profile_id: &str, dir: &Path) -> String {
    format!("{}|{}", profile_id, dir.to_string_lossy().to_lowercase())
}

fn candidate_dirs(scan_roots: &[String]) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    for root in scan_roots {
        let rp = PathBuf::from(root.trim());
        if rp.as_os_str().is_empty() || !rp.is_dir() {
            continue;
        }
        if let Ok(rd) = std::fs::read_dir(&rp) {
            for e in rd.flatten() {
                if let Ok(ft) = e.file_type() {
                    if ft.is_dir() {
                        dirs.push(e.path());
                        let dname = e.file_name().to_string_lossy().to_string();
                        if dname.contains("网盘") || dname.contains("发布") {
                            if let Ok(sub) = std::fs::read_dir(e.path()) {
                                for se in sub.flatten().take(80) {
                                    if let Ok(ft2) = se.file_type() {
                                        if ft2.is_dir() {
                                            dirs.push(se.path());
                                            if dname.contains("网盘") {
                                                if let Ok(sub2) = std::fs::read_dir(se.path()) {
                                                    for sse in sub2.flatten().take(40) {
                                                        if let Ok(ft3) = sse.file_type() {
                                                            if ft3.is_dir() {
                                                                dirs.push(sse.path());
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    // Filter %LOCALAPPDATA% subdirs by launcher-related names BEFORE enumerating (avoid 400 dir read_dirs)
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        if let Ok(rd) = std::fs::read_dir(&local) {
            for e in rd.flatten().take(500) {
                let name = e.file_name().to_string_lossy().to_lowercase();
                let hint = ["vodka", "tequila", "larp", "darner", "victory", "suspect", "bogdy", "lmb", "skuza"]
                    .iter()
                    .any(|k| name.contains(k));
                if !hint { continue; }
                if let Ok(ft) = e.file_type() {
                    if ft.is_dir() {
                        dirs.push(e.path());
                    }
                }
            }
        }
    }
    dirs
}

pub fn find_executable_in_dir(dir: &Path, names: &[&str]) -> Option<PathBuf> {
    let rd = std::fs::read_dir(dir).ok()?;
    let entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    for name in names {
        for p in &entries {
            if p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.eq_ignore_ascii_case(name))
                .unwrap_or(false)
            {
                return Some(p.clone());
            }
        }
    }
    None
}

/// Match launcher profile from pre-collected lowercase file names (no per-profile disk scan).
fn match_profile_from_names(lower_names: &HashSet<String>) -> Option<ck_profiles::LauncherProfile> {
    let profiles = ck_profiles::all_profiles();
    let priority = ["vodka-continued", "tequila", "suspect", "vodka", "lmb", "larpcity", "victory", "darner", "larp"];
    for pid in priority {
        if let Some(p) = profiles.iter().find(|p| p.id == pid) {
            let hit = p.exe_names.iter().any(|n| lower_names.contains(&n.to_lowercase()))
                || p.launcher_exe_names.iter().any(|n| lower_names.contains(&n.to_lowercase()));
            if hit {
                return Some(p.clone());
            }
        }
    }
    None
}

pub fn build_instances_sync(settings: &AppSettings) -> Vec<InstanceInfo> {
    let dirs = candidate_dirs(&settings.scan_roots);
    // Index each directory's filenames once (replaces 9x read_dir per dir)
    let mut indexed: Vec<(PathBuf, HashSet<String>, Option<ck_profiles::LauncherProfile>)> = Vec::new();
    for d in &dirs {
        if let Ok(rd) = std::fs::read_dir(d) {
            let mut names = HashSet::new();
            for e in rd.flatten().take(600) {
                if let Some(n) = e.file_name().to_str() {
                    names.insert(n.to_lowercase());
                }
            }
            let prof = match_profile_from_names(&names);
            indexed.push((d.clone(), names, prof));
        }
    }

    let mut out = Vec::new();
    let mut used_dirs: Vec<PathBuf> = Vec::new();
    let mut pre_claimed: HashMap<String, PathBuf> = HashMap::new();
    for (pid, c) in &settings.custom_paths {
        let cp = PathBuf::from(c.trim());
        if cp.is_dir() && !used_dirs.contains(&cp) {
            used_dirs.push(cp.clone());
            pre_claimed.insert(pid.clone(), cp);
        }
    }

    for prof in ck_profiles::all_profiles() {
        let mut chosen: Option<PathBuf> = pre_claimed.get(prof.id).cloned();
        if chosen.is_none() {
            for (d, _, p_opt) in &indexed {
                if used_dirs.contains(d) { continue; }
                if p_opt.as_ref().map(|p| p.id == prof.id).unwrap_or(false) {
                    used_dirs.push(d.clone());
                    chosen = Some(d.clone());
                    break;
                }
            }
        }

        let fallback_icon_id = prof.id.to_string();
        if let Some(install_dir) = chosen {
            let engine_exe = find_executable_in_dir(&install_dir, prof.exe_names);
            let launcher_exe = find_executable_in_dir(&install_dir, prof.launcher_exe_names);
            let icon_exe = launcher_exe.clone().or_else(|| engine_exe.clone());
            let ver = launcher_exe
                .as_ref()
                .and_then(|p| ck_uninstall::read_pe_version(p))
                .or_else(|| engine_exe.as_ref().and_then(|p| ck_uninstall::read_pe_version(p)));
            let installed = engine_exe.is_some() || launcher_exe.is_some() || settings.custom_paths.contains_key(prof.id);
            out.push(InstanceInfo {
                profile_id: prof.id.to_string(),
                name: prof.name.to_string(),
                install_dir,
                engine_exe,
                launcher_exe,
                version: ver,
                installed,
                icon_exe,
                fallback_icon_id,
            });
        } else {
            out.push(InstanceInfo {
                profile_id: prof.id.to_string(),
                name: prof.name.to_string(),
                install_dir: PathBuf::new(),
                engine_exe: None,
                launcher_exe: None,
                version: None,
                installed: false,
                icon_exe: None,
                fallback_icon_id,
            });
        }
    }
    out
}

pub fn build_best_icon_for(inst: &InstanceInfo) -> Option<egui::ColorImage> {
    let mut ci = inst.icon_exe.as_ref().and_then(|p| icons::extract_exe_icon(p));
    let generic = ci.as_ref().map(|c| icons::is_generic_default_icon(c) || c.size[0] < 48 || !icons::icon_has_solid_content(c)).unwrap_or(true);
    if inst.fallback_icon_id == "lmb" || generic {
        if let Some(png) = icons::fallback_png_for(&inst.fallback_icon_id) {
            if let Some(fb) = icons::decode_png_color_image(png) {
                if !icons::is_generic_default_icon(&fb) {
                    return Some(fb);
                }
            }
        }
        // Generic/default exe icon -> None means UI renders a clean monogram character tile
        if generic { return None; }
    }
    ci
}

pub fn spawn_full_scan(settings: AppSettings, tx: Sender<BgMsg>, logs: SharedLogs, ctx: egui::Context) {
    std::thread::spawn(move || {
        push_log(&logs, "INFO", "开始只读扫描启动器实例与 PE 版本");
        let instances = build_instances_sync(&settings);
        let found = instances.iter().filter(|i| i.installed).count();
        push_log(&logs, "INFO", format!("实例扫描完成：共 {} 个档案，检测到 {} 个已安装实例", instances.len(), found));
        let _ = tx.send(BgMsg::ScanDone(instances.clone()));
        ctx.request_repaint();

        // Extract official icons on background thread so UI never blocks on COM
        let mut imgs = Vec::new();
        for inst in &instances {
            if let Some(ci) = build_best_icon_for(inst) {
                imgs.push((inst.profile_id.clone(), ci));
            }
        }
        let _ = tx.send(BgMsg::IconsReady(imgs));
        ctx.request_repaint();
    });
}

pub fn spawn_runtime_scan(key: String, root: PathBuf, profile_id: String, tx: Sender<BgMsg>, ctx: egui::Context) {
    std::thread::spawn(move || {
        let statuses = ck_runtimes::scan_root(&root, &profile_id);
        let _ = tx.send(BgMsg::RtDone(key, root, statuses));
        ctx.request_repaint();
    });
}

pub fn spawn_cleanup_plan(
    key: String,
    inst: InstanceInfo,
    all_dirs: Vec<(String, PathBuf)>,
    tx: Sender<BgMsg>,
    logs: SharedLogs,
    ctx: egui::Context,
) {
    std::thread::spawn(move || {
        push_log(&logs, "INFO", format!("开始统计「{}」目录占用与联接关系（只读，不跟随 Junction）", inst.name));
        let plan = ck_uninstall::build_cleanup_plan(
            &inst.profile_id,
            &inst.name,
            &inst.install_dir,
            &all_dirs,
        );
        push_log(&logs, "INFO", format!("「{}」清理计划已生成：{} 个候选项", inst.name, plan.items.len()));
        let root = inst.install_dir.clone();
        let _ = tx.send(BgMsg::PlanDone(key, root, plan));
        ctx.request_repaint();
    });
}

pub fn mode_label(mode: RuntimeMode) -> &'static str {
    match mode {
        RuntimeMode::VodkaManifest => "VODKA 运行库清单",
        RuntimeMode::VcManifest => "Vodka Continued 运行库清单",
        RuntimeMode::TequilaManifest => "Tequila 运行库清单",
        RuntimeMode::SelfManaged => "启动器自管运行库",
        RuntimeMode::Bundled => "官方包已自带运行库",
    }
}
