#![windows_subsystem = "windows"]

mod actions;
mod app;
mod icons;
mod kerosene_official;
mod isolation;
mod isolation_ui;
mod models;
mod mod_center;
mod mod_center_ui;
mod mod_sources;
mod patch_notes;
mod sponsor;
mod mod_uninstall;
mod scanner;
mod theme;
mod updater;
mod views;
mod views_pages;
mod widgets;

fn main() {
    let icon = icons::load_window_icon();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("CityKit")
            .with_decorations(false)
            .with_taskbar(true)
            .with_resizable(true)
            .with_inner_size([1360.0, 880.0])
            .with_min_inner_size([1060.0, 700.0])
            .with_icon(icon),
        multisampling: 0,
        ..Default::default()
    };
    let _ = eframe::run_native(
        "CityKit",
        options,
        Box::new(|cc| Ok(Box::new(app::CityKitApp::new(cc)))),
    );
}
