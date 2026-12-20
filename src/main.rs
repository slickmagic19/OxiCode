#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use oxicode::app::OxiApp;
use std::sync::Arc;

fn main() -> eframe::Result<()> {
    let settings = oxicode::config::Settings::load();
    let (w, h) = settings
        .window
        .map(|(w, h)| (w.clamp(1000.0, 1600.0), h.clamp(620.0, 900.0)))
        .unwrap_or((1280.0, 760.0));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("OxiCode")
            .with_inner_size([w, h])
            .with_maximized(settings.maximized)
            .with_position([70.0, 36.0])
            .with_min_inner_size([1000.0, 620.0])
            .with_app_id("ai.oxicode.editor")
            .with_icon(Arc::new(window_icon())),
        ..Default::default()
    };
    eframe::run_native(
        "OxiCode",
        options,
        Box::new(|cc| Ok(Box::new(OxiApp::new(cc)))),
    )
}

/// The brand mark, rasterised at 256 px so Windows can scale it for the
/// taskbar and the alt-tab switcher without it going soft.
fn window_icon() -> egui::IconData {
    let (w, h, rgba) = oxicode::brand::icon_rgba(256);
    egui::IconData {
        rgba,
        width: w,
        height: h,
    }
}
