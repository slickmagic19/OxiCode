//! Diagnostics & Logs settings section: where the log lives, its last 40
//! lines, a button to open the logs folder and one to export a redacted
//! diagnostics bundle for bug reports.

use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use egui::{CornerRadius, RichText, Stroke, Ui};

use crate::logging;
use crate::theme::{self, Theme};

const PREVIEW_LINES: usize = 40;
const CACHE_TTL: Duration = Duration::from_secs(2);

struct Preview {
    path: std::path::PathBuf,
    lines: Vec<String>,
    fetched: Instant,
}

static PREVIEW: Mutex<Option<Preview>> = Mutex::new(None);
static STATUS: Mutex<Option<(String, bool)>> = Mutex::new(None);

fn cached_tail(force: bool) -> Vec<String> {
    let path = logging::current_log_path();
    let mut guard = PREVIEW.lock().unwrap_or_else(|e| e.into_inner());
    let stale = force
        || guard
            .as_ref()
            .is_none_or(|p| p.path != path || p.fetched.elapsed() > CACHE_TTL);
    if stale {
        let lines = logging::tail_lines(PREVIEW_LINES);
        *guard = Some(Preview {
            path,
            lines,
            fetched: Instant::now(),
        });
    }
    guard.as_ref().map(|p| p.lines.clone()).unwrap_or_default()
}

fn set_status(text: impl Into<String>, error: bool) {
    let mut guard = STATUS.lock().unwrap_or_else(|e| e.into_inner());
    *guard = Some((text.into(), error));
}

fn status() -> Option<(String, bool)> {
    STATUS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Open a folder in the system file manager.
pub fn open_folder(path: &Path) {
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("explorer").arg(path).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(path).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
}

/// Open the file manager with `path` selected.
pub fn reveal_file(path: &Path) {
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("explorer")
            .arg(format!("/select,{}", path.display()))
            .spawn();
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Some(parent) = path.parent() {
            open_folder(parent);
        }
    }
}

pub fn show(ui: &mut Ui, theme: &Theme) {
    let log_dir = logging::log_dir();
    let log_path = logging::current_log_path();
    let lines = cached_tail(false);
    let mut refresh = false;
    let mut open_logs = false;
    let mut export = false;

    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.add_space(20.0);
        ui.vertical(|ui| {
            let width = (ui.available_width() - 24.0).max(120.0);
            ui.set_width(width);
            ui.label(
                RichText::new("Log file")
                    .font(theme::ui_medium(13.0))
                    .color(theme.text),
            );
            ui.add_space(2.0);
            ui.add(
                egui::Label::new(
                    RichText::new(log_path.display().to_string())
                        .font(theme::mono_font(11.5))
                        .color(theme.text_dim),
                )
                .truncate(),
            );
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.spacing_mut().item_spacing.y = 6.0;
                if crate::ui::secondary_button(ui, "Open Logs Folder", theme).clicked() {
                    open_logs = true;
                }
                if crate::ui::secondary_button(ui, "Export Diagnostics", theme).clicked() {
                    export = true;
                }
                if crate::ui::ghost_button(ui, "Refresh", theme).clicked() {
                    refresh = true;
                }
            });
            if let Some((text, is_error)) = status() {
                ui.add_space(6.0);
                let color = if is_error { theme.red } else { theme.text_dim };
                ui.add(
                    egui::Label::new(RichText::new(text).font(theme::ui_font(11.5)).color(color))
                        .truncate(),
                );
            }
            ui.add_space(10.0);
            ui.label(
                RichText::new(format!("Recent log lines (last {PREVIEW_LINES})"))
                    .font(theme::ui_medium(12.5))
                    .color(theme.text),
            );
            ui.add_space(4.0);
            egui::Frame::new()
                .fill(theme.panel_soft)
                .stroke(Stroke::new(1.0, theme.border_soft))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width((width - 22.0).max(80.0));
                    ui.spacing_mut().item_spacing.y = 2.0;
                    if lines.is_empty() {
                        ui.label(
                            RichText::new("No log entries yet.")
                                .font(theme::ui_font(12.0))
                                .color(theme.text_faint),
                        );
                    } else {
                        for line in &lines {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(line)
                                        .font(theme::mono_font(11.0))
                                        .color(theme.text_dim),
                                )
                                .truncate(),
                            );
                        }
                    }
                });
        });
    });

    if open_logs {
        match logging::ensure_log_dir() {
            Some(dir) => {
                open_folder(&dir);
                set_status(format!("Opened {}", dir.display()), false);
            }
            None => set_status(format!("Could not create {}", log_dir.display()), true),
        }
    }
    if export {
        match logging::export_diagnostics() {
            Ok(path) => {
                reveal_file(&path);
                set_status(format!("Exported {}", path.display()), false);
            }
            Err(e) => set_status(format!("Export failed: {e}"), true),
        }
    }
    if refresh {
        let _ = cached_tail(true);
    }
}
