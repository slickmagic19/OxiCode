//! Run Task modal: the workspace's Cargo, npm and Make tasks in a searchable
//! picker. Picking one hands the command back to the app, which opens a fresh
//! terminal tab in the workspace folder and runs it there.

use std::path::Path;

use egui::{pos2, vec2, Color32, CornerRadius, Key, Margin, RichText, Sense, Stroke, Ui, Vec2};

use crate::icons::{self, Icon};
use crate::tasks::{self, Task};
use crate::theme::{self, Theme};
use crate::util::fuzzy_score;

#[derive(Default)]
pub struct TaskPaletteState {
    pub open: bool,
    pub query: String,
    pub selected: usize,
    pub focus: bool,
    pub tasks: Vec<Task>,
}

impl TaskPaletteState {
    /// Open the picker and rescan `root` for tasks.
    pub fn open_for(&mut self, root: Option<&Path>) {
        self.tasks = root.map(tasks::detect).unwrap_or_default();
        self.open = true;
        self.query.clear();
        self.selected = 0;
        self.focus = true;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.query.clear();
        self.selected = 0;
    }

    fn filtered(&self) -> Vec<Task> {
        let q = self.query.trim().to_lowercase();
        if q.is_empty() {
            return self.tasks.clone();
        }
        let mut scored: Vec<(i32, Task)> = self
            .tasks
            .iter()
            .filter_map(|task| {
                let label = task.label.to_lowercase();
                if label.contains(&q) {
                    Some((400 + q.len() as i32 * 4, task.clone()))
                } else {
                    fuzzy_score(&q, &task.label).map(|s| (s, task.clone()))
                }
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0));
        scored.into_iter().map(|(_, t)| t).collect()
    }
}

