use crate::actions;
use crate::app::{fmt_size, kero_loader_rel, CityKitApp, Page};
use crate::theme::{mix, Palette, ThemeKind};
use crate::views::switch_toggle;
use crate::widgets;
use ck_runtimes::State;
use ck_uninstall::{ItemCategory, summarize_selected};
use egui::{Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};
use std::path::{Path, PathBuf};

fn page_header(ui: &mut Ui, title: &str, desc: &str, p: &Palette) {
    ui.label(RichText::new(title).size(19.0).strong().color(p.text));
    ui.add_space(2.0);
    ui.label(RichText::new(desc).size(12.0).color(p.sub));
    ui.add_space(12.0);
}

fn fixed_pill(ui: &mut Ui, text: &str, slot_w: f32, color: Color32, soft_bg: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(slot_w, 26.0), Sense::hover());
    let galley = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(11.5), color);
    let pw = (galley.size().x + 14.0).min(slot_w - 2.0);
    let pr = Rect::from_min_size(Pos2::new(rect.left(), rect.center().y - 9.5), Vec2::new(pw, 19.0));
    ui.painter().rect_filled(pr, 5.0, soft_bg);
    ui.painter().text(pr.center(), egui::Align2::CENTER_CENTER, text, FontId::proportional(11.5), color);
}

fn chevron_btn(ui: &mut Ui, up: bool, enabled: bool, p: &Palette) -> bool {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(20.0, 30.0), sense);
    let c = rect.center();
    let col = if enabled { if resp.hovered() { p.accent } else { p.text } } else { p.t3 };
    let col = if enabled { col } else { widgets::rgba_tint(p.t3, 100) };
    let (p1, p2, p3) = if up {
        (Pos2::new(c.x - 3.5, c.y + 1.5), Pos2::new(c.x, c.y - 2.5), Pos2::new(c.x + 3.5, c.y + 1.5))
    } else {
        (Pos2::new(c.x - 3.5, c.y - 1.5), Pos2::new(c.x, c.y + 2.5), Pos2::new(c.x + 3.5, c.y - 1.5))
    };
    ui.painter().line_segment([p1, p2], Stroke::new(1.5_f32, col));
    ui.painter().line_segment([p2, p3], Stroke::new(1.5_f32, col));
    enabled && resp.clicked()
}

fn fixed_ghost_btn(ui: &mut Ui, text: &str, slot_w: f32, p: &Palette) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(slot_w, 26.0), Sense::click());
    let t = ui.ctx().animate_bool_with_time(resp.id.with("fg"), resp.hovered(), 0.12);
    if t > 0.01 { ui.painter().rect_filled(rect, 6.0, mix(Color32::TRANSPARENT, p.hover, t)); }
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, text, FontId::proportional(12.0), mix(p.sub, p.text, t));
    resp
}

fn cat_badge(cat: &ItemCategory, p: &Palette) -> (&'static str, Color32, Color32) {
    match cat {
        ItemCategory::Cache => ("缓存", p.info, p.info_soft),
        ItemCategory::Program => ("程序文件", p.sub, p.card2),
        ItemCategory::UserData => ("用户数据 · 默认保留", p.warn, p.warn_soft),
        ItemCategory::External => ("外部备份/目录 · 保留", p.warn, p.warn_soft),
        ItemCategory::JunctionLink => ("Junction 链接 · 不穿透", p.ok, p.ok_soft),
        ItemCategory::PointerFile => ("指针文件", p.accent, p.accent_soft),
    }
}

pub fn draw_page(ctx: &egui::Context, app: &mut CityKitApp, ui: &mut Ui) {
    match app.page {
        Page::Overview => page_overview(app, ui),
        Page::Runtimes => page_runtimes(app, ui),
        Page::Updates => page_updates(app, ui),
        Page::Mods => page_mods(app, ui),
        Page::Uninstall => page_uninstall(app, ui),
        Page::Backups => page_backups(app, ui),
        Page::Logs => page_logs(app, ui),
        Page::Settings => page_settings(app, ui),
    }
    if app.backup_delete_target.is_some() {
        draw_backup_delete_modal(ctx, app);
    }
    let _ = ctx;
}

fn card_subtitle(ui: &mut Ui, title: &str, right_note: Option<&str>, p: &Palette) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).size(14.0).strong().color(p.text));
        if let Some(n) = right_note {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(n).size(11.5).color(p.t3));
            });
        }
    });
    ui.add_space(8.0);
}

fn col_card(ui: &mut Ui, p: &Palette, outer_w: f32, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(p.panel)
        .stroke(Stroke::new(1.0_f32, widgets::rgba_tint(p.border, 145)))
        .corner_radius(CornerRadius::same(11))
        .inner_margin(egui::Margin::symmetric(16, 14))
        .shadow(egui::epaint::Shadow { offset: [0, 4], blur: 14, spread: 0, color: widgets::rgba_tint(Color32::BLACK, if p.is_light { 12 } else { 30 }) })
        .show(ui, |ui| {
            ui.vertical(|ui| {
                let inner = (outer_w - 34.0).max(140.0);
                ui.set_width(inner);
                ui.set_max_width(inner);
                add(ui);
            });
        });
}

// ===================== Overview =====================
fn page_overview(app: &mut CityKitApp, ui: &mut Ui) {
    let p = app.pal();
    let installed_cnt = app.instances.iter().filter(|i| i.installed).count();
    let cur_name = app.cur().name.clone();
    page_header(ui, "总览", "主流启动器实例、官方图标、运行库模式与安装目录一览。点击行切换当前实例，右侧按钮直达常用操作。", &p);

    crate::isolation_ui::draw_overview_isolation_card(app, ui, &p);
    ui.add_space(10.0);

    let mut select_target: Option<String> = None;
    let mut open_dir_path: Option<PathBuf> = None;
    let mut jump_rt: Option<String> = None;
    let mut jump_upd: Option<String> = None;
    let mut jump_uninst: Option<String> = None;

    // One clean list card containing summary header + compact launcher rows
    widgets::full_card(&p, ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.label(RichText::new(format!("启动器列表 · 已识别 {installed_cnt} / {}", app.instances.len())).size(14.0).strong().color(p.text));
            widgets::pill(ui, &format!("当前：{cur_name}"), p.accent, p.accent_soft);
            if app.scanning { ui.spinner(); }
            ui.add_space(8.0);
            let mut ms = app.settings.manual_sort;
            if switch_toggle(ui, &mut ms, &p, "手动排序") {
                app.set_manual_sort(ms);
            }
            if app.settings.manual_sort {
                ui.label(RichText::new("用行左侧箭头调整顺序").size(11.0).color(p.t3));
            }
            ui.add_space(8.0);
            let mut view_sel = if app.overview_list_view { 0usize } else { 1usize };
            let opts = vec!["列表".to_string(), "卡片".to_string()];
            if widgets::segmented(ui, &opts, &mut view_sel, &p) {
                app.overview_list_view = view_sel == 0;
            }
            if widgets::ghost_button(ui, "重新扫描", &p).clicked() && !app.scanning {
                app.start_scan();
            }
        });
        ui.add_space(10.0);
        ui.painter().line_segment([Pos2::new(ui.min_rect().left(), ui.cursor().top()), Pos2::new(ui.min_rect().right(), ui.cursor().top())], Stroke::new(1.0_f32, widgets::rgba_tint(p.border, 120)));
        ui.add_space(4.0);

        let cur_sel = app.selected_id.clone();
        let avail_w = ui.available_width();
        // Exact fixed column budget: icon 34 + name 176 + mode 124 + path(flex) + buttons
        // Buttons: open 78 + rt 56 + upd 50 + un 50 = 234 (+ inter-item gaps 6*8=48)
        let fixed_non_path = 34.0 + 12.0 + 176.0 + 12.0 + 124.0 + 12.0 + 234.0 + 48.0;
        let manual_extra = if app.settings.manual_sort { 52.0 } else { 0.0 };
        let path_w = (avail_w - fixed_non_path - manual_extra - 24.0).max(120.0);

        if app.overview_list_view {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                ui.add_space(34.0);
                ui.add_sized([176.0, 18.0], egui::Label::new(RichText::new("启动器 / 版本").size(11.0).color(p.t3)).truncate());
                ui.add_sized([124.0, 18.0], egui::Label::new(RichText::new("运行库方式").size(11.0).color(p.t3)).truncate());
                ui.label(RichText::new("安装目录（点击行可设为当前实例）").size(11.0).color(p.t3));
            });
            ui.add_space(2.0);
            let mut move_req: Option<(usize, isize)> = None;
            for idx in 0..app.instances.len() {
                let inst = &app.instances[idx];
                let is_sel = inst.profile_id == cur_sel;
                let hover_bg_idx = ui.painter().add(egui::epaint::Shape::Noop);
                let row_bg = if is_sel { mix(p.panel, p.accent, 0.14) } else { Color32::TRANSPARENT };
                let mut open_a = false;
                let mut rt_a = false;
                let mut upd_a = false;
                let mut un_a = false;
                let frame = egui::Frame::new()
                    .fill(row_bg)
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(8, 4));
                let ir = frame.show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(avail_w - 20.0);
                        ui.set_max_width(avail_w - 20.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if app.settings.manual_sort {
                                let up_ok = idx > 0;
                                let dn_ok = idx + 1 < app.instances.len();
                                if chevron_btn(ui, true, up_ok, &p) { move_req = Some((idx, -1)); }
                                if chevron_btn(ui, false, dn_ok, &p) { move_req = Some((idx, 1)); }
                            }
                            let icon_r = ui.allocate_space(Vec2::new(34.0, 34.0)).1;
                            if let Some(tex) = app.tex_for(&inst.fallback_icon_id) {
                                egui::Image::from_texture(egui::load::SizedTexture::new(tex.id(), Vec2::new(34.0, 34.0))).corner_radius(8.0).paint_at(ui, icon_r);
                            } else {
                                crate::views::draw_monogram_icon(ui, icon_r, &inst.profile_id, &inst.name, &p);
                            }
                            ui.vertical(|ui| {
                                ui.set_width(176.0);
                                ui.set_max_width(176.0);
                                ui.add(egui::Label::new(RichText::new(&inst.name).size(13.0).strong().color(p.text)).truncate());
                                let vs = inst.version.clone().unwrap_or_else(|| if inst.installed { "已识别".into() } else { "未识别到目录".into() });
                                ui.add(egui::Label::new(RichText::new(vs).size(11.0).color(if is_sel { p.accent } else { p.t3 })).truncate());
                            });
                            let (mode_s, mode_c, mode_bg) = match ck_profiles::profile_by_id(&inst.profile_id).map(|pr| pr.runtime_mode) {
                                Some(ck_profiles::RuntimeMode::VodkaManifest) => ("VODKA 清单", p.accent, p.accent_soft),
                                Some(ck_profiles::RuntimeMode::VcManifest) => ("VC 清单", p.ok, p.ok_soft),
                                Some(ck_profiles::RuntimeMode::TequilaManifest) => ("Tequila 清单", p.info, p.info_soft),
                                Some(ck_profiles::RuntimeMode::SelfManaged) => ("启动器自管", p.sub, p.card2),
                                _ => ("官方包内置", p.ok, p.ok_soft),
                            };
                            fixed_pill(ui, mode_s, 124.0, mode_c, mode_bg);

                            ui.vertical(|ui| {
                                ui.set_width(path_w);
                                ui.set_max_width(path_w);
                                let path_s = if inst.install_dir.as_os_str().is_empty() { "未指定目录（顶栏「更换」可指定）".to_string() } else { inst.install_dir.display().to_string() };
                                ui.add(egui::Label::new(RichText::new(&path_s).size(11.5).color(if inst.installed { p.sub } else { p.t3 })).truncate()).on_hover_text(&path_s);
                                ui.label(RichText::new(if is_sel { "● 当前选中实例" } else { "" }).size(10.5).color(p.accent));
                            });

                            if widgets::secondary_button(ui, "打开目录", &p, true).clicked() { open_a = true; }
                            if app.rt_key_for(&inst.profile_id).is_some() {
                                if fixed_ghost_btn(ui, "运行库", 50.0, &p).clicked() { rt_a = true; }
                            } else {
                                let _ = ui.allocate_space(Vec2::new(50.0, 24.0));
                            }
                            if fixed_ghost_btn(ui, "更新", 44.0, &p).clicked() { upd_a = true; }
                            if fixed_ghost_btn(ui, "卸载", 44.0, &p).clicked() { un_a = true; }
                        });
                    });
                });
                let lmin_x = if app.settings.manual_sort { ir.response.rect.left() + 76.0 } else { ir.response.rect.left() };
                let left_click_rect = Rect::from_min_max(Pos2::new(lmin_x, ir.response.rect.top()), Pos2::new(ir.response.rect.right() - 340.0, ir.response.rect.bottom()));
                if ui.interact(left_click_rect, ui.id().with(("ovrow-click", idx)), Sense::click()).clicked() { select_target = Some(inst.profile_id.clone()); }
                // 去掉悬停时突兀出现的 1px 外框线，改用无描边的柔和底色提亮（铺在本行文字下层）
                if ir.response.hovered() && !is_sel {
                    ui.painter().set(hover_bg_idx, egui::epaint::RectShape::new(
                        ir.response.rect, 8.0, mix(p.panel, p.hover, 0.6), Stroke::NONE, StrokeKind::Inside,
                    ));
                }
                if open_a { select_target = Some(inst.profile_id.clone()); open_dir_path = Some(inst.install_dir.clone()); }
                if rt_a { jump_rt = Some(inst.profile_id.clone()); }
                if upd_a { jump_upd = Some(inst.profile_id.clone()); }
                if un_a { jump_uninst = Some(inst.profile_id.clone()); }
                ui.add_space(2.0);
            }
            if let Some((midx, mdelta)) = move_req {
                app.move_instance(midx, mdelta);
            }
        } else {
            // Fallback card grid (kept available via segmented toggle)
            let avail = ui.available_width();
            let cols = 4usize;
            let outer_w = ((avail - 12.0 * 3.0) / 4.0).max(190.0);
            let inner_w = (outer_w - 28.0).max(150.0);
            let rows_count = (app.instances.len() + cols - 1) / cols;
            for r in 0..rows_count {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    for c in 0..cols {
                        let idx = r * cols + c;
                        if idx >= app.instances.len() { break; }
                        let inst = &app.instances[idx];
                        let is_sel = inst.profile_id == cur_sel;
                        let frame = egui::Frame::new().fill(p.panel).stroke(Stroke::new(1.0_f32, if is_sel { p.accent } else { p.border })).corner_radius(CornerRadius::same(10)).inner_margin(egui::Margin::symmetric(12, 10));
                        let ires = frame.show(ui, |ui| {
                            ui.set_min_width(inner_w); ui.set_max_width(inner_w);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&inst.name).size(13.0).strong().color(p.text));
                                ui.label(RichText::new(inst.version.clone().unwrap_or_else(|| "-".into())).size(11.0).color(p.t3));
                            });
                            ui.label(RichText::new(if inst.installed { "已识别" } else { "未安装" }).size(11.0).color(if inst.installed { p.ok } else { p.t3 }));
                        });
                        if ui.interact(ires.response.rect, ui.id().with(("ovcard-click", idx)), Sense::click()).clicked() { select_target = Some(inst.profile_id.clone()); }
                    }
                });
                ui.add_space(10.0);
            }
        }
    });

    if let Some(id) = select_target { app.select_instance(&id); }
    if let Some(d) = open_dir_path {
        if let Err(e) = actions::open_dir(&d) { app.toast(e, p.danger); }
    }
    if let Some(id) = jump_rt { app.select_instance(&id); app.set_page(Page::Runtimes); }
    if let Some(id) = jump_upd {
        let need_q = app.find_release(&id).is_none();
        app.select_instance(&id);
        app.set_page(Page::Updates);
        if need_q && !app.updates_checking { app.start_updates_check(); }
    }
    if let Some(id) = jump_uninst { app.select_instance(&id); app.set_page(Page::Uninstall); }

    ui.add_space(12.0);
    let col_w = ((ui.available_width() - 12.0) / 2.0).max(280.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        col_card(ui, &p, col_w, |ui| {
            card_subtitle(ui, "运行库镜像加速与本地复用", Some("GitHub 源生效"), &p);
            ui.label(RichText::new(format!("主镜像：{}", app.settings.mirror_primary)).size(12.0).color(p.text));
            let mut pr = app.prefer_local_reuse;
            if switch_toggle(ui, &mut pr, &p, "优先复制本机可复用运行库（免下载）") { app.prefer_local_reuse = pr; }
        });
        col_card(ui, &p, col_w, |ui| {
            card_subtitle(ui, "更新与汉化说明", Some("仅提示 · 不下载"), &p);
            ui.add(egui::Label::new(RichText::new("汉化版本提示覆盖 VODKA、Vodka Continued、LarpMoreBetter、LarpCity、Victory Bogdy 对应的 5 个公开汉化仓库；Tequila 官方已内置简体中文。启动器与汉化更新均只提示不下载，点击「更新」可打开上游发布页，GitHub 项目支持复制镜像加速链接。").size(12.0).color(p.sub)).wrap());
        });
    });
}

