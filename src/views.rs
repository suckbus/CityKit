use crate::actions;
use crate::app::{CityKitApp, Page, BILIBILI_URL};
use crate::theme::{hex, mix, Palette, ThemeKind};
use crate::widgets;
use egui::{Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};

fn draw_nav_icon(painter: &egui::Painter, c: Pos2, page: Page, col: Color32) {
    let st = Stroke::new(1.4_f32, col);
    match page {
        Page::Overview => {
            for (dx, dy) in [(-4.0, -4.0), (2.0, -4.0), (-4.0, 2.0), (2.0, 2.0)] {
                let r = Rect::from_min_size(Pos2::new(c.x + dx, c.y + dy), Vec2::new(5.5, 5.5));
                painter.rect_stroke(r, 1.5, st, StrokeKind::Inside);
            }
        }
        Page::Runtimes => {
            let top = vec![Pos2::new(c.x, c.y - 6.0), Pos2::new(c.x + 6.5, c.y - 2.5), Pos2::new(c.x, c.y + 1.0), Pos2::new(c.x - 6.5, c.y - 2.5), Pos2::new(c.x, c.y - 6.0)];
            painter.add(egui::Shape::line(top, st));
            painter.line_segment([Pos2::new(c.x - 6.5, c.y + 0.5), Pos2::new(c.x, c.y + 4.0)], st);
            painter.line_segment([Pos2::new(c.x, c.y + 4.0), Pos2::new(c.x + 6.5, c.y + 0.5)], st);
        }
        Page::Updates => {
            painter.circle_stroke(c, 6.5, st);
            painter.line_segment([Pos2::new(c.x, c.y + 3.5), Pos2::new(c.x, c.y - 3.5)], st);
            painter.line_segment([Pos2::new(c.x - 2.5, c.y - 1.0), Pos2::new(c.x, c.y - 3.5)], st);
            painter.line_segment([Pos2::new(c.x, c.y - 3.5), Pos2::new(c.x + 2.5, c.y - 1.0)], st);
        }
        Page::Mods => {
            for (dy, knob) in [(-4.0, -2.0), (0.0, 2.5), (4.0, -1.0)] {
                painter.line_segment([Pos2::new(c.x - 6.0, c.y + dy), Pos2::new(c.x + 6.0, c.y + dy)], st);
                painter.circle_filled(Pos2::new(c.x + knob, c.y + dy), 1.8, col);
            }
        }
        Page::Uninstall => {
            painter.line_segment([Pos2::new(c.x - 6.5, c.y - 4.0), Pos2::new(c.x + 6.5, c.y - 4.0)], st);
            painter.line_segment([Pos2::new(c.x - 2.0, c.y - 4.0), Pos2::new(c.x - 2.0, c.y - 6.0)], st);
            painter.line_segment([Pos2::new(c.x - 2.0, c.y - 6.0), Pos2::new(c.x + 2.0, c.y - 6.0)], st);
            painter.line_segment([Pos2::new(c.x + 2.0, c.y - 6.0), Pos2::new(c.x + 2.0, c.y - 4.0)], st);
            let body = Rect::from_min_max(Pos2::new(c.x - 4.8, c.y - 3.0), Pos2::new(c.x + 4.8, c.y + 6.0));
            painter.rect_stroke(body, 1.5, st, StrokeKind::Inside);
        }
        Page::Backups => {
            painter.line_segment([Pos2::new(c.x - 6.0, c.y - 4.5), Pos2::new(c.x - 1.5, c.y - 4.5)], st);
            painter.line_segment([Pos2::new(c.x - 1.5, c.y - 4.5), Pos2::new(c.x - 0.5, c.y - 2.8)], st);
            painter.line_segment([Pos2::new(c.x - 0.5, c.y - 2.8), Pos2::new(c.x + 6.0, c.y - 2.8)], st);
            let body = Rect::from_min_max(Pos2::new(c.x - 6.0, c.y - 4.5), Pos2::new(c.x + 6.0, c.y + 5.0));
            painter.rect_stroke(body, 1.5, st, StrokeKind::Inside);
        }
        Page::Logs => {
            for dy in [-4.5, 0.0, 4.5] {
                painter.line_segment([Pos2::new(c.x - 6.0, c.y + dy), Pos2::new(c.x + 6.0, c.y + dy)], st);
            }
        }
        Page::Settings => {
            painter.circle_stroke(c, 4.2, st);
            painter.circle_filled(c, 1.3, col);
            for k in 0..8 {
                let a = k as f32 * std::f32::consts::FRAC_PI_4;
                let p1 = Pos2::new(c.x + a.cos() * 5.2, c.y + a.sin() * 5.2);
                let p2 = Pos2::new(c.x + a.cos() * 7.0, c.y + a.sin() * 7.0);
                painter.line_segment([p1, p2], st);
            }
        }
    }
}

fn draw_icon_tip(ctx: &egui::Context, id: egui::Id, alpha: f32, top_y: f32, center_x: f32, half_shift: f32, text: &str, p: &Palette) {
    if alpha <= 0.02 { return; }
    let pos = Pos2::new(center_x - half_shift, top_y);
    egui::Area::new(id)
        .order(egui::Order::Tooltip)
        .interactable(false)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            let a = (alpha * 255.0) as u8;
            egui::Frame::new()
                .fill(widgets::rgba_tint(p.panel, a))
                .stroke(Stroke::new(1.0_f32, widgets::rgba_tint(p.border, a)))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::symmetric(9, 4))
                .show(ui, |ui| {
                    ui.label(RichText::new(text).size(11.5).color(widgets::rgba_tint(p.text, a)));
                });
        });
}

