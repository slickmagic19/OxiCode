//! File History modal: lists the local snapshots recorded before each save of
//! a file, previews the selected version and restores it.

use std::path::PathBuf;

use egui::{pos2, vec2, Color32, CornerRadius, Key, Margin, RichText, Sense, Stroke, Ui, Vec2};

use crate::history::{self, Version};
use crate::icons::{self, Icon};
use crate::theme::{self, Theme};

#[derive(Default)]
pub struct HistoryState {
    pub open: bool,
    pub path: Option<PathBuf>,
    pub versions: Vec<Version>,
    pub selected: usize,
    pub preview: Option<String>,
    pub preview_file: String,
    pub message: Option<(String, bool)>,
}

impl HistoryState {
    /// Open the modal for `path` and load its recorded versions (newest first).
    pub fn open(&mut self, path: PathBuf) {
        self.versions = history::list(&path);
        self.path = Some(path);
        self.selected = 0;
        self.preview = None;
        self.preview_file.clear();
        self.message = None;
        self.open = true;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.preview = None;
        self.preview_file.clear();
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum HistoryOutcome {
    Restored {
        path: PathBuf,
        content: String,
        file: String,
    },
}

pub fn show(
    ctx: &egui::Context,
    state: &mut HistoryState,
    theme: &Theme,
) -> Option<HistoryOutcome> {
    if !state.open {
        return None;
    }
    let Some(path) = state.path.clone() else {
        state.open = false;
        return None;
    };
    let screen = ctx.content_rect();
    let outer_w = 760.0f32.min(screen.width() - 32.0).max(320.0);
    let outer_h = 480.0f32.min(screen.height() - 64.0).max(300.0);
    let inner_w = outer_w - 2.0 * theme::space::L;
    let inner_h = outer_h - 2.0 * theme::space::L;
    let mut close = false;
    let mut restore_clicked = false;

    if state.versions.is_empty() {
        state.selected = 0;
    } else {
        state.selected = state.selected.min(state.versions.len() - 1);
    }
    if let Some(version) = state.versions.get(state.selected) {
        if state.preview_file != version.file {
            state.preview = history::read(&path, &version.file);
            state.preview_file = version.file.clone();
        }
    } else {
        state.preview = None;
        state.preview_file.clear();
    }

    egui::Area::new(egui::Id::unique("history-scrim"))
        .order(crate::ui::SCRIM_ORDER)
        .fixed_pos(pos2(0.0, 0.0))
        .interactable(true)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter()
                .rect_filled(rect, 0.0, Color32::from_black_alpha(150));
            if resp.clicked() {
                close = true;
            }
        });

