use crate::actions;
use crate::models::{push_log, AppSettings, BgTask, InstanceInfo, SharedLogs};
use crate::scanner::{cache_key, BgMsg, ReleaseInfo};
use crate::theme::{apply_theme_palette, Palette, ThemeKind};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const BILIBILI_URL: &str = "https://space.bilibili.com/192426856";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Page {
    Overview,
    Runtimes,
    Updates,
    Mods,
    Uninstall,
    Backups,
    Logs,
    Settings,
}

impl Page {
    pub const NAV: [Page; 7] = [
        Page::Overview,
        Page::Runtimes,
        Page::Updates,
        Page::Mods,
        Page::Uninstall,
        Page::Backups,
        Page::Settings,
    ];
    pub fn title(self) -> &'static str {
        match self {
            Page::Overview => "总览",
            Page::Runtimes => "运行库",
            Page::Updates => "更新与汉化",
            Page::Mods => "修改器",
            Page::Uninstall => "卸载清理",
            Page::Backups => "备份管理",
            Page::Logs => "运行日志",
            Page::Settings => "设置",
        }
    }
    pub fn index(self) -> usize {
        match self {
            Page::Overview => 0,
            Page::Runtimes => 1,
            Page::Updates => 2,
            Page::Mods => 3,
            Page::Uninstall => 4,
            Page::Backups => 5,
            Page::Settings => 6,
            Page::Logs => 7,
        }
    }
}

#[derive(Clone)]
/// Steamcommunity_302 同款快照圆形揭示状态机：
/// 先抓一帧旧界面整屏截图（此时主题尚未切换），拿到截图后立刻切新主题并绘制新界面，
/// 顶层用旧截图挖一个从点击处扩散的圆洞；连点时按 s302 的 skipTransition 逻辑直接落新主题。
pub enum ThemeReveal {
    WaitingShot {
        target: ThemeKind,
        origin: egui::Pos2,
        max_r: f32,
        dur_ms: f32,
        requested_at: Instant,
        req_sent: bool,
    },
    Running {
        tex: egui::TextureHandle,
        image: egui::ColorImage,
        r_cleared: f32,
        origin: egui::Pos2,
        max_r: f32,
        dur_ms: f32,
        start: Instant,
    },
}

#[derive(Clone)]
pub struct RtInstallRequest {
    pub profile_id: String,
    pub ck: String,
    pub root: PathBuf,
    pub ids: Vec<String>,
    pub kind_label: String,
    pub ack: bool,
    pub force_redownload: bool,
}

pub struct UninstallConfirm {
    pub profile_id: String,
    pub ck: String,
    pub step: u8,
    pub ack_text: String,
    pub ack_final: bool,
}

pub struct KeroWizard {
    pub target_profile_id: String,
    pub target_name: String,
    pub target_root: PathBuf,
    pub step: u8,
    pub hotkey: String,
    pub chinese_menu: bool,
    pub plan: Option<ck_mods::KerosenePlan>,
    pub install_bat_found: bool,
}

#[derive(Debug, Clone)]
pub struct EntryRow {
    pub name: String,
    pub rel: String,
    pub full: PathBuf,
    pub exists: bool,
    pub version: String,
    pub role: String,
}

#[derive(Debug, Clone)]
pub struct MenyooCand {
    pub root: PathBuf,
    pub script_dir: PathBuf,
    pub has_script: bool,
    pub summary: String,
}

fn override_key(ck: &str, path: &Path) -> String {
    format!("{}::{}", ck, path.to_string_lossy().to_lowercase())
}

pub fn kero_loader_rel(profile_id: &str) -> Option<&'static str> {
    ck_mods::planned_loader_rel_for_profile(profile_id)
}

pub fn fmt_size(b: u64) -> String {
    if b >= 1024 * 1024 * 1024 {
        format!("{:.2} GiB", b as f64 / (1024.0 * 1024.0 * 1024.0))
    } else if b >= 1024 * 1024 {
        format!("{:.1} MiB", b as f64 / (1024.0 * 1024.0))
    } else if b >= 1024 {
        format!("{:.1} KiB", b as f64 / 1024.0)
    } else {
        format!("{b} B")
    }
}

pub struct CityKitApp {
    pub ctx: egui::Context,
    pub settings: AppSettings,
    pub theme: ThemeKind,
    pub theme_reveal: Option<ThemeReveal>,
    pub demo_mode: bool,
    pub demo_tick: u32,
    pub live_pal: Palette,
    pub applied_theme: ThemeKind,
    pub applied_pal: Palette,

    pub instances: Vec<InstanceInfo>,
    pub selected_id: String,
    pub icons_tex: HashMap<String, egui::TextureHandle>,
    pub logo_tex: Option<egui::TextureHandle>,

    pub tx: Sender<BgMsg>,
    pub rx: Receiver<BgMsg>,
    next_task_id: u64,

    // Keyed by cache_key (profile_id + install_dir)
    pub rt_status: HashMap<String, Vec<ck_runtimes::PackageStatus>>,
    pub rt_scanning: HashSet<String>,
    pub rt_pkgs: HashMap<String, Vec<ck_runtimes::Package>>,
    pub rt_open_targets: HashMap<String, Vec<Option<PathBuf>>>,
    pub install_modal: Option<RtInstallRequest>,
    pub reuse_preview: HashMap<String, Vec<(String, PathBuf, PathBuf)>>,
    pub reuse_loading: HashSet<String>,
    pub donor_dirs: Vec<PathBuf>,
    pub prefer_local_reuse: bool,
    pub mirror_latency_ms: Option<u64>,
    pub mirror_latency_ok: bool,
    pub mirror_checking: bool,
    pub mirror_last_target: String,
    pub mirror_last_check: Option<Instant>,

    pub update_results: HashMap<String, ReleaseInfo>,
    pub updates_checking: bool,
    pub self_update_checking: bool,
    pub self_update_result: Option<String>,
    pub updates_show_all: bool,

    // Keyed by cache_key; checkbox overrides keyed by (cache_key, item path)
    pub plans: HashMap<String, ck_uninstall::CleanupPlan>,
    pub plan_roots: HashMap<String, PathBuf>,
    pub plan_loading: HashSet<String>,
    pub plan_open_kinds: HashMap<String, Vec<u8>>,
    pub checked_overrides: HashMap<String, bool>,
    pub uninstall_filter: u8,
    pub uninstall_confirm: Option<UninstallConfirm>,
    pub dry_run_dir: PathBuf,
    pub backups_root: PathBuf,
    pub backups_dir_edit: String,
    pub backups_list: Vec<(String, u64)>,
    pub backups_loaded: bool,
    pub backup_delete_target: Option<String>,

    pub mod_rows: HashMap<String, Vec<EntryRow>>,
    pub menyoo_cands: HashMap<String, Vec<MenyooCand>>,
    pub kero_wizard: Option<KeroWizard>,
    pub mod_presence_cache: HashMap<String, crate::mod_uninstall::ModPresence>,
    pub mod_uninstall_open: Option<crate::mod_uninstall::ModUninstallKind>,
    pub mod_uninstall_root: PathBuf,
    pub mod_uninstall_pid: String,
    pub mod_uninstall_plan: Option<crate::mod_uninstall::ModUninstallPlan>,
    pub mod_uninstall_checked: HashMap<String, bool>,
    pub mod_uninstall_firewall: bool,

    pub page: Page,
    pub page_changed_at: Instant,
    pub scanning: bool,
    pub overview_list_view: bool,
    pub path_bar_open: bool,
    pub desktop_prompt_open: bool,
    pub desktop_dont_ask_again: bool,
    pub path_edit: String,
    pub scan_roots_edit: String,
    pub scan_setup_open: bool,
    pub scan_setup_input: String,
    pub scan_setup_msg: Option<String>,
    pub auto_scan_running: bool,
    pub auto_scan_from_setup: bool,
    pub rescan_queued: bool,
    pub mod_cache_dir_edit: String,
    pub toasts: Vec<(String, egui::Color32, Instant)>,
    pub tasks: Vec<BgTask>,
    pub task_fraction: HashMap<u64, f32>,
    pub task_detail: HashMap<u64, String>,
    pub logs: SharedLogs,
    pub log_view_buf: String,
    pub patch_notes_open: bool,
    pub sponsor_open: bool,
    pub isolation_modal: Option<crate::isolation_ui::IsolationModalState>,
    pub iso_card_cache: crate::isolation_ui::IsolationCardCache,
    pub demo_iso_modal_pending: bool,
    pub demo_tq_modal_pending: bool,
    pub demo_select_pending: Option<String>,
    pub demo_kero_pending: bool,
    pub mod_center: crate::mod_center::ModCenter,
}

