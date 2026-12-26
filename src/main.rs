#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use oxicode::app::OxiApp;
use std::sync::Arc;

fn main() -> eframe::Result<()> {
    // `OxiCode mcp` serves the API client to the IDE's agent over stdio; the
    // same executable is the MCP server Kilo is configured to launch.
    if std::env::args().nth(1).as_deref() == Some("mcp") {
        oxicode::mcp::serve();
        return Ok(());
    }
    let settings = oxicode::config::Settings::load();
    let (w, h) = settings
        .window
        .map(|(w, h)| (w.clamp(1000.0, 1600.0), h.clamp(620.0, 900.0)))
        .unwrap_or((1280.0, 760.0));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("OxiCode")
            // One chrome row of our own, the way VS Code draws its title bar:
            // the OS frame only contributed a second row.
            .with_decorations(false)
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

/// The brand mark from the shipped PNG, so the taskbar, alt-tab and the mark
/// inside the window are the same artwork.
fn window_icon() -> egui::IconData {
    let image = image::load_from_memory(oxicode::brand::MARK_PNG)
        .expect("the brand mark is a PNG")
        .to_rgba8();
    egui::IconData {
        rgba: image.as_raw().clone(),
        width: image.width(),
        height: image.height(),
    }
}
