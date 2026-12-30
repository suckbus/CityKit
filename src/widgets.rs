use crate::theme::{mix, Palette};
use egui::{
    epaint::{Mesh, PathShape, Shape, StrokeKind, WHITE_UV},
    Color32, CornerRadius, FontId, Margin, Painter, Pos2, Rect, Response, RichText, Sense, Stroke, TextStyle, TextureId, Ui, Vec2,
};

pub fn rgba_tint(c: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
}

/// 统一的路径输入框：占位示例文字使用更淡的提示色，真实输入文字仍保持正常正文颜色。
pub fn path_input(ui: &mut Ui, value: &mut String, hint: &str, width: f32, p: &Palette) -> Response {
    let hint_color = mix(p.t3, p.card, if p.is_light { 0.42 } else { 0.22 });
    ui.scope(|ui| {
        // egui 的 hint_text 使用 weak_text_color()，由 override_text_color 派生；
        // TextEdit 显式指定 text_color 后，已输入内容不会被提示色影响。
        ui.visuals_mut().override_text_color = Some(hint_color);
        ui.add(
            egui::TextEdit::singleline(value)
                .text_color(p.text)
                .desired_width(width)
                .min_size(egui::vec2(width, 28.0))
                .hint_text(hint),
        )
    })
    .inner
}

/// Rounded rectangle filled with a multi-stop horizontal gradient.
pub fn gradient_rounded_rect(painter: &Painter, rect: Rect, radius: f32, stops: &[Color32]) {
    if stops.is_empty() || rect.width() <= 0.5 || rect.height() <= 0.5 {
        return;
    }
    if stops.len() == 1 {
        painter.rect_filled(rect, radius, stops[0]);
        return;
    }
    let r = radius.min(rect.width().min(rect.height()) * 0.5);
    let mut pts: Vec<Pos2> = Vec::with_capacity(40);
    let corners = [
        (Pos2::new(rect.right() - r, rect.top() + r), -std::f32::consts::FRAC_PI_2, 0.0),
        (Pos2::new(rect.right() - r, rect.bottom() - r), 0.0, std::f32::consts::FRAC_PI_2),
        (Pos2::new(rect.left() + r, rect.bottom() - r), std::f32::consts::FRAC_PI_2, std::f32::consts::PI),
        (Pos2::new(rect.left() + r, rect.top() + r), std::f32::consts::PI, 3.0 * std::f32::consts::FRAC_PI_2),
    ];
    let segs = 14;
    for (center, a0, a1) in corners {
        for i in 0..=segs {
            let t = i as f32 / segs as f32;
            let a = a0 + (a1 - a0) * t;
            pts.push(Pos2::new(center.x + r * a.cos(), center.y + r * a.sin()));
        }
    }

    let sample_color = |x: f32| -> Color32 {
        let u = ((x - rect.left()) / rect.width()).clamp(0.0, 1.0) * (stops.len() - 1) as f32;
        let idx = (u.floor() as usize).min(stops.len() - 2);
        mix(stops[idx], stops[idx + 1], u - idx as f32)
    };

    let mut mesh = Mesh {
        texture_id: TextureId::Managed(0),
        ..Default::default()
    };
    let center = rect.center();
    mesh.colored_vertex(center, sample_color(center.x));
    for &p in &pts {
        mesh.colored_vertex(p, sample_color(p.x));
    }
    let n = pts.len() as u32;
    for i in 0..n {
        let a = 1 + i;
        let b = 1 + (i + 1) % n;
        mesh.add_triangle(0, a, b);
    }
    for v in &mut mesh.vertices {
        v.uv = WHITE_UV;
    }
    painter.add(Shape::Mesh(std::sync::Arc::new(mesh)));
}

fn button_size(ui: &Ui, text: &str, height: f32, pad_x: f32) -> Vec2 {
    let galley = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(12.5), Color32::WHITE);
    Vec2::new((galley.size().x + pad_x * 2.0).max(56.0), height)
}

