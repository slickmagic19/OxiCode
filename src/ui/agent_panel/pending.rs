//! Pending-edit review strip: the agent's staged file edits with Apply /
//! Reject per file and Apply All / Reject All for the whole turn.

use super::style::{count_badge, section_label, small_button};
use super::{AgentAction, AgentUi};
use crate::agent::pending::PendingEdit;
use crate::theme::Theme;
use egui::{CornerRadius, Sense, Ui};

const ROW_H: f32 = 30.0;

/// Height the strip needs for `count` pending edits.
pub fn height(count: usize, open: bool) -> f32 {
    let rows = count.min(4) as f32;
    if !open {
        12.0 + 28.0 + 10.0 + 6.0
    } else {
        12.0 + 28.0 + 8.0 + rows * ROW_H + 8.0 + 6.0
    }
}

pub fn strip(
    ui: &mut Ui,
    edits: &[&PendingEdit],
    state: &mut AgentUi,
    theme: &Theme,
    actions: &mut Vec<AgentAction>,
) {
    if edits.is_empty() {
        return;
    }
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, theme.border);
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 7.0;
        if small_button(
            ui,
            if state.pending_open { "Hide" } else { "Show" },
            theme,
            true,
        )
        .clicked()
        {
            state.pending_open = !state.pending_open;
        }
        section_label(ui, "Pending edits", theme);
        count_badge(ui, edits.len(), theme);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if small_button(ui, "Reject all", theme, true).clicked() {
                actions.push(AgentAction::RejectAllPending);
            }
            if small_button(ui, "Apply all", theme, true).clicked() {
                actions.push(AgentAction::ApplyAllPending);
            }
        });
    });
    if !state.pending_open {
        ui.add_space(6.0);
        return;
    }
    ui.add_space(4.0);
    egui::ScrollArea::vertical()
        .id_salt("pending-edits-list")
        .max_height(4.0 * ROW_H + 4.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 3.0;
            for edit in edits {
                row(ui, edit, theme, actions);
            }
        });
    ui.add_space(4.0);
}

fn row(ui: &mut Ui, edit: &PendingEdit, theme: &Theme, actions: &mut Vec<AgentAction>) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), ROW_H - 3.0),
        Sense::hover(),
    );
    ui.painter()
        .rect_filled(rect, CornerRadius::same(7), theme.surface);
    let mut x = rect.left() + 8.0;
    let (letter, color) = if edit.is_created() {
        ('A', theme.green)
    } else {
        ('M', theme.yellow)
    };
    ui.painter().text(
        egui::pos2(x + 6.0, rect.center().y),
        egui::Align2::CENTER_CENTER,
        letter.to_string(),
        crate::theme::mono_font(10.5),
        color,
    );
    x += 20.0;

    let apply_w = 50.0;
    let reject_w = 56.0;
    let buttons_w = apply_w + reject_w + 14.0;
    let right = rect.right() - buttons_w;
    let add_g = ui.painter().layout_no_wrap(
        format!("+{}", edit.added),
        crate::theme::mono_font(11.0),
        theme.green,
    );
    let del_g = ui.painter().layout_no_wrap(
        format!("−{}", edit.removed),
        crate::theme::mono_font(11.0),
        theme.red,
    );
    let del_x = right - del_g.size().x;
    let add_x = del_x - 6.0 - add_g.size().x;
    ui.painter().galley(
        egui::pos2(add_x, rect.center().y - add_g.size().y * 0.5),
        add_g,
        theme.green,
    );
    ui.painter().galley(
        egui::pos2(del_x, rect.center().y - del_g.size().y * 0.5),
        del_g,
        theme.red,
    );
    let path_w = (add_x - x - 8.0).max(40.0);
    let tip = if edit.is_created() {
        format!("new file {}", edit.rel)
    } else {
        format!("{} lines + / -", edit.rel)
    };
    let resp = ui.interact(
        egui::Rect::from_min_max(rect.min, egui::pos2(rect.left() + path_w, rect.bottom())),
        ui.scope_id().with(("pending-file", edit.id)),
        Sense::hover(),
    );
    ui.painter().text(
        egui::pos2(x, rect.center().y),
        egui::Align2::LEFT_CENTER,
        crate::design::ellipsize(&edit.rel, path_w, 7.0),
        crate::theme::mono_font(11.5),
        theme.text_dim,
    );
    resp.on_hover_text(tip);

    let apply_rect = egui::Rect::from_min_size(
        egui::pos2(rect.right() - buttons_w, rect.center().y - 10.0),
        egui::vec2(apply_w, 20.0),
    );
    let reject_rect = egui::Rect::from_min_size(
        egui::pos2(rect.right() - reject_w - 2.0, rect.center().y - 10.0),
        egui::vec2(reject_w, 20.0),
    );
    for (r, label, tip, accent, action) in [
        (
            apply_rect,
            "Apply",
            "Write the staged edit to disk",
            theme.accent,
            AgentAction::ApplyPending(edit.id),
        ),
        (
            reject_rect,
            "Reject",
            "Discard the staged edit",
            theme.red,
            AgentAction::RejectPending(edit.id),
        ),
    ] {
        let hit = ui.interact(
            r,
            ui.scope_id().with(("pending-btn", label, edit.id)),
            Sense::click(),
        );
        let hovered = hit.hovered();
        let fill = if hovered {
            super::style::tint(theme.surface_hi, accent, 0.22)
        } else {
            theme.surface_hi
        };
        ui.painter().rect_filled(r, CornerRadius::same(5), fill);
        ui.painter().text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            label,
            crate::theme::ui_medium(11.0),
            if hovered { accent } else { theme.text_dim },
        );
        if hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if hit.on_hover_text(tip).clicked() {
            actions.push(action);
        }
    }
}