// ===================== Runtimes =====================
fn page_runtimes(app: &mut CityKitApp, ui: &mut Ui) {
    let p = app.pal();
    let pid = app.cur().profile_id.clone();
    let pname = app.cur().name.clone();
    page_header(ui, "运行库", "VODKA、Vodka Continued 与 Tequila 各自独立运行库清单；镜像分段加速下载、修复并优先复用本机已有运行库。", &p);

    let Some(rt_key) = app.rt_key_for(&pid) else {
        widgets::soft_banner(ui, &format!("{pname} 不使用手动运行库清单"), "该启动器运行库由官方自管或官方包已内置。可在顶栏切换实例，或直接进入下方 VODKA / VC / Tequila 面板。", &p, p.info, p.info_soft);
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            if widgets::primary_button(ui, "切到 VODKA 运行库", &p, true).clicked() { app.select_instance("vodka"); }
            ui.add_space(8.0);
            if widgets::secondary_button(ui, "切到 VC 运行库", &p, true).clicked() { app.select_instance("vodka-continued"); }
            ui.add_space(8.0);
            if widgets::secondary_button(ui, "切到 Tequila 运行库", &p, true).clicked() { app.select_instance("tequila"); }
        });
        return;
    };

    let (root, ck) = app.rt_root_and_key(&pid);
    if !app.rt_status.contains_key(&ck) && !app.rt_scanning.contains(&ck) {
        app.trigger_runtime_scan(&pid, &root);
    }

    let (mfg_label, mfg_detail) = match rt_key {
        "tequila" => (
            "Tequila MFG 1.8.2",
            "已适配 Tequila v1.0.0 官方清单（15 个包，新增 OptiScaler 与 dlssg-to-xefg）。MFG 锁定 1.8.2；dlss-nr、dlss-nr-compat、optiscaler、dlssg-to-xefg、virage 为可选包，默认不在「安装推荐组件」里。".to_string(),
        ),
        "vodka-continued" => (
            "VC 专属 MFG 1.8.1",
            "已适配 Vodka Continued 官方内置运行库清单（上游 tag vodka-continued-1.1.4，12 个包 / 32 个条目，MFG 锁定 1.8.1）。VODKA 原版的 MFG 1.7.3 在 VC 中被标为过期，本页安装会替换为该目录下的 1.8.1；dlss-rr、dlss-latewarp、dlss-int8、dlss-nr、dlss-nr-compat 共 5 个为可选包（其中 NR 两包来自约 745MB 整合包且共用本地缓存大包，不重复下载）。".to_string(),
        ),
        _ => (
            "VODKA MFG 1.7.3",
            "锁定 VODKA 上游 0.9.2 清单（10 包 / 37 个必选成员，MFG 1.7.3），与 VC 的 1.8.1 和 Tequila 的 1.8.2 清单完全隔离、互不混用。".to_string(),
        ),
    };
    widgets::soft_banner(ui, &format!("{mfg_label} · 三清单互不混用"), &mfg_detail, &p, p.info, p.info_soft);

    ui.add_space(6.0);
    ui.add(egui::Label::new(RichText::new(format!("运行库落盘根目录：{}（读取 paths.larpExe 所在目录，与上游 runtime_dir 一致）", root.display())).size(11.5).color(p.sub)).wrap());
    if rt_key == "vodka" || rt_key == "vodka-continued" {
        let norm = |p: &std::path::Path| p.to_string_lossy().trim_end_matches(['\\', '/']).to_lowercase();
        let v_root = app.runtime_root_for_profile("vodka");
        let vc_root = app.runtime_root_for_profile("vodka-continued");
        if !v_root.as_os_str().is_empty() && !vc_root.as_os_str().is_empty() && norm(&v_root) == norm(&vc_root) {
            widgets::soft_banner(
                ui,
                "提示：VODKA 与 Vodka Continued 当前共用同一运行库目录",
                "两者核心路径 paths.larpExe 指向同一目录（尚未做便携/共存隔离）。在该目录安装 MFG 1.8.1 会覆盖 VODKA 的 MFG 1.7.3；反之 VODKA 修复会把 MFG 换回 1.7.3，而 VC 又会将其视为旧版。若希望两套运行库独立共存，请先在「总览 → 启动器配置与便携隔离」为 VC 开启共存隔离（指向本目录 vodka-continued.exe）或为各自开启官方便携。",
                &p, p.warn, p.warn_soft,
            );
        }
    }
    if let Some(baseline) = ck_runtimes::manifest_baseline_tag(rt_key) {
        let brand = if rt_key == "tequila" { "Tequila" } else { "Vodka Continued" };
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("当前内置运行库清单基准：{brand} {baseline}")).size(11.5).color(p.t3));
            if let Some(r) = app.find_release(rt_key) {
                if r.tag != "查询失败" {
                    let shown = crate::updater::display_release_tag(&r.tag);
                    if manifest_baseline_matches(&r.tag, baseline) {
                        widgets::pill(ui, &format!("上游 {shown} 与清单基准匹配"), p.ok, p.ok_soft);
                    } else {
                        widgets::pill(ui, &format!("上游已到 {shown}，清单基准为 {baseline}"), p.warn, p.warn_soft);
                    }
                }
            } else {
                ui.label(RichText::new("尚未查询上游最新 tag").size(11.0).color(p.t3));
            }
            if widgets::ghost_button(ui, "查询上游最新版本", &p).clicked() {
                app.start_updates_check();
            }
        });
        if let Some(r) = app.find_release(rt_key) {
            if r.tag != "查询失败" && !manifest_baseline_matches(&r.tag, baseline) {
                widgets::soft_banner(ui, &format!("上游 {brand} 已发布 {}，运行库清单可能需要适配", crate::updater::display_release_tag(&r.tag)), "上游未来若升级运行库版本或增减包，旧基准清单可能缺少新组件或拉取旧版。CityKit 运行库页显示的是内置基准清单（不会自动混入未核对的版本）；可先点下方按钮打开上游 Release 查看新增组件说明。", &p, p.warn, p.warn_soft);
                let rel_url = ck_profiles::profile_by_id(pid.as_str()).map(|pr| pr.release_page_url).unwrap_or("https://github.com/recompdev/tequila/releases");
                if widgets::secondary_button(ui, &format!("打开 {brand} 上游 Release 页核对"), &p, true).clicked() {
                    actions::open_url(rel_url);
                }
                ui.add_space(6.0);
            }
        }
    }
    ui.add_space(10.0);

    // Precompute cheap id lists & counters from status refs (no Package clones)
    let (total_n, verified_n, missing_n, mismatch_n, recommended_ids, all_ids, bad_ids) = {
        let statuses = app.rt_status.get(&ck);
        let mut vn = 0usize; let mut mn = 0usize; let mut mmn = 0usize; let mut tn = 0usize;
        let mut bad = Vec::new();
        if let Some(sts) = statuses {
            tn = sts.len();
            for s in sts {
                match s.state {
                    State::Verified => vn += 1,
                    State::Missing => {
                        mn += 1;
                        // Bulk repair targets recommended packages and partially-installed damaged optional ones;
                        // never pulls in a huge uninstalled optional pack (like 745MB NR) without explicit choice.
                        if !s.group.eq_ignore_ascii_case("optional") { bad.push(s.id.clone()); }
                    }
                    State::Mismatched => {
                        mmn += 1;
                        bad.push(s.id.clone());
                    }
                }
            }
        }
        let (mut rec, mut all) = (Vec::new(), Vec::new());
        if let Some(pl) = app.rt_pkgs.get(rt_key) {
            for pkg in pl.iter() {
                all.push(pkg.id.clone());
                if pkg.group == "recommended" { rec.push(pkg.id.clone()); }
            }
        }
        (tn, vn, mn, mmn, rec, all, bad)
    };

    widgets::full_card(&p, ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{pname} 运行库状态")).size(14.0).strong().color(p.text));
            if app.rt_scanning.contains(&ck) {
                ui.spinner();
                widgets::pill(ui, "后台校验 SHA-256 中", p.info, p.info_soft);
            } else if total_n > 0 {
                widgets::pill(ui, &format!("已校验 {verified_n}/{total_n}"), if verified_n == total_n { p.ok } else { p.warn }, if verified_n == total_n { p.ok_soft } else { p.warn_soft });
                if missing_n > 0 { widgets::pill(ui, &format!("缺失 {missing_n}"), p.danger, p.danger_soft); }
                if mismatch_n > 0 { widgets::pill(ui, &format!("哈希不符 {mismatch_n}"), p.warn, p.warn_soft); }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mut pr = app.prefer_local_reuse;
                if switch_toggle(ui, &mut pr, &p, "本机复用（直接复制）") { app.prefer_local_reuse = pr; }
            });
        });
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
            if widgets::primary_button(ui, &format!("安装推荐组件（{}）", recommended_ids.len()), &p, !app.scanning).clicked() {
                app.install_modal = Some(crate::app::RtInstallRequest { profile_id: pid.clone(), ck: ck.clone(), root: root.clone(), ids: recommended_ids.clone(), kind_label: "推荐组件".into(), ack: false, force_redownload: false });
            }
            if widgets::secondary_button(ui, &format!("安装全部（含可选 {}）", all_ids.len()), &p, true).clicked() {
                app.install_modal = Some(crate::app::RtInstallRequest { profile_id: pid.clone(), ck: ck.clone(), root: root.clone(), ids: all_ids.clone(), kind_label: "全部组件（含可选）".into(), ack: false, force_redownload: false });
            }
            if widgets::secondary_button(ui, &format!("修复缺失/损坏（{}）", bad_ids.len()), &p, !bad_ids.is_empty() && total_n > 0).clicked() {
                app.install_modal = Some(crate::app::RtInstallRequest { profile_id: pid.clone(), ck: ck.clone(), root: root.clone(), ids: bad_ids.clone(), kind_label: "异常修复（推荐缺失或损坏项）".into(), ack: false, force_redownload: true });
            }
            if widgets::ghost_button(ui, "检测本机可复用文件", &p).clicked() {
                app.trigger_reuse_check(&pid, rt_key, &root, &all_ids);
            }
            if widgets::ghost_button(ui, "导出安装预演清单", &p).clicked() {
                let exp_ids = if !bad_ids.is_empty() { bad_ids.clone() } else { recommended_ids.clone() };
                app.export_rt_dry_run(&pid, &root, &exp_ids);
            }
            if widgets::ghost_button(ui, "重新扫描哈希", &p).clicked() {
                app.trigger_runtime_scan(&pid, &root);
            }
        });
    });
    ui.add_space(10.0);

    // Local reuse preview strip (cached from background task, no hashing in UI thread)
    if app.reuse_loading.contains(&ck) {
        widgets::soft_banner(ui, "正在后台比对本机其他目录的同哈希文件…", "比对在后台线程进行 SHA-256 校验，不会阻塞界面。", &p, p.info, p.info_soft);
        ui.add_space(10.0);
    } else if let Some(items) = app.reuse_preview.get(&ck).filter(|v| !v.is_empty()) {
        let sample = items.iter().take(2).map(|(pid_s, donor, _)| format!("{pid_s} <- {}", donor.display())).collect::<Vec<_>>().join("；");
        widgets::soft_banner(ui, &format!("本机可免下载复用 {} 个文件（安装时直接复制，不再重复哈希）", items.len()), &sample, &p, p.ok, p.ok_soft);
        ui.add_space(10.0);
    }

    // Compact runtime rows in a single card (prototype .rt-row)
    let mut modal_ids: Option<(Vec<String>, String)> = None;
    let mut open_targets: Vec<PathBuf> = Vec::new();
    widgets::full_card(&p, ui, |ui| {
        ui.set_min_width(ui.available_width());
        if let Some(pl) = app.rt_pkgs.get(rt_key) {
            let targets = app.rt_open_targets.get(&ck);
            let n = pl.len();
            for (idx, pkg) in pl.iter().enumerate() {
                let st = app.rt_status.get(&ck).and_then(|v| v.iter().find(|s| s.id == pkg.id));
                let row_rect_top = ui.cursor().min;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    // Title + status pills（运行库列表不显示图标）
                    ui.vertical(|ui| {
                        ui.set_min_width((ui.available_width() - 250.0).max(300.0));
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.label(RichText::new(&pkg.title).size(13.0).strong().color(p.text));
                            match st.map(|s| s.state) {
                                Some(State::Verified) => widgets::pill(ui, &format!("已校验 {}/{}", st.map(|s| s.installed).unwrap_or(0), st.map(|s| s.total).unwrap_or(0)), p.ok, p.ok_soft),
                                Some(State::Missing) => widgets::pill(ui, "缺失", p.danger, p.danger_soft),
                                Some(State::Mismatched) => widgets::pill(ui, "哈希不符", p.warn, p.warn_soft),
                                None => widgets::pill(ui, if app.rt_scanning.contains(&ck) { "扫描中" } else { "未扫描" }, p.t3, p.card2),
                            }
                            if ck_runtimes::is_optional_package(pkg) {
                                widgets::pill(ui, "可选", p.info, p.info_soft);
                            }
                            if pkg.experimental {
                                widgets::pill(ui, "实验", p.warn, p.warn_soft);
                            }
                        });
                        let detail = match st {
                            Some(s) if !s.missing.is_empty() => format!("缺少：{}", s.missing.iter().take(2).cloned().collect::<Vec<_>>().join(", ")),
                            Some(s) if !s.mismatched.is_empty() => format!("SHA-256 不一致：{}", s.mismatched.iter().take(2).cloned().collect::<Vec<_>>().join(", ")),
                            _ => pkg.detail.clone(),
                        };
                        ui.add(egui::Label::new(RichText::new(detail).size(11.5).color(p.sub)).truncate());
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let is_ok = matches!(st.map(|s| s.state), Some(State::Verified));
                        let lbl = if is_ok { "重装" } else { "安装" };
                        if widgets::primary_button(ui, lbl, &p, true).clicked() {
                            modal_ids = Some((vec![pkg.id.clone()], pkg.title.clone()));
                        }
                        if let Some(Some(tpath)) = targets.and_then(|tv| tv.get(idx)).cloned() {
                            if widgets::ghost_button(ui, "定位", &p).clicked() { open_targets.push(tpath); }
                        }
                    });
                });
                ui.add_space(4.0);
                let bottom_y = ui.cursor().top();
                if idx + 1 < n {
                    ui.painter().line_segment([Pos2::new(row_rect_top.x, bottom_y), Pos2::new(ui.available_rect_before_wrap().right(), bottom_y)], Stroke::new(1.0_f32, widgets::rgba_tint(p.line_soft, 140)));
                }
                ui.add_space(4.0);
            }
        }
    });
    if let Some(tpath) = open_targets.first() {
        if let Err(e) = actions::open_dir_select(tpath) { app.toast(e, p.danger); }
    }
    if let Some((ids, label)) = modal_ids {
        app.install_modal = Some(crate::app::RtInstallRequest { profile_id: pid.clone(), ck: ck.clone(), root: root.clone(), ids, kind_label: label, ack: false, force_redownload: true });
    }
}