pub fn primary_button(ui: &mut Ui, text: &str, p: &Palette, enabled: bool) -> Response {
    let size = button_size(ui, text, 30.0, 13.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    let t = ui.ctx().animate_bool_with_time(resp.id.with("hov"), resp.hovered() && enabled, 0.14);
    let down = resp.is_pointer_button_down_on() && enabled;
    let mut fill = if enabled { mix(p.accent, p.accent_h, t) } else { p.card2 };
    if down { fill = mix(fill, Color32::BLACK, 0.08); }
    let painter = ui.painter();
    // VODKA/LarpCity style: solid fill, zero inner white stroke, no resting outer rim; soft outer glow only on hover
    if enabled && t > 0.02 {
        painter.rect_filled(rect.expand(2.0 * t), 10.0, rgba_tint(p.accent, (20.0 * t) as u8));
    }
    painter.rect_filled(rect, 8.0, fill);
    let center = Pos2::new(rect.center().x, rect.center().y + if down { 1.0 } else { 0.0 });
    painter.text(center, egui::Align2::CENTER_CENTER, text, FontId::proportional(12.5), if enabled { p.button_text } else { p.t3 });
    resp
}

pub fn secondary_button(ui: &mut Ui, text: &str, p: &Palette, enabled: bool) -> Response {
    let size = button_size(ui, text, 30.0, 12.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    let t = ui.ctx().animate_bool_with_time(resp.id.with("hov"), resp.hovered() && enabled, 0.14);
    let down = resp.is_pointer_button_down_on() && enabled;
    let fill = mix(p.card2, p.hover, t);
    let border = mix(p.border, p.t3, t * 0.8);
    let fg = if enabled { p.text } else { p.t3 };
    ui.painter().rect_filled(rect, 8.0, fill);
    ui.painter().rect_stroke(rect, 8.0, Stroke::new(1.0_f32, border), StrokeKind::Inside);
    let center = Pos2::new(rect.center().x, rect.center().y + if down { 1.0 } else { 0.0 });
    ui.painter().text(center, egui::Align2::CENTER_CENTER, text, FontId::proportional(12.5), fg);
    resp
}

pub fn ghost_button(ui: &mut Ui, text: &str, p: &Palette) -> Response {
    let size = button_size(ui, text, 28.0, 9.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let t = ui.ctx().animate_bool_with_time(resp.id.with("hov"), resp.hovered(), 0.14);
    let down = resp.is_pointer_button_down_on();
    // LarpCity .btn.ghost:hover { background: var(--surface); color: var(--fg) }
    if t > 0.01 {
        ui.painter().rect_filled(rect, 8.0, mix(Color32::TRANSPARENT, p.card2, t));
    }
    let center = Pos2::new(rect.center().x, rect.center().y + if down { 1.0 } else { 0.0 });
    ui.painter().text(center, egui::Align2::CENTER_CENTER, text, FontId::proportional(12.5), mix(p.sub, p.text, t));
    resp
}

pub fn danger_outline_button(ui: &mut Ui, text: &str, p: &Palette, enabled: bool) -> Response {
    let size = button_size(ui, text, 30.0, 13.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    let t = ui.ctx().animate_bool_with_time(resp.id.with("hov"), resp.hovered() && enabled, 0.14);
    let border = rgba_tint(p.danger, if enabled { (110.0 + 60.0 * t) as u8 } else { 40 });
    let bg = rgba_tint(p.danger, if enabled { (16.0 + 14.0 * t) as u8 } else { 10 });
    ui.painter().rect_filled(rect, 8.0, bg);
    ui.painter().rect_stroke(rect, 8.0, Stroke::new(1.0_f32, border), StrokeKind::Inside);
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, text, FontId::proportional(12.5), if enabled { p.danger } else { p.t3 });
    resp
}

pub fn pill(ui: &mut Ui, text: &str, color: Color32, soft_bg: Color32) {
    egui::Frame {
        fill: soft_bg,
        corner_radius: CornerRadius::same(5),
        inner_margin: Margin::symmetric(7, 1),
        ..Default::default()
    }
    .show(ui, |ui| {
        ui.label(RichText::new(text).size(11.5).color(color).strong());
    });
}

pub fn card_frame(p: &Palette) -> egui::Frame {
    egui::Frame {
        fill: p.panel,
        stroke: Stroke::new(1.0_f32, mix(p.panel, p.border, 0.55)),
        corner_radius: CornerRadius::same(11),
        inner_margin: Margin::symmetric(16, 14),
        shadow: egui::epaint::Shadow {
            offset: [0, 4],
            blur: 16,
            spread: 0,
            color: rgba_tint(Color32::BLACK, if p.is_light { 8 } else { 22 }),
        },
        ..Default::default()
    }
}

pub fn full_card(p: &Palette, ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let avail = ui.available_width().max(120.0);
    let inner_w = (avail - 36.0).max(80.0);
    card_frame(p).show(ui, |ui| {
        ui.vertical(|ui| {
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            add(ui);
        });
    });
}

pub fn soft_banner(ui: &mut Ui, title: &str, body: &str, p: &Palette, color: Color32, soft_bg: Color32) {
    egui::Frame {
        fill: soft_bg,
        stroke: Stroke::new(1.0_f32, rgba_tint(color, 62)),
        corner_radius: CornerRadius::same(10),
        inner_margin: Margin::symmetric(14, 10),
        ..Default::default()
    }
    .show(ui, |ui| {
        let w = ui.available_width().max(80.0);
        ui.set_min_width(w);
        ui.set_max_width(w);
        ui.label(RichText::new(title).size(13.0).strong().color(color));
        ui.add_space(2.0);
        ui.label(RichText::new(body).size(12.0).color(p.sub));
    });
}

pub fn progress_bar(ui: &mut Ui, p: &Palette, width: f32, fraction: Option<f32>, active: bool) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 6.0), Sense::hover());
    ui.painter().rect_filled(rect, 3.0, p.card2);
    let target = fraction.unwrap_or(0.0).clamp(0.0, 1.0);
    let animated = ui.ctx().animate_value_with_time(resp.id.with("frac"), target, 0.25);
    if let Some(_) = fraction {
        if animated > 0.001 {
            let fw = (rect.width() * animated).max(6.0).min(rect.width());
            let fill_rect = Rect::from_min_size(rect.min, Vec2::new(fw, rect.height()));
            ui.painter().rect_filled(fill_rect, 3.0, p.accent);
        }
    } else if active {
        // Moving indeterminate highlight segment (30fps while active)
        let now = ui.input(|i| i.time) as f32;
        let phase = (now * 1.2).sin() * 0.5 + 0.5;
        let seg_w = rect.width() * 0.35;
        let x = rect.left() + (rect.width() - seg_w) * phase;
        let seg = Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(seg_w, rect.height()));
        ui.painter().rect_filled(seg, 3.0, p.accent);
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
    }
}

