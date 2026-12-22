use crate::config::Settings;
use crate::icons::{self, Icon};
use crate::theme::{self, space, Theme};
use crate::util::middle_ellipsis;
use egui::{vec2, CornerRadius, RichText, Sense, Stroke, Ui};
use std::path::PathBuf;

pub enum WelcomeAction {
    OpenFolder,
    OpenRecent(PathBuf),
    OpenSettings,
    OpenPalette,
}

pub fn show(
    ui: &mut Ui,
    settings: &Settings,
    theme: &Theme,
    has_workspace: bool,
) -> Option<WelcomeAction> {
    let mut action = None;
    let full = ui.available_rect_before_wrap();
    ui.allocate_ui(full.size(), |ui| {
        ui.vertical_centered(|ui| {
            let top = ((full.height() - 430.0) * 0.5).clamp(24.0, 120.0);
            ui.add_space(top);

            let (rect, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
            icons::logo(ui.painter(), rect, theme.text);
            ui.add_space(space::L);
            ui.label(
                RichText::new("OxiCode")
                    .font(theme::ui_medium(25.0))
                    .color(theme.text),
            );
            ui.add_space(space::XS);
            ui.label(
                RichText::new("A fast, native editor with Kilo Code agents")
                    .size(12.5)
                    .color(theme.text_faint),
            );
            ui.add_space(space::XL);

            if !has_workspace {
                ui.label(
                    RichText::new("Open a folder to get started")
                        .size(13.0)
                        .color(theme.text_dim),
                );
                ui.add_space(space::M);
            }

            let label = if has_workspace {
                "Open a file"
            } else {
                "Open Folder"
            };
            let btn = crate::ui::primary_button(ui, label, Some(Icon::Folder), theme);
            if btn.clicked() {
                action = if has_workspace {
                    Some(WelcomeAction::OpenPalette)
                } else {
                    Some(WelcomeAction::OpenFolder)
                };
            }
            ui.add_space(space::S);
            ui.horizontal(|ui| {
                let total_w = 230.0;
                ui.add_space(((ui.available_width() - total_w) * 0.5).max(0.0));
                ui.spacing_mut().item_spacing.x = space::M;
                if crate::ui::ghost_button(ui, "Quick open", theme).clicked() {
                    action = Some(WelcomeAction::OpenPalette);
                }
                ui.label(RichText::new("·").size(11.0).color(theme.text_disabled));
                if crate::ui::ghost_button(ui, "Settings", theme).clicked() {
                    action = Some(WelcomeAction::OpenSettings);
                }
            });
            if has_workspace {
                ui.add_space(space::L);
                if crate::ui::ghost_button(ui, "Open a different folder", theme).clicked() {
                    action = Some(WelcomeAction::OpenFolder);
                }
            }

            if !settings.recent_folders.is_empty() {
                ui.add_space(space::XL);
                crate::ui::section_label(ui, "Recent folders", theme);
                ui.add_space(space::S);
                let row_w = 360.0f32.min(full.width() - 48.0);
                for recent in settings.recent_folders.iter().take(5) {
                    let path = PathBuf::from(recent);
                    if !path.is_dir() {
                        continue;
                    }
                    let label = path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| recent.clone());
                    let (rect, resp) = ui.allocate_exact_size(vec2(row_w, 40.0), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(
                            rect,
                            CornerRadius::same(space::RADIUS_M),
                            theme.surface,
                        );
                    }
                    icons::paint(
                        ui.painter(),
                        egui::Rect::from_min_size(
                            rect.min + vec2(space::M, 12.0),
                            vec2(16.0, 16.0),
                        ),
                        Icon::Folder,
                        theme.text_faint,
                        1.2,
                    );
                    ui.painter().text(
                        rect.min + vec2(space::XL + space::M, 6.0),
                        egui::Align2::LEFT_TOP,
                        middle_ellipsis(&label, 30),
                        theme::ui_medium(12.5),
                        theme.text_dim,
                    );
                    ui.painter().text(
                        rect.min + vec2(space::XL + space::M, 22.0),
                        egui::Align2::LEFT_TOP,
                        middle_ellipsis(recent, 46),
                        theme::ui_font(10.0),
                        theme.text_faint,
                    );
                    if resp.clicked() {
                        action = Some(WelcomeAction::OpenRecent(path));
                    }
                }
            }

            ui.add_space(space::XL);
            let show_agent = full.width() >= 470.0;
            let total = if show_agent { 380.0 } else { 252.0 };
            ui.horizontal(|ui| {
                ui.add_space(((ui.available_width() - total) * 0.5).max(0.0));
                shortcut(ui, "Ctrl+P", "files", theme);
                shortcut(ui, "Ctrl+Shift+P", "commands", theme);
                if show_agent {
                    shortcut(ui, "Ctrl+`", "agent", theme);
                }
            });
            ui.add_space(space::XL);
            ui.label(
                RichText::new("Kilo Code runs locally · no account relay")
                    .size(10.5)
                    .color(theme.text_disabled),
            );
        });
    });
    action
}

fn shortcut(ui: &mut Ui, key: &str, label: &str, theme: &Theme) {
    ui.horizontal(|ui| {
        egui::Frame::new()
            .fill(theme.surface)
            .stroke(Stroke::new(1.0, theme.border))
            .corner_radius(CornerRadius::same(5))
            .inner_margin(egui::Margin::symmetric(6, 2))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(key)
                        .size(9.5)
                        .color(theme.text_faint)
                        .monospace(),
                );
            });
        ui.add_space(2.0);
        ui.label(RichText::new(label).size(10.0).color(theme.text_faint));
        ui.add_space(space::M);
    });
}
