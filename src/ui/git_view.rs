use egui::{vec2, CornerRadius, RichText, Sense, Stroke, Ui};

use crate::git::{GitEntry, GitStatus};
use crate::theme::space;
use crate::theme::Theme;

#[derive(Default)]
pub struct GitUi {
    pub status: GitStatus,
    pub message: String,
    pub focus_message: bool,
    pub last_refresh: Option<std::time::Instant>,
}

pub struct GitOutcome {
    pub refresh: bool,
    pub stage_all: bool,
    pub unstage_all: bool,
    pub commit: bool,
    pub open: Option<String>,
    pub discard: Option<String>,
    pub diff: Option<String>,
}

pub fn show(ui: &mut Ui, state: &mut GitUi, theme: &Theme) -> GitOutcome {
    let mut out = GitOutcome {
        refresh: false,
        stage_all: false,
        unstage_all: false,
        commit: false,
        open: None,
        discard: None,
        diff: None,
    };
    let pad = space::L;
    ui.add_space(space::M);
    ui.horizontal(|ui| {
        ui.add_space(pad);
        let branch = if state.status.branch.is_empty() {
            "—"
        } else {
            &state.status.branch
        };
        ui.label(RichText::new(branch).size(11.0).color(theme.text_dim));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(pad);
            if crate::ui::icon_button(
                ui,
                crate::icons::Icon::Refresh,
                24.0,
                "Refresh status",
                theme,
            )
            .clicked()
            {
                out.refresh = true;
            }
        });
    });
    ui.add_space(space::S);

    if let Some(err) = &state.status.error {
        if state.status.repo {
            ui.horizontal_wrapped(|ui| {
                ui.add_space(pad);
                ui.label(RichText::new(err).size(11.0).color(theme.yellow));
            });
        } else {
            empty_state(
                ui,
                "No repository",
                "This folder is not a git repository. Open a folder that contains a .git directory to see changes here.",
                theme,
            );
        }
        return out;
    }

    if !state.status.repo {
        empty_state(
            ui,
            "No repository",
            "This folder is not a git repository. Open a folder that contains a .git directory to see changes here.",
            theme,
        );
        return out;
    }

    ui.horizontal(|ui| {
        ui.add_space(pad);
        if crate::ui::ghost_button(ui, "Stage All", theme).clicked() {
            out.stage_all = true;
        }
        if crate::ui::ghost_button(ui, "Unstage All", theme).clicked() {
            out.unstage_all = true;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(pad);
            ui.label(
                RichText::new(format!("{} changed", state.status.entries.len()))
                    .size(10.0)
                    .color(theme.text_faint),
            );
        });
    });
    ui.add_space(space::XS);
    ui.horizontal(|ui| {
        ui.add_space(pad - 1.0);
        crate::ui::hline(ui, theme);
    });
    ui.add_space(space::XS);

    if state.status.entries.is_empty() {
        empty_state(
            ui,
            "Clean tree",
            "No changes since the last commit. Edited files will show up here.",
            theme,
        );
    } else {
        let height = (ui.available_height() - 118.0).max(80.0);
        crate::ui::vscroll(ui, "git-changes")
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                for entry in &state.status.entries {
                    match entry_row(ui, entry, theme, pad) {
                        Some(EntryAction::Open) => out.open = Some(entry.path.clone()),
                        Some(EntryAction::Discard) => out.discard = Some(entry.path.clone()),
                        Some(EntryAction::Diff) => out.diff = Some(entry.path.clone()),
                        None => {}
                    }
                }
            });
    }

    ui.add_space(space::S);
    ui.horizontal(|ui| {
        ui.add_space(pad);
        let edit = ui.add(
            egui::TextEdit::singleline(&mut state.message)
                .id_salt("git-commit-message")
                .hint_text(
                    RichText::new("Commit message")
                        .size(11.5)
                        .color(theme.text_faint),
                )
                .desired_width(ui.available_width() - pad - 74.0)
                .margin(vec2(space::S, 5.0)),
        );
        if state.focus_message {
            edit.request_focus();
            state.focus_message = false;
        }
        if edit.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            out.commit = true;
        }
        let enabled = !state.message.trim().is_empty();
        let button = egui::Button::new(RichText::new("Commit").size(11.0).color(if enabled {
            egui::Color32::WHITE
        } else {
            theme.text_faint
        }))
        .fill(if enabled { theme.accent } else { theme.surface })
        .stroke(Stroke::new(1.0, theme.border))
        .corner_radius(CornerRadius::same(space::RADIUS_S))
        .min_size(vec2(62.0, 26.0));
        if ui.add_enabled(enabled, button).clicked() {
            out.commit = true;
        }
    });
    ui.add_space(space::S);
    out
}

enum EntryAction {
    Open,
    Discard,
    Diff,
}

fn empty_state(ui: &mut Ui, title: &str, body: &str, theme: &Theme) {
    let width = ui.available_width();
    ui.add_space(space::M);
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(
            (space::L + 4.0) as i8,
            space::M as i8,
        ))
        .show(ui, |ui| {
            ui.set_width(width - (space::L + 4.0) * 2.0);
            ui.vertical_centered(|ui| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), Sense::hover());
                crate::icons::paint(
                    ui.painter(),
                    rect.shrink(4.0),
                    crate::icons::Icon::Layers,
                    theme.text_disabled,
                    1.2,
                );
                ui.add_space(space::S);
                ui.label(
                    RichText::new(title)
                        .size(12.0)
                        .color(theme.text_dim)
                        .strong(),
                );
                ui.add_space(space::XS);
                ui.label(
                    RichText::new(body)
                        .size(11.0)
                        .color(theme.text_faint)
                        .line_height(Some(1.5)),
                );
            });
        });
}

fn entry_row(ui: &mut Ui, entry: &GitEntry, theme: &Theme, pad: f32) -> Option<EntryAction> {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
    let hovered = resp.hovered();
    if hovered {
        ui.painter().rect_filled(
            rect.shrink2(vec2(6.0, 1.0)),
            CornerRadius::same(space::RADIUS_S),
            egui::Color32::from_white_alpha(6),
        );
    }
    let color = if entry.staged() {
        theme.green
    } else {
        theme.yellow
    };
    let dot = egui::pos2(rect.left() + pad + 2.0, rect.center().y);
    ui.painter().circle_filled(dot, 3.0, color);
    ui.painter().text(
        egui::pos2(rect.left() + pad + 12.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        crate::design::ellipsize(&entry.path, rect.width() - pad * 2.0 - 12.0, 6.2),
        crate::theme::ui_font(11.5),
        theme.text_dim,
    );
    ui.painter().text(
        egui::pos2(rect.right() - pad, rect.center().y),
        egui::Align2::RIGHT_CENTER,
        entry.label(),
        crate::theme::ui_font(9.5),
        color,
    );
    let mut action = None;
    if resp.clicked() {
        action = Some(EntryAction::Open);
    }
    resp.context_menu(|ui| {
        if ui.button("View Diff").clicked() {
            action = Some(EntryAction::Diff);
            ui.close();
        }
        if ui.button("Discard Changes…").clicked() {
            action = Some(EntryAction::Discard);
            ui.close();
        }
    });
    action
}