// ===================== Updates =====================
fn page_updates(app: &mut CityKitApp, ui: &mut Ui) {
    let p = app.pal();
    if app.update_results.is_empty() && !app.updates_checking {
        app.start_updates_check();
    }
    page_header(ui, "更新与汉化", "只做版本与 Release 提示，不内置自动下载：点击「官网 / Release 页」用默认浏览器打开；GitHub 源可额外复制镜像加速链接。", &p);

    let cur_pid = app.cur().profile_id.clone();
    let cur_name = app.cur().name.clone();
    let cur_ver = app.cur().version.clone().unwrap_or_else(|| "-".into());
    let cur_rt_installed = app.cur().installed;
    let (rel_url, is_gh, src_note, zh_repo, zh_builtin) = {
        let prof = ck_profiles::profile_by_id(&cur_pid);
        let rurl = prof.as_ref().map(|pr| pr.release_page_url).unwrap_or("").to_string();
        let gh = prof.as_ref().map(|pr| pr.is_github_source).unwrap_or(false);
        let sn = prof.as_ref().map(|pr| pr.source_host_note).unwrap_or("").to_string();
        let zr = prof.as_ref().and_then(|pr| pr.zh_repo).unwrap_or("").to_string();
        let zb = prof.as_ref().and_then(|pr| pr.zh_builtin_note).unwrap_or("").to_string();
        (rurl, gh, sn, zr, zb)
    };
    let is_vodka_orig = cur_pid == "vodka";
    let is_victory_orig = cur_pid == "victory";
    let cur_discontinued = ck_profiles::is_discontinued(&cur_pid);

    ui.horizontal(|ui| {
        if widgets::primary_button(ui, if app.updates_checking { "正在后台查询…" } else { "检查全部启动器与汉化更新" }, &p, !app.updates_checking).clicked() {
            app.start_updates_check();
        }
        if app.updates_checking { ui.spinner(); }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let mut all = app.updates_show_all;
            if switch_toggle(ui, &mut all, &p, "表格显示全部实例") { app.updates_show_all = all; }
        });
    });
    ui.add_space(10.0);

    if is_vodka_orig {
        widgets::soft_banner(ui, "VODKA 原 GitHub 源已停更（仓库 404）", "skuza-oss/vodka 原仓库已不可访问，CityKit 不对其做无效的 API 轮询；如需更新请关注官方现行发布渠道。请勿访问冒名的假站下载。", &p, p.warn, p.warn_soft);
        ui.add_space(10.0);
    }
    if is_victory_orig {
        widgets::soft_banner(ui, "Victory Bogdy 上游已停更（仓库已删除）", "官方自建仓库已删除，CityKit 不对其做无效的 API 轮询；已安装的版本仍可正常使用，你的汉化仓库仍会单独检查更新。", &p, p.warn, p.warn_soft);
        ui.add_space(10.0);
    }

    let mut open_urls: Vec<String> = Vec::new();
    let mut copy_urls: Vec<String> = Vec::new();
    let col_w = ((ui.available_width() - 12.0) / 2.0).max(280.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        col_card(ui, &p, col_w, |ui| {
            card_subtitle(ui, "启动器更新提示", Some(if cur_rt_installed { "已识别本地版本" } else { "未识别本地安装" }), &p);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&cur_name).size(13.5).strong().color(p.text));
                widgets::pill(ui, &format!("本地 {cur_ver}"), p.sub, p.card2);
                if let Some(r) = app.find_release(&cur_pid) {
                    if r.tag == "查询失败" {
                        widgets::pill(ui, "上游查询失败", p.danger, p.danger_soft);
                    } else if r.tag == "停更" {
                        widgets::pill(ui, "上游 停更", p.warn, p.warn_soft);
                    } else if cur_rt_installed && cur_ver != "-" && !release_matches_local(&r.tag, &cur_ver) {
                        widgets::pill(ui, &format!("上游 {} · 有新版本", crate::updater::display_release_tag(&r.tag)), p.ok, p.ok_soft);
                    } else {
                        widgets::pill(ui, &format!("上游 {}", crate::updater::display_release_tag(&r.tag)), p.info, p.info_soft);
                    }
                } else if app.updates_checking {
                    widgets::pill(ui, "查询中…", p.t3, p.card2);
                } else {
                    widgets::pill(ui, "尚未查询", p.t3, p.card2);
                }
            });
            if let Some(r) = app.find_release(&cur_pid) {
                let ncol = if r.tag == "查询失败" { p.warn } else { p.sub };
                ui.add(egui::Label::new(RichText::new(&r.note).size(11.0).color(ncol)).wrap());
            }
            let un = ck_profiles::profile_by_id(&cur_pid).map(|pr| pr.update_notice).unwrap_or("");
            if !un.is_empty() {
                ui.add_space(4.0);
                ui.add(egui::Label::new(RichText::new(format!("更新说明：{un}")).size(11.0).color(p.t3)).wrap());
            }
            ui.add_space(6.0);
            ui.label(RichText::new(&src_note).size(11.5).color(p.t3));
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                if widgets::primary_button(ui, "打开官网 / Release 页", &p, !rel_url.is_empty() && !cur_discontinued).clicked() {
                    open_urls.push(rel_url.clone());
                }
                if is_gh && !rel_url.is_empty() && !cur_discontinued {
                    if widgets::secondary_button(ui, "复制镜像加速页链接", &p, true).clicked() {
                        if let Some(mu) = actions::mirror_url_for(&rel_url, &app.settings.mirror_primary) { copy_urls.push(mu); }
                    }
                }
            });
            ui.add_space(6.0);
            let tip = if cur_discontinued {
                "官方源已停更（仓库已删除或不可访问），暂无可跳转的官方更新页面；已安装版本仍可正常使用。"
            } else if is_gh {
                "小提示：复制的是经镜像前缀拼接的链接，仅写入剪贴板，需你自行粘贴到浏览器下载；GitHub 直连慢时可使用。"
            } else if !rel_url.is_empty() {
                "该源不是 GitHub（官方自建 git 服务或 GTA Hub），gh-proxy 类镜像站不适用，请直接从官方页面下载。"
            } else {
                "未核实到可靠官方自动更新源，「打开官网」按钮已禁用（不提供下载）。"
            };
            ui.add(egui::Label::new(RichText::new(tip).size(11.0).color(p.t3)).wrap());
        });
        col_card(ui, &p, col_w, |ui| {
            card_subtitle(ui, "汉化补丁说明", None, &p);
            if !zh_builtin.is_empty() {
                widgets::pill(ui, "官方内置简体中文", p.ok, p.ok_soft);
                ui.add_space(6.0);
                ui.add(egui::Label::new(RichText::new(&zh_builtin).size(11.5).color(p.sub)).wrap());
                ui.label(RichText::new("无需额外汉化包；启动器汉化更新不适用。").size(11.0).color(p.t3));
            } else if !zh_repo.is_empty() {
                let key = format!("zh:{cur_pid}");
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&zh_repo).size(12.5).strong().color(p.accent));
                    if let Some(r) = app.find_release(&key) {
                        if r.tag == "查询失败" {
                            widgets::pill(ui, "查询失败", p.danger, p.danger_soft);
                        } else {
                            widgets::pill(ui, &format!("最新 {}", crate::updater::display_release_tag(&r.tag)), p.ok, p.ok_soft);
                        }
                    } else {
                        widgets::pill(ui, "查询中…", p.t3, p.card2);
                    }
                });
                if let Some(r) = app.find_release(&key) {
                    let ncol = if r.tag == "查询失败" { p.warn } else { p.sub };
                    ui.add(egui::Label::new(RichText::new(&r.note).size(11.0).color(ncol)).wrap());
                }
                ui.add_space(8.0);
                let repo_url = format!("https://github.com/{zh_repo}/releases");
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if widgets::primary_button(ui, "打开汉化 Release 页", &p, true).clicked() { open_urls.push(repo_url.clone()); }
                    if widgets::secondary_button(ui, "复制镜像加速链接", &p, true).clicked() {
                        if let Some(mu) = actions::mirror_url_for(&repo_url, &app.settings.mirror_primary) { copy_urls.push(mu); }
                    }
                });
            } else {
                widgets::pill(ui, "暂未收录对应汉化仓库", p.t3, p.card2);
                ui.add_space(6.0);
                ui.label(RichText::new("CityKit 不会拿其他项目的汉化包强行套用到该启动器。").size(11.5).color(p.sub));
            }
        });
    });

    for u in open_urls { actions::open_url(&u); app.toast("已用默认浏览器打开官方页面（未触发下载）", p.ok); }
    for u in copy_urls { app.ctx.copy_text(u.clone()); app.toast(format!("已复制镜像加速链接到剪贴板：{u}"), p.info); }

    ui.add_space(12.0);
    widgets::full_card(&p, ui, |ui| {
        ui.set_min_width(ui.available_width());
        card_subtitle(ui, if app.updates_show_all { "全部实例更新与汉化对照" } else { "当前实例与汉化速查" }, Some("点击行内按钮跳转，绝不自动下载"), &p);
        let mut row_open: Vec<String> = Vec::new();
        let mut row_copy: Vec<String> = Vec::new();
        for inst in &app.instances {
            if !app.updates_show_all && inst.profile_id != cur_pid { continue; }
            let prof = ck_profiles::profile_by_id(&inst.profile_id);
            let url = prof.as_ref().map(|pr| pr.release_page_url).unwrap_or("");
            let gh = prof.as_ref().map(|pr| pr.is_github_source).unwrap_or(false);
            let zh = prof.as_ref().and_then(|pr| pr.zh_repo).unwrap_or("");
            let builtin = prof.as_ref().and_then(|pr| pr.zh_builtin_note).is_some();
            ui.horizontal(|ui| {
                ui.set_min_width(ui.available_width());
                ui.add_sized([170.0, 24.0], egui::Label::new(RichText::new(&inst.name).size(12.5).strong().color(p.text)).truncate());
                ui.add_sized([100.0, 24.0], egui::Label::new(RichText::new(inst.version.clone().unwrap_or_else(|| "-".into())).size(12.0).color(p.t3)).truncate());
                let tag_txt = app.find_release(&inst.profile_id).map(|r| r.tag.as_str()).unwrap_or(if ck_profiles::is_discontinued(&inst.profile_id) { "停更" } else if url.is_empty() { "未设源" } else { "未查询" });
                let tag_show = crate::updater::display_release_tag(tag_txt);
                let (tc, tb) = if tag_txt == "查询失败" { (p.danger, p.danger_soft) } else if tag_txt == "停更" { (p.warn, p.warn_soft) } else if tag_txt == "未查询" || tag_txt == "未设源" { (p.t3, p.card2) } else if inst.version.as_ref().map(|lv| !release_matches_local(tag_txt, lv)).unwrap_or(false) { (p.ok, p.ok_soft) } else { (p.info, p.info_soft) };
                widgets::pill(ui, &tag_show, tc, tb);
                
                ui.add_space(6.0);
                let zh_txt = if builtin { "内置简中".into() } else if zh.is_empty() { "未收录".into() } else { zh.to_string() };
                ui.add_sized([240.0, 24.0], egui::Label::new(RichText::new(zh_txt).size(11.5).color(p.sub)).truncate());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ck_profiles::is_discontinued(&inst.profile_id) {
                        ui.label(RichText::new("官方已停更").size(11.0).color(p.t3));
                    } else if !url.is_empty() {
                        if widgets::ghost_button(ui, "打开官网", &p).clicked() { row_open.push(url.to_string()); }
                        if gh && widgets::ghost_button(ui, "复制镜像链接", &p).clicked() {
                            if let Some(mu) = actions::mirror_url_for(url, &app.settings.mirror_primary) { row_copy.push(mu); }
                        }
                    } else {
                        ui.label(RichText::new("源未核实").size(11.0).color(p.t3));
                    }
                });
            });
            ui.add_space(6.0);
        }
        for u in row_open { actions::open_url(&u); }
        for u in row_copy { app.ctx.copy_text(u); app.toast("已复制镜像加速链接（未下载）", p.info); }
    });
}

