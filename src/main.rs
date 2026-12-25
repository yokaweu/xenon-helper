// В релизной сборке не показываем консольное окно.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod apps;
mod backup;
mod cleanup;
mod explorer;
mod faceit;
mod hardware;
mod logo_raster;
mod startup;
mod system;
mod theme;
mod tweaks;
mod widgets;

use eframe::egui;
use std::sync::Arc;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Xenon Helper")
            .with_inner_size([1200.0, 820.0])
            .with_min_inner_size([860.0, 560.0])
            // Своя шапка окна: так тёмная и светлая темы выглядят цельно.
            .with_decorations(false)
            .with_icon(Arc::new(widgets::window_icon())),
        centered: true,
        ..Default::default()
    };

    eframe::run_native(
        "Xenon Helper",
        options,
        Box::new(|cc| Ok(Box::new(app::XenonApp::new(cc)))),
    )
}