fn draw_bili_tv(painter: &egui::Painter, c: Pos2, pink: Color32) {
    let body = Rect::from_center_size(Pos2::new(c.x, c.y + 1.2), Vec2::new(16.0, 12.5));
    painter.rect_stroke(body, 3.0, Stroke::new(1.6_f32, pink), StrokeKind::Inside);
    painter.line_segment([Pos2::new(c.x - 4.0, c.y - 7.0), Pos2::new(c.x - 2.2, c.y - 4.2)], Stroke::new(1.5_f32, pink));
    painter.line_segment([Pos2::new(c.x + 4.0, c.y - 7.0), Pos2::new(c.x + 2.2, c.y - 4.2)], Stroke::new(1.5_f32, pink));
    painter.line_segment([Pos2::new(c.x - 3.2, c.y + 0.3), Pos2::new(c.x - 3.2, c.y + 2.6)], Stroke::new(1.7_f32, pink));
    painter.line_segment([Pos2::new(c.x + 3.2, c.y + 0.3), Pos2::new(c.x + 3.2, c.y + 2.6)], Stroke::new(1.7_f32, pink));
}

pub fn switch_toggle(ui: &mut Ui, on: &mut bool, p: &Palette, label: &str) -> bool {
    let mut changed = false;
    let (mut clicked, _) = (false, ());
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(34.0, 19.0), Sense::click());
        if resp.clicked() { changed = true; clicked = true; }
        let _ = clicked;
        let new_val = if changed { !*on } else { *on };
        let t = ui.ctx().animate_bool_with_time(resp.id.with("sw"), new_val, 0.16);
        let bg = mix(mix(p.card2, p.t3, 0.2), p.accent, t);
        ui.painter().rect_filled(rect, 10.0, bg);
        ui.painter().rect_stroke(rect, 10.0, Stroke::new(1.0_f32, mix(p.border, p.accent_h, t)), StrokeKind::Inside);
        let cx = rect.left() + 9.5 + (rect.width() - 19.0) * t;
        ui.painter().circle_filled(Pos2::new(cx, rect.center().y), 6.8, Color32::WHITE);
        if ui.add(egui::Label::new(RichText::new(label).size(12.5).color(p.text)).sense(Sense::click())).clicked() {
            changed = true;
        }
    });
    if changed { *on = !*on; }
    changed
}

pub fn draw_monogram_icon(ui: &Ui, rect: Rect, profile_id: &str, name: &str, p: &Palette) {
    let pairs = [
        (crate::theme::hex("#5b6cff"), crate::theme::hex("#9b5cff")),
        (crate::theme::hex("#2575e6"), crate::theme::hex("#2de2e6")),
        (crate::theme::hex("#c04dff"), crate::theme::hex("#ff5e8a")),
        (crate::theme::hex("#10a88b"), crate::theme::hex("#3ce88f")),
        (crate::theme::hex("#3b7cff"), crate::theme::hex("#2dd4bf")),
        (crate::theme::hex("#ff7a45"), crate::theme::hex("#ffb84d")),
    ];
    let h: usize = profile_id.bytes().fold(0usize, |acc, b| acc.wrapping_add(b as usize * 31));
    let (c1, c2) = if profile_id == "larpcity" { pairs[1] } else { pairs[h % pairs.len()] };
    widgets::gradient_rounded_rect(ui.painter(), rect, (rect.width() * 0.25).min(8.0), &[c1, c2]);
    ui.painter().rect_stroke(rect, (rect.width() * 0.25).min(8.0), Stroke::new(1.0_f32, widgets::rgba_tint(Color32::WHITE, 42)), StrokeKind::Inside);
    let txt = crate::app::monogram_text(profile_id, name);
    let fs = if txt.chars().count() >= 2 { rect.width() * 0.38 } else { rect.width() * 0.46 };
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, txt, FontId::proportional(fs), Color32::WHITE);
    let _ = p;
}

fn icon_widget(ui: &mut Ui, tex: Option<egui::TextureHandle>, profile_id: &str, label_fallback: &str, p: &Palette, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(size, size), Sense::hover());
    let r = (size * 0.25).min(9.0);
    if let Some(t) = tex {
        let tint = Color32::WHITE;
        egui::Image::from_texture(egui::load::SizedTexture::new(t.id(), Vec2::new(size, size)))
            .corner_radius(r)
            .paint_at(ui, rect);
        let _ = tint;
    } else {
        draw_monogram_icon(ui, rect, profile_id, label_fallback, p);
    }
}

pub fn draw_app(ctx: &egui::Context, app: &mut CityKitApp) {
    let p = app.pal();
    draw_topbar(ctx, app, &p);
    draw_sidebar(ctx, app, &p);
    draw_statusbar(ctx, app, &p);

    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(p.bg).inner_margin(egui::Margin::symmetric(18, 14)))
        .show(ctx, |ui| {
            let t = (app.page_changed_at.elapsed().as_millis() as f32 / 180.0).clamp(0.0, 1.0);
            let ease = 1.0 - (1.0 - t).powi(3);
            let top_pad = ((1.0 - ease) * 10.0).round() as i8;
            egui::Frame::new().inner_margin(egui::Margin { top: top_pad, bottom: 0, left: 0, right: 0 }).show(ui, |ui| {
                let w = ui.available_width();
                ui.set_min_width(w);
                egui::ScrollArea::vertical()
                    .id_salt(("page-scroll", app.page))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        crate::views_pages::draw_page(ctx, app, ui);
                    });
            });
        });

    draw_path_bar_if_open(ctx, app, &p);
    crate::isolation_ui::draw_isolation_modal(ctx, app, &p);
    draw_window_resize_handles(ctx);
    draw_toasts(ctx, app, &p);
}