    egui::Area::new(egui::Id::unique("history-modal"))
        .order(crate::ui::MODAL_ORDER)
        .fixed_pos(pos2(
            screen.center().x - outer_w / 2.0,
            screen.center().y - outer_h / 2.0,
        ))
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme.surface)
                .stroke(Stroke::new(1.0, theme.border_strong))
                .corner_radius(CornerRadius::same(theme::space::RADIUS_L))
                .inner_margin(Margin::same(theme::space::L as i8))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 18],
                    blur: 44,
                    spread: 0,
                    color: Color32::from_black_alpha(190),
                })
                .show(ui, |ui| {
                    ui.set_width(inner_w);
                    ui.set_min_height(inner_h);
                    if ui.input(|i| i.key_pressed(Key::Escape)) {
                        close = true;
                    }

                    ui.horizontal(|ui| {
                        let (irect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                        icons::paint(ui.painter(), irect, Icon::History, theme.text_dim, 1.3);
                        ui.add_space(theme::space::XS);
                        ui.label(
                            RichText::new("File History")
                                .font(theme::ui_medium(14.0))
                                .color(theme.text),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if crate::ui::icon_button(ui, Icon::Close, 26.0, "Close", theme)
                                .clicked()
                            {
                                close = true;
                            }
                            ui.add_space(theme::space::S);
                            ui.label(
                                RichText::new(format!(
                                    "{} version{}",
                                    state.versions.len(),
                                    if state.versions.len() == 1 { "" } else { "s" }
                                ))
                                .size(10.5)
                                .color(theme.text_faint),
                            );
                        });
                    });
                    ui.add_space(theme::space::XS);
                    let file_name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| path.display().to_string());
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("{} · {}", file_name, path.display()))
                                .size(10.5)
                                .color(theme.text_faint),
                        )
                        .truncate(),
                    );
                    ui.add_space(theme::space::M);
                    crate::ui::hline(ui, theme);
                    ui.add_space(theme::space::S);

                    let body_h = (inner_h - 104.0).max(140.0);
                    let list_w = 238.0f32.min(inner_w * 0.38).max(170.0);
                    let preview_w = (inner_w - list_w - theme::space::M).max(160.0);

                    ui.horizontal(|ui| {
                        ui.allocate_ui_with_layout(
                            vec2(list_w, body_h),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                if state.versions.is_empty() {
                                    ui.add_space(theme::space::XL);
                                    ui.label(
                                        RichText::new("No local history yet")
                                            .size(12.0)
                                            .color(theme.text_dim),
                                    );
                                    ui.add_space(theme::space::XS);
                                    ui.label(
                                        RichText::new(
                                            "Versions appear here after the file is saved from the editor.",
                                        )
                                        .size(10.5)
                                        .color(theme.text_faint),
                                    );
                                    return;
                                }
                                crate::ui::vscroll(ui, "history-list")
                                    .max_height(body_h)
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        for (idx, version) in state.versions.iter().enumerate() {
                                            let selected = idx == state.selected;
                                            let label = if idx == 0 {
                                                "Latest".to_string()
                                            } else {
                                                String::new()
                                            };
                                            let resp = version_row(
                                                ui,
                                                list_w,
                                                selected,
                                                theme,
                                                |ui| {
                                                    ui.label(
                                                        RichText::new(history::format_time(
                                                            version.saved_at,
                                                        ))
                                                        .size(11.5)
                                                        .color(theme.text),
                                                    );
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            ui.label(
                                                                RichText::new(history::human_size(
                                                                    version.size,
                                                                ))
                                                                .size(10.0)
                                                                .color(theme.text_faint),
                                                            );
                                                        },
                                                    );
                                                },
                                                &label,
                                            );
                                            if resp.clicked() {
                                                state.selected = idx;
                                                state.message = None;
                                            }
                                        }
                                    });
                            },
                        );
                        ui.add_space(theme::space::M);
                        ui.allocate_ui_with_layout(
                            vec2(preview_w, body_h),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                if let Some(version) = state.versions.get(state.selected) {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(format!(
                                                "Preview · {}",
                                                history::format_time(version.saved_at)
                                            ))
                                            .size(10.5)
                                            .color(theme.text_faint),
                                        );
                                    });
                                    ui.add_space(theme::space::XS);
                                    egui::Frame::new()
                                        .fill(theme.bg)
                                        .stroke(Stroke::new(1.0, theme.border))
                                        .corner_radius(CornerRadius::same(
                                            theme::space::RADIUS_M,
                                        ))
                                        .inner_margin(Margin::same(8))
                                        .show(ui, |ui| {
                                            ui.set_width((preview_w - 16.0).max(80.0));
                                            ui.set_min_height((body_h - 40.0).max(60.0));
                                            crate::ui::vscroll(ui, "history-preview")
                                                .max_height((body_h - 52.0).max(48.0))
                                                .auto_shrink([false, false])
                                                .show(ui, |ui| {
                                                    let text = state
                                                        .preview
                                                        .clone()
                                                        .unwrap_or_else(|| {
                                                            "This version is no longer available."
                                                                .to_string()
                                                        });
                                                    let shown: String = text
                                                        .lines()
                                                        .take(400)
                                                        .collect::<Vec<_>>()
                                                        .join("\n");
                                                    ui.label(
                                                        RichText::new(shown)
                                                            .font(theme::mono_font(11.5))
                                                            .color(theme.text),
                                                    );
                                                });
                                        });
                                } else {
                                    ui.add_space(theme::space::XL);
                                    ui.label(
                                        RichText::new("Nothing to preview")
                                            .size(11.5)
                                            .color(theme.text_faint),
                                    );
                                }
                            },
                        );
                    });

                    ui.add_space(theme::space::S);
                    crate::ui::hline(ui, theme);
                    ui.add_space(theme::space::S);
                    ui.horizontal(|ui| {
                        if let Some((text, is_err)) = state.message.clone() {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(text)
                                        .size(11.0)
                                        .color(if is_err { theme.red } else { theme.text_dim }),
                                )
                                .truncate(),
                            );
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if crate::ui::secondary_button(ui, "Close", theme).clicked() {
                                close = true;
                            }
                            ui.add_space(theme::space::S);
                            let enabled = !state.versions.is_empty();
                            ui.add_enabled_ui(enabled, |ui| {
                                if crate::ui::primary_button(ui, "Restore", None, theme).clicked()
                                {
                                    restore_clicked = true;
                                }
                            });
                        });
                    });
                });
        });

    if restore_clicked {
        if let Some(version) = state.versions.get(state.selected).cloned() {
            match history::restore(&path, &version.file) {
                Ok(content) => {
                    state.message = Some((
                        format!(
                            "Restored version from {}",
                            history::format_time(version.saved_at)
                        ),
                        false,
                    ));
                    return Some(HistoryOutcome::Restored {
                        path,
                        content,
                        file: version.file,
                    });
                }
                Err(e) => {
                    state.message = Some((e, true));
                }
            }
        }
    }
    if close {
        state.close();
    }
    None
}

fn version_row(
    ui: &mut Ui,
    width: f32,
    selected: bool,
    theme: &Theme,
    content: impl FnOnce(&mut Ui),
    badge: &str,
) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 34.0), Sense::hover());
    if selected || ui.rect_contains_pointer(rect) {
        ui.painter().rect_filled(
            rect.shrink2(Vec2::new(0.0, 2.0)),
            CornerRadius::same(theme::space::RADIUS_S),
            if selected {
                theme.surface_hi
            } else {
                theme.surface
            },
        );
        if selected {
            ui.painter().rect_filled(
                egui::Rect::from_min_max(
                    pos2(rect.left(), rect.top() + 6.0),
                    pos2(rect.left() + 2.0, rect.bottom() - 6.0),
                ),
                CornerRadius::same(1),
                theme.accent,
            );
        }
    }
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(10.0, 4.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    if !badge.is_empty() {
        egui::Frame::new()
            .fill(theme.accent_soft)
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::symmetric(5, 1))
            .show(&mut child, |ui| {
                ui.label(RichText::new(badge).size(9.5).color(theme.accent));
            });
        child.add_space(6.0);
    }
    child.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
        content(ui);
    });
    crate::ui::pointer(
        ui.interact(
            rect,
            ui.scope_id()
                .with(("history-row", rect.min.x.to_bits(), rect.min.y.to_bits())),
            Sense::click(),
        ),
    )
}