impl CityKitApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        // Borrowed Cow::Borrowed via from_static uses zero-copy FontRef in epaint (skips the bytes.clone()
        // into FontVec at fonts.rs:206), cutting one 18.79 MiB heap copy. Load msyh from system at runtime
        // (never redistributed in exe to respect font licensing).
        let mut fonts = egui::FontDefinitions::default();
        // 运行时从系统字体目录读取（不随程序分发中文字体），非简体中文版 Windows 按回退链尝试。
        let windir = std::env::var_os("WINDIR").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from("C:\\Windows"));
        let font_dir = windir.join("Fonts");
        let mut font_loaded = None;
        for fname in ["msyh.ttc", "msyhbd.ttc", "msjh.ttc", "simhei.ttf", "simsun.ttc"] {
            let fp = font_dir.join(fname);
            if let Ok(bytes) = std::fs::read(&fp) {
                let leaked: &'static [u8] = Box::leak(bytes.into_boxed_slice());
                fonts.font_data.insert("cjk-ui".into(), egui::FontData::from_static(leaked).into());
                font_loaded = Some(fname);
                break;
            }
        }
        match font_loaded {
            Some(name) => {
                if let Some(list) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
                    list.insert(0, "cjk-ui".into());
                }
                // 日志页等使用 Monospace；egui 默认等宽字体不含中文，追加 CJK 回退避免显示成方框字
                if let Some(list) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
                    list.push("cjk-ui".into());
                }
                eprintln!("[CityKit] system CJK font loaded: {}", name);
            }
            None => {
                eprintln!("[CityKit] WARNING: no CJK font found in {} (msyh/simhei/simsun fallback all missing); Chinese text may not render", font_dir.display());
            }
        }
        cc.egui_ctx.set_fonts(fonts);
        // Avoid Ctrl+scroll/key zoom accumulating permanent per-zoom Fonts copies
        cc.egui_ctx.options_mut(|o| { o.zoom_with_keyboard = false; });

        let settings = AppSettings::load();
        crate::models::set_mod_cache_root(settings.mod_cache_root_path());
        let theme = settings.theme;
        let pal = theme.palette();
        apply_theme_palette(&cc.egui_ctx, &pal, theme == ThemeKind::Light);

        // Immediate placeholder instances (zero disk scan on first paint) -> background scan fills real paths.
        let mut instances: Vec<InstanceInfo> = ck_profiles::all_profiles().iter().map(|p| InstanceInfo {
            profile_id: p.id.to_string(),
            name: p.name.to_string(),
            install_dir: PathBuf::new(),
            engine_exe: None,
            launcher_exe: None,
            version: None,
            installed: false,
            icon_exe: None,
            fallback_icon_id: p.id.to_string(),
        }).collect();
        if instances.is_empty() {
            instances.push(InstanceInfo {
                profile_id: "vodka".into(), name: "VODKA".into(), install_dir: PathBuf::new(),
                engine_exe: None, launcher_exe: None, version: None, installed: false, icon_exe: None, fallback_icon_id: "vodka".into(),
            });
        }

        let mut icons_tex = HashMap::new();
        for inst in &instances {
            if let Some(png) = crate::icons::fallback_png_for(&inst.fallback_icon_id) {
                if let Some(ci) = crate::icons::decode_png_color_image(png) {
                    let t = cc.egui_ctx.load_texture(format!("icon-{}", inst.profile_id), ci, egui::TextureOptions::LINEAR);
                    icons_tex.insert(inst.profile_id.clone(), t);
                }
            }
        }
        let logo_tex = crate::icons::decode_png_color_image(include_bytes!("../assets/logo-256.png"))
            .map(|ci| cc.egui_ctx.load_texture("citykit-logo", ci, egui::TextureOptions::LINEAR));

        let (tx, rx) = channel();
        let logs: SharedLogs = Arc::new(Mutex::new(Vec::new()));
        push_log(&logs, "INFO", format!("CityKit {} 启动，Rust + egui 原生模式", env!("CARGO_PKG_VERSION")));

        let mut rt_pkgs = HashMap::new();
        rt_pkgs.insert("tequila".to_string(), ck_runtimes::packages_for("tequila"));
        rt_pkgs.insert("vodka".to_string(), ck_runtimes::packages_for("vodka"));
        rt_pkgs.insert("vodka-continued".to_string(), ck_runtimes::packages_for("vodka-continued"));

        let data_root = AppSettings::data_root();
        let scan_roots_edit = settings.scan_roots.join("\n");
        let mod_cache_dir_edit = settings.mod_cache_dir.clone();
        // 第一次打开（从未完成引导且没有任何扫描目录/自定义路径）时弹出目录引导；
        // --first-run-setup 用于预览验收时强制显示该弹窗。
        let first_run_needed = !settings.first_run_prompted
            && settings.scan_roots.iter().all(|s| s.trim().is_empty())
            && settings.custom_paths.is_empty();
        let scan_setup_open = first_run_needed || std::env::args().any(|a| a == "--first-run-setup");
        let ctx = cc.egui_ctx.clone();

        let show_desktop_prompt = !settings.allow_desktop_launch && actions::running_from_desktop_root();
        let initial_backups_root = if settings.backups_dir.trim().is_empty() { data_root.join("backups") } else { PathBuf::from(settings.backups_dir.trim()) };
        let initial_backups_edit = settings.backups_dir.clone();
        let mut app = Self {
            ctx: ctx.clone(),
            settings,
            theme,
            theme_reveal: None,
            demo_mode: std::env::args().any(|a| a == "--demo-mode"),
            demo_tick: 0,
            live_pal: pal,
            applied_theme: theme,
            applied_pal: pal,
            instances,
            selected_id: "vodka".into(),
            icons_tex,
            logo_tex,
            tx,
            rx,
            next_task_id: 1,
            rt_status: HashMap::new(),
            rt_scanning: HashSet::new(),
            rt_pkgs,
            rt_open_targets: HashMap::new(),
            install_modal: None,
            reuse_preview: HashMap::new(),
            reuse_loading: HashSet::new(),
            donor_dirs: Vec::new(),
            prefer_local_reuse: true,
            mirror_latency_ms: None,
            mirror_latency_ok: false,
            mirror_checking: false,
            mirror_last_target: String::new(),
            mirror_last_check: None,
            update_results: HashMap::new(),
            updates_checking: false,
            self_update_checking: false,
            self_update_result: None,
            updates_show_all: false,
            plans: HashMap::new(),
            plan_roots: HashMap::new(),
            plan_loading: HashSet::new(),
            plan_open_kinds: HashMap::new(),
            checked_overrides: HashMap::new(),
            uninstall_filter: 0,
            uninstall_confirm: None,
            dry_run_dir: data_root.join("dry-run"),
            backups_root: initial_backups_root,
            backups_dir_edit: initial_backups_edit,
            backups_list: Vec::new(),
            backups_loaded: false,
            backup_delete_target: None,
            mod_rows: HashMap::new(),
            menyoo_cands: HashMap::new(),
            kero_wizard: None,
            mod_presence_cache: HashMap::new(),
            mod_uninstall_open: None,
            mod_uninstall_root: PathBuf::new(),
            mod_uninstall_pid: String::new(),
            mod_uninstall_plan: None,
            mod_uninstall_checked: HashMap::new(),
            mod_uninstall_firewall: false,
            page: initial_page_from_args(),
            page_changed_at: Instant::now(),
            scanning: true,
            overview_list_view: true,
            path_bar_open: false,
            desktop_prompt_open: show_desktop_prompt,
            desktop_dont_ask_again: false,
            path_edit: String::new(),
            scan_roots_edit,
            scan_setup_open,
            scan_setup_input: String::new(),
            scan_setup_msg: None,
            auto_scan_running: false,
            auto_scan_from_setup: false,
            rescan_queued: false,
            mod_cache_dir_edit,
            toasts: Vec::new(),
            tasks: Vec::new(),
            task_fraction: HashMap::new(),
            task_detail: HashMap::new(),
            logs,
            log_view_buf: String::new(),
            patch_notes_open: false,
            sponsor_open: false,
            isolation_modal: None,
            iso_card_cache: Default::default(),
            demo_iso_modal_pending: std::env::args().any(|x| x == "--demo-isolation-modal"),
            demo_tq_modal_pending: std::env::args().any(|x| x == "--demo-tequila-modal"),
            demo_select_pending: select_arg_from_cli(),
            demo_kero_pending: std::env::args().any(|x| x == "--kero-wizard"),
            mod_center: crate::mod_center::ModCenter::new(),
        };
        // Auto-show Patch Notes once per CityKit version (skipped for scripted QA launches with --page / --demo).
        {
            let cur_ver = env!("CARGO_PKG_VERSION");
            let qa_args = std::env::args().any(|a| a == "--page" || a.starts_with("--demo") || a == "--patch-notes");
            if app.settings.last_patch_notes_version != cur_ver {
                app.settings.last_patch_notes_version = cur_ver.to_string();
                let _ = app.settings.save();
                if !qa_args && !app.scan_setup_open { app.patch_notes_open = true; }
            }
            if std::env::args().any(|a| a == "--patch-notes") { app.patch_notes_open = true; }
            if std::env::args().any(|a| a == "--sponsor") { app.open_sponsor_modal(); }
        }
        crate::scanner::spawn_full_scan(app.settings.clone(), app.tx.clone(), app.logs.clone(), ctx);
        app.apply_instance_order();
        app.trigger_mirror_latency_check(true);
        app
    }

    pub fn pal(&self) -> Palette { self.live_pal }

    pub fn toast(&mut self, msg: impl Into<String>, color: egui::Color32) {
        let m = msg.into();
        push_log(&self.logs, "INFO", &m);
        self.toasts.push((m, color, Instant::now()));
        if self.toasts.len() > 4 { self.toasts.remove(0); }
        self.ctx.request_repaint();
    }

    pub fn set_theme(&mut self, t: ThemeKind) {
        self.set_theme_at(t, None);
    }

    pub fn set_theme_palette_immediate(&mut self, t: ThemeKind) {
        self.theme = t;
        self.settings.theme = t;
        let _ = self.settings.save();
        let target_pal = t.palette();
        self.live_pal = target_pal;
        self.applied_pal = target_pal;
        self.applied_theme = t;
        apply_theme_palette(&self.ctx, &target_pal, target_pal.is_light);
    }

    pub fn set_theme_at(&mut self, t: ThemeKind, origin: Option<egui::Pos2>) {
        if self.theme == t && self.theme_reveal.is_none() {
            return;
        }
        // s302 原版连点行为：过渡进行中再次点击时跳过当前过渡（skipTransition）直接切到新目标
        if self.theme_reveal.is_some() {
            self.theme_reveal = None;
            self.set_theme_palette_immediate(t);
            self.ctx.request_repaint();
            return;
        }
        let scr = self.ctx.screen_rect();
        let o0 = origin.unwrap_or_else(|| {
            self.ctx.input(|i| i.pointer.interact_pos()).unwrap_or_else(|| egui::Pos2::new(scr.right() - 56.0, 26.0))
        });
        let o = egui::Pos2::new(o0.x.clamp(scr.left(), scr.right()), o0.y.clamp(scr.top(), scr.bottom()));
        let dx = (o.x - scr.left()).max(scr.right() - o.x).max(0.0);
        let dy = (o.y - scr.top()).max(scr.bottom() - o.y).max(0.0);
        let max_r = (dx * dx + dy * dy).sqrt() + 24.0;
        let dur_ms = s302_reveal_duration_ms(max_r);
        self.theme_reveal = Some(ThemeReveal::WaitingShot {
            target: t,
            origin: o,
            max_r,
            dur_ms,
            requested_at: Instant::now(),
            req_sent: false,
        });
        self.ctx.request_repaint();
    }

    pub fn cycle_theme(&mut self) {
        self.cycle_theme_at(None);
    }

    pub fn cycle_theme_at(&mut self, origin: Option<egui::Pos2>) {
        let next = match self.theme {
            ThemeKind::City => ThemeKind::Dark,
            ThemeKind::Dark => ThemeKind::Light,
            ThemeKind::Light => ThemeKind::City,
        };
        self.set_theme_at(next, origin);
    }

    pub fn set_page(&mut self, p: Page) {
        if self.page != p {
            self.page = p;
            self.page_changed_at = Instant::now();
            self.path_bar_open = false;
            if p == Page::Backups && !self.backups_loaded {
                self.refresh_backups_list();
            }
        }
    }

    pub fn cur_index(&self) -> usize {
        self.instances.iter().position(|i| i.profile_id == self.selected_id).unwrap_or(0)
    }

    pub fn cur(&self) -> &InstanceInfo {
        &self.instances[self.cur_index()]
    }

    pub fn cur_cache_key(&self) -> String {
        cache_key(&self.cur().profile_id, &self.cur().install_dir)
    }

    pub fn select_instance(&mut self, id: &str) {
        if self.selected_id != id {
            self.selected_id = id.to_string();
            self.path_bar_open = false;
            self.uninstall_confirm = None;
            self.reuse_preview.clear();
        }
    }

    pub fn tex_for(&self, profile_id: &str) -> Option<egui::TextureHandle> {
        self.icons_tex.get(profile_id).cloned()
    }

    pub fn rt_key_for(&self, profile_id: &str) -> Option<&'static str> {
        match profile_id {
            "vodka" => Some("vodka"),
            "vodka-continued" => Some("vodka-continued"),
            "tequila" => Some("tequila"),
            _ => None,
        }
    }

    /// Official runtimes live under `runtime_dir(larpExe)` = parent directory of configured core exe.
    /// Reads effective launcher-config.json (local portable config first, then shared AppData config)
    /// so enabling portable isolation (which separates larpExe) naturally separates runtime roots.
    pub fn runtime_root_for_profile(&self, profile_id: &str) -> PathBuf {
        let Some(inst) = self.instances.iter().find(|i| i.profile_id == profile_id) else { return PathBuf::new(); };
        if inst.install_dir.as_os_str().is_empty() { return inst.install_dir.clone(); }
        let local_cfg = inst.install_dir.join("launcher-config.json");
        let roaming = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default();
        let shared_cfg = match profile_id {
            "vodka" | "vodka-continued" => roaming.join("app.skuza.vodka").join("launcher-config.json"),
            "tequila" => roaming.join("app.tequila.launcher").join("launcher-config.json"),
            _ => PathBuf::new(),
        };
        let read_paths = |p: &std::path::Path| -> Option<PathBuf> {
            let txt = std::fs::read_to_string(p).ok()?;
            let v: serde_json::Value = serde_json::from_str(&txt).ok()?;
            let exe = v.get("paths")?.get("larpExe")?.as_str()?.trim().to_string();
            if exe.is_empty() { return None; }
            PathBuf::from(&exe).parent().filter(|par| !par.as_os_str().is_empty()).map(|par| par.to_path_buf())
        };
        if local_cfg.is_file() {
            if let Some(par) = read_paths(&local_cfg) { return par; }
        }
        if shared_cfg.is_file() {
            if let Some(par) = read_paths(&shared_cfg) { return par; }
        }
        inst.install_dir.clone()
    }

    pub fn rt_root_and_key(&self, profile_id: &str) -> (PathBuf, String) {
        let root = self.runtime_root_for_profile(profile_id);
        let key = cache_key(profile_id, &root);
        (root, key)
    }

    pub fn open_sponsor_modal(&mut self) {
        self.sponsor_open = true;
    }

    /// Build a sanitized diagnostic report for pasting to the author (clipboard only, never auto-sent).
    pub fn build_error_report(&self) -> String {
        let cur = self.cur();
        let local_cfg = cur.install_dir.join("launcher-config.json");
        let marker = cur.install_dir.join(crate::isolation::PORTABLE_MARKER_NAME);
        let mut s = String::new();
        s.push_str("=== CityKit 错误报告 (Diagnostic Report) ===\n");
        s.push_str(&format!("生成时间(HH:MM:SS): {}\n", crate::models::chrono_now_hms()));
        s.push_str(&format!("CityKit 版本: {} (正式版)\n", env!("CARGO_PKG_VERSION")));
        s.push_str("系统环境: Windows x86_64\n");
        s.push_str(&format!("当前主题: {} | 数据目录: {}\n", self.settings.theme.label(), AppSettings::data_root().display()));
        s.push_str(&format!(
            "当前实例: {} ({}) | 目录: {} | 程序版本: {} | 运行库方式: {}\n",
            cur.name, cur.profile_id, cur.install_dir.display(),
            cur.version.clone().unwrap_or_else(|| "-".into()),
            crate::scanner::mode_label(ck_profiles::profile_by_id(cur.profile_id.as_str()).map(|p| p.runtime_mode).unwrap_or(ck_profiles::RuntimeMode::SelfManaged))
        ));
        s.push_str(&format!(
            "运行库落盘根目录(larpExe父目录): {} | 本地launcher-config.json: {} | vodka-portable.txt: {}\n",
            self.runtime_root_for_profile(&cur.profile_id).display(),
            if local_cfg.is_file() { "存在" } else { "无" },
            if marker.is_file() { "存在" } else { "无" },
        ));
        s.push_str(&format!(
            "镜像设置: 主={} 备={} | 本机同哈希复用={}\n",
            self.settings.mirror_primary, self.settings.mirror_fallbacks, self.prefer_local_reuse
        ));
        s.push_str(&format!(
            "运行库清单基准: Tequila={} VC={} | 内置包数: VODKA={} VC={} Tequila={}\n",
            ck_runtimes::manifest_baseline_tag("tequila").unwrap_or("-"),
            ck_runtimes::manifest_baseline_tag("vodka-continued").unwrap_or("-"),
            ck_runtimes::packages_for("vodka").len(),
            ck_runtimes::packages_for("vodka-continued").len(),
            ck_runtimes::packages_for("tequila").len(),
        ));
        s.push_str("\n--- 最近后台任务（最多 5 条） ---\n");
        if self.tasks.is_empty() {
            s.push_str("(暂无后台任务)\n");
        } else {
            for t in self.tasks.iter().rev().take(5) {
                let state = if t.done { if t.ok { "已完成" } else { "未完成/失败" } } else { "进行中" };
                s.push_str(&format!("- [{}] {} — {}\n", state, t.title, t.status));
            }
        }
        s.push_str("\n--- 错误与警告日志（WARN / ERROR，如有） ---\n");
        if let Ok(v) = self.logs.lock() {
            let errs: Vec<&crate::models::LogLine> = v.iter().rev().filter(|l| {
                let lv = l.level.to_uppercase();
                lv.starts_with("WARN") || lv.starts_with("ERROR")
            }).take(40).collect();
            if errs.is_empty() {
                s.push_str("(本次会话未记录到 WARN / ERROR 级别日志，附最近常规日志)\n");
                s.push_str("\n--- 最近常规日志（最后 20 条） ---\n");
                let start = v.len().saturating_sub(20);
                for l in &v[start..] {
                    s.push_str(&format!("{} [{}] {}\n", l.time, l.level, l.text));
                }
            } else {
                for l in errs.iter().rev() {
                    s.push_str(&format!("{} [{}] {}\n", l.time, l.level, l.text));
                }
            }
        } else {
            s.push_str("(日志锁暂不可用)\n");
        }
        let up = std::env::var("USERPROFILE").unwrap_or_default();
        crate::patch_notes::sanitize_user_profile(&s, &up)
    }

    pub fn start_scan(&mut self) {
        self.iso_card_cache.dirty = true;
        if self.scanning { self.rescan_queued = true; return; }
        self.scanning = true;
        crate::scanner::spawn_full_scan(self.settings.clone(), self.tx.clone(), self.logs.clone(), self.ctx.clone());
        self.ctx.request_repaint();
    }

    /// 首次启动引导：使用用户输入的目录作为扫描根目录并开始扫描。
    pub fn apply_first_run_dir(&mut self, raw: &str) -> Result<(), String> {
        let cleaned = raw.trim().trim_matches('"').trim();
        if cleaned.is_empty() {
            return Err("请先输入存放启动器的目录".into());
        }
        let p = PathBuf::from(cleaned);
        if !p.is_dir() {
            return Err(format!("目录不存在或不是文件夹：{}", p.display()));
        }
        self.settings.scan_roots = vec![p.display().to_string()];
        self.settings.first_run_prompted = true;
        self.settings.save()?;
        self.scan_roots_edit = self.settings.scan_roots.join("\n");
        self.scan_setup_open = false;
        self.scan_setup_msg = None;
        self.start_scan();
        Ok(())
    }

    pub fn dismiss_first_run_setup(&mut self) {
        self.scan_setup_open = false;
        self.scan_setup_msg = None;
        self.settings.first_run_prompted = true;
        let _ = self.settings.save();
    }

    /// 自动查找本机启动器目录（后台执行，结果由 BgMsg::AutoScanDone 回传）。
    pub fn start_auto_scan(&mut self, from_setup: bool) {
        if self.auto_scan_running {
            return;
        }
        self.auto_scan_running = true;
        self.auto_scan_from_setup = from_setup;
        self.scan_setup_msg = None;
        crate::scanner::spawn_auto_scan(self.tx.clone(), self.logs.clone(), self.ctx.clone(), from_setup);
        self.ctx.request_repaint();
    }

    pub fn save_mod_cache_dir_edit(&mut self) -> Result<(), String> {
        let cleaned = self.mod_cache_dir_edit.trim().trim_matches('"').trim().to_string();
        if cleaned.is_empty() {
            self.settings.mod_cache_dir.clear();
        } else {
            let p = PathBuf::from(&cleaned);
            std::fs::create_dir_all(&p).map_err(|e| format!("无法创建修改器缓存目录 {}：{e}", p.display()))?;
            self.settings.mod_cache_dir = p.display().to_string();
        }
        self.settings.save()?;
        crate::models::set_mod_cache_root(self.settings.mod_cache_root_path());
        self.mod_cache_dir_edit = self.settings.mod_cache_dir.clone();
        Ok(())
    }

    pub fn reset_mod_cache_dir(&mut self) -> Result<(), String> {
        self.mod_cache_dir_edit.clear();
        self.settings.mod_cache_dir.clear();
        self.settings.save()?;
        crate::models::set_mod_cache_root(self.settings.mod_cache_root_path());
        Ok(())
    }

    pub fn trigger_runtime_scan(&mut self, profile_id: &str, root: &Path) {
        if root.as_os_str().is_empty() { return; }
        let key = cache_key(profile_id, root);
        if self.rt_scanning.contains(&key) { return; }
        self.rt_scanning.insert(key.clone());
        crate::scanner::spawn_runtime_scan(key, root.to_path_buf(), profile_id.to_string(), self.tx.clone(), self.ctx.clone());
        self.ctx.request_repaint();
    }

    pub fn trigger_cleanup_plan(&mut self, profile_id: &str) {
        let root = self.cur().install_dir.clone();
        if root.as_os_str().is_empty() { return; }
        let key = cache_key(profile_id, &root);
        if self.plan_loading.contains(&key) { return; }
        self.plan_loading.insert(key.clone());
        let inst = self.cur().clone();
        let all_dirs: Vec<(String, PathBuf)> = self.instances.iter()
            .filter(|i| i.installed && !i.install_dir.as_os_str().is_empty())
            .map(|i| (i.profile_id.clone(), i.install_dir.clone())).collect();
        crate::scanner::spawn_cleanup_plan(key, inst, all_dirs, self.tx.clone(), self.logs.clone(), self.ctx.clone());
        self.ctx.request_repaint();
    }

    pub fn trigger_reuse_check(&mut self, profile_id: &str, rt_key: &str, root: &Path, ids: &[String]) {
        let key_root = root.to_path_buf();
        let ck = cache_key(profile_id, &key_root);
        if self.reuse_loading.contains(&ck) { return; }
        self.reuse_loading.insert(ck.clone());
        let mut d: Vec<PathBuf> = Vec::new();
        for inst in &self.instances {
            if inst.profile_id == profile_id { continue; }
            let rr = self.runtime_root_for_profile(&inst.profile_id);
            if !rr.as_os_str().is_empty() && rr != root && !d.contains(&rr) { d.push(rr); }
        }
        let ids_owned = ids.to_vec();
        let rt_key_owned = rt_key.to_string();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let all = ck_runtimes::packages_for(&rt_key_owned);
            let sub: Vec<ck_runtimes::Package> = all.into_iter().filter(|p| ids_owned.contains(&p.id)).collect();
            let out = ck_runtimes::plan_local_reuse_for_packages(&key_root, &sub, &d);
            let _ = tx.send(BgMsg::ReuseDone(ck, key_root, out));
            ctx.request_repaint();
        });
        self.ctx.request_repaint();
    }

    pub fn spawn_rt_install(&mut self, profile_id: &str, root: &Path, ids: Vec<String>, force_redownload: bool) {
        if ids.is_empty() || root.as_os_str().is_empty() { return; }
        let rt_key = self.rt_key_for(profile_id).unwrap_or("vodka").to_string();
        let ck = cache_key(profile_id, root);
        let total_bytes_hint: u64 = ids.iter().map(|id| {
            self.rt_pkgs.get(&rt_key).and_then(|v| v.iter().find(|p| &p.id == id)).map(|p| (p.members.len() as u64).max(1) * 1024 * 1024).unwrap_or(1024 * 1024)
        }).sum();
        let proxy = self.settings.mirror_primary.trim().to_string();
        let fallbacks: Vec<String> = self.settings.mirror_fallbacks.split([',', '\n', ' ']).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        let cache_dir = AppSettings::data_root().join("runtime-cache");
        let donors: Option<Vec<PathBuf>> = if self.prefer_local_reuse {
            let mut d: Vec<PathBuf> = Vec::new();
            for inst in &self.instances {
                if inst.profile_id == profile_id { continue; }
                let rr = self.runtime_root_for_profile(&inst.profile_id);
                if !rr.as_os_str().is_empty() && rr != root && !d.contains(&rr) { d.push(rr); }
            }
            if d.is_empty() { None } else { Some(d) }
        } else { None };

        let id = self.next_task_id;
        self.next_task_id += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_thread = cancel.clone();
        let short_label = match rt_key.as_str() { "tequila" => "Tequila", "vodka-continued" => "VC", _ => "VODKA" };
        self.tasks.push(BgTask {
            id,
            title: format!("安装 {} 个运行库包（{}）", ids.len(), short_label),
            status: "准备中".into(),
            done: false,
            ok: false,
            cancel: Some(cancel),
        });
        self.task_fraction.insert(id, 0.0);
        self.rt_scanning.insert(ck.clone());
        self.ctx.request_repaint();

        let pkgs: Vec<ck_runtimes::Package> = self.rt_pkgs.get(&rt_key)
            .map(|v| v.iter().filter(|p| ids.contains(&p.id)).cloned().collect()).unwrap_or_default();
        let tx = self.tx.clone();
        let logs = self.logs.clone();
        let ctx = self.ctx.clone();
        let root_buf = root.to_path_buf();
        let profile_owned = profile_id.to_string();
        let _ = total_bytes_hint;
        push_log(&self.logs, "INFO", format!("开始运行库安装任务 #{id}，目录 {}，镜像 {}", root.display(), proxy));

        std::thread::spawn(move || {
            // 进程检测、donor 索引扫描等准备工作全部放在后台线程，点击确认后界面立刻返回
            {
                let running_lower = crate::actions::running_process_names_lower();
                let mut watched: Vec<&str> = crate::isolation::WATCHED_PROCESSES.to_vec();
                for n in crate::isolation::TEQUILA_WATCHED_PROCESSES {
                    if !watched.iter().any(|w| w.eq_ignore_ascii_case(n)) { watched.push(*n); }
                }
                let running: Vec<&str> = watched.into_iter().filter(|n| running_lower.contains(&n.to_ascii_lowercase())).collect();
                if !running.is_empty() {
                    let names = running.join("、");
                    let msg = format!("检测到相关程序正在运行（{names}），请先手动退出后再安装运行库。");
                    push_log(&logs, "WARN", format!("运行库安装被进程检测阻断：{names}"));
                    let _ = tx.send(BgMsg::RtScanCancel(cache_key(&profile_owned, &root_buf)));
                    let _ = tx.send(BgMsg::TaskDone { id, ok: false, message: msg });
                    ctx.request_repaint();
                    return;
                }
            }
            let n = pkgs.len();
            let mut ok_count = 0usize;
            let mut fail_notes: Vec<String> = Vec::new();
            let pkg_weights: Vec<u64> = pkgs.iter().map(|p| (p.members.len() as u64).max(1)).collect();
            // 整批安装只构建一次 donor 索引（后台线程），避免在 UI 线程递归扫描造成点击后卡顿
            let donor_index = donors.as_ref().map(|d| ck_runtimes::LocalDonorIndex::build(d, &root_buf));
            // 整批共享镜像健康状态：连续失败的线路会被排到候选末尾，避免每个包反复切换耗时
            let batch_state = ck_runtimes::BatchDownloadState::new();
            let mut consecutive_fail = 0usize;

            for (i, pkg) in pkgs.iter().enumerate() {
                if cancel_thread.load(Ordering::Relaxed) {
                    fail_notes.push("已取消".into());
                    break;
                }
                let pkg_base = 0u64;
                let pkg_weight = pkg_weights[i];
                let pkg_name = pkg.title.clone();
                let pkg_id = pkg.id.clone();
                let last_emit = std::cell::Cell::new(Instant::now() - Duration::from_millis(500));
                let cb = |prog: ck_runtimes::DownloadProgress| {
                    let now = Instant::now();
                    if now.duration_since(last_emit.get()) < Duration::from_millis(80) && prog.downloaded_bytes < prog.total_bytes {
                        return;
                    }
                    last_emit.set(now);
                    let _ = (pkg_base, pkg_weight);
                    let frac_in_pkg = if prog.total_bytes > 0 {
                        (prog.downloaded_bytes as f64 / prog.total_bytes as f64).clamp(0.0, 1.0)
                    } else { 0.0 };
                    let est_done = (((i as f64 + frac_in_pkg) / n.max(1) as f64) * 1000.0) as u64;
                    let pct = (est_done as f64 / 10.0).min(100.0);
                    let short_mirror = prog.mirror_label.chars().take(28).collect::<String>();
                    let stage_cn = match prog.stage.as_str() {
                        "download" => "下载中",
                        "verify" => "校验中",
                        "extract" => "安装中",
                        "local-copy" => "本地复制",
                        "cache-reuse" => "复用压缩包缓存",
                        "retry" => "重建连接重试",
                        other => other,
                    };
                    let label = format!("{} · {} · {} · {}%", pkg_name, stage_cn, short_mirror, pct.round() as u32);
                    let _ = tx.send(BgMsg::TaskBytes(id, est_done, 1000, label));
                    ctx.request_repaint();
                };
                let res = ck_runtimes::download_and_install_with_progress_indexed(
                    &root_buf, pkg, &proxy, &fallbacks, &cache_dir,
                    &cancel_thread, donors.as_deref(), donor_index.as_ref(), None, false, force_redownload, Some(&batch_state), &cb,
                );
                match res {
                    Ok(_) => {
                        ok_count += 1;
                        consecutive_fail = 0;
                        push_log(&logs, "INFO", format!("[{id}] 完成包 {pkg_id}（{pkg_name}）"));
                    }
                    Err(e) => {
                        consecutive_fail += 1;
                        push_log(&logs, "WARN", format!("[{id}] 包 {pkg_id} 未完成：{e}"));
                        fail_notes.push(format!("{pkg_name}: {e}"));
                        if cancel_thread.load(Ordering::Relaxed) { break; }
                        if consecutive_fail >= 2 {
                            let stop_msg = "连续 2 个运行库包全部线路失败，已停止后续下载；请检查网络或在设置中更换镜像后重试".to_string();
                            push_log(&logs, "WARN", format!("[{id}] {stop_msg}"));
                            fail_notes.push(stop_msg);
                            break;
                        }
                    }
                }
            }
            let (ok, msg) = if fail_notes.is_empty() && ok_count == n {
                (true, format!("{ok_count}/{n} 个运行库包已安装，后台校验中"))
            } else if ok_count > 0 {
                (true, format!("部分完成：成功 {ok_count}/{n}，失败 {} 项（查看日志详情，后台校验中）", fail_notes.len()))
            } else {
                (false, format!("未完成安装：{}", fail_notes.first().cloned().unwrap_or_else(|| "已取消".into())))
            };
            let _ = tx.send(BgMsg::TaskProgress(id, msg.clone()));
            let _ = tx.send(BgMsg::TaskDone { id, ok, message: msg });
            ctx.request_repaint();
            // 安装任务已结束；SHA-256 全量校验放到后台继续执行，完成后更新运行库状态
            if ok_count > 0 {
                let statuses = ck_runtimes::scan_root(&root_buf, &profile_owned);
                let _ = tx.send(BgMsg::RtDone(cache_key(&profile_owned, &root_buf), root_buf.clone(), statuses));
            } else {
                let _ = tx.send(BgMsg::RtScanCancel(cache_key(&profile_owned, &root_buf)));
            }
            ctx.request_repaint();
        });
    }

    pub fn export_rt_dry_run(&mut self, profile_id: &str, root: &Path, ids: &[String]) {
        let rt_key = self.rt_key_for(profile_id).unwrap_or("vodka");
        let pkgs = self.rt_pkgs.get(rt_key).cloned().unwrap_or_default();
        let mut txt = format!("CityKit 运行库安装预演清单（仅预览，未下载、未写入启动器目录）\n目标目录：{}\n镜像前缀：{}\n\n", root.display(), self.settings.mirror_primary);
        for pkg in pkgs.iter().filter(|p| ids.contains(&p.id)) {
            let src_url = match &pkg.source {
                ck_runtimes::Source::Archive { url, .. } => url.clone(),
                ck_runtimes::Source::Files { base } => format!("{base}/<files>"),
            };
            txt.push_str(&format!("[{}] {}\n  来源：{}\n", pkg.id, pkg.title, src_url));
            for m in &pkg.members {
                let dst = ck_runtimes::member_dest_path(root, pkg, m);
                txt.push_str(&format!("    -> {} (SHA-256: {}...)\n", dst.display(), &m.sha256[..m.sha256.len().min(16)]));
            }
        }
        match self.write_dry_file(&format!("runtime-dryrun-{}.txt", profile_id), &txt) {
            Ok(p) => { self.toast(format!("已导出运行库安装预演清单：{}", p.display()), self.pal().ok); }
            Err(e) => self.toast(format!("导出失败：{e}"), self.pal().danger),
        }
    }

    pub fn ensure_mod_presence(&mut self, profile_id: &str, root: &Path) -> crate::mod_uninstall::ModPresence {
        let ck = cache_key(profile_id, root);
        if let Some(p) = self.mod_presence_cache.get(&ck) { return p.clone(); }
        let p = crate::mod_uninstall::detect_mod_presence(profile_id, root);
        self.mod_presence_cache.insert(ck, p.clone());
        p
    }

    pub fn open_mod_uninstall(&mut self, kind: crate::mod_uninstall::ModUninstallKind) {
        let inst = self.cur().clone();
        let plan = match kind {
            crate::mod_uninstall::ModUninstallKind::Kerosene => {
                crate::mod_uninstall::build_kerosene_uninstall_plan(&inst.profile_id, &inst.install_dir)
            }
            crate::mod_uninstall::ModUninstallKind::MenyooDx12 => {
                crate::mod_uninstall::build_menyoo_uninstall_plan(&inst.install_dir)
            }
        };
        self.mod_uninstall_checked = plan.items.iter().map(|it| (it.path.display().to_string(), it.default_checked)).collect();
        self.mod_uninstall_root = inst.install_dir.clone();
        self.mod_uninstall_pid = inst.profile_id.clone();
        self.mod_uninstall_plan = Some(plan);
        self.mod_uninstall_firewall = false;
        self.mod_uninstall_open = Some(kind);
    }

    pub fn export_mod_uninstall_report(&mut self) {
        let Some(kind) = self.mod_uninstall_open else { return; };
        let Some(plan) = self.mod_uninstall_plan.clone() else { return; };
        let sel_items: Vec<&crate::mod_uninstall::ModUninstallItem> = if plan.method == crate::mod_uninstall::ModUninstallMethod::FileSet {
            plan.items.iter().filter(|it| self.mod_uninstall_checked.get(&it.path.display().to_string()).copied().unwrap_or(false)).collect()
        } else { Vec::new() };
        let ts = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);

        if kind == crate::mod_uninstall::ModUninstallKind::Kerosene {
            let total_b: u64 = sel_items.iter().map(|i| i.size_bytes).sum();
            let mut txt = format!(
                "CityKit Kerosene 卸载预演清单（仅生成清单，未删除任何文件）\n目标目录：{}\n预演方式：精确文件集清单（先备份后移除）\n已勾选 {} 项，合计约 {}\n\n【拟移除项目】\n",
                plan.root.display(), sel_items.len(), fmt_size(total_b)
            );
            for it in &sel_items {
                txt.push_str(&format!("- [{}] {}  ({})  -- {}\n", it.rel, it.label, fmt_size(it.size_bytes), it.note));
            }
            txt.push_str("\n【保护说明】\n- 默认保留 ViceHook.dll/ini 与 Kerosene 历史备份目录，可在确认独占后手动勾选。\n- 不触碰 mods\\menyooStuff、mods\\MenyooDX12.dll 及其他未列出的 MOD 文件。\n- 当前仅导出预演清单，不执行真实删除。\n");
            if !plan.warnings.is_empty() {
                txt.push_str("\n【注意事项】\n");
                for w in &plan.warnings { txt.push_str(&format!("- {w}\n")); }
            }
            let payload = serde_json::json!({
                "mode": "dry-run-preview",
                "kind": "Kerosene",
                "root": plan.root,
                "selected_items": sel_items.iter().map(|it| &it.path).collect::<Vec<_>>(),
                "estimated_bytes": total_b,
                "warnings": plan.warnings,
            });
            let base = format!("kerosene-uninstall-{}", ts);
            match (self.write_dry_file(&format!("{base}.txt"), &txt), self.write_dry_file(&format!("{base}.json"), &payload.to_string())) {
                (Ok(p1), Ok(_)) => { self.mod_uninstall_open = None; self.toast(format!("已导出 Kerosene 卸载预演清单：{}", p1.display()), self.pal().ok); }
                other => { let _ = other; self.toast("导出清单失败：写入 TXT 或 JSON 文件时出错", self.pal().danger); },
            }
        } else {
            let cmd = plan.official_command().unwrap_or_else(|| "（未找到 Uninstall-Menyoo.cmd 或官方 install.ps1，请从 MenyooDX12Installer 安装包目录的 scripts\\install.ps1 运行卸载）".into());
            let fw_cmd = if self.mod_uninstall_firewall { plan.firewall_admin_command() } else { None };
            let mut txt = format!(
                "CityKit Menyoo DX12 卸载预演清单（仅生成清单，未删除任何文件）\n目标目录：{}\n卸载方式：Menyoo 官方脚本卸载\n\n【官方卸载将执行的操作】\n1. 通过指纹校验识别并移除 Menyoo 自己的代理/插件 DLL（不会误删第三方 dxgi.dll、version.dll）。\n2. 自动恢复被替换的原 dxgi.dll / version.dll 备份，以及 OptiScaler、链式加载器（dxgi_chain.dll）或超宽屏加载器（ultrawide\\dxgi.dll）。\n3. 先备份 menyooStuff 中的用户配置/存档数据，再删除 menyooStuff 或 mods\\menyooStuff 目录。\n4. 删除 Update-Menyoo.cmd 和 Uninstall-Menyoo.cmd，并注销已安装目录登记。\n\n【官方卸载命令】\n{cmd}\n",
                plan.root.display()
            );
            if let Some(fc) = &fw_cmd {
                txt.push_str(&format!("\n【可选：管理员 PowerShell 执行以下命令移除联机防火墙规则】\n{fc}\n"));
            }
            txt.push_str("\n【注意事项】\n");
            for w in &plan.warnings { txt.push_str(&format!("- {w}\n")); }
            let payload = serde_json::json!({
                "mode": "dry-run-preview",
                "kind": "MenyooDX12",
                "root": plan.root,
                "uninstaller_cmd": plan.cmd_path,
                "install_ps1": plan.script_path,
                "active_uninstaller": plan.active_uninstaller_path(),
                "official_command": plan.official_command(),
                "firewall_admin_command": fw_cmd,
                "warnings": plan.warnings,
            });
            let base = format!("menyoo-uninstall-{}", ts);
            match (self.write_dry_file(&format!("{base}.txt"), &txt), self.write_dry_file(&format!("{base}.json"), &payload.to_string())) {
                (Ok(p1), Ok(_)) => { self.mod_uninstall_open = None; self.toast(format!("已导出 Menyoo 卸载预演清单：{}", p1.display()), self.pal().ok); }
                other => { let _ = other; self.toast("导出清单失败：写入 TXT 或 JSON 文件时出错", self.pal().danger); },
            }
        }
    }

    pub fn write_dry_file(&self, name: &str, content: &str) -> Result<PathBuf, String> {
        std::fs::create_dir_all(&self.dry_run_dir).map_err(|e| e.to_string())?;
        let p = self.dry_run_dir.join(name);
        std::fs::write(&p, content).map_err(|e| e.to_string())?;
        Ok(p)
    }

    pub fn start_updates_check(&mut self) {
        if self.updates_checking { return; }
        self.updates_checking = true;
        let list: Vec<(String, String, String, String, Option<String>)> = self.instances.iter().map(|inst| {
            let prof = ck_profiles::profile_by_id(&inst.profile_id);
            let url = prof.as_ref().map(|p| p.release_page_url.to_string()).unwrap_or_default();
            let zh = prof.as_ref().and_then(|p| p.zh_repo).unwrap_or("").to_string();
            let lv = inst.version.clone();
            (inst.profile_id.clone(), inst.name.clone(), url, zh, lv)
        }).collect();
        let mut mirrors = vec![self.settings.mirror_primary.clone()];
        mirrors.extend(self.settings.fallbacks_vec());
        crate::updater::spawn_update_check(list, mirrors, self.tx.clone(), self.ctx.clone());
        self.toast("正在后台查询官方更新与汉化 Release（仅查询提示，不下载）", self.pal().info);
    }

    pub fn start_self_update_check(&mut self) {
        if self.self_update_checking { return; }
        self.self_update_checking = true;
        crate::updater::spawn_self_update_check(self.tx.clone(), self.ctx.clone());
    }

    pub fn find_release(&self, key: &str) -> Option<&ReleaseInfo> {
        self.update_results.get(key)
    }

    pub fn apply_instance_order(&mut self) {
        sort_instances_list(&mut self.instances, self.settings.manual_sort, &self.settings.instance_order);
    }

    pub fn set_manual_sort(&mut self, on: bool) {
        self.settings.manual_sort = on;
        if on {
            // Start manual order from currently visible order so toggling ON never jumps rows
            self.settings.instance_order = self.instances.iter().map(|i| i.profile_id.clone()).collect();
        } else {
            self.apply_instance_order();
        }
        let _ = self.settings.save();
    }

    pub fn move_instance(&mut self, idx: usize, delta: isize) {
        let target = (idx as isize + delta);
        if target < 0 || target >= self.instances.len() as isize { return; }
        let target = target as usize;
        self.instances.swap(idx, target);
        self.settings.instance_order = self.instances.iter().map(|i| i.profile_id.clone()).collect();
        let _ = self.settings.save();
        self.ctx.request_repaint();
    }

    pub fn save_backups_dir_edit(&mut self) -> Result<(), String> {
        let trimmed = self.backups_dir_edit.trim().to_string();
        if trimmed.is_empty() {
            self.settings.backups_dir = String::new();
            self.backups_root = AppSettings::data_root().join("backups");
        } else {
            let p = PathBuf::from(&trimmed);
            std::fs::create_dir_all(&p).map_err(|e| format!("无法创建备份目录 {}：{e}", p.display()))?;
            self.settings.backups_dir = trimmed.clone();
            self.backups_root = p;
        }
        self.settings.save()?;
        self.refresh_backups_list();
        self.ctx.request_repaint();
        Ok(())
    }

    pub fn trigger_mirror_latency_check(&mut self, force: bool) {
        if self.mirror_checking { return; }
        let target = {
            let t = self.settings.mirror_primary.trim();
            if t.is_empty() { "https://github.com".to_string() } else { t.to_string() }
        };
        if !target.starts_with("http://") && !target.starts_with("https://") {
            self.mirror_checking = false;
            self.mirror_latency_ms = None;
            self.mirror_latency_ok = false;
            self.mirror_last_target = target;
            self.mirror_last_check = Some(Instant::now());
            return;
        }
        if !force && self.mirror_last_target == target {
            if let Some(t0) = self.mirror_last_check {
                if t0.elapsed().as_secs() < 120 && (self.mirror_latency_ms.is_some() || self.mirror_latency_ok) { return; }
            }
        }
        self.mirror_checking = true;
        let url = target.clone();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let agent = ureq::AgentBuilder::new()
                .timeout_connect(Duration::from_millis(2500))
                .timeout(Duration::from_millis(4500))
                .build();
            let t0 = Instant::now();
            let res = agent.get(&url).set("User-Agent", "CityKit latency-probe").call();
            let ms = t0.elapsed().as_millis() as u64;
            let ok = match &res {
                Ok(_) => true,
                Err(ureq::Error::Status(code, _)) => *code < 500,
                Err(ureq::Error::Transport(_)) => false,
            };
            let _ = tx.send(BgMsg::MirrorLatency(ms, ok, target));
            ctx.request_repaint();
        });
    }

    pub fn item_checked(&self, ck: &str, path: &Path, default_checked: bool) -> bool {
        self.checked_overrides.get(&override_key(ck, path)).copied().unwrap_or(default_checked)
    }

    pub fn set_item_checked(&mut self, ck: &str, plan_key_for_home: Option<PathBuf>, item_id: &str, path: &Path, val: bool) {
        self.checked_overrides.insert(override_key(ck, path), val);
        if item_id == "suspect-data" {
            if let Some(home_path) = plan_key_for_home {
                self.checked_overrides.insert(override_key(ck, &home_path), val);
            }
        }
        // 便携配置与便携标记联动勾选（防止只勾选其一导致便携状态与预期不一致）
        if item_id.starts_with("inst-portable-config-") {
            let marker_path = self.plans.get(ck).and_then(|plan| {
                plan.items.iter().find(|it| it.id.starts_with("inst-portable-marker-")).map(|it| it.path.clone())
            });
            if let Some(mp) = marker_path {
                self.checked_overrides.insert(override_key(ck, &mp), val);
            }
        }
    }

    pub fn selected_summary(&self, ck: &str) -> (usize, u64) {
        if let Some(plan) = self.plans.get(ck) {
            return ck_uninstall::summarize_selected(plan, &|id| {
                plan.items.iter().find(|it| it.id == id)
                    .map(|it| self.item_checked(ck, &it.path, it.default_checked))
                    .unwrap_or(false)
            });
        }
        (0, 0)
    }

    pub fn export_dry_run_report(&mut self, ck: &str) {
        let Some(plan) = self.plans.get(ck) else { return; };
        let (cnt, bytes) = self.selected_summary(ck);
        let mut txt = format!(
            "CityKit 卸载清理预演报告（未执行任何删除）\n生成时间：{}\n实例：{}\n安装目录：{}\n勾选清理项：{} 项，约 {}\n\n【将清理项】\n",
            crate::models::chrono_now_hms(), plan.instance_name, self.plan_roots.get(ck).map(|p| p.display().to_string()).unwrap_or_default(), cnt, fmt_size(bytes)
        );
        let mut kept = String::from("\n【保留不动项】\n");
        for it in &plan.items {
            let checked = self.item_checked(ck, &it.path, it.default_checked);
            let line = format!("- [{}] {} | {:?} | {} | 目标 {:?}\n  说明：{}\n", it.id, it.label, it.category, it.path.display(), it.junction_target, it.note);
            if checked { txt.push_str(&line); } else { kept.push_str(&line); }
        }
        txt.push_str(&kept);
        txt.push_str("\n安全约束：Junction 链接只删链接自身、绝不穿透目标目录；Shared 标记共享目录不自动勾选；本预览版不执行真实删除。\n");
        match self.write_dry_file(&format!("cleanup-{}.txt", plan.instance_id), &txt) {
            Ok(p) => {
                let json_name = format!("cleanup-{}.json", plan.instance_id);
                let _ = self.write_dry_file(&json_name, &ck_uninstall::plan_to_json(plan));
                self.toast(format!("模拟清理清单已导出（TXT + JSON）：{}", p.display()), self.pal().ok);
            }
            Err(e) => self.toast(format!("导出失败：{e}"), self.pal().danger),
        }
    }

    pub fn refresh_backups_list(&mut self) {
        let mut out = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&self.backups_root) {
            for e in rd.flatten().take(50) {
                if let Ok(ft) = e.file_type() {
                    let name = e.file_name().to_string_lossy().to_string();
                    let size = if ft.is_dir() { ck_uninstall::dir_size_no_follow(&e.path()) } else { 0 };
                    out.push((name, size));
                }
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        self.backups_list = out;
        self.backups_loaded = true;
    }

    /// 删除备份目录下的单个条目。名称必须来自备份列表的根级子项，
    /// 遇到符号链接/联接点只移除链接本身，绝不穿透删除目标内容。
    pub fn delete_backup_entry(&mut self, name: &str) -> Result<(), String> {
        if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\']) {
            return Err("非法的备份名称".to_string());
        }
        let path = self.backups_root.join(name);
        let md = std::fs::symlink_metadata(&path)
            .map_err(|e| format!("备份条目不存在或无法访问 {}：{}", path.display(), e))?;
        let ftype = md.file_type();
        let is_reparse = {
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                md.file_attributes() & 0x400 != 0
            }
            #[cfg(not(windows))]
            {
                ftype.is_symlink()
            }
        };
        if ftype.is_symlink() || is_reparse {
            if md.is_dir() {
                std::fs::remove_dir(&path).map_err(|e| format!("移除目录链接失败 {}：{}", path.display(), e))?;
            } else {
                std::fs::remove_file(&path).map_err(|e| format!("移除文件链接失败 {}：{}", path.display(), e))?;
            }
        } else if ftype.is_dir() {
            std::fs::remove_dir_all(&path).map_err(|e| format!("删除备份目录失败 {}：{}", path.display(), e))?;
        } else {
            std::fs::remove_file(&path).map_err(|e| format!("删除备份文件失败 {}：{}", path.display(), e))?;
        }
        crate::models::push_log(&self.logs, "INFO", format!("已删除备份：{}", path.display()));
        self.refresh_backups_list();
        Ok(())
    }

    pub fn refresh_mod_cache(&mut self, profile_id: &str, root: &Path) {
        if root.as_os_str().is_empty() { return; }
        let ck = cache_key(profile_id, root);
        let mut rels: Vec<(String, String, String)> = Vec::new();
        if let Some(ldr) = kero_loader_rel(profile_id) {
            rels.push(("Kerosene 加载器".into(), ldr.into(), "加载器（xinput1_4 代理入口）".into()));
        }
        rels.push(("ViceHook 主体".into(), "mods\\ViceHook.dll".into(), "Kerosene 核心组件".into()));
        rels.push(("Kerosene 插件".into(), "mods\\Kerosene.asi".into(), "ASI 插件".into()));
        rels.push(("Kerosene 简中语言包".into(), "mods\\Kerosene\\locales\\zh-CN.ini".into(), "内置语言资源".into()));
        let mny_stuff_rel = if root.join("mods\\menyooStuff").is_dir() { "mods\\menyooStuff" } else { "menyooStuff" };
        rels.push(("Menyoo DX12 脚本目录".into(), mny_stuff_rel.into(), "Menyoo 配置/脚本目录".into()));
        rels.push(("Menyoo DX12 ASI".into(), "mods\\MenyooDX12.asi".into(), "Menyoo 插件候选".into()));
        let mny_dll_rel = if root.join("mods\\MenyooDX12.dll").is_file() { "mods\\MenyooDX12.dll" } else { "MenyooDX12.dll" };
        rels.push(("Menyoo DX12 DLL".into(), mny_dll_rel.into(), "Menyoo 候选".into()));
        let rows: Vec<EntryRow> = rels.into_iter().map(|(name, rel, role)| {
            let full = root.join(&rel);
            let exists = full.exists();
            let version = if exists && rel.ends_with(".dll") { ck_uninstall::read_pe_version(&full).unwrap_or_else(|| "-".into()) } else { "-".into() };
            EntryRow { name, rel, full, exists, version, role }
        }).collect();
        self.mod_rows.insert(ck.clone(), rows);

        let mut mcands = Vec::new();
        for (sub, label) in [("mods", "mods\\ 目录候选"), (".", "安装根目录候选"), ("scripts", "scripts\\ 目录候选")] {
            let croot = if sub == "." { root.to_path_buf() } else { root.join(sub) };
            let sdir = croot.join("menyooStuff");
            if croot.exists() {
                let has_menyoo = croot.join("MenyooDX12.asi").exists() || croot.join("Menyoo.asi").exists() || root.join("mods\\MenyooDX12.asi").exists();
                if has_menyoo || sdir.exists() {
                    let script_count = count_files_shallow(&sdir);
                    let summary = format!("配置目录 {}（{} 个顶层文件）", sdir.display(), script_count);
                    mcands.push(MenyooCand { root: croot.clone(), script_dir: sdir, has_script: has_menyoo, summary: format!("{label} · {summary}") });
                }
            }
        }
        self.menyoo_cands.insert(ck.clone(), mcands);
        self.mod_presence_cache.remove(&ck);
    }

    pub fn open_menyoo_dir_dryrun(&mut self, name: &str, summary: &str) {
        let content = format!("Menyoo DX12 安装预演说明（仅导出规划，未复制、未覆盖、未备份任何文件）\n目标：{name}\n范围：{summary}\n说明：脚本目录将按结构合并至目标目录，冲突项将先备份再覆盖。\n");
        let fname = format!("menyoo-dryrun-{}.txt", name.chars().filter(|c| c.is_alphanumeric()).take(12).collect::<String>());
        match self.write_dry_file(&fname, &content) {
            Ok(p) => self.toast(format!("已导出 Menyoo 安装预演说明：{}", p.display()), self.pal().ok),
            Err(e) => self.toast(format!("导出失败：{e}"), self.pal().danger),
        }
    }

    pub fn open_kero_wizard(&mut self) {
        let inst = self.cur().clone();
        let target_root = if inst.install_dir.as_os_str().is_empty() {
            if inst.profile_id == "darner" {
                std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default().join("darner")
            } else { PathBuf::new() }
        } else { inst.install_dir.clone() };
        if target_root.as_os_str().is_empty() {
            let p = self.pal();
            self.toast("目标启动器目录尚未识别，请先在工作台上方「更换目录」指定目录", p.warn);
            return;
        }
        let target_profile_id = inst.profile_id.clone();
        let target_name = inst.name.clone();
        let hotkey = ck_mods::default_hotkey_for_profile(&inst.profile_id);
        let chinese_menu = true;
        let mut wiz = KeroWizard {
            target_profile_id,
            target_name,
            target_root,
            step: 1,
            hotkey,
            chinese_menu,
            plan: None,
            install_bat_found: false,
        };
        let mut tmp_found = wiz.install_bat_found;
        wiz.plan = Self::compute_kero_plan(&wiz, &mut tmp_found);
        wiz.install_bat_found = tmp_found;
        self.kero_wizard = Some(wiz);
    }

    pub fn compute_kero_plan(wiz: &KeroWizard, found_out: &mut bool) -> Option<ck_mods::KerosenePlan> {
        // Read local official install.bat (read-only) if present for accurate warnings
        let mut bat_text = String::new();
        let target_root = wiz.target_root.clone();
        let mut candidates = vec![
            target_root.join("install.bat"),
            target_root.join("Kerosene\\install.bat"),
            AppSettings::data_root().join("Kerosene\\install.bat"),
        ];
        if let Some(env_dir) = std::env::var_os("KEROSENE_DIR").filter(|v| !v.is_empty()) {
            candidates.insert(0, std::path::PathBuf::from(env_dir).join("install.bat"));
        }
        for p in &candidates {
            if let Ok(t) = std::fs::read_to_string(p) {
                bat_text = t;
                *found_out = true;
                break;
            }
        }
        let locale_key = ck_mods::detect_chinese_config_key(&bat_text, "").map(|(_, k, _)| k).unwrap_or_default();
        let input = ck_mods::KerosenePlanInput {
            launcher_profile_id: wiz.target_profile_id.clone(),
            kerosene_version: "0.15.0-alpha".into(),
            target_dir: target_root,
            hotkey: wiz.hotkey.clone(),
            chinese_menu: wiz.chinese_menu,
            locale_key_name: locale_key,
        };
        Some(ck_mods::build_kerosene_plan(&input, &bat_text))
    }

    pub fn rebuild_kero_plan(&mut self) {
        if let Some(wiz) = self.kero_wizard.as_mut() {
            let mut found = wiz.install_bat_found;
            wiz.plan = Self::compute_kero_plan(wiz, &mut found);
            wiz.install_bat_found = found;
        }
    }

    pub fn export_kero_plan_json(&mut self) {
        let Some(wiz) = self.kero_wizard.as_ref() else { return; };
        if let Some(plan) = &wiz.plan {
            if let Ok(json) = serde_json::to_string_pretty(plan) {
                let fname = format!("kerosene-plan-{}.json", wiz.target_profile_id);
                match self.write_dry_file(&fname, &json) {
                    Ok(p) => self.toast(format!("已导出 Kerosene 官方规则安装规划（未执行安装）：{}", p.display()), self.pal().ok),
                    Err(e) => self.toast(format!("导出失败：{e}"), self.pal().danger),
                }
            }
        }
    }

    pub fn update_messages(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                BgMsg::ScanDone(list) => {
                    self.scanning = false;
                    // Invalidate stale dir-bound caches where directory changed (cache_key includes dir so old keys never collide).
                    self.donor_dirs = list.iter().filter(|i| i.installed && !i.install_dir.as_os_str().is_empty()).map(|i| i.install_dir.clone()).collect();
                    self.instances = list;
                    self.iso_card_cache.dirty = true;
                    self.apply_instance_order();
                    if !self.instances.iter().any(|i| i.profile_id == self.selected_id) {
                        if let Some(first) = self.instances.first() { self.selected_id = first.profile_id.clone(); }
                    }
                    if self.rescan_queued {
                        self.rescan_queued = false;
                        self.start_scan();
                    }
                    self.ctx.request_repaint();
                }
                BgMsg::AutoScanDone { roots, found, from_setup } => {
                    self.auto_scan_running = false;
                    if roots.is_empty() {
                        let msg = "未自动找到启动器目录。请手动输入存放启动器的上级目录（例如 E:\\GameTools\\GTA VI Tools）。".to_string();
                        if from_setup || self.scan_setup_open { self.scan_setup_msg = Some(msg.clone()); }
                        self.toast(msg, self.pal().warn);
                    } else if from_setup {
                        self.settings.scan_roots = roots.clone();
                        self.settings.first_run_prompted = true;
                        let _ = self.settings.save();
                        self.scan_roots_edit = roots.join("\n");
                        self.scan_setup_open = false;
                        self.scan_setup_msg = None;
                        self.start_scan();
                        self.toast(format!("已自动找到 {} 类启动器，扫描根目录已保存：{}", found, roots.join("；")), self.pal().ok);
                    } else {
                        for r in &roots {
                            if !self.settings.scan_roots.iter().any(|x| x.eq_ignore_ascii_case(r)) {
                                self.settings.scan_roots.push(r.clone());
                            }
                        }
                        let _ = self.settings.save();
                        self.scan_roots_edit = self.settings.scan_roots.join("\n");
                        self.start_scan();
                        self.toast(format!("自动扫描找到 {} 类启动器，已更新扫描根目录（{} 个）", found, roots.len()), self.pal().ok);
                    }
                    self.ctx.request_repaint();
                }
                BgMsg::IconsReady(imgs) => {
                    for (pid, ci) in imgs {
                        let tex = self.ctx.load_texture(format!("icon-live-{pid}"), ci, egui::TextureOptions::LINEAR);
                        self.icons_tex.insert(pid, tex);
                    }
                    self.ctx.request_repaint();
                }
                BgMsg::RtScanCancel(key) => {
                    self.rt_scanning.remove(&key);
                    self.ctx.request_repaint();
                }
                BgMsg::RtDone(key, _root, statuses) => {
                    self.rt_scanning.remove(&key);
                    // Precompute open targets once here so render never calls exists()/is_dir() per frame.
                    let rt_key = if statuses.iter().any(|s| s.id.contains("tequila")) || key.starts_with("tequila|") { "tequila" } else { "vodka" };
                    let pkgs = self.rt_pkgs.get(rt_key).cloned().unwrap_or_default();
                    let mut opens = Vec::new();
                    for pkg in pkgs.iter().filter(|p| statuses.iter().any(|s| s.id == p.id)) {
                        let mut target: Option<PathBuf> = None;
                        if let Some(m) = pkg.members.iter().find(|m| !m.optional).or_else(|| pkg.members.first()) {
                            let p1 = ck_runtimes::member_dest_path(&_root, pkg, m);
                            if p1.exists() { target = Some(p1); }
                            else if let Some(par) = p1.parent() { if par.is_dir() { target = Some(par.to_path_buf()); } }
                        }
                        opens.push((pkg.id.clone(), target));
                    }
                    // Align to pkgs order for all packages of this rt_key
                    let mut full_targets: Vec<Option<PathBuf>> = Vec::new();
                    if let Some(all_pkgs) = self.rt_pkgs.get(rt_key) {
                        for p in all_pkgs {
                            let t = opens.iter().find(|(id, _)| id == &p.id).and_then(|(_, t)| t.clone());
                            full_targets.push(t);
                        }
                    }
                    self.rt_open_targets.insert(key.clone(), full_targets);
                    self.rt_status.insert(key, statuses);
                    self.ctx.request_repaint();
                }
                BgMsg::PlanDone(key, _root, plan) => {
                    self.plan_loading.remove(&key);
                    let mut kinds = Vec::new();
                    for it in &plan.items {
                        if it.junction_target.is_some() { kinds.push(1u8); }
                        else if it.path.is_dir() { kinds.push(1u8); }
                        else if it.path.is_file() { kinds.push(2u8); }
                        else { kinds.push(0u8); }
                    }
                    self.plan_open_kinds.insert(key.clone(), kinds);
                    self.plan_roots.insert(key.clone(), _root);
                    self.plans.insert(key, plan);
                    self.ctx.request_repaint();
                }
                BgMsg::TaskProgress(id, text) => {
                    if let Some(t) = self.tasks.iter_mut().find(|t| t.id == id) { t.status = text; }
                    self.ctx.request_repaint();
                }
                BgMsg::TaskBytes(id, done, total, detail) => {
                    let f = if total > 0 { (done as f32 / total as f32).clamp(0.0, 1.0) } else { 0.0 };
                    self.task_fraction.insert(id, f);
                    self.task_detail.insert(id, detail.clone());
                    if let Some(t) = self.tasks.iter_mut().find(|t| t.id == id && !t.done) { t.status = detail; }
                }
                BgMsg::ReuseDone(key, _root, list) => {
                    self.reuse_loading.remove(&key);
                    self.reuse_preview.insert(key, list);
                    self.ctx.request_repaint();
                }
                BgMsg::TaskDone { id, ok, message } => {
                    if let Some(t) = self.tasks.iter_mut().find(|t| t.id == id) {
                        t.done = true; t.ok = ok; t.status = message.clone();
                    }
                    self.task_fraction.insert(id, 1.0);
                    self.toast(message, if ok { self.pal().ok } else { self.pal().warn });
                    self.ctx.request_repaint();
                }
                BgMsg::UpdateResults(list) => {
                    self.updates_checking = false;
                    for r in list { self.update_results.insert(r.key.clone(), r); }
                    push_log(&self.logs, "INFO", format!("更新/汉化提示查询完成：{} 条结果（仅提示，不自动下载）", self.update_results.len()));
                    self.ctx.request_repaint();
                }
                BgMsg::IsolationPreviewDone { token, preview } => {
                    let mut resubmit = false;
                    if let Some(modal) = self.isolation_modal.as_mut() {
                        if modal.req_token == token {
                            modal.preview = preview;
                            modal.preview_ready = true;
                            modal.loading = false;
                            // 与旧版打开时的行为保持一致：data 超过 512MB 时默认不自动复制
                            if modal.kind.is_enable()
                                && modal.options.point_cache_to_self
                                && modal.preview.copy_data_bytes > crate::isolation::MAX_AUTO_COPY_DATA_BYTES
                                && modal.options.copy_data_to_vc
                            {
                                modal.options.copy_data_to_vc = false;
                                modal.preview_ready = false;
                                modal.loading = true;
                                resubmit = true;
                            }
                        }
                    }
                    if resubmit {
                        if let Some(modal) = self.isolation_modal.as_mut() {
                            let token2 = crate::isolation_ui::spawn_isolation_preview(
                                self.tx.clone(), self.ctx.clone(), modal.kind, &modal.target_dir, &self.backups_root, &modal.options,
                            );
                            modal.req_token = token2;
                        }
                    }
                    self.ctx.request_repaint();
                }
                BgMsg::MirrorLatency(ms, ok, target) => {
                    self.mirror_checking = false;
                    self.mirror_latency_ms = if ok { Some(ms) } else { None };
                    self.mirror_latency_ok = ok;
                    self.mirror_last_target = target;
                    self.mirror_last_check = Some(Instant::now());
                    self.ctx.request_repaint();
                }
                BgMsg::SelfUpdateResult(s) => {
                    self.self_update_checking = false;
                    self.self_update_result = Some(s.clone());
                    self.toast(s, self.pal().info);
                    self.ctx.request_repaint();
                }
            }
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        ctx.input(|i| {
            let ctrl = i.modifiers.ctrl;
            if ctrl {
                if i.key_pressed(egui::Key::Num1) { self.set_page(Page::Overview); }
                if i.key_pressed(egui::Key::Num2) { self.set_page(Page::Runtimes); }
                if i.key_pressed(egui::Key::Num3) { self.set_page(Page::Updates); }
                if i.key_pressed(egui::Key::Num4) { self.set_page(Page::Mods); }
                if i.key_pressed(egui::Key::Num5) { self.set_page(Page::Uninstall); }
                if i.key_pressed(egui::Key::Num6) { self.set_page(Page::Backups); }
                if i.key_pressed(egui::Key::Num7) { self.set_page(Page::Settings); }
                if i.key_pressed(egui::Key::O) {
                    let dir = self.cur().install_dir.clone();
                    if let Err(e) = actions::open_dir(&dir) { self.toast(e, self.pal().danger); }
                }
                if i.key_pressed(egui::Key::T) { self.cycle_theme(); }
            }
            if i.key_pressed(egui::Key::Escape) {
                if self.install_modal.is_some() { self.install_modal = None; }
                else if self.uninstall_confirm.is_some() { self.uninstall_confirm = None; }
                else if self.kero_wizard.is_some() { self.kero_wizard = None; }
                else if self.path_bar_open { self.path_bar_open = false; }
            }
        });
    }

    fn tick_theme_and_anim(&mut self, ctx: &egui::Context) {
        if self.demo_mode {
            self.demo_tick += 1;
            if self.demo_tick == 8 {
                let long_p = format!("模拟清理清单已导出（TXT + JSON）：{}\\cleanup-vodka.txt", self.dry_run_dir.display());
                self.toast(long_p, self.pal().ok);
            }
            if self.demo_tick >= 30 && (self.demo_tick - 30) % 75 == 0 {
                let next = if self.theme == ThemeKind::City { ThemeKind::Light } else { ThemeKind::City };
                let scr = ctx.screen_rect();
                self.set_theme_at(next, Some(egui::Pos2::new(scr.right() - 96.0, 26.0)));
            }
        }
        let Some(cur) = self.theme_reveal.take() else { return; };
        match cur {
            ThemeReveal::WaitingShot { target, origin, max_r, dur_ms, requested_at, req_sent } => {
                if !req_sent {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
                    self.theme_reveal = Some(ThemeReveal::WaitingShot { target, origin, max_r, dur_ms, requested_at, req_sent: true });
                    ctx.request_repaint();
                    return;
                }
                let mut found: Option<std::sync::Arc<egui::ColorImage>> = None;
                ctx.input(|i| {
                    for ev in &i.events {
                        if let egui::Event::Screenshot { image, .. } = ev {
                            found = Some(image.clone());
                            break;
                        }
                    }
                });
                if let Some(img) = found {
                    let mut ci = (*img).clone();

                    let tex = ctx.load_texture("theme-reveal-old-snapshot", ci.clone(), egui::TextureOptions::NEAREST);
                    self.set_theme_palette_immediate(target);
                    self.theme_reveal = Some(ThemeReveal::Running { tex, image: ci, r_cleared: 0.0, origin, max_r, dur_ms, start: Instant::now() });
                    ctx.request_repaint();
                } else if requested_at.elapsed().as_millis() > 500 {
                    self.set_theme_palette_immediate(target);
                } else {
                    self.theme_reveal = Some(ThemeReveal::WaitingShot { target, origin, max_r, dur_ms, requested_at, req_sent: true });
                    ctx.request_repaint();
                }
            }
            ThemeReveal::Running { mut tex, mut image, mut r_cleared, origin, max_r, dur_ms, start } => {
                if start.elapsed().as_secs_f32() * 1000.0 >= dur_ms {
                    drop(tex); // 释放纹理与像素缓冲
                } else {
                    let t = (start.elapsed().as_secs_f32() * 1000.0 / dur_ms).clamp(0.0, 1.0);
                    let r_new = (max_r * t).min(max_r);
                    // 只清理新增环带（r_cleared..r_new），圆形单调扩大，每个像素最多被写一次透明
                    apply_circle_ring_alpha(&mut image, ctx.screen_rect(), origin, r_cleared, r_new);
                    tex.set(image.clone(), egui::TextureOptions::NEAREST);
                    r_cleared = r_new;
                    self.theme_reveal = Some(ThemeReveal::Running { tex, image, r_cleared, origin, max_r, dur_ms, start });
                    ctx.request_repaint();
                }
            }
        }
    }
}