fn caption_btn(ui: &mut Ui, kind: u8, is_max: bool, p: &Palette) -> bool {
    // kind: 0 close, 1 maximize/restore, 2 minimize
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(40.0, 28.0), Sense::click());
    let t = ui.ctx().animate_bool_with_time(resp.id.with("cbh"), resp.hovered(), 0.12);
    let bg = if kind == 0 { mix(p.topbar, hex("#e81123"), t) } else { mix(p.topbar, p.hover, t) };
    ui.painter().rect_filled(rect, 6.0, bg);
    let col = if kind == 0 && t > 0.4 { Color32::WHITE } else { mix(p.sub, p.text, t) };
    let c = rect.center();
    match kind {
        0 => {
            let s = 4.5_f32;
            ui.painter().line_segment([Pos2::new(c.x - s, c.y - s), Pos2::new(c.x + s, c.y + s)], Stroke::new(1.3_f32, col));
            ui.painter().line_segment([Pos2::new(c.x - s, c.y + s), Pos2::new(c.x + s, c.y - s)], Stroke::new(1.3_f32, col));
        }
        1 => {
            let st = Stroke::new(1.2_f32, col);
            if is_max {
                ui.painter().rect_stroke(Rect::from_center_size(Pos2::new(c.x + 2.0, c.y - 2.0), Vec2::new(8.0, 8.0)), 1.0, st, StrokeKind::Inside);
                ui.painter().rect_filled(Rect::from_center_size(Pos2::new(c.x - 1.8, c.y + 1.8), Vec2::new(8.0, 8.0)), 1.0, p.topbar);
                ui.painter().rect_stroke(Rect::from_center_size(Pos2::new(c.x - 1.8, c.y + 1.8), Vec2::new(8.0, 8.0)), 1.0, st, StrokeKind::Inside);
            } else {
                ui.painter().rect_stroke(Rect::from_center_size(c, Vec2::new(9.5, 9.5)), 1.2, st, StrokeKind::Inside);
            }
        }
        _ => {
            ui.painter().line_segment([Pos2::new(c.x - 5.0, c.y), Pos2::new(c.x + 5.0, c.y)], Stroke::new(1.3_f32, col));
        }
    }
    resp.clicked()
}

fn draw_topbar(ctx: &egui::Context, app: &mut CityKitApp, p: &Palette) {
    ensure_win_dwm_round_shadow(ctx);
    let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    egui::TopBottomPanel::top("citykit-topbar")
        .show_separator_line(false)
        .exact_height(52.0)
        .frame(egui::Frame::new().fill(p.topbar).stroke(Stroke::NONE).inner_margin(egui::Margin::symmetric(14, 10)))
        .show(ctx, |ui| {
            let header_rect = ui.max_rect();
            // Background drag handle allocated BEFORE controls so controls win clicks, empty areas drag window
            let drag_bg = ui.interact(header_rect, ui.id().with("titlebar-drag-bg"), Sense::click_and_drag());
            if drag_bg.drag_started() {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            if drag_bg.double_clicked() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max));
            }
            // Ultra-soft single bottom hairline (faint so bar melts into sidebar & content)
            let bottom_y = header_rect.bottom() - 0.5;
            ui.painter().line_segment([Pos2::new(header_rect.left(), bottom_y), Pos2::new(header_rect.right(), bottom_y)], Stroke::new(1.0_f32, widgets::rgba_tint(p.border, 60)));

            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                // Caption brand icon + clickable version badge -> Patch Notes (Argus style)
                if let Some(tex) = &app.logo_tex {
                    let img_r = ui.add(egui::Image::from_texture(egui::load::SizedTexture::new(tex.id(), Vec2::new(20.0, 20.0))).corner_radius(5.0));
                    let ir = ui.interact(img_r.rect, ui.id().with("topbar-logo-pn"), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(format!("查看 v{} 更新内容（Patch Notes）", env!("CARGO_PKG_VERSION")));
                    if ir.clicked() { app.patch_notes_open = true; }
                }
                ui.label(RichText::new("CityKit").size(12.0).strong().color(p.sub));
                let ver_txt = format!("v{}", env!("CARGO_PKG_VERSION"));
                let (vr, vresp) = ui.allocate_exact_size(Vec2::new(58.0, 21.0), Sense::click());
                let vt = ui.ctx().animate_bool_with_time(vresp.id.with("vh"), vresp.hovered(), 0.14);
                ui.painter().rect_filled(vr, 6.0, mix(p.accent_soft, p.accent, vt * 0.24));
                ui.painter().rect_stroke(vr, 6.0, Stroke::new(1.0_f32, mix(p.accent_soft, p.accent, 0.4 + vt * 0.4)), egui::StrokeKind::Inside);
                ui.painter().text(vr.center(), egui::Align2::CENTER_CENTER, &ver_txt, FontId::proportional(11.5), p.accent);
                let vresp = vresp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(format!("查看 {ver_txt} 更新内容（Patch Notes）"));
                if vresp.clicked() { app.patch_notes_open = true; }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    // Drawn rightmost-first: [close][max][min] ... [B站][检查更新][主题]
                    if caption_btn(ui, 0, is_max, p) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    if caption_btn(ui, 1, is_max, p) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max));
                    }
                    if caption_btn(ui, 2, is_max, p) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    }
                    ui.add_space(8.0);

                    // Bilibili author button (same 30x30 pink accent + custom tip)
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(30.0, 28.0), Sense::click());
                    let t = ui.ctx().animate_bool_with_time(resp.id.with("bh"), resp.hovered(), 0.14);
                    let pink = hex("#fb7299");
                    let bg = mix(p.topbar, widgets::rgba_tint(pink, 40), t);
                    ui.painter().rect_filled(rect, 8.0, bg);
                    draw_bili_tv(ui.painter(), rect.center(), pink);
                    if resp.clicked() { actions::open_url(BILIBILI_URL); }
                    let tip_alpha = ui.ctx().animate_bool_with_time(resp.id.with("btip"), resp.hovered(), 0.14);
                    if tip_alpha > 0.02 {
                        let pos = Pos2::new(rect.left() - 6.0, rect.bottom() + 8.0);
                        egui::Area::new(egui::Id::new("bili-author-tip"))
                            .order(egui::Order::Tooltip)
                            .interactable(false)
                            .fixed_pos(pos)
                            .show(ctx, |ui| {
                                let a = (tip_alpha * 255.0) as u8;
                                egui::Frame::new()
                                    .fill(widgets::rgba_tint(p.panel, a))
                                    .stroke(Stroke::new(1.0_f32, widgets::rgba_tint(p.border, a)))
                                    .corner_radius(CornerRadius::same(6))
                                    .inner_margin(egui::Margin::symmetric(9, 4))
                                    .show(ui, |ui| {
                                        ui.label(RichText::new("作者主页").size(11.5).color(widgets::rgba_tint(p.text, a)));
                                    });
                            });
                    }

                    if widgets::ghost_button(ui, "检查更新", p).clicked() {
                        app.set_page(Page::Updates);
                        app.start_updates_check();
                    }
                    ui.add_space(4.0);
                    let tr = widgets::secondary_button(ui, &format!("主题：{}", app.theme.label()), p, true);
                    if tr.clicked() {
                        app.cycle_theme_at(Some(tr.rect.center()));
                    }
                });
            });
        });
}

