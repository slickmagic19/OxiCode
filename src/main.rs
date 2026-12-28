#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use oxicode::app::OxiApp;
use oxicode::cli::Launch;
use std::sync::Arc;

fn main() -> eframe::Result<()> {
    // Command-line switches are answered before any window is created:
    // `--help`/`--version` print and exit, `mcp` serves the API client to the
    // IDE's agent over stdio, and everything else boots the editor (whose
    // startup reads the same arguments to pick a workspace and file).
    match oxicode::cli::parse_args(std::env::args().skip(1)) {
        Launch::Mcp => {
            oxicode::mcp::serve();
            return Ok(());
        }
        Launch::Help => {
            print_to_console(&oxicode::cli::help_text());
            return Ok(());
        }
        Launch::Version => {
            print_to_console(&oxicode::cli::version_text());
            return Ok(());
        }
        Launch::Editor(_) => {}
    }
    oxicode::logging::init();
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

/// Write to stdout, joining the parent console first on Windows. The release
/// build is a GUI-subsystem binary, so without `AttachConsole` its output
/// would vanish when run from cmd or PowerShell.
fn print_to_console(text: &str) {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn AttachConsole(process_id: u32) -> i32;
        }
        // ATTACH_PARENT_PROCESS; fails harmlessly when there is no console
        // or stdout is already redirected to a pipe or file.
        unsafe {
            AttachConsole(u32::MAX);
        }
    }
    println!("{text}");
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
