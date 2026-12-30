use crate::app::CityKitApp;
use crate::{actions, widgets};
use eframe::egui;
use egui::RichText;

pub fn draw_sponsor_modal(ctx: &egui::Context, app: &mut CityKitApp) {
    if !app.sponsor_open { return; }
    let p = app.pal();
    let mut close_btn = false;
    let mut open_bili = false;

    let close = crate::views_pages::modal_shell(
        ctx,
        "modal-citykit-sponsor",
        "支持 CityKit",
        450.0,
        &p,
        |ui| {
            ui.add(egui::Label::new(RichText::new("CityKit 免费开源，所有功能都没有门槛。如果你愿意支持作者继续维护与更新，欢迎来 B 站给我充电或点个关注；不赞助也完全不影响任何功能。").size(12.5).color(p.text)).wrap());
            ui.add_space(10.0);

            egui::Frame::new()
                .fill(p.card)
                .stroke(egui::Stroke::new(1.0_f32, p.border))
                .corner_radius(egui::CornerRadius::same(10))
                .inner_margin(egui::Margin::symmetric(14, 12))
                .show(ui, |ui| {
                    ui.label(RichText::new("B 站充电 / 关注支持").size(13.5).strong().color(p.text));
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(RichText::new("通过 B 站平台完成支付，实名与收款账户只跟平台核验，不会在页面或付款信息中暴露给粉丝。").size(11.5).color(p.sub)).wrap());
                    ui.add_space(10.0);
                    if widgets::primary_button(ui, "前往 B 站主页充电：渴口可乐 ↗", &p, true).clicked() { open_bili = true; }
                });
        },
        |ui| {
            if widgets::primary_button(ui, "关闭", &p, true).clicked() { close_btn = true; }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.label(RichText::new("自愿支持 · 感谢你的认可").size(11.5).color(p.t3));
            });
        },
    );

    if open_bili { actions::open_url("https://space.bilibili.com/192426856"); }
    if close || close_btn { app.sponsor_open = false; }
}