fn draw_sidebar(ctx: &egui::Context, app: &mut CityKitApp, p: &Palette) {
    egui::SidePanel::left("citykit-sidebar")
        .exact_width(206.0)
        .resizable(false)
        .show_separator_line(false)
        .frame(egui::Frame::new().fill(p.side).stroke(Stroke::NONE).inner_margin(egui::Margin { left: 12, right: 12, top: 14, bottom: 12 }))
        .show(ctx, |ui| {
            let full_w = ui.available_width();
            ui.set_width(full_w);

            // Brand
            ui.horizontal(|ui| {
                ui.add_space(4.0);
                if let Some(tex) = &app.logo_tex {
                    ui.add(egui::Image::from_texture(egui::load::SizedTexture::new(tex.id(), Vec2::new(34.0, 34.0))).corner_radius(8.0));
                } else {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(34.0, 34.0), Sense::hover());
                    widgets::gradient_rounded_rect(ui.painter(), r, 9.0, &[p.accent, p.info]);
                }
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(RichText::new("CityKit").size(16.5).strong().color(p.text));
                    ui.label(RichText::new("启动器工具箱").size(10.5).color(p.t3));
                });
                // Small sponsor heart icon near sidebar logo / brand row (opens Bilibili support modal)
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(24.0, 24.0), Sense::click());
                    let ht = ui.ctx().animate_bool_with_time(resp.id.with("hh"), resp.hovered(), 0.14);
                    let rose = hex("#e0707b");
                    ui.painter().rect_filled(rect, 7.0, mix(p.side, widgets::rgba_tint(rose, 42), ht));
                    let c = rect.center() + Vec2::new(0.0, 0.6);
                    let hc = mix(rose, hex("#d85360"), ht);
                    ui.painter().circle_filled(c + Vec2::new(-2.7, -1.8), 3.0, hc);
                    ui.painter().circle_filled(c + Vec2::new(2.7, -1.8), 3.0, hc);
                    ui.painter().add(egui::Shape::convex_polygon(
                        vec![c + Vec2::new(-5.5, -1.3), c + Vec2::new(5.5, -1.3), c + Vec2::new(0.0, 5.8)],
                        hc,
                        Stroke::NONE,
                    ));
                    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    if resp.clicked() { app.open_sponsor_modal(); }
                    draw_icon_tip(ctx, resp.id.with("htip"), ui.ctx().animate_bool_with_time(resp.id.with("tip"), resp.hovered(), 0.14), rect.bottom() + 6.0, rect.center().x, 46.0, "支持一下 CityKit", &p);
                });
            });
            ui.add_space(10.0);
            ui.painter().line_segment([Pos2::new(ui.min_rect().left(), ui.cursor().top()), Pos2::new(ui.min_rect().right(), ui.cursor().top())], Stroke::new(1.0_f32, widgets::rgba_tint(p.line_soft, 130)));
            ui.add_space(10.0);

            // Launcher instance selector moved above 工作台 (matching launcher-list selection state)
            let cur_id = app.cur().profile_id.clone();
            let cur_name = app.cur().name.clone();
            let cur_ver = app.cur().version.clone().unwrap_or_else(|| "-".into());
            egui::Frame::new()
                .fill(p.card)
                .stroke(Stroke::new(1.0_f32, widgets::rgba_tint(p.border, 110)))
                .corner_radius(egui::CornerRadius::same(9))
                .inner_margin(egui::Margin::symmetric(8, 7))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        icon_widget(ui, app.tex_for(&cur_id), &cur_id, &cur_name, p, 22.0);
                        let mut chosen: Option<String> = None;
                        let combo_w = (ui.available_width() - 2.0).max(80.0);
                        let combo_resp = egui::ComboBox::from_id_salt("sidebar-inst-combo")
                            .width(combo_w)
                            .wrap_mode(egui::TextWrapMode::Truncate)
                            .selected_text(RichText::new(&cur_name).size(11.5).strong().color(p.text))
                            .show_ui(ui, |ui| {
                                for inst in &app.instances {
                                    let dot = if inst.installed { "● " } else { "○ " };
                                    if ui.selectable_label(inst.profile_id == cur_id, RichText::new(format!("{dot}{}", inst.name)).size(12.0)).clicked() {
                                        chosen = Some(inst.profile_id.clone());
                                    }
                                }
                            });
                        combo_resp.response.on_hover_text(&cur_name);
                        if let Some(id) = chosen { app.select_instance(&id); }
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("启动器版本 {cur_ver}")).size(10.5).color(p.sub));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if widgets::ghost_button(ui, "更换目录", p).clicked() {
                                app.path_bar_open = !app.path_bar_open;
                                app.path_edit = app.cur().install_dir.display().to_string();
                            }
                        });
                    });
                });
            ui.add_space(10.0);

            ui.label(RichText::new("工作台").size(11.0).color(p.t3));
            ui.add_space(4.0);
            for page in Page::NAV {
                let sel = app.page == page;
                let badge: Option<String> = match page {
                    Page::Runtimes => {
                        let cnt = app.rt_scanning.len();
                        if cnt > 0 { Some(cnt.to_string()) } else { None }
                    }
                    Page::Uninstall => {
                        let ck = app.cur_cache_key();
                        if let Some(plan) = app.plans.get(&ck) { Some(plan.items.len().to_string()) } else { None }
                    }
                    _ => None,
                };
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(full_w, 37.0), Sense::click());
                let t = ui.ctx().animate_bool_with_time(resp.id.with("nav"), sel || resp.hovered(), 0.14);
                let bg = if sel { p.accent_soft } else { mix(Color32::TRANSPARENT, p.hover, t) };
                if bg != Color32::TRANSPARENT { ui.painter().rect_filled(rect, 8.0, bg); }
                let fg = if sel { p.accent } else { mix(p.sub, p.text, t) };
                draw_nav_icon(ui.painter(), Pos2::new(rect.left() + 18.0, rect.center().y), page, fg);
                ui.painter().text(Pos2::new(rect.left() + 34.0, rect.center().y), egui::Align2::LEFT_CENTER, page.title(), FontId::proportional(12.8), fg);
                if let Some(b) = badge {
                    let bw = 18.0 + b.len() as f32 * 6.0;
                    let br = Rect::from_center_size(Pos2::new(rect.right() - bw * 0.5 - 8.0, rect.center().y), Vec2::new(bw, 18.0));
                    ui.painter().rect_filled(br, 5.0, if sel { p.accent_soft } else { p.card2 });
                    ui.painter().text(br.center(), egui::Align2::CENTER_CENTER, b, FontId::proportional(10.5), if sel { p.accent } else { p.sub });
                }
                if resp.clicked() { app.set_page(page); }
                ui.add_space(2.0);
            }

            // Mirror latency status block: separator line + clean left-aligned rows (no border card)
            let remaining = (ui.available_height() - 94.0).max(0.0);
            ui.add_space(remaining);
            let line_w = ui.available_width();
            let sep_y = ui.cursor().top();
            ui.painter().line_segment([Pos2::new(ui.min_rect().left(), sep_y), Pos2::new(ui.min_rect().left() + line_w, sep_y)], Stroke::new(1.0_f32, widgets::rgba_tint(p.line_soft, 160)));
            ui.add_space(9.0);

            let (dot_col, lat_txt, state_txt) = if app.mirror_checking {
                (p.info, "HTTPS 测速中…".to_string(), "正在探测镜像线路".to_string())
            } else if app.mirror_latency_ok {
                if let Some(ms) = app.mirror_latency_ms {
                    if ms < 800 { (p.ok, format!("延迟 {ms} ms"), "镜像线路正常".to_string()) }
                    else { (p.warn, format!("延迟 {ms} ms"), "延迟偏高，可考虑切换镜像".to_string()) }
                } else { (p.ok, "线路可达".to_string(), "镜像线路可达".to_string()) }
            } else {
                (p.danger, "连接超时/失败".to_string(), "镜像不可达，检查主镜像前缀".to_string())
            };

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (r, _) = ui.allocate_exact_size(Vec2::new(10.0, 14.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 5.5, widgets::rgba_tint(dot_col, 40));
                ui.painter().circle_filled(r.center(), 3.2, dot_col);
                let lat_resp = ui.add(egui::Label::new(RichText::new(&lat_txt).size(12.0).strong().color(dot_col)).sense(Sense::click()).truncate());
                if lat_resp.clicked() {
                    app.trigger_mirror_latency_check(true);
                }
                let hover_txt = format!("{state_txt}\n点击延迟文字可重新测速（HTTPS 往返耗时，非 ICMP ping）");
                lat_resp.on_hover_text(hover_txt);
                ui.label(RichText::new("点字测速").size(10.0).color(p.t3));
            });
            let host = app.settings.mirror_primary.trim().trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/').to_string();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(16.0);
                ui.add(egui::Label::new(RichText::new(if host.is_empty() { "主镜像未设置".into() } else { host }).size(11.0).color(p.sub)).truncate());
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(16.0);
                ui.add(egui::Label::new(RichText::new("镜像 HTTPS 线路监测").size(10.5).color(p.t3)).truncate());
            });
        });
}