fn count_files_shallow(dir: &Path) -> usize {
    std::fs::read_dir(dir).map(|rd| rd.flatten().count()).unwrap_or(0)
}


impl eframe::App for CityKitApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        let c = self.pal().bg;
        [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0, 1.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.demo_iso_modal_pending {
            if self.instances.iter().any(|i| i.profile_id == "vodka-continued" && i.installed && !i.install_dir.as_os_str().is_empty()) {
                self.demo_iso_modal_pending = false;
                crate::isolation_ui::demo_open_vc_isolation_modal(self);
            }
        }
        if self.demo_tq_modal_pending {
            if self.instances.iter().any(|i| i.profile_id == "tequila" && i.installed && !i.install_dir.as_os_str().is_empty()) {
                self.demo_tq_modal_pending = false;
                crate::isolation_ui::demo_open_tequila_portable_modal(self);
            }
        }
        if let Some(pid) = self.demo_select_pending.clone() {
            if self.instances.iter().any(|i| i.profile_id == pid) {
                self.demo_select_pending = None;
                self.select_instance(&pid);
            }
        }
        self.handle_shortcuts(ctx);
        self.update_messages();
        self.poll_mod_center();
        if self.demo_kero_pending && !self.scanning && !self.cur().install_dir.as_os_str().is_empty() {
            self.demo_kero_pending = false;
            self.open_kero_wizard();
        }
        self.tick_theme_and_anim(ctx);

        if !self.mirror_checking && self.settings.mirror_primary.trim() != self.mirror_last_target {
            self.trigger_mirror_latency_check(true);
        }
        if self.applied_pal != self.live_pal || self.applied_theme != self.theme {
            apply_theme_palette(ctx, &self.live_pal, self.live_pal.is_light);
            self.applied_pal = self.live_pal;
            self.applied_theme = self.theme;
        }
        crate::views::draw_app(ctx, self);
        crate::views_pages::draw_modals(ctx, self);
        crate::views::draw_theme_reveal_overlay(ctx, self);

        // Repaint policy: animate transitions (page slide 200ms, palette lerp) & toasts; workers actively request_repaint.
        let page_anim_active = self.page_changed_at.elapsed().as_millis() < 220;
        let toast_active = self.toasts.iter().any(|(_, _, t)| t.elapsed().as_millis() < 4200);
        self.toasts.retain(|(_, _, t)| t.elapsed().as_millis() < 4200);
        if page_anim_active || toast_active {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }
}