// ===================== Mods =====================
fn page_mods(app: &mut CityKitApp, ui: &mut Ui) {
    crate::mod_center_ui::draw_mods_page(app, ui);
}

// ===================== Uninstall =====================
fn page_uninstall(app: &mut CityKitApp, ui: &mut Ui) {
    let p = app.pal();
    let pid = app.cur().profile_id.clone();
    let pname = app.cur().name.clone();
    let root = app.cur().install_dir.clone();
    let ck = app.cur_cache_key();

    if !app.plans.contains_key(&ck) && !app.plan_loading.contains(&ck) && !root.as_os_str().is_empty() {
        app.trigger_cleanup_plan(&pid);
    }

    page_header(ui, "卸载清理", "只读统计各启动器残留、体积、C 盘配置与缓存。所有 Junction 联接点绝不穿透统计或删除；共享缓存默认不勾选。", &p);

    if root.as_os_str().is_empty() {
        widgets::soft_banner(ui, "当前实例尚未识别到安装目录", "可以在顶栏点击「更换」手动指定目录后再进行体积统计与残留分析。", &p, p.info, p.info_soft);
        return;
    }

    let presence = app.ensure_mod_presence(&pid, &root);
    let mut goto_mods_uninst = false;
    if !presence.labels.is_empty() {
        widgets::full_card(&p, ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("检测到修改器 / MOD 相关文件（{} 处）", presence.labels.len())).size(13.0).strong().color(p.warn));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if widgets::secondary_button(ui, "前往修改器页处理卸载", &p, true).clicked() { goto_mods_uninst = true; }
                });
            });
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new("已默认保留（不勾选）：mods、备份/配置/脚本目录、根目录加载器与代理 DLL（xinput1_4.dll、dxgi.dll 等）以及 Menyoo 脚本。").size(11.5).color(p.sub)).wrap());
            ui.add(egui::Label::new(RichText::new("注意：若手动勾选 bin 等包含加载器的大目录，其中的 MOD 加载器会被连带删除。建议先卸载修改器再卸载启动器。当前检测到：").size(11.5).color(p.t3)).wrap());
            ui.add(egui::Label::new(RichText::new(presence.labels.iter().take(5).cloned().collect::<Vec<_>>().join("；")).size(11.0).color(p.t3)).wrap());
        });
        ui.add_space(10.0);
    }
    if goto_mods_uninst { app.set_page(Page::Mods); }

    let filter_labels = vec!["全部项目".to_string(), "仅缓存".into(), "仅程序/其他".into(), "仅用户保留项/链接".into()];
    let mut filter_sel = app.uninstall_filter as usize;
    let mut refresh = false;
    let mut reset_ov = false;
    let mut export = false;
    let mut open_confirm = false;

    widgets::full_card(&p, ui, |ui| {
        let (cnt, bytes) = app.selected_summary(&ck);
        ui.horizontal(|ui| {
            ui.label(RichText::new(&pname).size(14.0).strong().color(p.text));
            if app.plan_loading.contains(&ck) {
                ui.spinner();
                widgets::pill(ui, "后台统计体积中…", p.info, p.info_soft);
            } else if let Some(pl) = app.plans.get(&ck) {
                widgets::pill(ui, &format!("候选 {} 项", pl.items.len()), p.sub, p.card2);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::danger_outline_button(ui, &format!("二次确认清理（{cnt}）"), &p, cnt > 0).clicked() { open_confirm = true; }
                if widgets::secondary_button(ui, "导出清理预演报告", &p, true).clicked() { export = true; }
                if widgets::secondary_button(ui, "刷新体积统计", &p, !app.plan_loading.contains(&ck)).clicked() { refresh = true; }
            });
        });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("当前勾选 {cnt} 项 · 预计释放 {}", fmt_size(bytes))).size(13.5).strong().color(p.accent));
            ui.add_space(14.0);
            widgets::segmented(ui, &filter_labels, &mut filter_sel, &p);
            if widgets::ghost_button(ui, "重置默认勾选", &p).clicked() { reset_ov = true; }
        });
    });
    app.uninstall_filter = filter_sel as u8;
    ui.add_space(10.0);

    if app.plan_loading.contains(&ck) && !app.plans.contains_key(&ck) {
        widgets::full_card(&p, ui, |ui| {
            ui.label(RichText::new("正在后台扫描目录大小（遇到 Junction 只记录链接目标、不进入目标目录）…").size(12.5).color(p.sub));
            ui.add_space(8.0);
            widgets::progress_bar(ui, &p, ui.available_width(), None, true);
        });
        return;
    }

    if open_confirm {
        app.uninstall_confirm = Some(crate::app::UninstallConfirm { profile_id: pid.clone(), ck: ck.clone(), step: 1, ack_text: String::new(), ack_final: false });
    }
    if reset_ov {
        let prefix = format!("{ck}::");
        app.checked_overrides.retain(|k, _| !k.starts_with(&prefix));
    }
    if refresh { app.trigger_cleanup_plan(&pid); }
    if export { app.export_dry_run_report(&ck); }

    struct RowAct {
        id: String, path: PathBuf, val: bool, home: Option<PathBuf>,
    }
    let mut checks: Vec<RowAct> = Vec::new();
    let mut open_paths: Vec<(PathBuf, u8)> = Vec::new();

    widgets::full_card(&p, ui, |ui| {
        ui.set_min_width(ui.available_width());
        let plan_opt = app.plans.get(&ck);
        if let Some(plan) = plan_opt {
            let kinds = app.plan_open_kinds.get(&ck);
            let home_path = plan.items.iter().find(|it| it.id == "suspect-home-txt").map(|it| it.path.clone());
            let mut shown = 0usize;
            for (idx, it) in plan.items.iter().enumerate() {
                let checked = app.item_checked(&ck, &it.path, it.default_checked);
                let visible = match app.uninstall_filter {
                    0 => true,
                    1 => matches!(it.category, ItemCategory::Cache),
                    2 => matches!(it.category, ItemCategory::Program),
                    _ => !checked || matches!(it.category, ItemCategory::UserData | ItemCategory::External | ItemCategory::JunctionLink | ItemCategory::PointerFile),
                };
                if !visible { continue; }
                shown += 1;
                let (cat_lbl, cat_c, cat_bg) = cat_badge(&it.category, &p);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let mut cval = checked;
                    ui.checkbox(&mut cval, "");
                    if cval != checked {
                        checks.push(RowAct { id: it.id.clone(), path: it.path.clone(), val: cval, home: home_path.clone() });
                    }
                    ui.vertical(|ui| {
                        ui.set_min_width((ui.available_width() - 220.0).max(340.0));
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.add(egui::Label::new(RichText::new(&it.label).size(12.5).strong().color(if checked { p.text } else { p.sub })).truncate()).on_hover_text(&it.note);
                            widgets::pill(ui, cat_lbl, cat_c, cat_bg);
                            if !it.shared_with.is_empty() {
                                widgets::pill(ui, &format!("共享: {}", it.shared_with.join(",")), p.warn, p.warn_soft);
                            }
                            if it.size_bytes >= 5 * 1024 * 1024 * 1024 {
                                widgets::pill(ui, "大体积项", p.warn, p.warn_soft);
                            }
                        });
                        ui.add(egui::Label::new(RichText::new(it.path.display().to_string()).size(11.0).color(p.t3)).truncate()).on_hover_text(format!("{}\n目标联接：{:?}\n说明：{}", it.path.display(), it.junction_target, it.note));
                        if let Some(jt) = &it.junction_target {
                            ui.add(egui::Label::new(RichText::new(format!("联接实际指向：{}（仅处理链接本身，不删目标内文件）", jt.display())).size(11.0).color(p.warn)).truncate()).on_hover_text(jt.display().to_string());
                        }
                        if it.id.starts_with("inst-portable-config-") {
                            ui.label(RichText::new("便携模式配置文件：勾选时会联动勾选便携标记，避免残留触发便携").size(10.5).color(p.info));
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let sz = if it.junction_target.is_some() { "链接本身 (0 B)" } else { &fmt_size(it.size_bytes) };
                        ui.label(RichText::new(sz).size(12.0).color(p.text));
                        ui.add_space(6.0);
                        let kind = kinds.and_then(|k| k.get(idx)).copied().unwrap_or(0);
                        if widgets::ghost_button(ui, if kind == 2 { "所在目录" } else { "打开位置" }, &p).clicked() {
                            open_paths.push((it.path.clone(), kind));
                        }
                    });
                });
                ui.add_space(2.0);
                let line_y = ui.cursor().top();
                ui.painter().line_segment([Pos2::new(ui.min_rect().left(), line_y), Pos2::new(ui.min_rect().right(), line_y)], Stroke::new(1.0_f32, widgets::rgba_tint(p.line_soft, 140)));
                ui.add_space(2.0);
            }
            if shown == 0 {
                ui.label(RichText::new("当前筛选条件下没有项目。").size(12.0).color(p.sub));
            }
        }
    });
    for c in checks { app.set_item_checked(&ck, c.home, &c.id, &c.path, c.val); }
    for (pth, kind) in open_paths {
        let r = if kind == 2 { actions::open_dir_select(&pth) } else { actions::open_dir(&pth) };
        if let Err(e) = r { app.toast(e, p.danger); }
    }
    // Pre-load helper re-export to silence unused warning if summarize_selected used only in app.rs
    let _ = summarize_selected as fn(&ck_uninstall::CleanupPlan, &dyn Fn(&str) -> bool) -> (usize, u64);
}

