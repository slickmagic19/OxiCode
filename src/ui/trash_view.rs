//! Trash modal: lists files and folders moved to the local trash and lets
//! them be restored to their original path or removed for good.

use std::path::PathBuf;

use egui::{pos2, vec2, Color32, CornerRadius, Key, Margin, RichText, Sense, Stroke, Ui, Vec2};

use crate::icons::{self, Icon};
use crate::theme::{self, Theme};
use crate::trash::{self, TrashItem};

#[derive(Default)]
pub struct TrashState {
    pub open: bool,
    pub items: Vec<TrashItem>,
    pub selected: usize,
    pub confirm_delete: Option<String>,
    pub message: Option<(String, bool)>,
}

impl TrashState {
    /// Open the modal and reload the trash listing.
    pub fn open(&mut self) {
        self.items = trash::list();
        self.selected = 0;
        self.confirm_delete = None;
        self.message = None;
        self.open = true;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.confirm_delete = None;
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum TrashOutcome {
    Restored { original: PathBuf, path: PathBuf },
    DeletedPermanently(String),
}

pub fn show(ctx: &egui::Context, state: &mut TrashState, theme: &Theme) -> Option<TrashOutcome> {
    if !state.open {
        return None;
    }
    let screen = ctx.content_rect();
    let outer_w = 680.0f32.min(screen.width() - 32.0).max(320.0);
    let outer_h = 460.0f32.min(screen.height() - 64.0).max(300.0);
    let inner_w = outer_w - 2.0 * theme::space::L;
    let inner_h = outer_h - 2.0 * theme::space::L;
    let mut close = false;
    let mut restore_id: Option<String> = None;
    let mut delete_id: Option<String> = None;
    let mut ask_delete: Option<String> = None;
    let mut cancel_confirm = false;

    if state.items.is_empty() {
        state.selected = 0;
    } else {
        state.selected = state.selected.min(state.items.len() - 1);
    }

    egui::Area::new(egui::Id::unique("trash-scrim"))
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

    egui::Area::new(egui::Id::unique("trash-modal"))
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
                        icons::paint(ui.painter(), irect, Icon::Trash, theme.text_dim, 1.3);
                        ui.add_space(theme::space::XS);
                        ui.label(
                            RichText::new("Trash")
                                .font(theme::ui_medium(14.0))
                                .color(theme.text),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if crate::ui::icon_button(
                                ui,
                                Icon::Close,
                                26.0,
                                "Close",
                                theme,
                            )
                            .clicked()
                            {
                                close = true;
                            }
                            ui.add_space(theme::space::S);
                            ui.label(
                                RichText::new(format!(
                                    "{} item{}",
                                    state.items.len(),
                                    if state.items.len() == 1 { "" } else { "s" }
                                ))
                                .size(10.5)
                                .color(theme.text_faint),
                            );
                        });
                    });
                    ui.add_space(theme::space::XS);
                    ui.label(
                        RichText::new(
                            "Deleted files stay here until you restore them or remove them for good.",
                        )
                        .size(11.0)
                        .color(theme.text_dim),
                    );
                    ui.add_space(theme::space::M);
                    crate::ui::hline(ui, theme);
                    ui.add_space(theme::space::S);

                    let body_h = (inner_h - 104.0).max(140.0);
                    let list_w = (inner_w * 0.46).clamp(200.0, 300.0);
                    let detail_w = (inner_w - list_w - theme::space::M).max(160.0);
                    let mut restore_clicked = false;
                    let mut delete_clicked = false;

                    ui.horizontal(|ui| {
                        ui.allocate_ui_with_layout(
                            vec2(list_w, body_h),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                if state.items.is_empty() {
                                    ui.add_space(theme::space::XL);
                                    ui.label(
                                        RichText::new("Trash is empty")
                                            .size(12.0)
                                            .color(theme.text_faint),
                                    );
                                    return;
                                }
                                crate::ui::vscroll(ui, "trash-list")
                                    .max_height(body_h)
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        for (idx, item) in state.items.iter().enumerate() {
                                            let selected = idx == state.selected;
                                            let resp = list_row(ui, list_w, selected, theme, |ui| {
                                                let icon = if item.is_dir {
                                                    Icon::Folder
                                                } else {
                                                    Icon::File
                                                };
                                                let color = if item.is_dir {
                                                    theme.accent
                                                } else {
                                                    theme.text_dim
                                                };
                                                let (irect, _) = ui.allocate_exact_size(
                                                    Vec2::splat(14.0),
                                                    Sense::hover(),
                                                );
                                                icons::paint(
                                                    ui.painter(),
                                                    irect,
                                                    icon,
                                                    color,
                                                    1.2,
                                                );
                                                ui.add_space(6.0);
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        ui.label(
                                                            RichText::new(trash::format_time(
                                                                item.deleted_at,
                                                            ))
                                                            .size(10.0)
                                                            .color(theme.text_faint),
                                                        );
                                                        ui.add_space(6.0);
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(&item.name)
                                                                    .size(12.0)
                                                                    .color(theme.text),
                                                            )
                                                            .truncate(),
                                                        );
                                                    },
                                                );
                                            });
                                            if resp.clicked() {
                                                state.selected = idx;
                                                cancel_confirm = true;
                                            }
                                        }
                                    });
                            },
                        );
                        ui.add_space(theme::space::M);
                        ui.allocate_ui_with_layout(
                            vec2(detail_w, body_h),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                let Some(item) = state.items.get(state.selected).cloned() else {
                                    return;
                                };
                                ui.label(
                                    RichText::new(&item.name)
                                        .font(theme::ui_medium(13.0))
                                        .color(theme.text),
                                );
                                ui.add_space(theme::space::XS);
                                ui.label(
                                    RichText::new(if item.is_dir {
                                        "Folder · Deleted to Trash"
                                    } else {
                                        "File · Deleted to Trash"
                                    })
                                    .size(10.5)
                                    .color(theme.text_faint),
                                );
                                ui.add_space(theme::space::S);
                                ui.label(
                                    RichText::new("Original location")
                                        .size(10.0)
                                        .color(theme.text_faint),
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(item.original.display().to_string())
                                            .size(11.5)
                                            .color(theme.text_dim),
                                    )
                                    .truncate(),
                                );
                                ui.add_space(theme::space::XS);
                                ui.label(
                                    RichText::new(format!(
                                        "Deleted {}",
                                        trash::format_time(item.deleted_at)
                                    ))
                                    .size(10.5)
                                    .color(theme.text_faint),
                                );
                                ui.add_space(theme::space::M);
                                let confirming = state.confirm_delete.as_deref()
                                    == Some(item.id.as_str());
                                if confirming {
                                    ui.label(
                                        RichText::new(format!(
                                            "Permanently delete “{}”? This cannot be undone.",
                                            item.name
                                        ))
                                        .size(11.5)
                                        .color(theme.red),
                                    );
                                    ui.add_space(theme::space::S);
                                    ui.horizontal(|ui| {
                                        if danger_button(ui, "Delete Permanently", theme)
                                            .clicked()
                                        {
                                            delete_clicked = true;
                                        }
                                        if crate::ui::secondary_button(ui, "Cancel", theme)
                                            .clicked()
                                        {
                                            cancel_confirm = true;
                                        }
                                    });
                                } else {
                                    ui.horizontal(|ui| {
                                        if crate::ui::primary_button(ui, "Restore", None, theme)
                                            .clicked()
                                        {
                                            restore_clicked = true;
                                        }
                                        if danger_button(ui, "Delete Permanently", theme)
                                            .clicked()
                                        {
                                            ask_delete = Some(item.id.clone());
                                        }
                                    });
                                }
                            },
                        );
                    });

                    if restore_clicked {
                        if let Some(item) = state.items.get(state.selected) {
                            restore_id = Some(item.id.clone());
                        }
                    }
                    if delete_clicked {
                        if let Some(item) = state.items.get(state.selected) {
                            delete_id = Some(item.id.clone());
                        }
                    }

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
                        });
                    });
                });
        });

    if let Some(id) = restore_id {
        match trash::restore(&id) {
            Ok(path) => {
                let original = state
                    .items
                    .iter()
                    .find(|i| i.id == id)
                    .map(|i| i.original.clone())
                    .unwrap_or_else(|| path.clone());
                state.items.retain(|i| i.id != id);
                state.confirm_delete = None;
                state.message = Some((format!("Restored to {}", path.display()), false));
                if state.selected >= state.items.len() && !state.items.is_empty() {
                    state.selected = state.items.len() - 1;
                }
                return Some(TrashOutcome::Restored { original, path });
            }
            Err(e) => {
                state.message = Some((e, true));
                state.confirm_delete = None;
            }
        }
    }
    if let Some(id) = delete_id {
        match trash::delete_permanently(&id) {
            Ok(()) => {
                state.items.retain(|i| i.id != id);
                state.confirm_delete = None;
                state.message = Some(("Deleted permanently".into(), false));
                if state.selected >= state.items.len() && !state.items.is_empty() {
                    state.selected = state.items.len() - 1;
                }
                return Some(TrashOutcome::DeletedPermanently(id));
            }
            Err(e) => {
                state.message = Some((e, true));
                state.confirm_delete = None;
            }
        }
    }
    if let Some(id) = ask_delete {
        state.confirm_delete = Some(id);
    }
    if cancel_confirm {
        state.confirm_delete = None;
    }
    if close {
        state.close();
    }
    None
}

fn danger_button(ui: &mut Ui, text: &str, theme: &Theme) -> egui::Response {
    let button = egui::Button::new(RichText::new(text).size(11.5).color(Color32::WHITE))
        .fill(theme.red)
        .corner_radius(CornerRadius::same(theme::space::RADIUS_M))
        .min_size(vec2(0.0, 28.0));
    ui.add(button)
}

fn list_row(
    ui: &mut Ui,
    width: f32,
    selected: bool,
    theme: &Theme,
    content: impl FnOnce(&mut Ui),
) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 40.0), Sense::hover());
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
                    pos2(rect.left(), rect.top() + 7.0),
                    pos2(rect.left() + 2.0, rect.bottom() - 7.0),
                ),
                CornerRadius::same(1),
                theme.accent,
            );
        }
    }
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(10.0, 2.0)))
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child.vertical(|ui| {
        ui.horizontal(|ui| {
            content(ui);
        });
    });
    crate::ui::pointer(
        ui.interact(
            rect,
            ui.scope_id()
                .with(("trash-row", rect.min.x.to_bits(), rect.min.y.to_bits())),
            Sense::click(),
        ),
    )
}