/// Steamcommunity_302 原版 duration = min(620, max(340, a / 2.6))；我们加快约一半：
/// duration = min(380, max(230, a / 4.8))（1360×880 窗口下约 330ms）

/// 将逻辑坐标圆心 origin、半径区间 [r0, r1) 内的像素置为全透明（预乘 [0,0,0,0]），r0>=r1 时只清整个 r1 圆内。
/// 按行只处理与圆相交的行区间，速度极快，边缘严格按像素中心判定，圆外像素保持原值不动。
pub fn apply_circle_ring_alpha(ci: &mut egui::ColorImage, scr: egui::Rect, origin: egui::Pos2, r0: f32, r1: f32) {
    let (w, h) = (ci.size[0], ci.size[1]);
    if w == 0 || h == 0 { return; }
    let sx = scr.width() / w as f32;
    let sy = scr.height() / h as f32;
    let cx = (origin.x - scr.left()) / sx;
    let cy = (origin.y - scr.top()) / sy;
    let r1_eff = r1 / sx.min(sy);
    let r0_eff = (r0 / sx.max(sy)).max(0.0);
    let y_min = ((cy - r1_eff).floor().max(0.0)) as usize;
    let y_max = ((cy + r1_eff).ceil().min((h - 1) as f32)) as usize;
    let inner_strict = r0_eff > 0.0;
    for y in y_min..=y_max {
        let py = y as f32 + 0.5 - cy;
        let dy2 = py * py;
        let r1sq = r1_eff * r1_eff;
        if dy2 >= r1sq { continue; }
        let half1 = (r1sq - dy2).sqrt();
        let x1_start = ((cx - half1).ceil().max(0.0)) as usize;
        let x1_end = ((cx + half1).floor().min((w - 1) as f32)) as usize;
        if x1_start > x1_end { continue; }
        let row_base = y * w;
        if !inner_strict || r0_eff <= 0.0 {
            for x in x1_start..=x1_end {
                ci.pixels[row_base + x] = egui::Color32::TRANSPARENT;
            }
        } else {
            let r0sq = r0_eff * r0_eff;
            let mut new_intervals: Vec<(usize, usize)> = Vec::with_capacity(2);
            if dy2 >= r0sq {
                new_intervals.push((x1_start, x1_end));
            } else {
                let half0 = (r0sq - dy2).sqrt();
                let x0_left_start = ((cx - half1).ceil().max(0.0)) as usize;
                let x0_left_end = ((cx - half0).floor().min((w - 1) as f32)) as usize;
                let x0_right_start = ((cx + half0).ceil().max(0.0)) as usize;
                let x0_right_end = x1_end;
                if x0_left_start <= x0_left_end { new_intervals.push((x0_left_start, x0_left_end)); }
                if x0_right_start <= x0_right_end { new_intervals.push((x0_right_start, x0_right_end)); }
            }
            for (s, e) in new_intervals {
                for x in s..=e {
                    ci.pixels[row_base + x] = egui::Color32::TRANSPARENT;
                }
            }
        }
    }
}