fn draw_statusbar(ctx: &egui::Context, app: &mut CityKitApp, p: &Palette) {
    let pop_key = egui::Id::new("task-queue-pop-open");
    egui::TopBottomPanel::bottom("citykit-taskbar")
        .show_separator_line(false)
        .exact_height(40.0)
        .frame(egui::Frame::new().fill(p.topbar).stroke(Stroke::NONE).inner_margin(egui::Margin::symmetric(16, 6)))
        .show(ctx, |ui| {
            let tk_top_y = ui.max_rect().top() + 0.5;
            ui.painter().line_segment([Pos2::new(ui.max_rect().left(), tk_top_y), Pos2::new(ui.max_rect().right(), tk_top_y)], Stroke::new(1.0_f32, widgets::rgba_tint(p.border, 85)));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let open_pop = ui.ctx().data(|d| d.get_temp::<bool>(pop_key).unwrap_or(false));
                let pill_lbl = "后台任务";
                let (pr, _) = ui.allocate_exact_size(Vec2::new(82.0, 22.0), Sense::click());
                ui.painter().rect_filled(pr, 5.0, p.info_soft);
                ui.painter().text(pr.center(), egui::Align2::CENTER_CENTER, pill_lbl, FontId::proportional(11.5), p.info);
                let clicked_pill = ui.interact(pr, ui.id().with("task-pill"), Sense::click());
                if clicked_pill.clicked() {
                    ui.ctx().data_mut(|d| d.insert_temp(pop_key, !open_pop));
                }

                let active_list: Vec<(u64, String, String, f32)> = app.tasks.iter().filter(|t| !t.done).map(|t| {
                    (t.id, t.title.clone(), t.status.clone(), app.task_fraction.get(&t.id).copied().unwrap_or(0.0))
                }).collect();
                let queue_total = app.tasks.len();

                if let Some((_, title, status, frac)) = active_list.last() {
                    ui.label(RichText::new(title).size(12.0).strong().color(p.text));
                    widgets::progress_bar(ui, p, 210.0, Some(*frac), true);
                    ui.label(RichText::new(format!("{:.0}%", frac * 100.0)).size(11.5).strong().color(p.accent));
                    ui.add_sized([300.0, 22.0], egui::Label::new(RichText::new(status).size(11.0).color(p.sub)).truncate());
                } else if let Some(last) = app.tasks.last() {
                    let color = if last.ok { p.ok } else { p.warn };
                    ui.label(RichText::new("最近任务").size(11.5).color(p.t3));
                    ui.add_sized([420.0, 22.0], egui::Label::new(RichText::new(format!("{} — {}", if last.ok { "已完成" } else { "未完成" }, last.status)).size(11.5).color(color)).truncate());
                } else {
                    let bg_jobs = app.plan_loading.len() + app.rt_scanning.len() + app.reuse_loading.len();
                    if bg_jobs > 0 {
                        ui.label(RichText::new(format!("后台只读统计/哈希校验进行中（{bg_jobs} 项）")).size(12.0).color(p.info));
                        widgets::progress_bar(ui, p, 210.0, None, true);
                        ui.label(RichText::new("大缓存首次统计需数秒，完成后自动缓存").size(11.0).color(p.sub));
                    } else {
                        ui.label(RichText::new("暂无后台任务 · 扫描与哈希校验均在后台线程执行，界面操作即时响应").size(11.5).color(p.t3));
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if widgets::ghost_button(ui, "查看日志", p).clicked() {
                        app.set_page(Page::Logs);
                    }
                    // Warning triangle icon next to 查看日志 -> copy sanitized error report (drawn left of 查看日志)
                    {
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(28.0, 24.0), Sense::click());
                        let wt = ui.ctx().animate_bool_with_time(resp.id.with("wh"), resp.hovered(), 0.14);
                        ui.painter().rect_filled(rect, 7.0, mix(p.topbar, widgets::rgba_tint(p.warn, 42), wt));
                        let c = rect.center() + Vec2::new(0.0, 0.8);
                        ui.painter().add(egui::Shape::convex_polygon(
                            vec![c + Vec2::new(0.0, -7.5), c + Vec2::new(-8.0, 5.8), c + Vec2::new(8.0, 5.8)],
                            p.warn,
                            Stroke::NONE,
                        ));
                        ui.painter().rect_filled(Rect::from_center_size(c + Vec2::new(0.0, -0.7), Vec2::new(1.9, 5.2)), 0.9, egui::Color32::WHITE);
                        ui.painter().circle_filled(c + Vec2::new(0.0, 3.9), 1.15, egui::Color32::WHITE);
                        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                        if resp.clicked() {
                            let rep = app.build_error_report();
                            ctx.copy_text(rep);
                            app.toast("已复制错误报告到剪贴板（含 WARN/ERROR 日志，如有；已脱敏用户名目录）", p.ok);
                        }
                        draw_icon_tip(ctx, resp.id.with("wtip"), ui.ctx().animate_bool_with_time(resp.id.with("tip"), resp.hovered(), 0.14), rect.top() - 31.0, rect.center().x, 138.0, "复制错误报告（含错误日志）", &p);
                    }
                    let active_n = active_list.len();
                    ui.label(RichText::new(format!("进行中 {active_n} · 队列 {queue_total}")).size(11.5).color(p.sub));
                });
            });
        });

    let open_now = ctx.data(|d| d.get_temp::<bool>(pop_key).unwrap_or(false));
    if open_now {
        // Snapshot only top 6 tasks (tiny bounded clone)
        let snap: Vec<(u64, String, String, bool, bool, Option<std::sync::Arc<std::sync::atomic::AtomicBool>>)> = app.tasks.iter().rev().take(6).map(|t| {
            (t.id, t.title.clone(), t.status.clone(), t.done, t.ok, t.cancel.clone())
        }).collect();
        let mut cancel_ids = Vec::new();
        let mut close = false;
        egui::Window::new("任务队列")
            .anchor(egui::Align2::LEFT_BOTTOM, egui::Vec2::new(16.0, -46.0))
            .collapsible(false)
            .resizable(false)
            .default_width(480.0)
            .frame(egui::Frame::new().fill(p.panel).stroke(Stroke::new(1.0_f32, p.border)).corner_radius(CornerRadius::same(11)).inner_margin(egui::Margin::symmetric(14, 12)).shadow(egui::epaint::Shadow { offset: [0, 6], blur: 20, spread: 0, color: widgets::rgba_tint(Color32::BLACK, 70) }))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("后台任务队列").size(13.0).strong().color(p.text));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::ghost_button(ui, "收起", p).clicked() { close = true; }
                    });
                });
                ui.separator();
                if snap.is_empty() {
                    ui.label(RichText::new("暂无任务").size(12.0).color(p.sub));
                }
                for (id, title, status, done, ok, cancel) in &snap {
                    ui.horizontal(|ui| {
                        let col = if !done { p.info } else if *ok { p.ok } else { p.warn };
                        widgets::pill(ui, if !done { "运行中" } else if *ok { "完成" } else { "中止" }, col, if !done { p.info_soft } else if *ok { p.ok_soft } else { p.warn_soft });
                        ui.label(RichText::new(title).size(12.0).strong().color(p.text));
                        if !done && cancel.is_some() {
                            if widgets::danger_outline_button(ui, "取消任务", p, true).clicked() {
                                cancel_ids.push(*id);
                            }
                        }
                    });
                    ui.add(egui::Label::new(RichText::new(status).size(11.0).color(p.t3)).truncate());
                    ui.add_space(6.0);
                }
            });
        if close { ctx.data_mut(|d| d.insert_temp(pop_key, false)); }
        for id in cancel_ids {
            if let Some(t) = app.tasks.iter().find(|t| t.id == id) {
                if let Some(flag) = &t.cancel { flag.store(true, std::sync::atomic::Ordering::Relaxed); }
            }
        }
    }
}