/// Segmented tabs matching prototype .tabs/.tab (sliding active pill).
pub fn segmented(ui: &mut Ui, labels: &[String], selected: &mut usize, p: &Palette) -> bool {
    let mut changed = false;
    egui::Frame {
        fill: p.card2,
        stroke: Stroke::new(1.0_f32, p.line_soft),
        corner_radius: CornerRadius::same(8),
        inner_margin: Margin::symmetric(3, 3),
        ..Default::default()
    }
    .show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (i, label) in labels.iter().enumerate() {
                let w = 14.0 * 0.0 + label.chars().count() as f32 * 12.5 + 22.0;
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(w.max(56.0), 26.0), Sense::click());
                let active = *selected == i;
                let t = ui.ctx().animate_bool_with_time(resp.id.with("tab"), active || resp.hovered(), 0.15);
                let bg = if active { crate::theme::mix(p.card2, p.accent, 0.14) } else if resp.hovered() { rgba_tint(p.hover, 120) } else { Color32::TRANSPARENT };
                let _ = t;
                ui.painter().rect_filled(rect, 6.0, bg);
                if active {
                    ui.painter().rect_stroke(rect, 6.0, Stroke::new(1.0_f32, rgba_tint(p.border, 160)), StrokeKind::Inside);
                }
                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, label, FontId::proportional(12.0), if active { p.text } else { p.sub });
                if resp.clicked() && *selected != i {
                    *selected = i;
                    changed = true;
                }
            }
        });
    });
    changed
}

