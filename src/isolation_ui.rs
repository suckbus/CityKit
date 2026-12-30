use crate::app::CityKitApp;
use crate::isolation::{
    build_isolation_preview, execute_isolation, inspect_portable, inspect_tequila_portable, IsolationKind, IsolationOptions,
    IsolationPreview, PortableStatus,
};
use crate::models::push_log;
use crate::scanner::BgMsg;
use crate::theme::Palette;
use crate::widgets;
use eframe::egui;
use egui::{Color32, CornerRadius, Pos2, RichText, Stroke, Ui, Vec2};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static ISO_PREVIEW_SEQ: AtomicU64 = AtomicU64::new(1);

pub struct IsolationModalState {
    pub kind: IsolationKind,
    pub target_dir: PathBuf,
    pub options: IsolationOptions,
    pub preview: IsolationPreview,
    pub ack_checked: bool,
    /// 预演是否已由后台线程计算完成（完成前界面显示加载中并禁用确认）
    pub preview_ready: bool,
    pub loading: bool,
    pub req_token: u64,
    /// 是否展开详细技术说明（默认折叠，保持主确认界面简洁）
    pub details_open: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct OtherNote {
    badge: &'static str,
    ok_style: bool,
    title: String,
    detail: String,
}

/// 缓存总览隔离卡的磁盘探测结果，避免在每一帧 UI 绘制里同步读配置、查联接与读 home.txt
/// （鼠标移动会触发高频重绘，每帧查重解析点会被安全软件钩子放大成可见卡顿）。
#[derive(Clone, Debug, Default)]
pub(crate) struct IsolationCardCache {
    pub(crate) loaded: bool,
    pub(crate) dirty: bool,
    pub(crate) vodka_st: Option<PortableStatus>,
    pub(crate) vc_st: Option<PortableStatus>,
    pub(crate) tequila_st: Option<PortableStatus>,
    pub(crate) notes: Vec<OtherNote>,
}

fn appdata_roaming() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\Users\\Default\\AppData\\Roaming"))
}

fn appdata_local() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\Users\\Default\\AppData\\Local"))
}

fn find_instance_dir(app: &CityKitApp, pid: &str) -> Option<PathBuf> {
    app.instances
        .iter()
        .find(|i| i.profile_id == pid && i.installed && !i.install_dir.as_os_str().is_empty())
        .map(|i| i.install_dir.clone())
}

/// 在后台线程计算隔离/便携预演（会递归统计 data/cache 体积与检查进程，不能在 UI 线程做）。
/// 返回本次请求的 token，结果通过 BgMsg::IsolationPreviewDone 回传。
pub fn spawn_isolation_preview(
    tx: std::sync::mpsc::Sender<BgMsg>,
    ctx: egui::Context,
    kind: IsolationKind,
    target_dir: &Path,
    backups_root: &Path,
    options: &IsolationOptions,
) -> u64 {
    let token = ISO_PREVIEW_SEQ.fetch_add(1, Ordering::Relaxed);
    let target = target_dir.to_path_buf();
    let broot = backups_root.to_path_buf();
    let opts = options.clone();
    std::thread::spawn(move || {
        // 一次性进程快照，避免对每个被监视进程名重复枚举进程列表
        let names = crate::actions::running_process_names_lower();
        let check = |n: &str| names.contains(&n.to_lowercase());
        let roaming = appdata_roaming();
        let preview = build_isolation_preview(kind, &target, &roaming, &broot, opts, &check);
        let _ = tx.send(BgMsg::IsolationPreviewDone { token, preview });
        ctx.request_repaint();
    });
    token
}

pub fn open_isolation_modal_for_dir(app: &mut CityKitApp, kind: IsolationKind, dir: PathBuf) {
    let b_root = app.backups_root.clone();
    let options = IsolationOptions::default();
    let preview = IsolationPreview::placeholder(kind, &dir, options.clone(), &b_root);
    let token = spawn_isolation_preview(app.tx.clone(), app.ctx.clone(), kind, &dir, &b_root, &options);
    app.isolation_modal = Some(IsolationModalState {
        kind,
        target_dir: dir,
        options,
        preview,
        ack_checked: false,
        preview_ready: false,
        loading: true,
        req_token: token,
        details_open: false,
    });
    app.ctx.request_repaint();
}

fn vc_core_healthy(st: &PortableStatus) -> bool {
    st.portable_active && !st.larp_exe_points_elsewhere
}