// ===================== Backups & Logs =====================
fn page_backups(app: &mut CityKitApp, ui: &mut Ui) {
    let p = app.pal();
    if !app.backups_loaded { app.refresh_backups_list(); }
    page_header(ui, "备份管理", "CityKit 执行安装/备份操作时的产物统一放在便携数据目录下（本预览版只导出规划与报告，不自动写启动器目录）。", &p);

    let mut open_dir = false;
    let mut refresh = false;
    widgets::full_card(&p, ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("备份目录：{}", app.backups_root.display())).size(12.0).color(p.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::secondary_button(ui, "打开目录", &p, true).clicked() { open_dir = true; }
                if widgets::secondary_button(ui, "自定义备份路径", &p, true).clicked() {
                    app.backups_dir_edit = app.settings.backups_dir.clone();
                    app.set_page(Page::Settings);
                }
                if widgets::ghost_button(ui, "刷新列表", &p).clicked() { refresh = true; }
            });
        });
        ui.add_space(8.0);
        if app.backups_list.is_empty() {
            widgets::soft_banner(ui, "暂无备份条目", "当正式安装/替换内核启用后，被覆盖文件会按时间戳备份到此处，保留最近记录便于回滚。", &p, p.info, p.info_soft);
        } else {
            let mut del_target: Option<String> = None;
            for (name, size) in &app.backups_list {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(name).size(12.5).strong().color(p.text));
                    ui.label(RichText::new(fmt_size(*size)).size(12.0).color(p.t3));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::ghost_button(ui, "删除", &p).clicked() {
                            del_target = Some(name.clone());
                        }
                    });
                });
            }
            if let Some(n) = del_target {
                app.backup_delete_target = Some(n);
            }
        }
    });
    if refresh { app.refresh_backups_list(); }
    if open_dir { let _ = std::fs::create_dir_all(&app.backups_root); let _ = actions::open_dir(&app.backups_root); }
}

fn draw_backup_delete_modal(ctx: &egui::Context, app: &mut CityKitApp) {
    let Some(name) = app.backup_delete_target.clone() else { return; };
    let p = app.pal();
    let path = app.backups_root.join(&name);
    let size = app.backups_list.iter().find(|(n, _)| n == &name).map(|(_, s)| *s).unwrap_or(0);
    let mut confirm = false;
    let mut cancel = false;
    let close = modal_shell(ctx, "modal-backup-delete", &format!("删除备份 · {name}"), 580.0, &p, |ui| {
        widgets::soft_banner(
            ui,
            "删除后无法恢复",
            "将永久删除该备份条目及其中的全部文件，不会影响当前正在使用的启动器与存档。请确认不再需要此备份后再删除。",
            &p,
            p.danger,
            p.danger_soft,
        );
        ui.add_space(10.0);
        ui.label(RichText::new(format!("备份条目：{}", name)).size(12.5).strong().color(p.text));
        ui.add_space(4.0);
        ui.label(RichText::new(format!("占用大小：{}", if size > 0 { fmt_size(size) } else { "文件".into() })).size(12.0).color(p.sub));
        ui.add_space(4.0);
        ui.label(RichText::new("完整路径：").size(12.0).color(p.sub));
        ui.add(egui::Label::new(RichText::new(path.display().to_string()).size(11.5).color(p.sub)).wrap());
    }, |ui| {
        if widgets::danger_outline_button(ui, "确认删除", &p, true).clicked() { confirm = true; }
        if widgets::secondary_button(ui, "取消", &p, true).clicked() { cancel = true; }
    });
    if confirm {
        match app.delete_backup_entry(&name) {
            Ok(()) => {
                let ok_c = app.pal().ok;
                app.toast(format!("已删除备份：{name}"), ok_c);
            }
            Err(e) => {
                let d = app.pal().danger;
                app.toast(e, d);
            }
        }
        app.backup_delete_target = None;
    } else if cancel || close {
        app.backup_delete_target = None;
    }
}

fn page_logs(app: &mut CityKitApp, ui: &mut Ui) {
    let p = app.pal();
    page_header(ui, "运行日志", "记录扫描、校验、下载、镜像回退与错误原因（最多保留最近 500 条内存日志，后台自动清理旧行）。", &p);
    widgets::full_card(&p, ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
            if widgets::primary_button(ui, "复制错误报告（如有）", &p, true).clicked() {
                let rep = app.build_error_report();
                ui.ctx().copy_text(rep);
                app.toast("错误报告已复制到剪贴板（含 WARN/ERROR 日志，已脱敏用户名路径）", p.ok);
            }
            if widgets::secondary_button(ui, "复制全部显示日志", &p, true).clicked() {
                let mut txt = String::new();
                if let Ok(v) = app.logs.lock() {
                    let start = v.len().saturating_sub(300);
                    for l in &v[start..] { txt.push_str(&format!("{} [{}] {}\n", l.time, l.level, l.text)); }
                }
                ui.ctx().copy_text(txt);
                app.toast("运行日志已复制到剪贴板", p.info);
            }
        });
        ui.add_space(8.0);
        app.log_view_buf.clear();
        if let Ok(v) = app.logs.lock() {
            let start = v.len().saturating_sub(300);
            for l in &v[start..] {
                app.log_view_buf.push_str(&format!("{} [{}] {}\n", l.time, l.level, l.text));
            }
        }
        ui.add(egui::TextEdit::multiline(&mut app.log_view_buf).desired_width(f32::INFINITY).desired_rows(30).font(egui::TextStyle::Monospace).interactive(false));
    });
}

// ===================== Settings =====================
fn page_settings(app: &mut CityKitApp, ui: &mut Ui) {
    let p = app.pal();
    page_header(ui, "设置", "镜像加速线路、本机复用偏好、CityKit 自身更新来源与主题外观。修改即时生效并保存到便携数据目录。", &p);

    let col_w = ((ui.available_width() - 12.0) / 2.0).max(280.0);
    let mut save_settings = false;
    let mut self_check = false;
    let mut open_data = false;
    let mut auto_scan_req = false;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        col_card(ui, &p, col_w, |ui| {
            card_subtitle(ui, "镜像加速与下载", Some("仅作用于 GitHub 源"), &p);
            ui.label(RichText::new("主镜像前缀").size(12.0).strong().color(p.text));
            ui.add(egui::TextEdit::singleline(&mut app.settings.mirror_primary).desired_width(f32::INFINITY).hint_text("https://gh-proxy.com/"));
            ui.add_space(8.0);
            ui.label(RichText::new("备用镜像（逗号分隔，失败自动回退）").size(12.0).strong().color(p.text));
            ui.add(egui::TextEdit::singleline(&mut app.settings.mirror_fallbacks).desired_width(f32::INFINITY).hint_text("https://ghfast.top/"));
            ui.add_space(8.0);
            let mut pr = app.prefer_local_reuse;
            if switch_toggle(ui, &mut pr, &p, "优先复用本机运行库（直接复制）") { app.prefer_local_reuse = pr; }
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new("安全规则：非 GitHub 源不走镜像前缀；下载安装后后台校验 SHA-256，本机可复用运行库直接复制。").size(11.0).color(p.sub)).wrap());
            ui.add_space(10.0);
            if widgets::primary_button(ui, "保存镜像与复用设置", &p, true).clicked() { save_settings = true; }
        });
        col_card(ui, &p, col_w, |ui| {
            card_subtitle(ui, "CityKit 软件自身更新", Some("仅提示不自动替换"), &p);
            ui.label(RichText::new(format!("当前版本：v{}（Rust + egui 单文件原生版）", env!("CARGO_PKG_VERSION"))).size(12.0).color(p.text));
            ui.label(RichText::new("更新来源：GitHub suckbus/citykit Releases").size(12.0).color(p.sub));
            ui.add(egui::Label::new(RichText::new("提示方式：检测到新版本后在下方显示结果提示，可点「Release 页」按钮打开页面查看，不自动下载替换。").size(11.0).color(p.t3)).wrap());
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                if widgets::primary_button(ui, "立即检查 CityKit 更新", &p, !app.self_update_checking).clicked() { self_check = true; }
                if widgets::ghost_button(ui, "Release 页", &p).clicked() { actions::open_url("https://github.com/suckbus/citykit/releases"); }
                if widgets::ghost_button(ui, "数据目录", &p).clicked() { open_data = true; }
            });
            if app.self_update_checking {
                ui.add_space(6.0);
                ui.horizontal(|ui| { ui.spinner(); ui.label(RichText::new("正在查询…").size(12.0).color(p.info)); });
            }
            if let Some(res) = &app.self_update_result {
                ui.add_space(6.0);
                ui.add(egui::Label::new(RichText::new(res).size(12.0).color(p.info)).wrap());
            }
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new("仅比对 GitHub 最新 Release tag 与本地版本号；软件自身更新与启动器更新分开处理。").size(11.0).color(p.t3)).wrap());
        });
    });
    if save_settings {
        match app.settings.save() {
            Ok(_) => { app.toast("镜像与下载偏好已保存", p.ok); app.trigger_mirror_latency_check(true); }
            Err(e) => app.toast(format!("保存失败：{e}"), p.danger),
        }
    }
    if self_check { app.start_self_update_check(); }
    if open_data {
        let root = crate::models::AppSettings::data_root();
        let _ = std::fs::create_dir_all(&root);
        if let Err(e) = actions::open_dir(&root) { app.toast(e, p.danger); }
    }

    ui.add_space(12.0);
    widgets::full_card(&p, ui, |ui| {
        card_subtitle(ui, "外观与主题（都市 / 深色 / 浅色）", Some("快捷键 Ctrl + T 循环切换，切换带平滑过渡"), &p);
        let avail = ui.available_width();
        let col = ((avail - 2.0 * 12.0) / 3.0).max(160.0);
        let kinds = [ThemeKind::City, ThemeKind::Dark, ThemeKind::Light];
        let mut pick: Option<ThemeKind> = None;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            for k in kinds {
                if widgets::theme_preview_card(ui, k, app.theme == k, &p, col) {
                    pick = Some(k);
                }
            }
        });
        if let Some(k) = pick { let p_pos = app.ctx.input(|i| i.pointer.interact_pos()); app.set_theme_at(k, p_pos); }
    });

    ui.add_space(12.0);
    let mut save_bk_dir = false;
    let mut open_bk_dir = false;
    let mut reset_bk_dir = false;
    let mut browse_bk_dir = false;
    widgets::full_card(&p, ui, |ui| {
        card_subtitle(ui, "备份目录（自定义存储位置）", Some("留空使用默认目录：exe 旁 CityKitData\\backups"), &p);
        let row_w = (ui.available_width() - 96.0).max(180.0);
        ui.horizontal(|ui| {
            widgets::path_input(ui, &mut app.backups_dir_edit, "例如 D:\\CityKit\\Backups（留空用默认）", row_w, &p);
            if widgets::secondary_button(ui, "选择目录…", &p, true).clicked() { browse_bk_dir = true; }
        });
        ui.add_space(4.0);
        ui.label(RichText::new(format!("当前生效目录：{}", app.backups_root.display())).size(11.5).color(p.t3));
        ui.label(RichText::new("说明：此处管理 CityKit 自身备份与归档目录；Kerosene 按官方脚本仍保留同级 Kerosene-backup\\ 目录便于跟随启动器迁移。").size(11.0).color(p.t3));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if widgets::primary_button(ui, "保存备份目录", &p, true).clicked() { save_bk_dir = true; }
            if widgets::secondary_button(ui, "打开备份目录", &p, true).clicked() { open_bk_dir = true; }
            if widgets::ghost_button(ui, "恢复默认", &p).clicked() { reset_bk_dir = true; }
        });
    });
    if save_bk_dir {
        match app.save_backups_dir_edit() {
            Ok(_) => app.toast(format!("备份目录已保存：{}", app.backups_root.display()), p.ok),
            Err(e) => app.toast(e, p.danger),
        }
    }
    if browse_bk_dir {
        let cur = app.backups_dir_edit.trim().to_string();
        let start = if cur.is_empty() { None } else { Some(Path::new(&cur)) };
        match actions::pick_folder_dialog(start, "选择备份目录") {
            Ok(Some(dir)) => app.backups_dir_edit = dir.display().to_string(),
            Ok(None) => {}
            Err(e) => app.toast(e, p.danger),
        }
    }
    if open_bk_dir {
        let _ = std::fs::create_dir_all(&app.backups_root);
        if let Err(e) = actions::open_dir(&app.backups_root) { app.toast(e, p.danger); }
    }
    if reset_bk_dir {
        app.backups_dir_edit.clear();
        match app.save_backups_dir_edit() {
            Ok(_) => app.toast("已恢复默认备份目录", p.ok),
            Err(e) => app.toast(e, p.danger),
        }
    }

    ui.add_space(12.0);
    let mut save_mc_dir = false;
    let mut open_mc_dir = false;
    let mut reset_mc_dir = false;
    let mut browse_mc_dir = false;
    widgets::full_card(&p, ui, |ui| {
        card_subtitle(ui, "修改器下载与缓存目录（自定义存储位置）", Some("留空使用默认目录：exe 旁 CityKitData\\mod-cache"), &p);
        let row_w = (ui.available_width() - 96.0).max(180.0);
        ui.horizontal(|ui| {
            widgets::path_input(ui, &mut app.mod_cache_dir_edit, "例如 D:\\CityKit\\ModCache（留空用默认）", row_w, &p);
            if widgets::secondary_button(ui, "选择目录…", &p, true).clicked() { browse_mc_dir = true; }
        });
        ui.add_space(4.0);
        ui.label(RichText::new(format!("当前生效目录：{}", app.settings.mod_cache_root_path().display())).size(11.5).color(p.t3));
        ui.label(RichText::new("说明：通过镜像下载的 Menyoo DX12 / Kerosene 官方包、解压缓存与后续重装/更新获取的包都会放在这里；更改目录不会自动搬移旧缓存，可手动复制旧目录内容到新位置。").size(11.0).color(p.t3));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if widgets::primary_button(ui, "保存修改器目录", &p, true).clicked() { save_mc_dir = true; }
            if widgets::secondary_button(ui, "打开目录", &p, true).clicked() { open_mc_dir = true; }
            if widgets::ghost_button(ui, "恢复默认", &p).clicked() { reset_mc_dir = true; }
        });
    });
    if save_mc_dir {
        match app.save_mod_cache_dir_edit() {
            Ok(_) => app.toast(format!("修改器缓存目录已保存：{}", app.settings.mod_cache_root_path().display()), p.ok),
            Err(e) => app.toast(e, p.danger),
        }
    }
    if browse_mc_dir {
        let cur = app.mod_cache_dir_edit.trim().to_string();
        let start = if cur.is_empty() { None } else { Some(Path::new(&cur)) };
        match actions::pick_folder_dialog(start, "选择修改器下载与缓存目录") {
            Ok(Some(dir)) => app.mod_cache_dir_edit = dir.display().to_string(),
            Ok(None) => {}
            Err(e) => app.toast(e, p.danger),
        }
    }
    if open_mc_dir {
        let root = app.settings.mod_cache_root_path();
        let _ = std::fs::create_dir_all(&root);
        if let Err(e) = actions::open_dir(&root) { app.toast(e, p.danger); }
    }
    if reset_mc_dir {
        match app.reset_mod_cache_dir() {
            Ok(_) => app.toast(format!("已恢复默认修改器缓存目录：{}", app.settings.mod_cache_root_path().display()), p.ok),
            Err(e) => app.toast(e, p.danger),
        }
    }

    ui.add_space(12.0);
    let mut scan_save = false;
    let mut scan_browse = false;
    widgets::full_card(&p, ui, |ui| {
        card_subtitle(ui, "启动器扫描根目录", Some("每行一个目录；扫描完全只读"), &p);
        ui.add(egui::TextEdit::multiline(&mut app.scan_roots_edit).desired_width(f32::INFINITY).desired_rows(2));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if widgets::secondary_button(ui, "保存扫描根目录并重新扫描", &p, true).clicked() { scan_save = true; }
            if widgets::secondary_button(ui, "选择目录…", &p, true).clicked() { scan_browse = true; }
            if widgets::ghost_button(ui, if app.auto_scan_running { "正在自动扫描…" } else { "自动扫描本机查找启动器" }, &p).clicked() && !app.auto_scan_running {
                auto_scan_req = true;
            }
            if app.auto_scan_running { ui.spinner(); }
        });
        ui.label(RichText::new("填写存放各个启动器文件夹的上级目录（例如 E:\\GameTools\\GTA VI Tools）；首次打开时也会提示你输入或自动扫描。").size(11.0).color(p.t3));
    });
    if scan_browse {
        let start = app.scan_roots_edit
            .lines()
            .map(|s| s.trim())
            .find(|s| !s.is_empty() && Path::new(s).is_dir())
            .map(Path::new);
        match actions::pick_folder_dialog(start, "选择启动器扫描根目录") {
            Ok(Some(dir)) => {
                let s = dir.display().to_string();
                let exists = app.scan_roots_edit.lines().any(|l| l.trim().eq_ignore_ascii_case(&s));
                if !exists {
                    if !app.scan_roots_edit.trim().is_empty() && !app.scan_roots_edit.ends_with('\n') {
                        app.scan_roots_edit.push('\n');
                    }
                    app.scan_roots_edit.push_str(&s);
                }
            }
            Ok(None) => {}
            Err(e) => app.toast(e, p.danger),
        }
    }
    if scan_save {
        app.settings.scan_roots = app.scan_roots_edit.split('\n').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        app.settings.first_run_prompted = true;
        let _ = app.settings.save();
        app.start_scan();
        app.toast("扫描根目录已保存，后台开始重新扫描", p.ok);
    }
    if auto_scan_req {
        app.start_auto_scan(false);
    }
}