pub fn s302_reveal_duration_ms(max_r: f32) -> f32 {
    (max_r / 4.8).clamp(230.0, 380.0)
}

/// 从窗口内点 origin 沿单位方向 (ux, uy) 射向屏幕边界的距离（用于生成精确的圆外旧图环带网格）
pub fn ray_dist_to_screen_edge(origin: egui::Pos2, ux: f32, uy: f32, scr: egui::Rect) -> f32 {
    let mut best = f32::INFINITY;
    if ux.abs() > 1e-6 {
        let edge_x = if ux > 0.0 { scr.right() } else { scr.left() };
        let d = (edge_x - origin.x) / ux;
        if d > 0.0 { best = best.min(d); }
    }
    if uy.abs() > 1e-6 {
        let edge_y = if uy > 0.0 { scr.bottom() } else { scr.top() };
        let d = (edge_y - origin.y) / uy;
        if d > 0.0 { best = best.min(d); }
    }
    if best.is_finite() { best } else { 0.0 }
}

pub fn monogram_text(profile_id: &str, name: &str) -> String {
    match profile_id {
        "larpcity" => return "LC".into(),
        "vodka-continued" => return "VC".into(),
        _ => {}
    }
    let words: Vec<&str> = name.split(|c: char| !c.is_alphanumeric()).filter(|s| !s.is_empty()).collect();
    if words.len() >= 2 {
        let a = words[0].chars().next().unwrap_or('C').to_ascii_uppercase();
        let b = words[1].chars().next().unwrap_or('K').to_ascii_uppercase();
        format!("{a}{b}")
    } else {
        let mut chs: String = name.chars().filter(|c| c.is_alphanumeric()).take(2).collect();
        if chs.is_empty() { chs = "CK".into(); }
        chs.to_uppercase()
    }
}