pub fn draw_overview_isolation_card(app: &mut CityKitApp, ui: &mut Ui, p: &Palette) {
    if !app.iso_card_cache.loaded || app.iso_card_cache.dirty {
        let roaming = appdata_roaming();
        let local = appdata_local();
        let vodka_dir = find_instance_dir(app, "vodka");
        let vc_dir = find_instance_dir(app, "vodka-continued");
        let tequila_dir = find_instance_dir(app, "tequila");
        app.iso_card_cache.vodka_st = vodka_dir.as_ref().map(|d| inspect_portable(d, false, &roaming));
        app.iso_card_cache.vc_st = vc_dir.as_ref().map(|d| inspect_portable(d, true, &roaming));
        app.iso_card_cache.tequila_st = tequila_dir.as_ref().map(|d| inspect_tequila_portable(d, &roaming));
        app.iso_card_cache.notes = collect_other_notes(app, &local);
        app.iso_card_cache.loaded = true;
        app.iso_card_cache.dirty = false;
    }
    let vodka_st = app.iso_card_cache.vodka_st.clone();
    let vc_st = app.iso_card_cache.vc_st.clone();
    let tequila_st = app.iso_card_cache.tequila_st.clone();
    let notes = app.iso_card_cache.notes.clone();

    if vodka_st.is_none() && vc_st.is_none() && tequila_st.is_none() && notes.is_empty() {
        return;
    }

    let mut action_open: Option<(IsolationKind, PathBuf)> = None;
    let avail_w = ui.available_width();
    let notes_open_key = egui::Id::new("ck-isolation-notes-open");
    let mut notes_open = ui.ctx().data(|d| d.get_temp::<bool>(notes_open_key).unwrap_or(false));

    egui::Frame::new()
        .fill(p.panel)
        .stroke(Stroke::new(1.0_f32, widgets::rgba_tint(p.border, 145)))
        .corner_radius(CornerRadius::same(11))
        .inner_margin(egui::Margin::symmetric(16, 13))
        .shadow(egui::epaint::Shadow {
            offset: [0, 4],
            blur: 14,
            spread: 0,
            color: widgets::rgba_tint(Color32::BLACK, if p.is_light { 12 } else { 30 }),
        })
        .show(ui, |ui| {
            ui.set_width((avail_w - 34.0).max(200.0));
            ui.vertical(|ui| {
                ui.set_width((avail_w - 34.0).max(200.0));
                ui.horizontal(|ui| {
                    ui.label(RichText::new("启动器配置与便携隔离").size(14.0).strong().color(p.text));
                    ui.add_space(8.0);
                    widgets::pill(ui, "官方便携机制", p.info, p.info_soft);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::ghost_button(ui, "刷新状态", p).clicked() {
                            app.iso_card_cache.dirty = true;
                            app.iso_card_cache.loaded = false;
                        }
                        ui.label(RichText::new("改动前自动备份 · 原版目录默认不动").size(11.0).color(p.t3));
                    });
                });
                ui.add_space(10.0);

                let mut drew_any = false;
                if let Some(st) = &vodka_st {
                    draw_vodka_row(ui, p, st, &mut action_open);
                    drew_any = true;
                }
                if let Some(st) = &vc_st {
                    if drew_any { ui.add_space(8.0); }
                    draw_vc_row(ui, p, st, &mut action_open);
                    drew_any = true;
                }
                if let Some(st) = &tequila_st {
                    if drew_any { ui.add_space(8.0); }
                    draw_tequila_row(ui, p, st, &mut action_open);
                }
                if vc_st.is_some() {
                    ui.add_space(6.0);
                    ui.add(egui::Label::new(RichText::new("提示：VC 的「共存隔离」底层就是开启 VC 官方便携（vodka-portable.txt / 本地 launcher-config.json），并额外对齐核心与独立数据目录，避免只开便携却仍与 VODKA 共用外部核心。一键还原 = 关闭该便携（标记与本地配置移入备份目录）。").size(11.0).color(p.t3)).wrap());
                }

                if !notes.is_empty() {
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        let warn_cnt = notes.iter().filter(|n| !n.ok_style).count();
                        ui.label(RichText::new("其他启动器检查").size(12.0).strong().color(p.text));
                        if warn_cnt > 0 {
                            widgets::pill(ui, &format!("{warn_cnt} 条联接/共享提醒"), p.warn, p.warn_soft);
                        } else {
                            widgets::pill(ui, "未发现配置互相覆盖", p.ok, p.ok_soft);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let expand_lbl = format!("展开 {} 项结果", notes.len());
                            if widgets::ghost_button(ui, if notes_open { "收起" } else { expand_lbl.as_str() }, p).clicked() {
                                notes_open = !notes_open;
                            }
                        });
                    });
                    if notes_open {
                        ui.add_space(6.0);
                        for n in &notes {
                            note_line(ui, p, n);
                            ui.add_space(4.0);
                        }
                    }
                }
            });
        });

    if let Some((kind, dir)) = action_open {
        open_isolation_modal_for_dir(app, kind, dir);
    }

    ui.ctx().data_mut(|d| d.insert_temp(notes_open_key, notes_open));
}