// ===================== Modal Shell & Modals =====================
pub(crate) fn modal_shell(
    ctx: &egui::Context,
    id: &'static str,
    title: &str,
    width: f32,
    p: &Palette,
    add_body: impl FnOnce(&mut Ui),
    add_footer: impl FnOnce(&mut Ui),
) -> bool {
    // Fullscreen backdrop blocks all clicks to underlying UI (real modal semantics)
    let bg_area = egui::Area::new(egui::Id::new((id, "backdrop")))
        .order(egui::Order::Middle)
        .interactable(true)
        .fixed_pos(Pos2::ZERO);
    bg_area.show(ctx, |ui| {
        let screen = ctx.screen_rect();
        ui.painter().rect_filled(screen, 0.0, Color32::from_rgba_unmultiplied(6, 4, 14, 150));
        ui.allocate_rect(screen, Sense::click());
    });

    let mut close = false;
    let area = egui::Area::new(egui::Id::new(id))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO);
    area.show(ctx, |ui| {
        egui::Frame::new()
            .fill(p.panel)
            .stroke(Stroke::new(1.0_f32, p.border))
            .corner_radius(CornerRadius::same(14))
            .shadow(egui::epaint::Shadow { offset: [0, 14], blur: 42, spread: 0, color: Color32::from_rgba_unmultiplied(0, 0, 0, 120) })
            .inner_margin(egui::Margin { left: 0, right: 0, top: 0, bottom: 0 })
            .show(ui, |ui| {
                ui.set_width(width);
                // Header
                egui::Frame::new().inner_margin(egui::Margin { left: 20, right: 16, top: 16, bottom: 12 }).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(title).size(15.5).strong().color(p.text));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let (r, resp) = ui.allocate_exact_size(Vec2::new(26.0, 26.0), Sense::click());
                            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, "×", FontId::proportional(18.0), if resp.hovered() { p.text } else { p.t3 });
                            if resp.clicked() { close = true; }
                        });
                    });
                });
                ui.painter().line_segment([Pos2::new(ui.min_rect().left(), ui.cursor().top()), Pos2::new(ui.min_rect().right(), ui.cursor().top())], Stroke::new(1.0_f32, widgets::rgba_tint(p.line_soft, 140)));

                // Body
                egui::Frame::new().inner_margin(egui::Margin::symmetric(20, 14)).show(ui, |ui| {
                    ui.set_width(width - 40.0);
                    egui::ScrollArea::vertical().max_height(460.0).auto_shrink([false, true]).show(ui, |ui| {
                        ui.set_width(width - 40.0);
                        add_body(ui);
                    });
                });

                // Footer (card2 background + top divider + bottom rounded corners like prototype .modal-foot)
                let foot_y = ui.cursor().top();
                egui::Frame::new()
                    .fill(p.card2)
                    .corner_radius(CornerRadius { nw: 0, ne: 0, sw: 13, se: 13 })
                    .inner_margin(egui::Margin { left: 20, right: 20, top: 11, bottom: 12 })
                    .show(ui, |ui| {
                        ui.set_width(width - 40.0);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            add_footer(ui);
                        });
                    });
                ui.painter().line_segment([Pos2::new(ui.min_rect().left(), foot_y), Pos2::new(ui.min_rect().right(), foot_y)], Stroke::new(1.0_f32, widgets::rgba_tint(p.line_soft, 140)));
            });
    });
    close
}

pub fn draw_modals(ctx: &egui::Context, app: &mut CityKitApp) {
    crate::patch_notes::draw_patch_notes_modal(ctx, app);
    crate::sponsor::draw_sponsor_modal(ctx, app);
    draw_mod_uninstall_modal(ctx, app);
    draw_desktop_modal(ctx, app);
    draw_rt_install_modal(ctx, app);
    draw_uninstall_modal(ctx, app);
    draw_kero_modal(ctx, app);
    crate::mod_center_ui::draw_mod_center_modals(ctx, app);
    draw_first_run_scan_modal(ctx, app);
}

fn draw_first_run_scan_modal(ctx: &egui::Context, app: &mut CityKitApp) {
    if !app.scan_setup_open { return; }
    let p = app.pal();
    let mut input = app.scan_setup_input.clone();
    let msg = app.scan_setup_msg.clone();
    let auto_running = app.auto_scan_running;
    let can_use = !input.trim().is_empty() && !auto_running;
    let use_dir = std::cell::Cell::new(false);
    let auto_scan = std::cell::Cell::new(false);
    let browse_dir = std::cell::Cell::new(false);
    let mut later = false;
    let close = modal_shell(ctx, "modal-first-run-scan", "开始使用 CityKit", 620.0, &p, |ui| {
        ui.label(RichText::new("CityKit 需要知道你的启动器放在哪里，才能识别版本、运行库和修改器。").size(12.5).strong().color(p.text));
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new("请填写存放各个启动器文件夹的上级目录，或让 CityKit 自动扫描本机常见位置。扫描全程只读，不会修改启动器文件。").size(11.5).color(p.sub)).wrap());
        ui.add_space(10.0);
        ui.label(RichText::new("启动器所在目录").size(12.0).strong().color(p.text));
        let row_w = (ui.available_width() - 96.0).max(180.0);
        let mut te_resp = None;
        ui.horizontal(|ui| {
            te_resp = Some(widgets::path_input(ui, &mut input, "例如 E:\\GameTools\\GTA VI Tools（存放 VODKA、Tequila 等文件夹）", row_w, &p));
            if widgets::secondary_button(ui, "选择目录…", &p, true).clicked() { browse_dir.set(true); }
        });
        if let Some(te) = te_resp {
            if te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !input.trim().is_empty() && !auto_running {
                use_dir.set(true);
            }
        }
        ui.add_space(8.0);
        if auto_running {
            ui.horizontal(|ui| { ui.spinner(); ui.label(RichText::new("正在自动扫描本机常见目录，请稍候…").size(12.0).color(p.info)); });
            ui.add_space(4.0);
        }
        if let Some(m) = &msg {
            ui.add(egui::Label::new(RichText::new(m).size(11.5).color(p.warn)).wrap());
            ui.add_space(4.0);
        }
        widgets::soft_banner(ui, "之后也可以修改", "扫描根目录与修改器下载目录都能在「设置」页随时调整；也可以手动指定单个启动器的目录。", &p, p.info, p.info_soft);
    }, |ui| {
        if widgets::primary_button(ui, "使用此目录并扫描", &p, can_use).clicked() { use_dir.set(true); }
        if widgets::secondary_button(ui, if auto_running { "自动扫描中…" } else { "自动扫描本机" }, &p, !auto_running).clicked() { auto_scan.set(true); }
        if widgets::ghost_button(ui, "稍后再说", &p).clicked() { later = true; }
    });
    if browse_dir.get() {
        let cur = input.trim().to_string();
        let start = if cur.is_empty() { None } else { Some(Path::new(&cur)) };
        match actions::pick_folder_dialog(start, "选择启动器所在目录") {
            Ok(Some(dir)) => { input = dir.display().to_string(); app.scan_setup_msg = None; }
            Ok(None) => {}
            Err(e) => app.scan_setup_msg = Some(e),
        }
    }
    app.scan_setup_input = input;
    if auto_scan.get() { app.start_auto_scan(true); }
    if use_dir.get() {
        let attempted = app.scan_setup_input.clone();
        match app.apply_first_run_dir(&attempted) {
            Ok(_) => { let okc = app.pal().ok; app.toast("已保存启动器扫描目录，正在重新扫描", okc); }
            Err(e) => app.scan_setup_msg = Some(e),
        }
    }
    if later || close { app.dismiss_first_run_setup(); }
}