pub fn sort_instances_list(list: &mut Vec<InstanceInfo>, manual: bool, order: &[String]) {
    if manual {
        let pos = |id: &str| order.iter().position(|o| o == id).unwrap_or(usize::MAX);
        list.sort_by(|a, b| pos(&a.profile_id).cmp(&pos(&b.profile_id)));
    } else {
        list.sort_by_key(|i| !i.installed);
    }
}

#[cfg(test)]
mod ui_unit_tests {
    use super::*;
    use crate::scanner::cache_key;

    #[test]
    fn cache_key_isolates_directories_for_same_profile() {
        let a = cache_key("tequila", Path::new(r"E:\Tools\Tequila"));
        let b = cache_key("tequila", Path::new(r"D:\Other\Tequila"));
        assert_ne!(a, b);
        assert_eq!(a, cache_key("TEQUILA".to_lowercase().as_str(), Path::new(r"e:\tools\tequila")));
    }

    #[test]
    fn override_keys_follow_path_not_position() {
        let ck = cache_key("vodka", Path::new(r"E:\Vodka"));
        let k_a = override_key(&ck, Path::new(r"E:\Vodka\cache"));
        let k_b = override_key(&ck, Path::new(r"E:\Vodka\mods"));
        assert_ne!(k_a, k_b);
        // Reorder of items never changes the override key for a given path
        let order1 = [Path::new(r"E:\Vodka\cache"), Path::new(r"E:\Vodka\mods")];
        let order2 = [Path::new(r"E:\Vodka\mods"), Path::new(r"E:\Vodka\cache")];
        let keys1: Vec<String> = order1.iter().map(|p| override_key(&ck, p)).collect();
        let keys2: Vec<String> = order2.iter().map(|p| override_key(&ck, p)).collect();
        assert_ne!(keys1[0], keys2[0]);
    }