pub fn show(ctx: &egui::Context, state: &mut TaskPaletteState, theme: &Theme) -> Option<Task> {
    if !state.open {
        return None;
    }
    let hits = state.filtered();
    let count = hits.len();
    state.selected = state.selected.min(count.saturating_sub(1));
    let screen = ctx.content_rect();
    let width = 560.0f32.min(screen.width() - 40.0);
    let mut close = false;
    let mut picked: Option<Task> = None;

    egui::Area::new(egui::Id::unique("task-palette-scrim"))
        .order(crate::ui::SCRIM_ORDER)
        .fixed_pos(pos2(0.0, 0.0))
        .interactable(true)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter()
                .rect_filled(rect, 0.0, Color32::from_black_alpha(140));
            if resp.clicked() {
                close = true;
            }
        });

    let anchor = pos2(
        screen.center().x - width / 2.0,
        (screen.top() + (screen.height() * 0.16).max(56.0))
            .min((screen.bottom() - 300.0).max(screen.top() + 24.0)),
    );
    egui::Area::new(egui::Id::unique("task-palette"))
        .order(crate::ui::MODAL_ORDER)
        .fixed_pos(anchor)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme.surface)
                .stroke(Stroke::new(1.0, theme.border_strong))
                .corner_radius(CornerRadius::same(theme::space::RADIUS_L))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 18],
                    blur: 48,
                    spread: 0,
                    color: Color32::from_black_alpha(200),
                })
                .show(ui, |ui| {
                    ui.set_width(width);
                    ui.allocate_ui_with_layout(
                        vec2(width, 52.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.add_space(theme::space::L);
                            let (irect, _) =
                                ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                            icons::paint(ui.painter(), irect, Icon::Play, theme.text_faint, 1.3);
                            let (field_rect, _) = ui.allocate_exact_size(
                                vec2((width - 92.0).max(80.0), crate::ui::FIELD_H),
                                Sense::hover(),
                            );
                            let edit = crate::ui::input(
                                ui,
                                field_rect,
                                &mut state.query,
                                crate::ui::Field::new("task-palette-input", 14.0, theme)
                                    .hint("Run a task…"),
                            );
                            if state.focus {
                                edit.request_focus();
                                state.focus = false;
                            }
                            let enter = ui.input(|i| i.key_pressed(Key::Enter));
                            let up = ui.input(|i| i.key_pressed(Key::ArrowUp));
                            let down = ui.input(|i| i.key_pressed(Key::ArrowDown));
                            if ui.input(|i| i.key_pressed(Key::Escape)) {
                                close = true;
                            }
                            if up && count > 0 {
                                state.selected = (state.selected + count - 1) % count;
                            }
                            if down && count > 0 {
                                state.selected = (state.selected + 1) % count;
                            }
                            if enter && count > 0 {
                                picked = Some(hits[state.selected].clone());
                                close = true;
                            }
                        },
                    );
                    crate::ui::hline(ui, theme);
                    ui.add_space(theme::space::XS);
                    crate::ui::vscroll(ui, "task-palette-results")
                        .max_height(360.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            if hits.is_empty() {
                                let msg = if state.tasks.is_empty() {
                                    "No tasks found in this workspace"
                                } else {
                                    "No matching tasks"
                                };
                                ui.allocate_ui_with_layout(
                                    vec2(width, 46.0),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.add_space(theme::space::L);
                                        ui.label(
                                            RichText::new(msg).size(12.0).color(theme.text_faint),
                                        );
                                    },
                                );
                            }
                            for (idx, task) in hits.iter().enumerate() {
                                let selected = idx == state.selected;
                                let resp = row(ui, width, selected, theme, |ui| {
                                    let badge = task.kind.label();
                                    egui::Frame::new()
                                        .fill(theme.bg)
                                        .stroke(Stroke::new(1.0, theme.border))
                                        .corner_radius(CornerRadius::same(4))
                                        .inner_margin(Margin::symmetric(5, 1))
                                        .show(ui, |ui| {
                                            ui.label(
                                                RichText::new(badge)
                                                    .size(10.0)
                                                    .color(theme.text_faint),
                                            );
                                        });
                                    ui.add_space(6.0);
                                    ui.label(
                                        RichText::new(&task.label).size(12.5).color(theme.text),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.add_space(6.0);
                                            ui.label(
                                                RichText::new(&task.source)
                                                    .size(10.5)
                                                    .color(theme.text_faint),
                                            );
                                        },
                                    );
                                });
                                if resp.clicked() {
                                    picked = Some(task.clone());
                                    close = true;
                                }
                            }
                        });
                    crate::ui::hline(ui, theme);
                    ui.horizontal(|ui| {
                        ui.add_space(theme::space::L);
                        ui.label(
                            RichText::new("Enter  run in a new terminal tab")
                                .size(10.0)
                                .color(theme.text_faint),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_space(theme::space::L);
                            ui.label(
                                RichText::new(format!(
                                    "{} task{}",
                                    count,
                                    if count == 1 { "" } else { "s" }
                                ))
                                .size(10.0)
                                .color(theme.text_disabled),
                            );
                            ui.add_space(theme::space::M);
                            ui.label(RichText::new("esc").size(10.0).color(theme.text_faint));
                        });
                    });
                    ui.add_space(theme::space::S);
                });
        });

    if close {
        state.close();
    }
    picked
}

fn row(
    ui: &mut Ui,
    width: f32,
    selected: bool,
    theme: &Theme,
    content: impl FnOnce(&mut Ui),
) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width - 12.0, 32.0), Sense::hover());
    if selected || ui.rect_contains_pointer(rect) {
        ui.painter().rect_filled(
            rect.shrink2(Vec2::new(6.0, 0.0)),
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
                    pos2(rect.left() + 6.0, rect.top() + 7.0),
                    pos2(rect.left() + 8.0, rect.bottom() - 7.0),
                ),
                CornerRadius::same(1),
                theme.accent,
            );
        }
    }
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(20.0, 3.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    content(&mut child);
    crate::ui::pointer(
        ui.interact(
            rect,
            ui.scope_id()
                .with(("task-row", rect.min.x.to_bits(), rect.min.y.to_bits())),
            Sense::click(),
        ),
    )
}