fn draw_rt_install_modal(ctx: &egui::Context, app: &mut CityKitApp) {
    let Some(modal) = app.install_modal.clone() else { return; };
    let p = app.pal();
    let rt_key = app.rt_key_for(&modal.profile_id).unwrap_or("vodka");
    let pkgs_for_list: Vec<(String, String, String, usize, String)> = app.rt_pkgs.get(rt_key).map(|pl| {
        pl.iter().filter(|pk| modal.ids.contains(&pk.id)).map(|pk| {
            let src = match &pk.source {
                ck_runtimes::Source::Archive { url, .. } => url.clone(),
                ck_runtimes::Source::Files { base } => format!("{base}/…"),
            };
            let kind = if src.starts_with("https://github.com/") { "GitHub（走镜像加速）".into() } else { src.split('/').nth(2).unwrap_or("直连").to_string() };
            (pk.id.clone(), pk.title.clone(), src, pk.members.len(), kind)
        }).collect()
    }).unwrap_or_default();

    let mut confirm = false;
    let mut dry_only = false;
    let ack_cell = std::cell::RefCell::new(modal.ack);
    let close = modal_shell(ctx, "modal-rt-install", &format!("运行库安装确认 · {}", modal.kind_label), 640.0, &p, |ui| {
        let cur_dir = modal.root.clone();
        ui.horizontal_wrapped(|ui| {
            widgets::pill(ui, &format!("{} 个包", modal.ids.len()), p.accent, p.accent_soft);
            widgets::pill(ui, &format!("目标：{}", cur_dir.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "-".into())), p.info, p.info_soft);
            ui.label(RichText::new(format!("主镜像：{}", app.settings.mirror_primary)).size(11.5).color(p.t3));
        });
        ui.add_space(8.0);
        if modal.profile_id != app.cur().profile_id {
            ui.label(RichText::new("注意：顶栏当前实例已切换，本次安装仍以弹窗发起时的实例与目录快照为准。").size(11.5).color(p.warn));
        }
        ui.label(RichText::new(format!("安装目标根目录：{}", cur_dir.display())).size(12.0).color(p.text));
        ui.add_space(8.0);
        for (_, title, _, members, src_kind) in &pkgs_for_list {
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).size(12.5).strong().color(p.text));
                widgets::pill(ui, src_kind, p.info, p.info_soft);
                ui.label(RichText::new(format!("{members} 个目标文件")).size(11.0).color(p.t3));
            });
            ui.add_space(3.0);
        }
        ui.add_space(8.0);
        widgets::soft_banner(ui, "镜像线路与安装流程", "仅对 GitHub 地址使用镜像前缀（失败自动回退备用镜像与直连）；大文件支持分段并发下载，下载完成直接安装，本地可复用文件直接复制；全部安装完成后在后台统一校验 SHA-256。支持随时取消并清理 .part 临时文件。", &p, p.info, p.info_soft);
        ui.add_space(8.0);
        let mut av = *ack_cell.borrow();
        if switch_toggle(ui, &mut av, &p, "我已核对目标目录、包数量与镜像线路，确认开始下载安装") { *ack_cell.borrow_mut() = av; }
    }, |ui| {
        let cur_av = *ack_cell.borrow();
        if widgets::secondary_button(ui, "导出安装规划（不下载）", &p, true).clicked() { dry_only = true; }
        if widgets::primary_button(ui, "确认下载并安装", &p, cur_av).clicked() { confirm = true; }
    });
    if let Some(m) = app.install_modal.as_mut() { m.ack = *ack_cell.borrow(); }
    if dry_only {
        app.export_rt_dry_run(&modal.profile_id, &modal.root, &modal.ids);
        app.install_modal = None;
    }
    if confirm {
        app.install_modal = None;
        app.spawn_rt_install(&modal.profile_id, &modal.root, modal.ids.clone(), modal.force_redownload);
    } else if close {
        app.install_modal = None;
    }
}

fn draw_uninstall_modal(ctx: &egui::Context, app: &mut CityKitApp) {
    let Some(uc) = app.uninstall_confirm.as_ref() else { return; };
    let ck = uc.ck.clone();
    let pid = uc.profile_id.clone();
    let step = uc.step;
    let ack_cell = std::cell::RefCell::new(uc.ack_text.clone());
    let mut ack_final = uc.ack_final;
    let pname = app.instances.iter().find(|i| i.profile_id == pid).map(|i| i.name.clone()).unwrap_or_else(|| pid.clone());
    let Some(plan) = app.plans.get(&ck) else { app.uninstall_confirm = None; return; };

    // Summarize from overrides without cloning selected items
    let (sel_count, sel_bytes) = app.selected_summary(&ck);
    let mut selected_names: Vec<(String, String, bool)> = Vec::new();
    for it in plan.items.iter().filter(|it| app.item_checked(&ck, &it.path, it.default_checked)).take(14) {
        let is_j = it.junction_target.is_some();
        selected_names.push((it.label.clone(), it.path.display().to_string(), is_j));
    }
    let selected_total_rows = plan.items.iter().filter(|it| app.item_checked(&ck, &it.path, it.default_checked)).count();
    let has_large = plan.items.iter().any(|it| app.item_checked(&ck, &it.path, it.default_checked) && it.size_bytes >= 5 * 1024 * 1024 * 1024);
    let expect_word = format!("确认卸载{pname}");

    let mut to_step2 = false;
    let mut to_step1 = false;
    let mut do_export = false;
    let p = app.pal();
    let close = modal_shell(ctx, "modal-uninstall", &format!("卸载清理二次确认（第 {step} / 2 步）"), 660.0, &p, |ui| {
        widgets::soft_banner(ui, "当前为模拟预演模式，不会删除任何文件", "下方确认流程仅用于核对影响范围并导出逐条清理清单（TXT + JSON），不会删除或移动任何文件，供你审阅确认。", &p, p.warn, p.warn_soft);
        ui.add_space(10.0);
        if step == 1 {
            ui.label(RichText::new(format!("已勾选 {sel_count} 项（列表显示前 {} 项），预计释放约 {}", selected_total_rows.min(14), fmt_size(sel_bytes))).size(13.0).strong().color(p.text));
            ui.add_space(8.0);
            for (lbl, path, is_j) in &selected_names {
                ui.horizontal(|ui| {
                    if *is_j { widgets::pill(ui, "仅链接", p.ok, p.ok_soft); }
                    ui.label(RichText::new(lbl).size(12.0).strong().color(p.text));
                    ui.label(RichText::new(path).size(11.0).color(p.t3));
                });
                ui.add_space(3.0);
            }
            if has_large {
                ui.add_space(6.0);
                widgets::soft_banner(ui, "包含 5 GiB 以上的大体积目录", "大体积缓存/内容删除后若重新下载会很慢，请确认这些目录确实不再需要。", &p, p.warn, p.warn_soft);
            }
        } else {
            ui.label(RichText::new("最后确认：核对目标实例名称与保护规则").size(13.0).strong().color(p.text));
            ui.add_space(6.0);
            ui.label(RichText::new(format!("目标实例：{pname}\n实例配置 ID：{pid}\n1. Junction 联接点绝不删除目标目录；2. 共享缓存默认不勾；3. 本步骤只导出报告文件，不执行删除。")).size(12.0).color(p.sub));
            ui.add_space(8.0);
            ui.label(RichText::new(format!("请输入「{expect_word}」以解锁导出：")).size(12.0).strong().color(p.text));
            let mut tmp_s = ack_cell.borrow().clone();
            if ui.add(egui::TextEdit::singleline(&mut tmp_s).desired_width(f32::INFINITY)).changed() { *ack_cell.borrow_mut() = tmp_s; }
        }
    }, |ui| {
        if step == 1 {
            if widgets::primary_button(ui, "下一步（最终确认）", &p, sel_count > 0).clicked() { to_step2 = true; }
        } else {
            let ok_txt = ack_cell.borrow().trim() == expect_word;
            if widgets::danger_outline_button(ui, "确认并导出模拟清理清单", &p, ok_txt).clicked() { do_export = true; }
            if widgets::secondary_button(ui, "返回上一步", &p, true).clicked() { to_step1 = true; }
        }
    });
    if let Some(m) = app.uninstall_confirm.as_mut() {
        m.ack_text = ack_cell.borrow().clone();
        m.ack_final = ack_final;
        if to_step2 { m.step = 2; }
        if to_step1 { m.step = 1; }
    }
    let _ = ack_final;
    if do_export {
        app.export_dry_run_report(&ck);
        app.uninstall_confirm = None;
    } else if close {
        app.uninstall_confirm = None;
    }
}

enum KeroAct { Next, Prev, SetHotkey(String), SetZh(bool), Export }

fn draw_kero_modal(ctx: &egui::Context, app: &mut CityKitApp) {
    let Some(wiz) = app.kero_wizard.as_ref() else { return; };
    let p = app.pal();
    let target_pid = wiz.target_profile_id.clone();
    let target_root_text = wiz.target_root.display().to_string();
    let target_name = wiz.target_name.clone();
    let step = wiz.step;
    let cur_hotkey = wiz.hotkey.clone();
    let zh_menu = wiz.chinese_menu;
    let bat_found = wiz.install_bat_found;

    // Hotkey rule lookup (static-ish small vec from ck-mods rules; computed once per frame is tiny)
    let rules = ck_mods::hotkey_rules();
    let matched_rule = rules.iter().find(|r| r.profile_key == target_pid)
        .or_else(|| rules.iter().find(|r| r.profile_key == "larp-family" && target_pid != "darner" && target_pid != "victory"));
    let conflict_keys: Vec<String> = matched_rule.map(|r| r.conflicting_launcher_keys.clone()).unwrap_or_else(|| vec!["F5".into(), "F6".into(), "F7".into(), "F8".into(), "F9".into(), "F10".into()]);
    let hotkey_conflict = conflict_keys.contains(&cur_hotkey);
    let default_hk = ck_mods::default_hotkey_for_profile(&target_pid);
    let mut candidate_keys: Vec<String> = vec![default_hk.clone(), "F4".into(), "F6".into(), "F7".into(), "Insert".into()];
    candidate_keys.sort(); candidate_keys.dedup();
    candidate_keys.sort_by_key(|k| if k == &default_hk { 0 } else { 1 });

    let plan_summary: Vec<String> = wiz.plan.as_ref().map(|pl| {
        pl.file_ops.iter().map(|op| format!("[{}] {} — {}", op.action, op.rel_dest, op.note)).collect()
    }).unwrap_or_default();
    let warnings: Vec<String> = wiz.plan.as_ref().map(|pl| pl.warnings.clone()).unwrap_or_default();
    let zip_filename = wiz.plan.as_ref().map(|pl| pl.zip_filename.clone()).unwrap_or_default();
    let backup_hint = wiz.plan.as_ref().map(|pl| pl.backup_dir_relative_hint.clone()).unwrap_or_else(|| "Kerosene-backup".into());

    let acts: std::cell::RefCell<Vec<KeroAct>> = std::cell::RefCell::new(Vec::new());
    let close = modal_shell(ctx, "modal-kero", &format!("Kerosene 中文安装向导 · 目标 {target_name}"), 700.0, &p, |ui| {
        ui.horizontal(|ui| {
            for (i, lbl) in ["1. 规则与包系", "2. 按键与中文", "3. 规划预览"].iter().enumerate() {
                let n = i as u8 + 1;
                if n == step { widgets::pill(ui, lbl, p.accent, p.accent_soft); } else { widgets::pill(ui, lbl, p.t3, p.card2); }
                if n < 3 { ui.add_space(6.0); }
            }
        });
        ui.add_space(8.0);
        ui.label(RichText::new(format!("向导锁定目标实例：{target_name} · 目标目录：{target_root_text}")).size(11.0).color(p.t3));
        ui.add_space(6.0);

        if step == 1 {
            widgets::soft_banner(ui, &format!("官方包：{zip_filename}"), &format!("备份目录提示：与 mods 根同级 {backup_hint}\\<时间戳>（官方只保留最新 3 份备份；本规划覆盖前一律先备份再复制）。"), &p, p.info, p.info_soft);
            ui.add_space(8.0);
            ui.label(RichText::new(format!("Kerosene 加载器位置：{}", kero_loader_rel(&target_pid).unwrap_or("不放置新加载器（见下方文件操作列表）"))).size(12.5).strong().color(p.text));
            ui.label(RichText::new("无关代理 DLL（dxgi.dll / version.dll / dinput8.dll / winmm.dll）不在官方目标清单内：规划只告警、绝不覆盖或删除。").size(11.5).color(p.sub));
        } else if step == 2 {
            ui.label(RichText::new("选择游戏内打开 Kerosene 菜单的热键（官方默认键已预填）：").size(12.5).strong().color(p.text));
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                for k in &candidate_keys {
                    if k == &cur_hotkey {
                        widgets::pill(ui, k, Color32::WHITE, p.accent);
                        let (r, _) = ui.allocate_exact_size(Vec2::new(0.0, 0.0), Sense::hover());
                        let _ = r;
                    } else if widgets::secondary_button(ui, k, &p, true).clicked() {
                        acts.borrow_mut().push(KeroAct::SetHotkey(k.clone()));
                    }
                }
            });
            ui.add_space(6.0);
            if hotkey_conflict {
                widgets::soft_banner(ui, "按键可能与启动器自身功能冲突", &format!("{cur_hotkey} 在官方文档列出的启动器保留键内（保留键：{}），建议改用 {default_hk} 或避开冲突键。热键选择仅记入规划清单，实际按键请在游戏内设置。", conflict_keys.join(", ")), &p, p.warn, p.warn_soft);
            } else {
                ui.label(RichText::new("当前按键未命中已知启动器保留键冲突（热键选择记入规划清单，实际按键请在游戏内设置）。").size(11.5).color(p.ok));
            }
            ui.add_space(10.0);
            let mut z = zh_menu;
            if switch_toggle(ui, &mut z, &p, "启用简体中文菜单集成") { acts.borrow_mut().push(KeroAct::SetZh(!zh_menu)); }
            ui.add_space(6.0);
            widgets::soft_banner(ui, "关于中文菜单（已按官方脚本核实，不编造配置键）", "官方 install.bat / INSTALL.txt 不写语言配置命令；包内自带 mods\\Kerosene\\locales\\zh-CN.ini。官方切换方式：游戏内 Kerosene 菜单 Settings > Language 选择「简体中文」并重启/重载游戏（程序会自行写入 mods\\Kerosene\\settings.ini 的 language=zh-CN）。", &p, p.info, p.info_soft);
        } else {
            ui.label(RichText::new(format!("生成 {} 项官方文件操作规划（仅导出规划 JSON，尚未执行安装）：", plan_summary.len())).size(13.0).strong().color(p.text));
            ui.add_space(6.0);
            for line in &plan_summary {
                ui.label(RichText::new(line).size(11.5).color(p.text));
            }
            ui.add_space(8.0);
            if !bat_found {
                ui.label(RichText::new("未读到本机 Kerosene install.bat，已按官方 INSTALL.txt 静态布局与无语言配置键规则保守生成规划。").size(11.0).color(p.t3));
            }
            if warnings.is_empty() {
                ui.label(RichText::new("无额外冲突告警。").size(11.5).color(p.ok));
            } else {
                for w in &warnings {
                    widgets::soft_banner(ui, "规划告警 / 注意", w, &p, p.warn, p.warn_soft);
                    ui.add_space(6.0);
                }
            }
        }
    }, |ui| {
        if step == 3 {
            if widgets::primary_button(ui, "导出安装规划 JSON（不执行安装）", &p, true).clicked() { acts.borrow_mut().push(KeroAct::Export); }
        }
        if step > 1 {
            if widgets::ghost_button(ui, "上一步", &p).clicked() { acts.borrow_mut().push(KeroAct::Prev); }
        }
        if step < 3 {
            if widgets::primary_button(ui, "下一步", &p, true).clicked() { acts.borrow_mut().push(KeroAct::Next); }
        }
    });

    for act in acts.into_inner() {
        match act {
            KeroAct::SetHotkey(k) => { if let Some(w) = app.kero_wizard.as_mut() { w.hotkey = k; } app.rebuild_kero_plan(); }
            KeroAct::SetZh(v) => { if let Some(w) = app.kero_wizard.as_mut() { w.chinese_menu = v; } app.rebuild_kero_plan(); }
            KeroAct::Next => { if let Some(w) = app.kero_wizard.as_mut() { w.step = (w.step + 1).min(3); } }
            KeroAct::Prev => { if let Some(w) = app.kero_wizard.as_mut() { w.step = (w.step - 1).max(1); } }
            KeroAct::Export => { app.export_kero_plan_json(); app.toast(format!("Kerosene 规划已导出（目标实例 {target_name}，未修改任何目录）"), p.ok); }
        }
    }
    if close { app.kero_wizard = None; }
}