    #[test]
    fn kero_loader_paths_match_official_script_layout() {
        assert_eq!(kero_loader_rel("vodka"), Some("xinput1_4.dll"));
        assert_eq!(kero_loader_rel("tequila"), Some("xinput1_4.dll"));
        assert_eq!(kero_loader_rel("larp"), Some("bin\\xinput1_4.dll"));
        assert_eq!(kero_loader_rel("larpcity"), Some("bin\\xinput1_4.dll"));
        assert_eq!(kero_loader_rel("lmb"), None);
        assert_eq!(kero_loader_rel("darner"), None);
        assert_eq!(kero_loader_rel("victory"), None);
    }

    #[test]
    fn dark_theme_is_neutral_blue_gray_not_brown() {
        let p = ThemeKind::Dark.palette();
        assert!(p.bg.b() > p.bg.r(), "dark bg should be cool blue-gray, got {:?}", p.bg);
        assert!(p.panel.b() > p.panel.r(), "dark panel must not be warm brown");
        assert_eq!(p.accent, crate::theme::hex("#d28f6b"));
        assert!(p.button_text.r() < 60, "soft clay accent uses dark ink");
    }

    #[test]
    fn default_theme_is_city_and_light_has_orange_accent() {
        assert_eq!(ThemeKind::City.label(), "都市");
        assert_eq!(ThemeKind::Dark.label(), "深色");
        assert_eq!(ThemeKind::Light.label(), "浅色");
        assert_eq!(ThemeKind::Light.palette().accent, crate::theme::hex("#4176b8"));
    }