fn row_frame(ui: &mut Ui, p: &Palette, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(p.card)
        .corner_radius(CornerRadius::same(9))
        .inner_margin(egui::Margin::symmetric(12, 9))
        .show(ui, |ui| {
            add(ui);
        });
}

fn draw_vodka_row(ui: &mut Ui, p: &Palette, st: &PortableStatus, action_open: &mut Option<(IsolationKind, PathBuf)>) {
    row_frame(ui, p, |ui| {
        let row_w = ui.available_width();
        let btn_area_w = 122.0;
        let left_w = (row_w - btn_area_w - 12.0).max(200.0);
        let mut open_kind: Option<IsolationKind> = None;
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(egui::vec2(left_w, 44.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("VODKA").size(13.5).strong().color(p.text));
                    if st.portable_active {
                        widgets::pill(ui, "便携已开启", p.ok, p.ok_soft);
                    } else {
                        widgets::pill(ui, "配置在 AppData", p.info, p.info_soft);
                    }
                });
                ui.add_space(3.0);
                let desc = if st.portable_active {
                    let cache_note = st
                        .paths
                        .as_ref()
                        .map(|p| format!("缓存目录：{}", p.cache_dir))
                        .unwrap_or_else(|| "缓存目录使用默认本目录 cache".to_string());
                    format!("配置位置：{} ｜ {}", st.install_dir.display(), cache_note)
                } else {
                    format!("当前配置读写：{}（开启便携后改存程序目录）", st.effective_base.display())
                };
                ui.add(egui::Label::new(RichText::new(desc).size(11.0).color(p.sub)).truncate())
                    .on_hover_text(if st.portable_active {
                        format!("配置位置：{}", st.install_dir.display())
                    } else {
                        st.effective_base.display().to_string()
                    });
            });
            ui.allocate_ui_with_layout(egui::vec2(btn_area_w, 44.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if st.portable_active {
                    if widgets::secondary_button(ui, "关闭便携", p, true).clicked() {
                        open_kind = Some(IsolationKind::VodkaPortableDisable);
                    }
                } else if widgets::secondary_button(ui, "开启便携", p, true).clicked() {
                    open_kind = Some(IsolationKind::VodkaPortableEnable);
                }
            });
        });
        if let Some(k) = open_kind {
            *action_open = Some((k, st.install_dir.clone()));
        }
    });
}

fn draw_vc_row(ui: &mut Ui, p: &Palette, st: &PortableStatus, action_open: &mut Option<(IsolationKind, PathBuf)>) {
    let healthy = vc_core_healthy(st);
    row_frame(ui, p, |ui| {
        let row_w = ui.available_width();
        let btn_area_w = 212.0;
        let left_w = (row_w - btn_area_w - 12.0).max(200.0);
        let mut open_kind: Option<IsolationKind> = None;
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(egui::vec2(left_w, 44.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Vodka Continued").size(13.5).strong().color(p.text));
                    if healthy {
                        widgets::pill(ui, "已隔离", p.ok, p.ok_soft);
                    } else if st.portable_active {
                        widgets::pill(ui, "便携已开但路径未对齐", p.warn, p.warn_soft);
                    } else {
                        widgets::pill(ui, "与原版共用配置", p.warn, p.warn_soft);
                    }
                    if st.local_config_exists && !st.marker_exists {
                        widgets::pill(ui, "本地配置触发便携", p.info, p.info_soft);
                    }
                });
                ui.add_space(3.0);
                let (desc, dcol) = if healthy {
                    let mods_txt = st
                        .paths
                        .as_ref()
                        .filter(|p| !p.data_dir.is_empty() && crate::isolation::is_inside_path(Path::new(&p.data_dir), &st.install_dir))
                        .map(|_| " · data 已独立")
                        .unwrap_or("");
                    (format!("使用自身目录配置，核心指向 vodka-continued.exe{}", mods_txt), p.sub)
                } else if !st.portable_active && st.larp_exe_points_elsewhere {
                    ("与 VODKA 共用 app.skuza.vodka；当前配置 larpExe 指向外部核心（非本目录 vodka-continued.exe）".to_string(), p.warn)
                } else if st.portable_active && st.larp_exe_points_elsewhere {
                    ("已检测到本地便携文件，但 larpExe 仍指向外部核心，点「完善隔离配置」自动修正".to_string(), p.warn)
                } else if !st.portable_active {
                    ("与 VODKA 共用公共配置；点「开启隔离」即开启其官方便携并独立核心与数据目录".to_string(), p.sub)
                } else {
                    ("配置已存于程序旁，但部分 paths 未指向本目录，可点按钮重新整理".to_string(), p.sub)
                };
                ui.add(egui::Label::new(RichText::new(&desc).size(11.0).color(dcol)).truncate()).on_hover_text(desc);
            });
            ui.allocate_ui_with_layout(egui::vec2(btn_area_w, 44.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if st.portable_active && widgets::ghost_button(ui, "还原隔离", p).clicked() {
                    open_kind = Some(IsolationKind::VcIsolateRestore);
                }
                let btn_label = if healthy { "重新配置隔离" } else if st.portable_active { "完善隔离配置" } else { "开启隔离" };
                if widgets::primary_button(ui, btn_label, p, true).clicked() {
                    open_kind = Some(IsolationKind::VcIsolateEnable);
                }
            });
        });
        if let Some(k) = open_kind {
            *action_open = Some((k, st.install_dir.clone()));
        }
    });
}

