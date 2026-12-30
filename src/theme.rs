use egui::style::{WidgetVisuals, Widgets};
use egui::{Color32, CornerRadius, FontId, Stroke, TextStyle, Visuals};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ThemeKind {
    City,  // 都市（低饱和暮紫玫瑰 + 雾青）
    Dark,  // 深色（原型蓝灰深底 + 日落橙强调，非棕色）
    Light, // 浅色（参考 MenyooDX12Installer 晴空）
}

impl ThemeKind {
    pub fn label(&self) -> &'static str {
        match self {
            ThemeKind::City => "都市",
            ThemeKind::Dark => "深色",
            ThemeKind::Light => "浅色",
        }
    }
    pub fn next(&self) -> Self {
        match self {
            ThemeKind::City => ThemeKind::Dark,
            ThemeKind::Dark => ThemeKind::Light,
            ThemeKind::Light => ThemeKind::City,
        }
    }
    pub fn palette(&self) -> Palette {
        match self {
            ThemeKind::City => Palette {
                // 低饱和暮紫玫瑰：压低霓虹粉/电光青饱和度，柔色状态底
                bg: hex("#12101c"),
                side: hex("#161224"),
                topbar: hex("#161224"),
                panel: hex("#1b172b"),
                card: hex("#211b33"),
                card2: hex("#29223e"),
                hover: hex("#312947"),
                border: hex("#342c4c"),
                line_soft: hex("#272038"),
                text: hex("#ece8f3"),
                sub: hex("#b4abc8"),
                t3: hex("#847b9c"),
                accent: hex("#d16b8f"),
                accent_h: hex("#d7809f"),
                accent2: hex("#d7809f"),
                accent_soft: mix(hex("#12101c"), hex("#d16b8f"), 0.15),
                info: hex("#56aec0"),
                info_soft: mix(hex("#12101c"), hex("#56aec0"), 0.15),
                ok: hex("#5ec795"),
                ok_soft: mix(hex("#12101c"), hex("#5ec795"), 0.13),
                warn: hex("#d6a857"),
                warn_soft: mix(hex("#12101c"), hex("#d6a857"), 0.13),
                danger: hex("#dd6c7e"),
                danger_soft: mix(hex("#12101c"), hex("#dd6c7e"), 0.14),
                button_text: hex("#1d0f1a"),
                is_light: false,
            },
            ThemeKind::Dark => Palette {
                bg: hex("#131822"),
                side: hex("#171d28"),
                topbar: hex("#171d28"),
                panel: hex("#1b222e"),
                card: hex("#202835"),
                card2: hex("#27303e"),
                hover: hex("#2d3847"),
                border: hex("#2e3948"),
                line_soft: hex("#252e3b"),
                text: hex("#dde3ed"),
                sub: hex("#98a5b8"),
                t3: hex("#707e92"),
                accent: hex("#d28f6b"),
                accent_h: hex("#da9f80"),
                accent2: hex("#da9f80"),
                accent_soft: mix(hex("#131822"), hex("#d28f6b"), 0.13),
                info: hex("#6f9fc2"),
                info_soft: mix(hex("#131822"), hex("#6f9fc2"), 0.13),
                ok: hex("#6ab38e"),
                ok_soft: mix(hex("#131822"), hex("#6ab38e"), 0.12),
                warn: hex("#c8a261"),
                warn_soft: mix(hex("#131822"), hex("#c8a261"), 0.12),
                danger: hex("#cc7874"),
                danger_soft: mix(hex("#131822"), hex("#cc7874"), 0.12),
                button_text: hex("#1c120c"),
                is_light: false,
            },
            ThemeKind::Light => Palette {
                bg: hex("#eceff3"),
                side: hex("#eef1f5"),
                topbar: hex("#f8f9fb"),
                panel: hex("#f8f9fb"),
                card: hex("#f8f9fb"),
                card2: hex("#f0f3f7"),
                hover: hex("#e6ecf4"),
                border: hex("#d7dfe9"),
                line_soft: hex("#e4eaf2"),
                text: hex("#263240"),
                sub: hex("#5c6a7b"),
                t3: hex("#8592a2"),
                accent: hex("#4176b8"),
                accent_h: hex("#5d8ec7"),
                accent2: hex("#5d8ec7"),
                accent_soft: mix(hex("#eceff3"), hex("#4176b8"), 0.09),
                info: hex("#3a6fa8"),
                info_soft: mix(hex("#eceff3"), hex("#4176b8"), 0.09),
                ok: hex("#2e8568"),
                ok_soft: mix(hex("#eceff3"), hex("#2e8568"), 0.10),
                warn: hex("#9a6726"),
                warn_soft: mix(hex("#eceff3"), hex("#c89a4b"), 0.14),
                danger: hex("#c45154"),
                danger_soft: mix(hex("#eceff3"), hex("#c45154"), 0.10),
                button_text: hex("#ffffff"),
                is_light: true,
            },
        }
    }
}

