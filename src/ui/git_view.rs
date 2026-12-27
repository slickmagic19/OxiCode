//! Source Control view, laid out like VS Code's: a commit box with a full-width
//! commit button, then collapsible "Changes" and "Staged Changes" lists whose
//! rows carry the file's type icon and a status letter.

use egui::{pos2, vec2, Color32, CornerRadius, RichText, Sense, Ui};

use crate::design;
use crate::file_icons;
use crate::git::{GitEntry, GitStatus};
use crate::icons::{self, Icon};
use crate::theme::{self, space, Theme};
use crate::ui::sidebar;

const ROW_H: f32 = 22.0;

pub struct GitUi {
    pub status: GitStatus,
    pub message: String,
    pub focus_message: bool,
    pub last_refresh: Option<std::time::Instant>,
    pub changes_open: bool,
    pub staged_open: bool,
}

impl Default for GitUi {
    fn default() -> Self {
        Self {
            status: GitStatus::default(),
            message: String::new(),
            focus_message: false,
            last_refresh: None,
            changes_open: true,
            staged_open: true,
        }
    }
}

pub struct GitOutcome {
    pub refresh: bool,
    pub stage_all: bool,
    pub unstage_all: bool,
    pub commit: bool,
    pub open: Option<String>,
    pub discard: Option<String>,
    pub diff: Option<String>,
    pub stage: Option<String>,
    pub unstage: Option<String>,
}

impl GitOutcome {
    fn new() -> Self {
        Self {
            refresh: false,
            stage_all: false,
            unstage_all: false,
            commit: false,
            open: None,
            discard: None,
            diff: None,
            stage: None,
            unstage: None,
        }
    }
}

pub fn show(ui: &mut Ui, state: &mut GitUi, theme: &Theme) -> GitOutcome {
    let mut out = GitOutcome::new();

    if !state.status.repo {
        let body = match &state.status.error {
            Some(err) => err.clone(),
            None => "This folder is not a git repository. Open a folder that contains a .git directory to see changes here.".to_string(),
        };
        sidebar::empty(ui, &body, theme);
        return out;
    }
    if let Some(err) = state.status.error.clone() {
        ui.horizontal_wrapped(|ui| {
            ui.add_space(sidebar::PAD);
            ui.label(RichText::new(err).size(11.0).color(theme.yellow));
        });
    }

    commit_box(ui, state, theme, &mut out);
    ui.add_space(space::S);

    let staged: Vec<&GitEntry> = state.status.entries.iter().filter(|e| e.staged()).collect();
    let changed: Vec<&GitEntry> = state
        .status
        .entries
        .iter()
        .filter(|e| e.work != ' ')
        .collect();
    let total = state.status.entries.len();

    crate::ui::vscroll(ui, "git-changes")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;

            if changed.is_empty() && staged.is_empty() {
                sidebar::empty(ui, "No changes since the last commit", theme);
                return;
            }

            if !changed.is_empty() {
                let toggle = sidebar::section_title_with_count(
                    ui,
                    "Changes",
                    changed.len(),
                    state.changes_open,
                    Some((Icon::Plus, "Stage all changes")),
                    theme,
                );
                if toggle.clicked {
                    state.changes_open = !state.changes_open;
                }
                if toggle.secondary {
                    out.stage_all = true;
                }
                if state.changes_open {
                    for entry in &changed {
                        entry_row(ui, entry, false, theme, &mut out);
                    }
                }
                if !staged.is_empty() {
                    ui.add_space(space::S);
                }
            }

            if !staged.is_empty() {
                let toggle = sidebar::section_title_with_count(
                    ui,
                    "Staged Changes",
                    staged.len(),
                    state.staged_open,
                    Some((Icon::Minus, "Unstage all changes")),
                    theme,
                );
                if toggle.clicked {
                    state.staged_open = !state.staged_open;
                }
                if toggle.secondary {
                    out.unstage_all = true;
                }
                if state.staged_open {
                    for entry in &staged {
                        entry_row(ui, entry, true, theme, &mut out);
                    }
                }
            }

            if total == 0 {
                sidebar::empty(ui, "No changes since the last commit", theme);
            }
        });
    out
}