fn draw_tequila_row(ui: &mut Ui, p: &Palette, st: &PortableStatus, action_open: &mut Option<(IsolationKind, PathBuf)>) {
    row_frame(ui, p, |ui| {
        let row_w = ui.available_width();
        let btn_area_w = 122.0;
        let left_w = (row_w - btn_area_w - 12.0).max(200.0);
        let mut open_kind: Option<IsolationKind> = None;
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(egui::vec2(left_w, 44.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Tequila").size(13.5).strong().color(p.text));
                    if st.portable_active {
                        widgets::pill(ui, "便携已开启", p.ok, p.ok_soft);
                    } else {
                        widgets::pill(ui, "配置在 AppData", p.info, p.info_soft);
                    }
                    if st.local_config_exists && !st.marker_exists {
                        widgets::pill(ui, "本地配置触发便携", p.info, p.info_soft);
                    }
                });
                ui.add_space(3.0);
                let desc = if st.portable_active {
                    let cache_note = st.paths.as_ref().map(|ps| format!("缓存目录：{}", ps.cache_dir)).unwrap_or_else(|| "缓存目录按配置路径".into());
                    format!("配置位置：{} ｜ {}", st.install_dir.display(), cache_note)
                } else {
                    format!("当前配置读写：{}（开启便携后改存程序目录）", st.effective_base.display())
                };
                ui.add(egui::Label::new(RichText::new(&desc).size(11.0).color(p.sub)).truncate()).on_hover_text(desc);
            });
            ui.allocate_ui_with_layout(egui::vec2(btn_area_w, 44.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if st.portable_active {
                    if widgets::secondary_button(ui, "关闭便携", p, true).clicked() {
                        open_kind = Some(IsolationKind::TequilaPortableDisable);
                    }
                } else if widgets::secondary_button(ui, "开启便携", p, true).clicked() {
                    open_kind = Some(IsolationKind::TequilaPortableEnable);
                }
            });
        });
        if let Some(k) = open_kind {
            *action_open = Some((k, st.install_dir.clone()));
        }
    });
}

fn note_line(ui: &mut Ui, p: &Palette, n: &OtherNote) {
    let fg = if n.ok_style { p.ok } else { p.warn };
    let bg = if n.ok_style { p.ok_soft } else { p.warn_soft };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        widgets::pill(ui, n.badge, fg, bg);
        ui.label(RichText::new(&n.title).size(12.0).strong().color(p.text));
    });
    ui.add(egui::Label::new(RichText::new(&n.detail).size(11.0).color(p.sub)).wrap());
}