fn draw_path_bar_if_open(ctx: &egui::Context, app: &mut CityKitApp, p: &Palette) {
    if !app.path_bar_open { return; }
    let cur_id = app.cur().profile_id.clone();
    let mut close = false;
    let mut save_ok = false;
    let mut browse = false;
    egui::Window::new("更换启动器安装目录")
        .anchor(egui::Align2::CENTER_TOP, egui::Vec2::new(0.0, 70.0))
        .collapsible(false)
        .resizable(false)
        .min_width(620.0)
        .max_width(620.0)
        .frame(egui::Frame::new().fill(p.panel).stroke(Stroke::new(1.0_f32, p.border)).corner_radius(CornerRadius::same(14)).inner_margin(egui::Margin::symmetric(18, 14)).shadow(egui::epaint::Shadow { offset: [0, 10], blur: 32, spread: 0, color: widgets::rgba_tint(Color32::BLACK, 100) }))
        .show(ctx, |ui| {
            ui.label(RichText::new("为该实例指定本地安装目录（只读验证，不修改任何文件）").size(12.5).color(p.sub));
            ui.add_space(8.0);
            let row_w = (ui.available_width() - 96.0).max(180.0);
            ui.horizontal(|ui| {
                widgets::path_input(ui, &mut app.path_edit, "例如 E:\\GameTools\\GTA VI Tools\\Vodka", row_w, p);
                if widgets::secondary_button(ui, "选择目录…", p, true).clicked() { browse = true; }
            });
            ui.add_space(8.0);
            ui.label(RichText::new("保存后会作为自定义路径优先匹配，并自动重扫运行库与目录体积。").size(11.5).color(p.t3));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if widgets::primary_button(ui, "保存并重扫", p, !app.path_edit.trim().is_empty()).clicked() { save_ok = true; }
                    if widgets::ghost_button(ui, "取消", p).clicked() { close = true; }
                });
            });
        });
    if browse {
        let cur = app.path_edit.trim().to_string();
        let start = if cur.is_empty() { None } else { Some(std::path::Path::new(&cur)) };
        match crate::actions::pick_folder_dialog(start, "选择启动器安装目录") {
            Ok(Some(dir)) => app.path_edit = dir.display().to_string(),
            Ok(None) => {}
            Err(e) => app.toast(e, p.danger),
        }
    }
    if save_ok {
        let pb = PathBuf::from(app.path_edit.trim());
        if pb.is_dir() {
            app.settings.custom_paths.insert(cur_id.clone(), pb.display().to_string());
            let _ = app.settings.save();
            app.scanning = false;
            app.start_scan();
            app.toast(format!("已保存 {} 的自定义目录，后台重扫中", pb.display()), p.ok);
            close = true;
        } else {
            app.toast("指定目录不存在，请检查路径", p.danger);
        }
    }
    if close { app.path_bar_open = false; }
}

