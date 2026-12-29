//! The Problems panel: the compiler's errors and warnings, one click from the
//! line that caused them.

use crate::diagnostics::Diagnostic;
use crate::icons::{self, Icon};
use crate::theme::{self, Theme};
use egui::{pos2, vec2, Align2, CornerRadius, Rect, Sense, Stroke, Ui};
use std::path::Path;

pub struct ProblemsOutput {
    pub close: bool,
    pub jump: Option<(std::path::PathBuf, usize, usize)>,
    pub rerun: bool,
    /// Index into the problems list whose row asked for "Fix this diagnostic".
    pub fix: Option<usize>,
}

pub fn show(
    ui: &mut Ui,
    problems: &[Diagnostic],
    running: bool,
    workspace: Option<&Path>,
    theme: &Theme,
) -> ProblemsOutput {
    let mut out = ProblemsOutput {
        close: false,
        jump: None,
        rerun: false,
        fix: None,
    };
    let head = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 30.0));
    ui.allocate_rect(head, Sense::hover());
    let errors = problems.iter().filter(|p| p.is_error()).count();
    let warnings = problems.len() - errors;
    ui.painter().text(
        pos2(head.left() + 12.0, head.center().y),
        Align2::LEFT_CENTER,
        "PROBLEMS",
        theme::ui_medium(11.0),
        theme.text_dim,
    );
    let summary = if running {
        "checking…".to_string()
    } else if problems.is_empty() {
        "No problems".to_string()
    } else {
        format!("{errors} errors · {warnings} warnings")
    };
    ui.painter().text(
        pos2(head.left() + 92.0, head.center().y),
        Align2::LEFT_CENTER,
        summary,
        theme::ui_font(11.0),
        if errors > 0 {
            theme.red
        } else {
            theme.text_faint
        },
    );
    // Refresh on the right, close to its left.
    let close =
        Rect::from_center_size(pos2(head.right() - 18.0, head.center().y), vec2(20.0, 20.0));
    let close_hit = ui.interact(close, ui.scope_id().with("problems-close"), Sense::click());
    if close_hit.hovered() {
        ui.painter()
            .rect_filled(close, CornerRadius::same(4), theme.wash(14));
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    icons::paint(
        ui.painter(),
        Rect::from_center_size(close.center(), vec2(11.0, 11.0)),
        Icon::Close,
        if close_hit.hovered() {
            theme.text
        } else {
            theme.text_dim
        },
        1.2,
    );
    if close_hit.clicked() {
        out.close = true;
    }
    let refresh =
        Rect::from_center_size(pos2(head.right() - 42.0, head.center().y), vec2(20.0, 20.0));
    let refresh_hit = ui.interact(
        refresh,
        ui.scope_id().with("problems-refresh"),
        Sense::click(),
    );
    if refresh_hit.hovered() {
        ui.painter()
            .rect_filled(refresh, CornerRadius::same(4), theme.wash(14));
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    icons::paint(
        ui.painter(),
        Rect::from_center_size(refresh.center(), vec2(11.0, 11.0)),
        Icon::Refresh,
        if refresh_hit.hovered() {
            theme.text
        } else {
            theme.text_dim
        },
        1.2,
    );
    if refresh_hit.clicked() {
        out.rerun = true;
    }
    ui.painter().line_segment(
        [head.left_bottom(), head.right_bottom()],
        Stroke::new(1.0, theme.border_soft),
    );

    if problems.is_empty() {
        ui.add_space(14.0);
        ui.vertical_centered(|ui| {
            ui.label(
                egui::RichText::new(if running {
                    "Running the project's checker…"
                } else {
                    "No problems reported"
                })
                .size(12.0)
                .color(theme.text_faint),
            );
        });
        return out;
    }

    let width = ui.available_width();
    egui::ScrollArea::vertical()
        .id_salt("problems-list")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let mut last_file: Option<std::path::PathBuf> = None;
            for (index, problem) in problems.iter().enumerate() {
                if last_file.as_deref() != Some(problem.path.as_path()) {
                    last_file = Some(problem.path.clone());
                    let (head_rect, _) = ui.allocate_exact_size(vec2(width, 24.0), Sense::hover());
                    let rel = crate::util::display_path(&problem.path, workspace);
                    ui.painter().text(
                        pos2(head_rect.left() + 12.0, head_rect.center().y),
                        Align2::LEFT_CENTER,
                        crate::design::ellipsize(&rel, width - 30.0, 6.4),
                        theme::ui_medium(11.5),
                        theme.text,
                    );
                }
                let (rect, resp) = ui.allocate_exact_size(vec2(width, 24.0), Sense::click());
                if resp.hovered() {
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(4), theme.wash(10));
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let color = if problem.is_error() {
                    theme.red
                } else {
                    theme.yellow
                };
                icons::paint(
                    ui.painter(),
                    Rect::from_center_size(
                        pos2(rect.left() + 20.0, rect.center().y),
                        vec2(11.0, 11.0),
                    ),
                    Icon::Warning,
                    color,
                    1.2,
                );
                let mut text_x = rect.left() + 36.0;
                if let Some(tag) = problem.source.as_deref() {
                    let galley = ui.painter().layout_no_wrap(
                        tag.to_string(),
                        theme::ui_medium(9.5),
                        theme.blue,
                    );
                    let tag_w = galley.size().x + 10.0;
                    let tag_rect = Rect::from_min_size(
                        pos2(text_x, rect.center().y - 8.0),
                        vec2(tag_w, 16.0),
                    );
                    ui.painter()
                        .rect_filled(tag_rect, CornerRadius::same(3), theme.wash(18));
                    ui.painter().galley(
                        pos2(tag_rect.left() + 5.0, tag_rect.center().y - galley.size().y * 0.5),
                        galley,
                        theme.blue,
                    );
                    text_x += tag_w + 6.0;
                }
                ui.painter().text(
                    pos2(text_x, rect.center().y),
                    Align2::LEFT_CENTER,
                    problem.message.clone(),
                    theme::ui_font(12.0),
                    theme.text,
                );
                ui.painter().text(
                    pos2(rect.right() - 12.0, rect.center().y),
                    Align2::RIGHT_CENTER,
                    format!("[{}:{}]", problem.line, problem.col),
                    theme::mono_font(10.5),
                    theme.text_faint,
                );
                // Hover action: a Fix pill just left of the position label.
                // Enter on a hovered row does the same.
                let mut fix_clicked = false;
                if resp.hovered() {
                    let chip = Rect::from_min_size(
                        pos2(rect.right() - 92.0, rect.center().y - 9.0),
                        vec2(40.0, 18.0),
                    );
                    let chip_hit = ui.interact(
                        chip,
                        ui.scope_id().with(("problem-fix", index)),
                        Sense::click(),
                    );
                    ui.painter()
                        .rect_filled(chip, CornerRadius::same(4), theme.wash(20));
                    ui.painter().text(
                        chip.center(),
                        Align2::CENTER_CENTER,
                        "Fix",
                        theme::ui_medium(10.5),
                        theme.blue,
                    );
                    if chip_hit.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if chip_hit.clicked() {
                        out.fix = Some(index);
                        fix_clicked = true;
                    }
                    if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        out.fix = Some(index);
                        fix_clicked = true;
                    }
                }
                if resp.clicked() && !fix_clicked {
                    out.jump = Some((problem.path.clone(), problem.line, problem.col));
                }
            }
        });
    out
}

/// Compact status-bar summary: click to open the panel.
pub fn badge(ui: &mut Ui, problems: &[Diagnostic], running: bool, theme: &Theme) -> bool {
    let errors = problems.iter().filter(|p| p.is_error()).count();
    let warnings = problems.len() - errors;
    let text = if running {
        "checking…".to_string()
    } else if errors == 0 && warnings == 0 {
        "0 problems".to_string()
    } else if errors == 0 {
        format!("{warnings} warnings")
    } else {
        format!("{errors} errors")
    };
    let color = if errors > 0 {
        theme.red
    } else if warnings > 0 {
        theme.yellow
    } else {
        theme.text_dim
    };
    let galley = ui
        .painter()
        .layout_no_wrap(text, theme::ui_font(11.0), color);
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 26.0, 20.0), Sense::click());
    icons::paint(
        ui.painter(),
        Rect::from_center_size(pos2(rect.left() + 10.0, rect.center().y), vec2(11.0, 11.0)),
        Icon::Warning,
        color,
        1.1,
    );
    ui.painter().galley(
        pos2(rect.left() + 20.0, rect.center().y - galley.size().y * 0.5),
        galley,
        color,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}