fn collect_other_notes(app: &CityKitApp, local: &Path) -> Vec<OtherNote> {
    let mut out = Vec::new();
    // 1. victory -> darner Junction 共用
    let v_link = local.join("victory");
    if ck_uninstall::is_reparse_point(&v_link) {
        if let Some(t) = ck_uninstall::junction_target(&v_link) {
            out.push(OtherNote {
                badge: "联接共用",
                ok_style: false,
                title: "Darner 与 victory 数据目录通过目录联接共用".to_string(),
                detail: format!(
                    "{} 是指向 {} 的 Junction，两处实为同一份文件：清理 darner 目录内容会同时影响经 victory 访问的程序。CityKit 卸载页已标为“目录联接”（默认只记录链接本身、绝不穿透删除目标）。",
                    v_link.display(),
                    t.display()
                ),
            });
        }
    }
    // 2. VIctoryBogdy Junction 指向外部盘
    let vb_link = local.join("VIctoryBogdy");
    if ck_uninstall::is_reparse_point(&vb_link) {
        if let Some(t) = ck_uninstall::junction_target(&vb_link) {
            out.push(OtherNote {
                badge: "链接外数据",
                ok_style: false,
                title: "Victory Bogdy 的 mods / data 等真实数据在联接目标目录".to_string(),
                detail: format!(
                    "%LOCALAPPDATA%\\VIctoryBogdy 实际指向 {}。卸载页只把链接列为“链接本身 (0 B)”（移除链接不会删目标盘文件），目标目录里的 mods、data、bogdy-cache 若要清理需你单独确认，不会默认勾选。",
                    t.display()
                ),
            });
        }
    }
    // 3. LarpCity 与 LMB 配置目录独立说明（不制造误报）
    let lc_cfg = local.join("LarpCity Launcher").join("config.json");
    let lmb_dir = local.join("LarpLauncher");
    if lc_cfg.exists() || lmb_dir.exists() {
        out.push(OtherNote {
            badge: "配置已独立",
            ok_style: true,
            title: "LarpCity 与 LarpMoreBetter（LMB）启动器配置互不覆盖".to_string(),
            detail: "LarpCity 配置在 Local\\LarpCity Launcher\\config.json，LMB 数据在 Local\\LarpLauncher（lmb.toml 等），各自独立，不需要隔离。共享的 Local\\larp\\cache 属于缓存，卸载清理时已默认标记共享保护。".to_string(),
        });
    }
    // 4. Suspect home.txt 已重定向
    let home_txt = local.join("Suspect").join("home.txt");
    if let Ok(s) = std::fs::read_to_string(&home_txt) {
        let target = s.lines().next().unwrap_or("").trim();
        if !target.is_empty() {
            out.push(OtherNote {
                badge: "已重定向",
                ok_style: true,
                title: "Suspect 已通过官方指针文件 home.txt 指向独立数据目录".to_string(),
                detail: format!("当前 home.txt 指向 {}，不与其他启动器共用默认数据目录，无需额外隔离（卸载时 home.txt 默认保留）。", target),
            });
        }
    }
    // 5. Tequila 独立配置说明（不擅自改写其 MFG 1.8.2 配置）
    if std::env::var_os("APPDATA").map(PathBuf::from).map(|p| p.join("app.tequila.launcher")).map(|p| p.is_dir()).unwrap_or(false) {
        out.push(OtherNote {
            badge: "目录独立",
            ok_style: true,
            title: "Tequila 使用独立的配置目录，不与 VODKA 系共用".to_string(),
            detail: "Tequila 配置位于 Roaming\\app.tequila.launcher（区别于 app.skuza.vodka），不与 VODKA 共用配置目录；其 MFG 1.8.2 运行库清单与 VODKA 不通用。需要把配置与缓存收进程序目录时，可直接用上方 Tequila 行的「开启便携」（官方原生便携开关）。".to_string(),
        });
    }
    let _ = app;
    out
}

fn banner_texts(kind: IsolationKind) -> (&'static str, &'static str) {
    match kind {
        IsolationKind::VcIsolateEnable => (
            "开启 VC 共存隔离",
            "让 Vodka Continued 使用独立的核心、配置与数据目录，避免与原版 VODKA 互相覆盖。原版配置与 AppData 文件保持不动，可随时还原。",
        ),
        IsolationKind::VcIsolateRestore => (
            "还原 VC 为 AppData 配置模式",
            "把本地配置与便携标记移入备份目录，恢复读取公共 AppData 配置；不会永久删除文件。",
        ),
        IsolationKind::VodkaPortableEnable => (
            "开启 VODKA 便携模式",
            "把配置、数据与缓存集中到 VODKA 自己的目录，不再读写 AppData 下的配置。原 AppData 文件保持不动，可随时关闭便携。",
        ),
        IsolationKind::VodkaPortableDisable => (
            "关闭 VODKA 便携模式",
            "把本地配置与便携标记移入备份目录，恢复读取 AppData；备份可随时找回。",
        ),
        IsolationKind::TequilaPortableEnable => (
            "开启 Tequila 便携模式",
            "把配置、数据与缓存集中到 Tequila 自己的目录。原 AppData 配置保持不动，可随时关闭便携。",
        ),
        IsolationKind::TequilaPortableDisable => (
            "关闭 Tequila 便携模式",
            "把本地配置与全部便携触发文件移入备份目录，恢复读取 AppData；备份可随时找回。",
        ),
    }
}