use std::path::PathBuf;

fn draw_toasts(ctx: &egui::Context, app: &CityKitApp, p: &Palette) {
    if app.toasts.is_empty() { return; }
    let screen = ctx.screen_rect();
    let mut copy_txt: Option<String> = None;
    let mut open_folder: Option<PathBuf> = None;

    egui::Area::new(egui::Id::new("citykit-toasts"))
        .order(egui::Order::Tooltip)
        .interactable(true)
        .anchor(egui::Align2::RIGHT_BOTTOM, Vec2::new(-22.0, -50.0))
        .show(ctx, |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                // Fixed inner text column width: long paths wrap cleanly to multiple lines (never clipped)
                let col_w = 560.0_f32;
                for (msg, col, t) in app.toasts.iter().take(3).collect::<Vec<_>>().into_iter().rev() {
                    let age_ms = t.elapsed().as_millis() as f32;
                    let alpha = if age_ms < 140.0 { age_ms / 140.0 } else if age_ms > 3800.0 { ((4200.0 - age_ms) / 400.0).clamp(0.0, 1.0) } else { 1.0 };
                    // Always opaque solid panel so background text never bleeds through the toast bubble
                    let bg = p.panel;
                    let border = mix(p.border, *col, 0.5);
                    let fg = p.text;

                    // Determine directory for optional "打开所在目录" shortcut (for exported report paths)
                    let dir_opt = msg.rsplit_once('：').map(|(_, s)| s.trim()).and_then(|s| {
                        let p = PathBuf::from(s);
                        if p.is_dir() { Some(p) } else { p.parent().filter(|d| d.is_dir()).map(|d| d.to_path_buf()) }
                    });
                    let p_buf = PathBuf::from(msg.rsplit_once('：').map(|(_, s)| s.trim()).unwrap_or(""));
                    let copyable_path = p_buf.is_absolute() || msg.contains(":\\");

                    let ir = egui::Frame::new()
                        .fill(bg)
                        .stroke(Stroke::new(1.0_f32, border))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(egui::Margin { left: 16, right: 14, top: 10, bottom: if dir_opt.is_some() || copyable_path { 7 } else { 10 } })
                        .shadow(egui::epaint::Shadow { offset: [0, 4], blur: 16, spread: 0, color: widgets::rgba_tint(Color32::BLACK, (70.0 * alpha) as u8) })
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(col_w);
                                ui.add(egui::Label::new(RichText::new(msg).size(12.0).color(fg)).wrap().sense(Sense::click()))
                                    .on_hover_text("点击复制完整文本");
                                if dir_opt.is_some() || copyable_path {
                                    ui.add_space(2.0);
                                    ui.allocate_ui_with_layout(egui::vec2(col_w, 20.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if let Some(ref d) = dir_opt {
                                            if widgets::ghost_button(ui, "打开所在目录", p).clicked() {
                                                open_folder = Some(d.clone());
                                            }
                                        }
                                        if copyable_path {
                                            if widgets::ghost_button(ui, "复制路径", p).clicked() {
                                                copy_txt = Some(msg.rsplit_once('：').map(|(_, s)| s.trim().to_string()).unwrap_or_else(|| msg.clone()));
                                            }
                                        }
                                    });
                                }
                            });
                        });
                    // Left accent strip centered vertically inside card
                    let cr = ir.response.rect;
                    ui.painter().rect_filled(
                        Rect::from_min_max(Pos2::new(cr.left() + 5.5, cr.top() + 10.0), Pos2::new(cr.left() + 8.0, cr.bottom() - 10.0)),
                        1.2,
                        widgets::rgba_tint(*col, (255.0 * alpha) as u8),
                    );
                    let _ = &ir;
                    if ir.response.clicked() {
                        copy_txt = Some(msg.clone());
                    }
                }
            });
        });

    if let Some(t) = copy_txt {
        ctx.copy_text(t);
    }
    if let Some(d) = open_folder {
        let _ = actions::open_dir(&d);
    }
}