fn draw_desktop_modal(ctx: &egui::Context, app: &mut CityKitApp) {
    if !app.desktop_prompt_open { return; }
    let p = app.pal();
    let exe_path = match std::env::current_exe() { Ok(pb) => pb.display().to_string(), Err(_) => String::from("CityKit.exe") };
    let suggested = r"D:\GameTools\CityKit";
    let mut dont_ask = app.desktop_dont_ask_again;
    let mut continue_once = false;
    let mut never_again = false;
    let mut exit_now = false;
    let mut copy_path = false;

    let close = modal_shell(ctx, "modal-desktop-launch", "建议将 CityKit 放在专用工具目录运行", 580.0, &p, |ui| {
        widgets::soft_banner(
            ui,
            "检测到 CityKit.exe 直接放在桌面根目录",
            "放在桌面根目录运行时，CityKit 会在桌面同级生成 CityKitData\\ 文件夹存放配置、下载缓存与清理报告，容易让桌面杂乱，也容易被清理工具或安全软件误扫。\n\n建议放入专用工具目录统一管理（例如 D:\\GameTools\\CityKit）。",
            &p, p.warn, p.warn_soft,
        );
        ui.add_space(10.0);
        ui.label(RichText::new(format!("当前路径：{exe_path}")).size(11.5).color(p.t3));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("建议路径：{suggested}\\CityKit.exe")).size(12.0).strong().color(p.accent));
            if widgets::ghost_button(ui, "复制建议路径", &p).clicked() { copy_path = true; }
        });
        ui.add_space(8.0);
        switch_toggle(ui, &mut dont_ask, &p, "以后允许从桌面根目录启动（不再弹出本提示）");
    }, |ui| {
        if widgets::primary_button(ui, "继续在此运行", &p, true).clicked() { never_again = true; }
        if widgets::secondary_button(ui, "仅本次继续（下次提醒）", &p, true).clicked() { continue_once = true; }
        if widgets::ghost_button(ui, "先退出，移好目录再开", &p).clicked() { exit_now = true; }
    });

    if copy_path {
        app.ctx.copy_text(suggested.to_string());
        app.toast("已复制建议目录路径到剪贴板", p.info);
    }
    app.desktop_dont_ask_again = dont_ask;
    if continue_once || never_again || close {
        // If user checked "不再提示" or explicitly chose primary "继续在此运行" with checkbox, persist
        if never_again || (continue_once && dont_ask) || dont_ask {
            app.settings.allow_desktop_launch = true;
            let _ = app.settings.save();
        }
        app.desktop_prompt_open = false;
    }
    if exit_now {
        app.desktop_prompt_open = false;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}


fn draw_mod_uninstall_modal(ctx: &egui::Context, app: &mut CityKitApp) {
    let Some(kind) = app.mod_uninstall_open else { return; };
    let Some(plan) = app.mod_uninstall_plan.clone() else { app.mod_uninstall_open = None; return; };
    let p = app.pal();
    let checked_cell = std::cell::RefCell::new(app.mod_uninstall_checked.clone());
    let mut fw = app.mod_uninstall_firewall;
    let mut do_export = false;
    let mut do_copy = false;
    let mut do_open_dir = false;

    let close = modal_shell(ctx, "modal-mod-uninstall", &format!("卸载 {}（预演模式）", kind.label()), 680.0, &p, |ui| {
        widgets::soft_banner(ui, "当前为模拟预演模式，不会删除任何文件", "核对下方内容并导出卸载预演清单（TXT + JSON），清单保存在 CityKitData\\dry-run 目录中。", &p, p.warn, p.warn_soft);
        ui.add_space(8.0);
        ui.add(egui::Label::new(RichText::new(format!("目标目录：{}", plan.root.display())).size(11.5).color(p.sub)).wrap());
        ui.add_space(8.0);

        if kind == crate::mod_uninstall::ModUninstallKind::Kerosene {
            if plan.items.is_empty() {
                ui.label(RichText::new("未在目标目录检测到 Kerosene 相关残留文件。").size(12.5).color(p.sub));
            } else {
                ui.label(RichText::new("可勾选的卸载项目（其他 MOD 目录不在此列表中）：").size(12.5).strong().color(p.text));
                ui.add_space(6.0);
                for it in &plan.items {
                    let key = it.path.display().to_string();
                    let mut val = { checked_cell.borrow().get(&key).copied().unwrap_or(it.default_checked) };
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if ui.checkbox(&mut val, "").changed() {
                            checked_cell.borrow_mut().insert(key.clone(), val);
                        }
                        ui.label(RichText::new(&it.label).size(12.5).strong().color(if val { p.text } else { p.sub }));
                        ui.label(RichText::new(fmt_size(it.size_bytes)).size(11.5).color(p.info));
                    });
                    ui.horizontal(|ui| {
                        ui.add_space(28.0);
                        ui.add(egui::Label::new(RichText::new(&it.note).size(11.0).color(p.t3)).wrap());
                    });
                    ui.add_space(4.0);
                }
            }
        } else {
            let has_script = plan.active_uninstaller_path().is_some();
            if let Some(sp) = plan.active_uninstaller_path() {
                ui.label(RichText::new(format!("官方卸载入口已就绪：{}", sp.display())).size(12.0).strong().color(p.ok));
            } else {
                ui.label(RichText::new("未找到 Uninstall-Menyoo.cmd 或官方 install.ps1，可导出检测位置与手动卸载指引。").size(12.0).strong().color(p.warn));
            }
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new("Menyoo 官方卸载脚本会自动完成：\n• 按文件指纹移除 Menyoo 代理 DLL（第三方 dxgi.dll / version.dll 不动）\n• 从备份恢复原有代理、OptiScaler 或链式加载器\n• 先备份用户配置再移除 menyooStuff，并清理 Menyoo 的 .cmd 脚本").size(11.5).color(p.text)).wrap());
            ui.add_space(8.0);
            if let Some(cmd) = plan.official_command() {
                egui::Frame::new().fill(p.card2).corner_radius(CornerRadius::same(6)).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
                    ui.label(RichText::new(&cmd).size(11.5).color(p.info));
                });
            }
            ui.add_space(6.0);
            switch_toggle(ui, &mut fw, &p, "在清单中附带管理员移除联机防火墙规则命令（默认不附带）");
            let _ = has_script;
        }

        if !plan.warnings.is_empty() {
            ui.add_space(8.0);
            for w in &plan.warnings {
                ui.add(egui::Label::new(RichText::new(format!("注意：{w}")).size(11.0).color(p.warn)).wrap());
                ui.add_space(3.0);
            }
        }
    }, |ui| {
        if kind == crate::mod_uninstall::ModUninstallKind::Kerosene {
            let sel_cnt = { checked_cell.borrow().values().filter(|v| **v).count() };
            if widgets::primary_button(ui, "导出卸载预演清单", &p, sel_cnt > 0).clicked() { do_export = true; }
            if widgets::secondary_button(ui, "重置默认勾选", &p, true).clicked() {
                let mut m = checked_cell.borrow_mut();
                m.clear();
                for it in &plan.items { m.insert(it.path.display().to_string(), it.default_checked); }
            }
        } else {
            if widgets::primary_button(ui, "导出卸载预演清单", &p, true).clicked() { do_export = true; }
            if widgets::secondary_button(ui, "复制官方卸载命令", &p, plan.official_command().is_some()).clicked() { do_copy = true; }
        }
        if widgets::ghost_button(ui, "打开目标目录", &p).clicked() { do_open_dir = true; }
    });

    app.mod_uninstall_checked = checked_cell.into_inner();
    app.mod_uninstall_firewall = fw;
    if do_export {
        app.export_mod_uninstall_report();
        return;
    }
    if do_copy {
        if let Some(cmd) = plan.official_command() {
            app.ctx.copy_text(cmd);
            app.toast("官方卸载命令已复制到剪贴板", p.ok);
        }
    }
    if do_open_dir {
        let _ = actions::open_dir(&plan.root);
    }
    if close { app.mod_uninstall_open = None; }
}

/// 上游 tag 与内置清单基准精确一致（忽略前导 v/V 与大小写；RC/Beta/hotfix/补丁后缀一律不算精确匹配）。
fn manifest_baseline_matches(upstream_tag: &str, baseline_tag: &str) -> bool {
    let up = upstream_tag.trim().trim_start_matches(['v', 'V']);
    let base = baseline_tag.trim().trim_start_matches(['v', 'V']);
    !up.is_empty() && up.eq_ignore_ascii_case(base)
}

fn release_matches_local(tag: &str, local: &str) -> bool {
    let t = tag.trim().to_lowercase();
    let l = local.trim().to_lowercase();
    if t.is_empty() || l.is_empty() || t.contains("zh") { return false; }
    let t1 = t.strip_prefix('v').unwrap_or(&t);
    let l1 = l.strip_prefix('v').unwrap_or(&l);
    if t1 == l1 { return true; }
    // 允许 "项目名-1.1.4" 或 "项目名-v1.1.4" 这类带连字符边界的后缀（避免 v11.1.4 误命中 1.1.4）
    t1.ends_with(&format!("-{l1}")) || t1.ends_with(&format!("-v{l1}"))
}

#[cfg(test)]
mod update_tag_tests {
    #[test]
    fn local_match_rules() {
        assert!(super::release_matches_local("v3.2.0", "3.2.0"));
        assert!(!super::release_matches_local("v3.2.0", "3.0.1"));
        assert!(super::release_matches_local("1.0.0", "1.0.0"));
        assert!(!super::release_matches_local("v1.0.0", "0.8.2"));
        assert!(super::release_matches_local("vodka-continued-1.1.4", "1.1.4"));
        assert!(!super::release_matches_local("v1.1.4-zh.1", "1.1.4"));
        assert!(!super::release_matches_local("v11.1.4", "1.1.4"));
    }

    #[test]
    fn baseline_exact_rules() {
        assert!(super::manifest_baseline_matches("v1.0.0", "v1.0.0"));
        assert!(super::manifest_baseline_matches("1.0.0", "v1.0.0"));
        assert!(super::manifest_baseline_matches("V1.0.0", "v1.0.0"));
        assert!(!super::manifest_baseline_matches("v1.0.0-RC1", "v1.0.0"));
        assert!(!super::manifest_baseline_matches("v1.0.0-Beta", "v1.0.0"));
        assert!(!super::manifest_baseline_matches("v11.0.0", "v1.0.0"));
        assert!(!super::manifest_baseline_matches("v1.0.01", "v1.0.0"));
        assert!(!super::manifest_baseline_matches("v1.0.1-beta", "v1.0.0"));
    }
}