pub fn draw_isolation_modal(ctx: &egui::Context, app: &mut CityKitApp, p: &Palette) {
    let Some(mut modal) = app.isolation_modal.take() else { return; };

    let (b_title, b_body) = banner_texts(modal.kind);
    let mut close_modal = false;
    let mut execute_now = false;
    let mut options_changed = false;
    let mut open_backup_dir = false;

    egui::Window::new(modal.kind.title())
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .collapsible(false)
        .resizable(false)
        .default_width(700.0)
        .frame(
            egui::Frame::new()
                .fill(p.panel)
                .stroke(Stroke::new(1.0_f32, widgets::rgba_tint(p.border, 180)))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(egui::Margin::symmetric(20, 16))
                .shadow(egui::epaint::Shadow { offset: [0, 14], blur: 36, spread: 0, color: widgets::rgba_tint(Color32::BLACK, 110) }),
        )
        .show(ctx, |ui| {
            ui.set_width(660.0);
            ui.set_max_width(660.0);
            egui::ScrollArea::vertical().max_height(620.0).auto_shrink([false, false]).show(ui, |ui| {
                ui.set_width(660.0);
                ui.vertical(|ui| {
                    ui.set_width(660.0);
                    widgets::soft_banner(ui, b_title, b_body, p, if modal.kind.is_enable() { p.info } else { p.warn }, if modal.kind.is_enable() { p.info_soft } else { p.warn_soft });
                    ui.add_space(10.0);

                    // 选项区（开启类）
                    if modal.kind == IsolationKind::VcIsolateEnable {
                        egui::Frame::new().fill(p.card).corner_radius(CornerRadius::same(9)).inner_margin(egui::Margin::symmetric(12, 9)).show(ui, |ui| {
                            let colw = ui.available_width().min(630.0); ui.set_max_width(colw); ui.set_width(colw);
                            ui.vertical(|ui| {
                                let colw = ui.available_width().min(630.0); ui.set_max_width(colw); ui.set_width(colw);
                                let sz = modal.preview.copy_data_bytes;
                                let too_big = modal.preview_ready && sz > crate::isolation::MAX_AUTO_COPY_DATA_BYTES && sz > 0;
                                let mut c1 = modal.options.copy_data_to_vc;
                                let sz_txt = if modal.preview_ready { crate::isolation::fmt_mb(sz) } else { "正在计算…".to_string() };
                                ui.add_enabled(!too_big, egui::Checkbox::new(&mut c1, RichText::new(format!("迁移现有 data（存档与本地设置）副本到 VC 目录（{sz_txt}）")).size(12.5).strong().color(p.text)));
                                ui.label(RichText::new("复制后两边已有存档一致、之后各自独立；源 data 原样保留。超过 512 MB 时禁用自动复制。").size(11.0).color(p.t3));
                                if c1 != modal.options.copy_data_to_vc { modal.options.copy_data_to_vc = c1; options_changed = true; }
                                ui.add_space(8.0);
                                let mut c2 = modal.options.independent_mods;
                                ui.checkbox(&mut c2, RichText::new("使用独立 MOD 目录（VC\\mods，初始不搬入原 MOD 文件）").size(12.5).strong().color(p.text));
                                ui.label(
                                    RichText::new(if modal.options.independent_mods {
                                        "测汉化/修改器互不干扰；需要沿用原 MOD 时可在 VC 设置页 Folders 改路径。"
                                    } else {
                                        "当前选择：与原版共用 MOD 目录——两边调整 MOD 开关仍会互相影响。"
                                    }).size(11.0).color(if modal.options.independent_mods { p.t3 } else { p.warn }),
                                );
                                if c2 != modal.options.independent_mods { modal.options.independent_mods = c2; options_changed = true; }
                            });
                        });
                        ui.add_space(10.0);
                    } else if matches!(modal.kind, IsolationKind::VodkaPortableEnable | IsolationKind::TequilaPortableEnable) {
                        let lname = if modal.kind.is_tequila() { "Tequila" } else { "VODKA" };
                        egui::Frame::new().fill(p.card).corner_radius(CornerRadius::same(9)).inner_margin(egui::Margin::symmetric(12, 9)).show(ui, |ui| {
                            let colw = ui.available_width().min(630.0); ui.set_max_width(colw); ui.set_width(colw);
                            ui.vertical(|ui| {
                                let colw = ui.available_width().min(630.0); ui.set_max_width(colw); ui.set_width(colw);
                                let mut c = modal.options.point_cache_to_self;
                                ui.checkbox(&mut c, RichText::new(format!("同时将配置中的 dataDir / cacheDir 指向 {lname} 自身目录下的 data 与 cache")).size(12.5).strong().color(p.text));
                                ui.label(RichText::new(if modal.kind.is_tequila() {
                                    "推荐保持勾选：你当前 Tequila 配置里 dataDir/cacheDir 是 AppData 绝对路径，若不重定向，开启便携后仍会往 AppData 写缓存。不新增 MOD 路径字段。"
                                } else {
                                    "当前 VODKA 的 data / cache 已在其目录内时不会产生路径变化。"
                                }).size(11.0).color(p.t3));
                                if c != modal.options.point_cache_to_self { modal.options.point_cache_to_self = c; options_changed = true; }
                                ui.add_space(8.0);
                                let sz = modal.preview.copy_data_bytes;
                                let too_big = modal.preview_ready && sz > crate::isolation::MAX_AUTO_COPY_DATA_BYTES && sz > 0;
                                let can_copy = modal.options.point_cache_to_self && !too_big;
                                let mut c2 = modal.options.copy_data_to_vc;
                                let sz_txt = if modal.preview_ready { crate::isolation::fmt_mb(sz) } else { "正在计算…".to_string() };
                                ui.add_enabled(can_copy, egui::Checkbox::new(&mut c2, RichText::new(format!("同时复制现有 data（存档与本地设置）副本到 {lname} 目录（{sz_txt}）")).size(12.5).strong().color(p.text)));
                                ui.label(RichText::new(if !modal.options.point_cache_to_self {
                                    "需先勾选上方 dataDir / cacheDir 指向自身目录；缓存 cache 不复制，将由启动器按需重建。"
                                } else if too_big {
                                    "源 data 超过 512 MB，已自动取消复制；可手动复制或保持不复制。"
                                } else {
                                    "复制后两边已有存档与本地设置一致、之后各自独立；原 data 目录原样保留，缓存 cache 不复制、按需重建。"
                                }).size(11.0).color(p.t3));
                                if c2 != modal.options.copy_data_to_vc { modal.options.copy_data_to_vc = c2; options_changed = true; }
                            });
                        });
                        ui.add_space(10.0);
                    }

                    if modal.loading || !modal.preview_ready {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(RichText::new("正在后台计算配置差异与目录体积，请稍候…（界面可继续操作）").size(12.0).color(p.info));
                        });
                        ui.add_space(8.0);
                    }

                    if modal.preview_ready {
                    // 修改路径对照
                    if !modal.preview.path_diffs.is_empty() {
                        ui.label(RichText::new("配置路径变化（未列出的字段原样保留）").size(13.0).strong().color(p.text));
                        ui.add_space(5.0);
                        egui::Frame::new().fill(p.card).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
                            let colw = ui.available_width().min(630.0); ui.set_max_width(colw); ui.set_width(colw);
                            ui.vertical(|ui| {
                                let colw = ui.available_width().min(630.0); ui.set_max_width(colw); ui.set_width(colw);
                                for d in &modal.preview.path_diffs {
                                    ui.label(RichText::new(&d.field_label).size(11.5).strong().color(p.sub));
                                    ui.add(egui::Label::new(RichText::new(format!("原：{}", d.old_value)).size(11.0).color(p.t3)).wrap());
                                    ui.add(egui::Label::new(RichText::new(format!("新：{}", d.new_value)).size(11.5).color(p.accent)).wrap());
                                    ui.add_space(4.0);
                                }
                            });
                        });
                        ui.add_space(10.0);
                    }

                    // 执行步骤
                    ui.label(RichText::new("执行清单（先备份，后写入/移出）").size(13.0).strong().color(p.text));
                    ui.add_space(4.0);
                    for (i, s) in modal.preview.steps.iter().enumerate() {
                        ui.add(egui::Label::new(RichText::new(format!("{}. {}", i + 1, s)).size(12.0).color(p.text)).wrap());
                    }

                    // 备份位置
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.add(egui::Label::new(RichText::new(format!("备份位置：{}（执行时新建时间戳子目录）", modal.preview.backup_parent.display())).size(11.5).color(p.sub)).wrap());
                        if widgets::ghost_button(ui, "打开备份目录", p).clicked() {
                            open_backup_dir = true;
                        }
                    });

                    // 警告列表（简短、面向确认的提示）
                    if !modal.preview.warnings.is_empty() {
                        ui.add_space(8.0);
                        ui.label(RichText::new("注意事项").size(12.5).strong().color(p.warn));
                        egui::Frame::new().fill(p.warn_soft).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
                            let colw = ui.available_width().min(630.0); ui.set_max_width(colw); ui.set_width(colw);
                            ui.vertical(|ui| {
                                let colw = ui.available_width().min(630.0); ui.set_max_width(colw); ui.set_width(colw);
                                for w in &modal.preview.warnings {
                                    ui.add(egui::Label::new(RichText::new(format!("• {}", w)).size(11.5).color(p.text)).wrap());
                                    ui.add_space(3.0);
                                }
                            });
                        });
                    }

                    // 详细说明默认折叠：保留版本兼容性、回滚与技术边界说明，不干扰主确认流程
                    if !modal.preview.detailed_notes.is_empty() {
                        ui.add_space(8.0);
                        let toggle_txt = if modal.details_open {
                            "收起详细说明"
                        } else {
                            "查看详细说明（兼容性、回滚与技术细节）"
                        };
                        if widgets::ghost_button(ui, toggle_txt, p).clicked() {
                            modal.details_open = !modal.details_open;
                        }
                        if modal.details_open {
                            ui.add_space(4.0);
                            egui::Frame::new().fill(p.card).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
                                let colw = ui.available_width().min(630.0); ui.set_max_width(colw); ui.set_width(colw);
                                ui.vertical(|ui| {
                                    let colw = ui.available_width().min(630.0); ui.set_max_width(colw); ui.set_width(colw);
                                    for note in &modal.preview.detailed_notes {
                                        ui.add(egui::Label::new(RichText::new(format!("• {}", note)).size(11.0).color(p.sub)).wrap());
                                        ui.add_space(4.0);
                                    }
                                });
                            });
                        }
                    }

                    // 阻断项
                    if !modal.preview.blockers.is_empty() {
                        ui.add_space(8.0);
                        egui::Frame::new().fill(p.card).stroke(Stroke::new(1.0_f32, p.danger)).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
                            let colw = ui.available_width().min(630.0); ui.set_max_width(colw); ui.set_width(colw);
                            ui.vertical(|ui| {
                                let colw = ui.available_width().min(630.0); ui.set_max_width(colw); ui.set_width(colw);
                                ui.label(RichText::new("存在阻断项，已禁止执行：").size(12.0).strong().color(p.danger));
                                for b in &modal.preview.blockers {
                                    ui.add(egui::Label::new(RichText::new(format!("• {}", b)).size(12.0).color(p.danger)).wrap());
                                }
                            });
                        });
                    }

                    } // end preview_ready

                    ui.add_space(12.0);
                    ui.checkbox(
                        &mut modal.ack_checked,
                        RichText::new("我已看清上述修改清单与备份位置，并确认相关启动器和游戏已关闭，授权按此执行。").size(12.0).color(p.text),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let can_run = modal.ack_checked && modal.preview_ready && modal.preview.blockers.is_empty();
                            if widgets::primary_button(ui, modal.kind.confirm_button_text(), p, can_run).clicked() {
                                execute_now = true;
                            }
                            if widgets::ghost_button(ui, "取消", p).clicked() {
                                close_modal = true;
                            }
                        });
                    });
                    let _ = Pos2::ZERO;
                });
            });
        });

    if options_changed {
        modal.ack_checked = false;
        modal.preview_ready = false;
        modal.loading = true;
        let b_root = modal.preview.backup_parent.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| modal.preview.backup_parent.clone());
        modal.req_token = spawn_isolation_preview(
            app.tx.clone(),
            app.ctx.clone(),
            modal.kind,
            &modal.target_dir,
            &b_root,
            &modal.options,
        );
        app.ctx.request_repaint();
    }
    if open_backup_dir {
        let _ = crate::actions::open_dir(&app.backups_root);
    }
    if close_modal {
        return;
    }
    if execute_now && modal.preview_ready {
        let kind = modal.kind;
        let profile_id = kind.profile_id().to_string();
        let was_enable = kind.is_enable();
        let roaming = appdata_roaming();
        let proc_names = crate::actions::running_process_names_lower();
        let check = |n: &str| proc_names.contains(&n.to_lowercase());
        match execute_isolation(&modal.preview, &roaming, &check) {
            Ok(backup_dir) => {
                let msg_head = match kind {
                    IsolationKind::VcIsolateEnable => "VC 共存隔离已开启",
                    IsolationKind::VcIsolateRestore => "VC 已还原为 AppData 配置模式（本地配置已移入备份）",
                    IsolationKind::VodkaPortableEnable => "VODKA 便携模式已开启",
                    IsolationKind::VodkaPortableDisable => "VODKA 便携已关闭（本地配置已移入备份）",
                    IsolationKind::TequilaPortableEnable => "Tequila 便携模式已开启（原 AppData 配置未动）",
                    IsolationKind::TequilaPortableDisable => "Tequila 便携已关闭（三个触发文件已全部移入备份）",
                };
                push_log(&app.logs, "INFO", format!("{}，备份目录 {}", msg_head, backup_dir.display()));
                // 清理体积与卸载缓存，下次进入自动重扫（本地多了/少了便携文件）
                app.plans.clear();
                app.checked_overrides.retain(|k, _| !k.starts_with(&format!("{}::", profile_id)));
                app.start_scan();
                app.toast(format!("{}。备份目录：{}", msg_head, backup_dir.display()), app.pal().ok);
                let _ = was_enable;
                return; // 关闭弹窗
            }
            Err(e) => {
                app.toast(format!("未执行成功：{e}"), app.pal().danger);
                push_log(&app.logs, "ERROR", format!("隔离操作失败：{e}"));
                modal.ack_checked = false;
                modal.preview_ready = false;
                modal.loading = true;
                modal.req_token = spawn_isolation_preview(
                    app.tx.clone(),
                    app.ctx.clone(),
                    modal.kind,
                    &modal.target_dir,
                    &app.backups_root,
                    &modal.options,
                );
            }
        }
    }
    app.isolation_modal = Some(modal);
}

/// QA 截图辅助：只打开 VC 隔离预览弹窗（不执行任何写操作）。
pub fn demo_open_vc_isolation_modal(app: &mut CityKitApp) {
    if let Some(d) = find_instance_dir(app, "vodka-continued") {
        open_isolation_modal_for_dir(app, IsolationKind::VcIsolateEnable, d);
    }
}

pub fn demo_open_tequila_portable_modal(app: &mut CityKitApp) {
    if let Some(d) = find_instance_dir(app, "tequila") {
        open_isolation_modal_for_dir(app, IsolationKind::TequilaPortableEnable, d);
    }
}