pub fn hex(s: &str) -> Color32 {
    Color32::from_hex(s).unwrap_or(Color32::WHITE)
}

pub fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// Simple linear RGBA interpolation (good for our opaque theme fields).
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_unmultiplied(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()), f(a.a(), b.a()))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub bg: Color32,
    pub side: Color32,
    pub topbar: Color32,
    pub panel: Color32,
    pub card: Color32,
    pub card2: Color32,
    pub hover: Color32,
    pub border: Color32,
    pub line_soft: Color32,
    pub text: Color32,
    pub sub: Color32,
    pub t3: Color32,
    pub accent: Color32,
    pub accent_h: Color32,
    pub accent2: Color32,
    pub accent_soft: Color32,
    pub info: Color32,
    pub info_soft: Color32,
    pub ok: Color32,
    pub ok_soft: Color32,
    pub warn: Color32,
    pub warn_soft: Color32,
    pub danger: Color32,
    pub danger_soft: Color32,
    pub button_text: Color32,
    pub is_light: bool,
}

impl Palette {
    pub fn lerp(&self, other: &Palette, t: f32) -> Palette {
        Palette {
            bg: mix(self.bg, other.bg, t),
            side: mix(self.side, other.side, t),
            topbar: mix(self.topbar, other.topbar, t),
            panel: mix(self.panel, other.panel, t),
            card: mix(self.card, other.card, t),
            card2: mix(self.card2, other.card2, t),
            hover: mix(self.hover, other.hover, t),
            border: mix(self.border, other.border, t),
            line_soft: mix(self.line_soft, other.line_soft, t),
            text: mix(self.text, other.text, t),
            sub: mix(self.sub, other.sub, t),
            t3: mix(self.t3, other.t3, t),
            accent: mix(self.accent, other.accent, t),
            accent_h: mix(self.accent_h, other.accent_h, t),
            accent2: mix(self.accent2, other.accent2, t),
            accent_soft: mix(self.accent_soft, other.accent_soft, t),
            info: mix(self.info, other.info, t),
            info_soft: mix(self.info_soft, other.info_soft, t),
            ok: mix(self.ok, other.ok, t),
            ok_soft: mix(self.ok_soft, other.ok_soft, t),
            warn: mix(self.warn, other.warn, t),
            warn_soft: mix(self.warn_soft, other.warn_soft, t),
            danger: mix(self.danger, other.danger, t),
            danger_soft: mix(self.danger_soft, other.danger_soft, t),
            button_text: mix(self.button_text, other.button_text, t),
            is_light: if t < 0.5 { self.is_light } else { other.is_light },
        }
    }
}