/// The commit message field with its full-width commit button.
fn commit_box(ui: &mut Ui, state: &mut GitUi, theme: &Theme, out: &mut GitOutcome) {
    ui.add_space(space::S);
    ui.horizontal(|ui| {
        ui.add_space(sidebar::PAD);
        let width = (ui.available_width() - sidebar::PAD).max(80.0);
        let edit = ui.add(
            egui::TextEdit::multiline(&mut state.message)
                .id_salt("git-commit-message")
                .hint_text(
                    RichText::new("Commit message")
                        .size(11.5)
                        .color(theme.text_faint),
                )
                .desired_width(width)
                .desired_rows(2)
                .margin(vec2(space::S, 4.0)),
        );
        if state.focus_message {
            edit.request_focus();
            state.focus_message = false;
        }
        if edit.has_focus()
            && ui.input(|i| {
                i.key_pressed(egui::Key::Enter) && (i.modifiers.command || i.modifiers.ctrl)
            })
        {
            out.commit = true;
        }
    });
    ui.add_space(6.0);

    let mut commit = false;
    ui.horizontal(|ui| {
        ui.add_space(sidebar::PAD);
        let width = (ui.available_width() - sidebar::PAD).max(80.0);
        commit = primary_button(ui, "Commit", width, theme);
    });
    if commit {
        out.commit = true;
    }
}

/// Filled accent button used for the commit action.
fn primary_button(ui: &mut Ui, label: &str, width: f32, theme: &Theme) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 24.0), Sense::click());
    let hot = resp.hovered();
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(space::RADIUS_S),
        if hot {
            theme.accent.gamma_multiply(1.1)
        } else {
            theme.accent
        },
    );
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        theme::ui_medium(11.5),
        theme::on_accent(theme.accent),
    );
    if hot {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

/// One changed file: type icon, name, and status letter.
fn entry_row(ui: &mut Ui, entry: &GitEntry, staged: bool, theme: &Theme, out: &mut GitOutcome) {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, theme.wash(6));
    }
    let x = rect.left() + sidebar::PAD + 6.0;
    let icon = file_icons::for_path(std::path::Path::new(&entry.path));
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(pos2(x + 6.0, rect.center().y), vec2(13.0, 13.0)),
        icon.icon,
        icon.color,
        1.1,
    );
    let name = entry.path.rsplit('/').next().unwrap_or(entry.path.as_str());
    let dir = entry
        .path
        .rsplit_once('/')
        .map(|(d, _)| d)
        .unwrap_or_default();
    let text_x = x + 18.0;
    let name_w = 6.2 * name.chars().count() as f32;
    let avail = (rect.right() - text_x - 26.0).max(24.0);
    ui.painter().text(
        pos2(text_x, rect.center().y),
        egui::Align2::LEFT_CENTER,
        design::ellipsize(name, avail, 6.2),
        theme::ui_font(12.0),
        theme.text_dim,
    );
    if !dir.is_empty() {
        let dir_x = text_x + name_w + 6.0;
        let room = (rect.right() - dir_x - 26.0).max(0.0);
        if room > 14.0 {
            ui.painter().text(
                pos2(dir_x, rect.center().y),
                egui::Align2::LEFT_CENTER,
                design::ellipsize(dir, room, 6.0),
                theme::ui_font(11.0),
                theme.text_disabled,
            );
        }
    }

    let (letter, color) = status_badge(entry, staged, theme);
    ui.painter().text(
        pos2(rect.right() - sidebar::PAD, rect.center().y),
        egui::Align2::RIGHT_CENTER,
        letter,
        theme::mono_font(10.0),
        color,
    );

    let resp = resp.on_hover_text(&entry.path);
    if resp.clicked() {
        out.open = Some(entry.path.clone());
    }
    resp.context_menu(|ui| {
        ui.set_min_width(180.0);
        sidebar::style_menu(ui, theme);
        if ui.button("Open File").clicked() {
            out.open = Some(entry.path.clone());
            ui.close();
        }
        if ui.button("Open Changes").clicked() {
            out.diff = Some(entry.path.clone());
            ui.close();
        }
        ui.separator();
        if staged {
            if ui.button("Unstage").clicked() {
                out.unstage = Some(entry.path.clone());
                ui.close();
            }
        } else if ui.button("Stage").clicked() {
            out.stage = Some(entry.path.clone());
            ui.close();
        }
        ui.separator();
        if ui.button("Discard Changes…").clicked() {
            out.discard = Some(entry.path.clone());
            ui.close();
        }
    });
}

fn status_badge(entry: &GitEntry, staged: bool, theme: &Theme) -> (String, Color32) {
    let code = if staged { entry.index } else { entry.work };
    let (letter, color) = match code {
        'A' => ("A", theme.green),
        'D' => ("D", theme.red),
        'R' => ("R", theme.syn_type),
        'M' => ("M", theme.yellow),
        '?' => ("U", theme.green),
        '!' => ("!", theme.red),
        'C' => ("C", theme.syn_type),
        'U' => ("!", theme.red),
        other => (
            "M",
            if other == ' ' {
                theme.text_faint
            } else {
                theme.yellow
            },
        ),
    };
    (letter.to_string(), color)
}