/// Miniature app window preview card for theme picker in Settings.
pub fn theme_preview_card(ui: &mut Ui, kind: crate::theme::ThemeKind, selected: bool, p: &Palette, width: f32) -> bool {
    let pal = kind.palette();
    let w = width.max(120.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 158.0), Sense::click());
    let t = ui.ctx().animate_bool_with_time(resp.id.with("sel"), selected || resp.hovered(), 0.16);
    let bg = mix(p.card2, p.card, t * 0.4);
    let border = if selected { p.accent } else { mix(p.border, p.t3, t) };
    ui.painter().rect_filled(rect, 10.0, bg);
    ui.painter().rect_stroke(rect, 10.0, Stroke::new(if selected { 1.8_f32 } else { 1.0_f32 }, border), StrokeKind::Inside);

    // Mini window mockup drawn with real palette
    let win = Rect::from_min_max(rect.min + Vec2::new(14.0, 12.0), Pos2::new(rect.right() - 14.0, rect.top() + 104.0));
    ui.painter().rect_filled(win, 7.0, pal.bg);
    ui.painter().rect_stroke(win, 7.0, Stroke::new(1.0_f32, pal.border), StrokeKind::Inside);
    // Topbar strip
    let bar = Rect::from_min_max(win.min, Pos2::new(win.right(), win.top() + 16.0));
    ui.painter().rect_filled(bar, CornerRadius { nw: 7, ne: 7, sw: 0, se: 0 }, pal.topbar);
    ui.painter().rect_filled(Rect::from_min_size(Pos2::new(bar.left() + 8.0, bar.top() + 5.0), Vec2::new(28.0, 5.0)), 2.5, pal.card2);
    ui.painter().rect_filled(Rect::from_min_size(Pos2::new(bar.right() - 34.0, bar.top() + 5.0), Vec2::new(9.0, 9.0)), 2.0, pal.accent);
    // Sidebar
    let side = Rect::from_min_max(Pos2::new(win.left(), win.top() + 16.0), Pos2::new(win.left() + 44.0, win.bottom()));
    ui.painter().rect_filled(side, CornerRadius { nw: 0, ne: 0, sw: 7, se: 0 }, pal.side);
    ui.painter().rect_filled(Rect::from_min_size(Pos2::new(side.left() + 5.0, side.top() + 8.0), Vec2::new(34.0, 10.0)), 4.0, pal.accent_soft);
    ui.painter().rect_filled(Rect::from_min_size(Pos2::new(side.left() + 9.0, side.top() + 11.5), Vec2::new(18.0, 3.0)), 1.5, pal.accent);
    // Content cards inside mockup（按卡片实际宽度伸缩，三列主题卡也保持铺满）
    let content_left = win.left() + 52.0;
    let content_right = win.right() - 10.0;
    let mini_gap = 8.0;
    let mini_w = ((content_right - content_left - mini_gap) / 2.0).max(60.0);
    for row in 0..2 {
        for col in 0..2 {
            let cx = content_left + col as f32 * (mini_w + mini_gap);
            let cy = win.top() + 26.0 + row as f32 * 28.0;
            let cr = Rect::from_min_size(Pos2::new(cx, cy), Vec2::new(mini_w, 22.0));
            ui.painter().rect_filled(cr, 4.0, pal.panel);
            ui.painter().rect_stroke(cr, 4.0, Stroke::new(1.0_f32, pal.line_soft), StrokeKind::Inside);
            ui.painter().rect_filled(Rect::from_min_size(Pos2::new(cr.left() + 5.0, cr.top() + 5.0), Vec2::new(24.0, 4.0)), 2.0, pal.text);
            ui.painter().rect_filled(Rect::from_min_size(Pos2::new(cr.left() + 5.0, cr.top() + 12.0), Vec2::new(34.0, 3.5)), 2.0, pal.t3);
            if row == 0 && col == 0 {
                ui.painter().rect_filled(Rect::from_min_size(Pos2::new(cr.right() - 18.0, cr.top() + 6.0), Vec2::new(13.0, 9.0)), 4.5, pal.accent);
            }
        }
    }

    // Label row under mockup
    ui.painter().text(Pos2::new(rect.left() + 14.0, rect.top() + 122.0), egui::Align2::LEFT_CENTER, kind.label(), FontId::proportional(14.5), p.text);
    let desc = match kind {
        crate::theme::ThemeKind::City => "默认 · 紫夜底色 + 品红青蓝霓虹",
        crate::theme::ThemeKind::Dark => "深灰面板 + 暖橙强调，沉稳低调",
        crate::theme::ThemeKind::Light => "清爽高对比，白天强光下易读",
    };
    ui.painter().text(Pos2::new(rect.left() + 14.0, rect.top() + 143.0), egui::Align2::LEFT_CENTER, desc, FontId::proportional(11.0), p.sub);
    if selected {
        let badge = Rect::from_min_size(Pos2::new(rect.right() - 58.0, rect.top() + 115.0), Vec2::new(46.0, 16.0));
        ui.painter().rect_filled(badge, 5.0, p.accent_soft);
        ui.painter().text(badge.center(), egui::Align2::CENTER_CENTER, "当前", FontId::proportional(10.5), p.accent);
    }
    resp.clicked()
}