#[cfg(windows)]
fn ensure_win_dwm_round_shadow(ctx: &egui::Context) {
    static APPLIED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if APPLIED.load(std::sync::atomic::Ordering::Relaxed) { return; }
    APPLIED.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = ctx;
    unsafe {
        #[link(name = "user32")]
        extern "system" { fn FindWindowW(cls: *const u16, title: *const u16) -> isize; }
        #[link(name = "dwmapi")]
        extern "system" {
            fn DwmSetWindowAttribute(hwnd: *mut std::ffi::c_void, attr: u32, val: *const std::ffi::c_void, sz: u32) -> i32;
            fn DwmExtendFrameIntoClientArea(hwnd: *mut std::ffi::c_void, margins: *const i32) -> i32;
        }
        let title_w: Vec<u16> = "CityKit".encode_utf16().chain(Some(0)).collect();
        let hwnd = FindWindowW(std::ptr::null(), title_w.as_ptr());
        if hwnd != 0 {
            // DWMWA_WINDOW_CORNER_PREFERENCE = 33, DWMWCP_ROUND = 2 (Windows 11 rounded corners)
            let pref: i32 = 2;
            let _ = DwmSetWindowAttribute(hwnd as *mut std::ffi::c_void, 33, &pref as *const i32 as *const _, 4);
            // Thin glass margin extends DWM drop shadow onto borderless window (Win10/11)
            let margins: [i32; 4] = [1, 1, 1, 1];
            let _ = DwmExtendFrameIntoClientArea(hwnd as *mut std::ffi::c_void, margins.as_ptr());
        }
    }
}

fn draw_window_resize_handles(ctx: &egui::Context) {
    let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    if is_max { return; }
    let scr = ctx.screen_rect();
    egui::Area::new(egui::Id::new("borderless-resize-handles"))
        .order(egui::Order::Middle)
        .interactable(true)
        .fixed_pos(egui::Pos2::ZERO)
        .show(ctx, |ui| {
            let t = 6.0_f32;
            let c = 16.0_f32;
            let specs: [(egui::Rect, egui::ResizeDirection, egui::CursorIcon, u32); 8] = [
                (egui::Rect::from_min_max(Pos2::new(scr.left() + c, scr.top()), Pos2::new(scr.right() - c, scr.top() + t)), egui::ResizeDirection::North, egui::CursorIcon::ResizeVertical, 1),
                (egui::Rect::from_min_max(Pos2::new(scr.left() + c, scr.bottom() - t), Pos2::new(scr.right() - c, scr.bottom())), egui::ResizeDirection::South, egui::CursorIcon::ResizeVertical, 2),
                (egui::Rect::from_min_max(Pos2::new(scr.left(), scr.top() + c), Pos2::new(scr.left() + t, scr.bottom() - c)), egui::ResizeDirection::West, egui::CursorIcon::ResizeHorizontal, 3),
                (egui::Rect::from_min_max(Pos2::new(scr.right() - t, scr.top() + c), Pos2::new(scr.right(), scr.bottom() - c)), egui::ResizeDirection::East, egui::CursorIcon::ResizeHorizontal, 4),
                (egui::Rect::from_min_size(Pos2::new(scr.left(), scr.top()), Vec2::new(c, c)), egui::ResizeDirection::NorthWest, egui::CursorIcon::ResizeNwSe, 5),
                (egui::Rect::from_min_size(Pos2::new(scr.right() - c, scr.top()), Vec2::new(c, c)), egui::ResizeDirection::NorthEast, egui::CursorIcon::ResizeNeSw, 6),
                (egui::Rect::from_min_size(Pos2::new(scr.left(), scr.bottom() - c), Vec2::new(c, c)), egui::ResizeDirection::SouthWest, egui::CursorIcon::ResizeNeSw, 7),
                (egui::Rect::from_min_size(Pos2::new(scr.right() - c, scr.bottom() - c), Vec2::new(c, c)), egui::ResizeDirection::SouthEast, egui::CursorIcon::ResizeNwSe, 8),
            ];
            for (rect, dir, cur, id_n) in specs {
                let resp = ui.interact(rect, egui::Id::new(("border-resize", id_n)), Sense::drag());
                if resp.hovered() || resp.dragged() { ctx.set_cursor_icon(cur); }
                if resp.drag_started() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
                }
            }
        });
}

pub fn draw_theme_reveal_overlay(ctx: &egui::Context, app: &CityKitApp) {
    // 像素级精确圆孔遮罩（alpha 圆洞在 tick 中推进），整张铺到屏幕上：
    // 不使用任何自定义三角形网格，彻底杜绝角落三角/弦线伪影，与 CSS clip-path: circle() 等价。
    let Some(crate::app::ThemeReveal::Running { tex, .. }) = &app.theme_reveal else { return; };
    let scr = ctx.screen_rect();
    let uv = egui::Rect::from_min_max(egui::Pos2::new(0.0, 0.0), egui::Pos2::new(1.0, 1.0));
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("theme-reveal-old-mask")));
    painter.image(tex.id(), scr, uv, Color32::WHITE);
}