    #[test]
    fn sort_instances_puts_installed_first_then_uninstalled_and_manual_respects_order() {
        let mk = |id: &str, inst: bool| InstanceInfo {
            profile_id: id.into(), name: id.into(), install_dir: PathBuf::new(),
            engine_exe: None, launcher_exe: None, version: None, installed: inst, icon_exe: None, fallback_icon_id: id.into(),
        };
        let mut list = vec![mk("un1", false), mk("in1", true), mk("un2", false), mk("in2", true)];
        sort_instances_list(&mut list, false, &[]);
        assert_eq!(list.iter().map(|i| i.profile_id.as_str()).collect::<Vec<_>>(), vec!["in1", "in2", "un1", "un2"]);

        let manual_order = vec!["un2".to_string(), "in1".to_string(), "un1".to_string(), "in2".to_string()];
        sort_instances_list(&mut list, true, &manual_order);
        assert_eq!(list.iter().map(|i| i.profile_id.as_str()).collect::<Vec<_>>(), vec!["un2", "in1", "un1", "in2"]);
    }

    #[test]
    fn monogram_text_for_larpcity_is_lc() {
        assert_eq!(monogram_text("larpcity", "LarpCity"), "LC");
        assert_eq!(monogram_text("vodka-continued", "Vodka Continued"), "VC");
    }
}


fn select_arg_from_cli() -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    args.windows(2).find(|w| w[0] == "--select").map(|w| w[1].clone())
}

fn initial_page_from_args() -> Page {
    let args: Vec<String> = std::env::args().collect();
    for w in args.windows(2) {
        if w[0] == "--page" {
            return match w[1].to_ascii_lowercase().as_str() {
                "runtimes" | "runtime" => Page::Runtimes,
                "updates" | "update" => Page::Updates,
                "mods" | "mod" => Page::Mods,
                "uninstall" => Page::Uninstall,
                "backups" | "backup" => Page::Backups,
                "logs" | "log" => Page::Logs,
                "settings" | "setting" => Page::Settings,
                _ => Page::Overview,
            };
        }
    }
    Page::Overview
}


#[cfg(test)]
mod theme_reveal_tests {
    use super::{ray_dist_to_screen_edge, s302_reveal_duration_ms};

    #[test]
    fn s302_faster_duration_is_shorter_than_original_formula() {
        let scr_diag_a = 1590.0_f32; // 1360x880 右上按钮附近的 a 量级
        let orig = (scr_diag_a / 2.6).min(620.0).max(340.0);
        let ours = s302_reveal_duration_ms(scr_diag_a);
        assert!(orig > 500.0 && orig <= 620.0, "original reference ~610ms, got {orig}");
        assert!(ours < orig * 0.65 && ours >= 230.0, "ours should be much faster: {ours}");
        assert_eq!(s302_reveal_duration_ms(100.0), 230.0);
        assert_eq!(s302_reveal_duration_ms(5000.0), 380.0);
    }

    #[test]
    fn ray_to_edge_hits_exact_screen_boundaries() {
        let scr = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 600.0));
        let o = egui::Pos2::new(300.0, 200.0);
        // straight right: distance = 1000 - 300 = 700
        assert!((ray_dist_to_screen_edge(o, 1.0, 0.0, scr) - 700.0).abs() < 1e-3);
        // straight up: distance = 200
        assert!((ray_dist_to_screen_edge(o, 0.0, -1.0, scr) - 200.0).abs() < 1e-3);
        // diagonal down-right (cos45, sin45): dx avail 700, dy avail 400 -> t = 400/sin45
        let s = std::f32::consts::FRAC_1_SQRT_2;
        let d = ray_dist_to_screen_edge(o, s, s, scr);
        let expected = 400.0 / s;
        assert!((d - expected).abs() < 0.05, "got {d} expected {expected}");
    }
}

#[cfg(test)]
mod circle_alpha_tests {
    use super::apply_circle_ring_alpha;

    #[test]
    fn alpha_ring_clears_only_inside_expanding_circle_and_never_outside() {
        let scr = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(200.0, 120.0));
        let mut ci = egui::ColorImage::new([200, 120], egui::Color32::WHITE);
        let origin = egui::Pos2::new(100.0, 60.0);
        // Pass 1: radius 0..30
        apply_circle_ring_alpha(&mut ci, scr, origin, 0.0, 30.0);
        // Pixel at center transparent; pixel at (140,60) (distance 40) still opaque
        assert_eq!(ci.pixels[60 * 200 + 100].a(), 0);
        assert_eq!(ci.pixels[60 * 200 + 140].a(), 255);
        // Pass 2: expand ring 30..60
        apply_circle_ring_alpha(&mut ci, scr, origin, 30.0, 60.0);
        assert_eq!(ci.pixels[60 * 200 + 155].a(), 0, "dist 55 should now be transparent");
        assert_eq!(ci.pixels[60 * 200 + 195].a(), 255, "dist 95 far outside circle must remain untouched");
        assert_eq!(ci.pixels[5 * 200 + 5].a(), 255, "top-left corner far away must stay opaque");
    }
}