pub fn apply_theme_palette(ctx: &egui::Context, p: &Palette, light_mode: bool) {
    let wv = |weak: Color32, border_c: Color32, fg: Color32| WidgetVisuals {
        bg_fill: weak,
        weak_bg_fill: weak,
        bg_stroke: Stroke::new(1.0_f32, border_c),
        corner_radius: CornerRadius::same(7),
        fg_stroke: Stroke::new(1.0_f32, fg),
        expansion: 1.0,
    };
    let mut visuals = if !p.is_light && !light_mode { Visuals::dark() } else if p.is_light { Visuals::light() } else { Visuals::dark() };
    visuals.dark_mode = !light_mode;
    visuals.override_text_color = Some(p.text);
    visuals.panel_fill = p.bg;
    visuals.window_fill = p.panel;
    visuals.faint_bg_color = p.card;
    visuals.extreme_bg_color = p.card2;
    visuals.hyperlink_color = p.info;
    visuals.selection.bg_fill = p.accent_soft;
    visuals.selection.stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets = Widgets {
        noninteractive: wv(Color32::TRANSPARENT, Color32::TRANSPARENT, p.sub),
        inactive: wv(p.card, p.border, p.text),
        hovered: wv(p.hover, p.t3, p.text),
        active: wv(p.accent, p.accent, p.button_text),
        open: wv(p.card, p.accent, p.text),
    };
    // egui 0.31 内部同时保存 dark_style 与 light_style 两个样式槽；默认 theme_preference = System
    // 同时同步 dark_style 与 light_style 两个样式槽，使任意槽被读取时都是当前调色板样式。
    ctx.set_theme(if light_mode { egui::ThemePreference::Light } else { egui::ThemePreference::Dark });
    let mut full_style = (*ctx.style()).clone();
    full_style.visuals = visuals;
    full_style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    full_style.spacing.button_padding = egui::vec2(10.0, 5.0);
    full_style.text_styles.insert(TextStyle::Heading, FontId::proportional(19.0));
    full_style.text_styles.insert(TextStyle::Body, FontId::proportional(13.0));
    full_style.text_styles.insert(TextStyle::Button, FontId::proportional(12.5));
    full_style.text_styles.insert(TextStyle::Small, FontId::proportional(11.5));
    full_style.text_styles.insert(TextStyle::Monospace, FontId::monospace(12.0));
    ctx.set_style_of(egui::Theme::Dark, full_style.clone());
    ctx.set_style_of(egui::Theme::Light, full_style);
}


#[cfg(test)]
mod palette_tests {
    use super::{hex, mix, ThemeKind};

    fn hsv_sat(c: egui::Color32) -> f32 {
        let mx = c.r().max(c.g()).max(c.b()) as f32;
        let mn = c.r().min(c.g()).min(c.b()) as f32;
        if mx == 0.0 { 0.0 } else { (mx - mn) / mx }
    }

    #[test]
    fn city_accent_is_low_saturation_rose_not_neon() {
        let p = ThemeKind::City.palette();
        assert_eq!(p.accent, hex("#d16b8f"));
        assert!(hsv_sat(p.accent) < 0.55, "city accent saturation should be muted, got {}", hsv_sat(p.accent));
        assert!(hsv_sat(p.info) < 0.65, "city info cyan should be muted");
    }

    #[test]
    fn light_palette_muted_sky_mist_matches_expected() {
        let p = ThemeKind::Light.palette();
        assert_eq!(p.bg, hex("#eceff3"));
        assert_eq!(p.accent, hex("#4176b8"));
        assert_eq!(p.button_text, hex("#ffffff"));
        assert_eq!(p.accent_soft, mix(hex("#eceff3"), hex("#4176b8"), 0.09));
    }

    #[test]
    fn dark_soft_backgrounds_are_opaque_not_alpha_boosted() {
        for k in [ThemeKind::City, ThemeKind::Dark] {
            let pal = k.palette();
            assert_eq!(pal.accent_soft.a(), 255);
            assert_eq!(pal.info_soft.a(), 255);
        }
    }

    fn srgb_lin(u: u8) -> f32 {
        let v = u as f32 / 255.0;
        if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    }
    fn lum(c: egui::Color32) -> f32 { 0.2126 * srgb_lin(c.r()) + 0.7152 * srgb_lin(c.g()) + 0.0722 * srgb_lin(c.b()) }
    fn contrast(a: egui::Color32, b: egui::Color32) -> f32 {
        let l1 = lum(a).max(lum(b)); let l2 = lum(a).min(lum(b));
        (l1 + 0.05) / (l2 + 0.05)
    }

    #[test]
    fn all_button_text_contrast_passes_wcag_aa() {
        for k in [ThemeKind::City, ThemeKind::Dark, ThemeKind::Light] {
            let p = k.palette();
            let cr = contrast(p.button_text, p.accent);
            assert!(cr >= 4.5, "{:?} button contrast too low: {cr:.2}", k);
            assert!(contrast(p.text, p.card) >= 4.5, "{:?} body text on card < 4.5", k);
            assert!(contrast(p.sub, p.card) >= 4.5, "{:?} secondary text on card < 4.5", k);
        }
    }

    #[test]
    fn dark_bg_is_not_brown() {
        let p = ThemeKind::Dark.palette();
        assert!(p.bg.b() > p.bg.r());
    }
}
