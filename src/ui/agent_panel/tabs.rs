//! Full-bleed session tab strip: one closable tab per open chat session, plus
//! new-chat and the searchable history dropdown.
//!
//! Chrome, not a card: the strip spans the panel edge to edge, tabs fill it
//! edge to edge in the editor's tab language (hairline separators, brand top
//! line on the active tab) and the action lane on the right is fixed so a
//! clipped tab can never run under the buttons. Scrolling is done by hand so
//! the band never grows a scrollbar and the brand line sits exactly on the
//! strip's top edge. Closing a tab only hides it from the strip — the saved
//! conversation stays in history, where the dropdown can reopen, rename or
//! (after a confirm) delete it.

use super::style::{hover_fill, icon_button, shimmer, tint, STRIP_H, TAB_H};
use super::{open_sessions, session_label, AgentAction, AgentData, AgentUi};
use crate::agent::sessions::{timestamp_label, SessionRecord};
use crate::icons::Icon;
use crate::theme::Theme;
use egui::{Color32, CornerRadius, Margin, Pos2, Rect, Sense, Stroke, Ui, Vec2};

const ACTIONS_W: f32 = 64.0;
/// Room a tab keeps on its right edge for its close button.
const CLOSE_W: f32 = 20.0;
/// History dropdown geometry.
const HISTORY_W: f32 = 340.0;
const HISTORY_H: f32 = 400.0;
const SEARCH_H: f32 = 38.0;
const ROW_H: f32 = 44.0;

pub fn strip(
    ui: &mut Ui,
    data: &AgentData,
    state: &mut AgentUi,
    theme: &Theme,
    actions: &mut Vec<AgentAction>,
) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, STRIP_H), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, theme.surface);
    ui.painter().line_segment(
        [
            egui::pos2(rect.left(), rect.bottom() - 0.5),
            egui::pos2(rect.right(), rect.bottom() - 0.5),
        ],
        Stroke::new(1.0, theme.border),
    );

    let tabs_w = (width - ACTIONS_W).max(60.0);

    // No sessions in hand yet: two placeholder tabs keep the strip's shape
    // while the folder's conversations arrive.
    if data.sessions.is_empty() && data.sessions_loading {
        let time = ui.input(|i| i.time);
        let clip = Rect::from_min_size(rect.left_top(), egui::vec2(tabs_w, TAB_H));
        for (i, w) in [128.0_f32, 96.0].iter().enumerate() {
            let left = rect.left() + if i == 0 { 0.0 } else { 128.0 };
            if left > clip.right() {
                break;
            }
            let tab = Rect::from_min_size(Pos2::new(left, rect.top()), Vec2::new(*w, TAB_H));
            ui.painter().line_segment(
                [
                    egui::pos2(tab.right(), tab.top()),
                    egui::pos2(tab.right(), tab.bottom()),
                ],
                Stroke::new(1.0, theme.border_soft),
            );
            let bone = Rect::from_center_size(tab.center(), egui::vec2(*w * 0.52, 8.0));
            shimmer(ui, bone, 4.0, theme, time + i as f64 * 0.35);
        }
        ui.ctx().request_repaint();
    }

    // Only open chats get a tab; closed ones live on in the history dropdown.
    let tabs: Vec<(String, String, bool)> = open_sessions(data)
        .into_iter()
        .map(|sess| {
            let title = data
                .title_for(&sess.id)
                .map(session_label)
                .unwrap_or_else(|| "New session".to_string());
            (
                sess.id.clone(),
                title,
                data.active.as_deref() == Some(sess.id.as_str()),
            )
        })
        .collect();
    let widths: Vec<f32> = tabs.iter().map(|(_, t, _)| tab_width(ui, t)).collect();
    let content_w: f32 = widths.iter().sum();

    // Wheel over the strip walks the tabs sideways; the offset lives in the
    // widget's own temp storage so it survives frames without a scroll area.
    let offset_id = ui.scope_id().with("session-tabs-offset");
    let mut offset = ui.data(|d| d.get_temp::<f32>(offset_id)).unwrap_or(0.0);
    let max_offset = (content_w - tabs_w).max(0.0);
    // The tab widgets sit on top of the strip, so ask the layer directly
    // instead of the strip's own response — otherwise hover never lands here.
    let band = Rect::from_min_size(rect.left_top(), egui::vec2(tabs_w, TAB_H));
    if max_offset > 0.0 && ui.ctx().rect_contains_pointer(ui.layer_id(), band) {
        let delta = ui.input_mut(|i| {
            let d = i.smooth_scroll_delta.y + i.smooth_scroll_delta.x;
            if d.abs() > 0.01 {
                // Swallow the wheel so the transcript underneath stays put.
                i.smooth_scroll_delta = egui::Vec2::ZERO;
            }
            d
        });
        if delta.abs() > 0.01 {
            offset -= delta;
            ui.ctx().request_repaint();
        }
    }
    offset = offset.clamp(0.0, max_offset);
    ui.data_mut(|d| d.insert_temp(offset_id, offset));

    let clip = Rect::from_min_size(rect.left_top(), egui::vec2(tabs_w, TAB_H));
    let painter = ui.painter().with_clip_rect(clip);
    let mut x = rect.left() - offset;
    for (i, ((id, title, active), w)) in tabs.iter().zip(widths.iter()).enumerate() {
        let tab = Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(*w, TAB_H));
        let hit = ui.interact(
            tab.intersect(clip),
            ui.scope_id().with(("session-tab", i)),
            Sense::click(),
        );
        if hit.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let close_hit = ui.interact(
            tab_close_rect(tab).intersect(clip),
            ui.scope_id().with(("session-tab-close", i)),
            Sense::click(),
        );
        if close_hit.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        paint_tab(
            &painter,
            tab,
            title,
            *active,
            hit.hovered(),
            close_hit.hovered(),
            theme,
        );
        if close_hit.clicked() {
            actions.push(AgentAction::CloseSession(id.clone()));
        } else if hit.clicked() {
            actions.push(AgentAction::SelectSession(id.clone()));
        }
        x += w;
    }

    // Fade the scrollable edge so a clipped tab reads as "more to the right"
    // instead of a sliced word.
    if content_w > tabs_w + 0.5 {
        let fade_w = 18.0;
        let left = rect.left() + tabs_w - fade_w;
        let top = rect.top();
        let bottom = rect.top() + TAB_H;
        let mut mesh = egui::Mesh::default();
        let base = theme.surface;
        let idx = mesh.vertices.len() as u32;
        mesh.colored_vertex(egui::pos2(left, top), Color32::TRANSPARENT);
        mesh.colored_vertex(egui::pos2(left + fade_w, top), base);
        mesh.colored_vertex(egui::pos2(left + fade_w, bottom), base);
        mesh.colored_vertex(egui::pos2(left, bottom), Color32::TRANSPARENT);
        mesh.add_triangle(idx, idx + 1, idx + 2);
        mesh.add_triangle(idx, idx + 2, idx + 3);
        ui.painter().add(mesh);
    }

    // Action lane, pinned to the panel's right edge: history then new chat.
    let lane = Rect::from_min_max(
        Pos2::new(rect.right() - ACTIONS_W, rect.top()),
        Pos2::new(rect.right(), rect.top() + TAB_H),
    );
    let mut row = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(lane)
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    row.spacing_mut().item_spacing.x = 2.0;
    row.add_space(4.0);
    let history = icon_button(&mut row, Icon::History, 24.0, "Chat history", theme);
    if history.clicked() {
        let open = !state.history_open;
        state.history_open = open;
        state.history_focus = open;
        state.history_query.clear();
        state.history_confirm = None;
        state.history_rename = None;
        state.history_rename_draft.clear();
    }
    if icon_button(&mut row, Icon::Plus, 24.0, "New session", theme).clicked() {
        actions.push(AgentAction::NewSession);
    }
    if state.history_open {
        history_popup(ui.ctx(), history.rect, data, state, theme, actions);
    }
}

fn tab_width(ui: &Ui, title: &str) -> f32 {
    let galley = ui.painter().layout_no_wrap(
        title.to_owned(),
        crate::theme::ui_font(12.5),
        Color32::WHITE,
    );
    (galley.size().x + 24.0 + CLOSE_W).clamp(64.0, 200.0)
}

/// The square a tab reserves on its right edge for its close button.
fn tab_close_rect(tab: Rect) -> Rect {
    Rect::from_center_size(
        Pos2::new(tab.right() - CLOSE_W * 0.5 - 4.0, tab.center().y),
        Vec2::splat(18.0),
    )
}

fn paint_tab(
    painter: &egui::Painter,
    rect: Rect,
    title: &str,
    active: bool,
    hovered: bool,
    close_hovered: bool,
    theme: &Theme,
) {
    if !active && hovered {
        painter.rect_filled(rect, CornerRadius::ZERO, hover_fill());
    }
    if active {
        painter.rect_filled(
            Rect::from_min_max(rect.min, egui::pos2(rect.right(), rect.bottom() + 1.0)),
            CornerRadius::ZERO,
            theme.panel,
        );
        // Brand line flush with the strip's top edge.
        painter.rect_filled(
            Rect::from_min_size(rect.left_top(), egui::vec2(rect.width(), 2.0)),
            CornerRadius::ZERO,
            theme.accent,
        );
    }
    painter.line_segment(
        [rect.right_top(), rect.right_bottom()],
        Stroke::new(1.0, theme.border),
    );
    painter.text(
        egui::pos2(rect.left() + 12.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        crate::design::ellipsize(title, (rect.width() - 40.0).max(12.0), 6.2),
        crate::theme::ui_font(12.5),
        if active { theme.text } else { theme.text_dim },
    );
    let close = tab_close_rect(rect);
    if close_hovered {
        painter.rect_filled(close, CornerRadius::same(4), hover_fill());
    }
    crate::icons::paint(
        painter,
        Rect::from_center_size(close.center(), Vec2::splat(11.0)),
        Icon::Close,
        if close_hovered {
            theme.text
        } else if active {
            theme.text_dim
        } else {
            theme.text_faint
        },
        1.1,
    );
}

/// Custom dropdown under the history button: a search field over every saved
/// conversation, newest first, each with rename and a confirmed delete.
fn history_popup(
    ctx: &egui::Context,
    anchor: Rect,
    data: &AgentData,
    state: &mut AgentUi,
    theme: &Theme,
    actions: &mut Vec<AgentAction>,
) {
    let mut close = false;
    let mut popup_rect = Rect::NOTHING;
    // Keep the popup's shadow clear of the window edge.
    let screen_right = ctx.content_rect().right();
    let right = anchor.right().min(screen_right - 28.0);
    egui::Area::new(egui::Id::unique("agent-history-popup"))
        .order(crate::ui::MODAL_ORDER)
        .fixed_pos(egui::pos2(right, anchor.bottom() + 4.0))
        .pivot(egui::Align2::RIGHT_TOP)
        // A search dropdown opens instantly: no fade hiding the list.
        .fade_in(false)
        .show(ctx, |ui| {
            let shown = egui::Frame::new()
                .fill(theme.surface_hi)
                .stroke(Stroke::new(1.0, theme.border_strong))
                .corner_radius(CornerRadius::same(10))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 10],
                    blur: 26,
                    spread: 0,
                    color: Color32::from_black_alpha(90),
                })
                .inner_margin(Margin::same(0))
                .show(ui, |ui| {
                    ui.set_width(HISTORY_W);
                    ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);

                    // Search field: icon on the left, auto-focused on open.
                    let (bar, _) =
                        ui.allocate_exact_size(egui::vec2(HISTORY_W, SEARCH_H), Sense::hover());
                    let edit_rect = Rect::from_min_max(
                        egui::pos2(bar.left() + 32.0, bar.top() + 6.0),
                        egui::pos2(bar.right() - 8.0, bar.bottom() - 6.0),
                    );
                    let search = crate::ui::input(
                        ui,
                        edit_rect,
                        &mut state.history_query,
                        crate::ui::Field::new("agent-history-search", 12.5, theme)
                            .hint("Search chats…"),
                    );
                    if state.history_focus {
                        search.request_focus();
                        state.history_focus = false;
                    }
                    crate::icons::paint(
                        ui.painter(),
                        Rect::from_min_size(
                            egui::pos2(bar.left() + 12.0, bar.top() + 12.0),
                            Vec2::splat(14.0),
                        ),
                        Icon::Search,
                        if search.has_focus() {
                            theme.text_dim
                        } else {
                            theme.text_faint
                        },
                        1.1,
                    );
                    ui.painter().line_segment(
                        [
                            egui::pos2(bar.left(), bar.bottom() - 0.5),
                            egui::pos2(bar.right(), bar.bottom() - 0.5),
                        ],
                        Stroke::new(1.0, theme.border),
                    );

                    let entries: Vec<&SessionRecord> = data.store.filtered(&state.history_query);
                    if entries.is_empty() {
                        let msg = if state.history_query.trim().is_empty() {
                            "No saved chats yet"
                        } else {
                            "No chats match your search"
                        };
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(HISTORY_W, 64.0), Sense::hover());
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            msg,
                            crate::theme::ui_font(12.0),
                            theme.text_faint,
                        );
                        return;
                    }
                    egui::ScrollArea::vertical()
                        .id_salt("agent-history-list")
                        .max_height(HISTORY_H - SEARCH_H - 2.0)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
                            for rec in entries {
                                if history_row(ui, rec, data, state, theme, actions) {
                                    close = true;
                                }
                            }
                        });
                });
            popup_rect = shown.response.rect;
        });

    let clicked_outside = ctx.input(|i| {
        i.pointer.any_click()
            && i.pointer
                .interact_pos()
                .map(|p| !anchor.expand(4.0).contains(p) && !popup_rect.expand(4.0).contains(p))
                .unwrap_or(false)
    });
    let escape = state.history_rename.is_none() && ctx.input(|i| i.key_pressed(egui::Key::Escape));
    if clicked_outside || escape {
        close = true;
    }
    if close {
        state.history_open = false;
        state.history_query.clear();
        state.history_confirm = None;
        state.history_rename = None;
        state.history_rename_draft.clear();
    }
}

/// One saved conversation in the history dropdown. Returns true when the popup
/// should close because a chat was opened or deleted.
fn history_row(
    ui: &mut Ui,
    rec: &SessionRecord,
    data: &AgentData,
    state: &mut AgentUi,
    theme: &Theme,
    actions: &mut Vec<AgentAction>,
) -> bool {
    let w = ui.available_width();
    let title = data
        .title_for(&rec.id)
        .map(session_label)
        .unwrap_or_else(|| rec.display_title());

    if state.history_confirm.as_deref() == Some(rec.id.as_str()) {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(w, ROW_H), Sense::hover());
        let bg = Rect::from_min_max(
            egui::pos2(rect.left() + 6.0, rect.top() + 2.0),
            egui::pos2(rect.right() - 6.0, rect.bottom() - 2.0),
        );
        ui.painter().rect(
            bg,
            CornerRadius::same(6),
            tint(theme.surface_hi, theme.red, 0.10),
            Stroke::new(1.0, tint(theme.border, theme.red, 0.35)),
            egui::StrokeKind::Inside,
        );
        ui.painter().text(
            egui::pos2(rect.left() + 14.0, rect.top() + 14.0),
            egui::Align2::LEFT_CENTER,
            "Delete chat?",
            crate::theme::ui_font(12.0),
            theme.text,
        );
        ui.painter().text(
            egui::pos2(rect.left() + 14.0, rect.top() + 31.0),
            egui::Align2::LEFT_CENTER,
            crate::design::ellipsize(&title, (w - 24.0 - 122.0).max(24.0), 6.0),
            crate::theme::ui_font(11.0),
            theme.text_faint,
        );
        let cancel_rect = Rect::from_center_size(
            egui::pos2(rect.right() - 104.0, rect.center().y),
            egui::vec2(52.0, 24.0),
        );
        let delete_rect = Rect::from_center_size(
            egui::pos2(rect.right() - 42.0, rect.center().y),
            egui::vec2(60.0, 24.0),
        );
        let cancel = chip(ui, cancel_rect, "Cancel", theme, false);
        let delete = chip(ui, delete_rect, "Delete", theme, true);
        if cancel.clicked() {
            state.history_confirm = None;
        } else if delete.clicked() {
            state.history_confirm = None;
            actions.push(AgentAction::DeleteSession(rec.id.clone()));
            return true;
        }
        return false;
    }

    if state.history_rename.as_deref() == Some(rec.id.as_str()) {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(w, ROW_H), Sense::hover());
        let field_rect = Rect::from_min_max(
            egui::pos2(rect.left() + 10.0, rect.top() + 9.0),
            egui::pos2(rect.right() - 34.0, rect.bottom() - 9.0),
        );
        ui.painter().rect(
            field_rect,
            CornerRadius::same(5),
            theme.surface,
            Stroke::new(1.0, theme.border_strong),
            egui::StrokeKind::Inside,
        );
        let resp = crate::ui::input(
            ui,
            field_rect.shrink2(egui::vec2(5.0, 0.0)),
            &mut state.history_rename_draft,
            crate::ui::Field::new("agent-history-rename", 12.0, theme),
        );
        if !resp.has_focus() {
            resp.request_focus();
        }
        let ok_rect = Rect::from_center_size(
            egui::pos2(rect.right() - 18.0, rect.center().y),
            Vec2::splat(24.0),
        );
        let ok = ui
            .interact(
                ok_rect,
                ui.scope_id().with(("history-rename-ok", rec.id.as_str())),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if ok.hovered() {
            ui.painter()
                .rect_filled(ok_rect, CornerRadius::same(5), hover_fill());
        }
        crate::icons::paint(
            ui.painter(),
            Rect::from_center_size(ok_rect.center(), Vec2::splat(13.0)),
            Icon::Check,
            if ok.hovered() {
                theme.text
            } else {
                theme.text_dim
            },
            1.1,
        );
        let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if enter || ok.clicked() {
            let title = state.history_rename_draft.trim().to_string();
            if !title.is_empty() {
                actions.push(AgentAction::RenameSessionTo {
                    id: rec.id.clone(),
                    title,
                });
            }
            state.history_rename = None;
            state.history_rename_draft.clear();
        } else if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            state.history_rename = None;
            state.history_rename_draft.clear();
        }
        return false;
    }

    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, ROW_H), Sense::click());
    let row_resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let hovered = row_resp.hovered();
    let active = data.active.as_deref() == Some(rec.id.as_str());
    if hovered || active {
        let bg = Rect::from_min_max(
            egui::pos2(rect.left() + 6.0, rect.top() + 2.0),
            egui::pos2(rect.right() - 6.0, rect.bottom() - 2.0),
        );
        ui.painter().rect_filled(
            bg,
            CornerRadius::same(6),
            if active {
                tint(theme.surface_hi, theme.accent, 0.10)
            } else {
                hover_fill()
            },
        );
    }
    let title_w = (w - 28.0 - 52.0).max(40.0);
    ui.painter().text(
        egui::pos2(rect.left() + 14.0, rect.top() + 14.0),
        egui::Align2::LEFT_CENTER,
        crate::design::ellipsize(&title, title_w, 6.2),
        crate::theme::ui_font(12.5),
        if active { theme.text } else { theme.text_dim },
    );
    let date = timestamp_label(rec.updated_at);
    let usage = rec.usage_label();
    let sub = match (date.is_empty(), usage.is_empty()) {
        (_, true) => date,
        (true, false) => usage,
        (false, false) => format!("{date} · {usage}"),
    };
    ui.painter().text(
        egui::pos2(rect.left() + 14.0, rect.top() + 31.0),
        egui::Align2::LEFT_CENTER,
        crate::design::ellipsize(&sub, title_w, 6.0),
        crate::theme::ui_font(11.0),
        theme.text_faint,
    );

    let mut open = row_resp.clicked();
    if hovered {
        let rename_rect = Rect::from_center_size(
            egui::pos2(rect.right() - 42.0, rect.center().y),
            Vec2::splat(22.0),
        );
        let delete_rect = Rect::from_center_size(
            egui::pos2(rect.right() - 20.0, rect.center().y),
            Vec2::splat(22.0),
        );
        let rename = ui
            .interact(
                rename_rect,
                ui.scope_id().with(("history-rename", rec.id.as_str())),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let delete = ui
            .interact(
                delete_rect,
                ui.scope_id().with(("history-delete", rec.id.as_str())),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if rename.hovered() {
            ui.painter()
                .rect_filled(rename_rect, CornerRadius::same(5), hover_fill());
        }
        if delete.hovered() {
            ui.painter()
                .rect_filled(delete_rect, CornerRadius::same(5), hover_fill());
        }
        crate::icons::paint(
            ui.painter(),
            Rect::from_center_size(rename_rect.center(), Vec2::splat(12.0)),
            Icon::Pencil,
            if rename.hovered() {
                theme.text
            } else {
                theme.text_faint
            },
            1.1,
        );
        crate::icons::paint(
            ui.painter(),
            Rect::from_center_size(delete_rect.center(), Vec2::splat(12.0)),
            Icon::Trash,
            if delete.hovered() {
                theme.red
            } else {
                theme.text_faint
            },
            1.1,
        );
        if rename.clicked() {
            state.history_rename = Some(rec.id.clone());
            state.history_rename_draft = title.clone();
            state.history_confirm = None;
            open = false;
        }
        if delete.clicked() {
            state.history_confirm = Some(rec.id.clone());
            open = false;
        }
    }
    if open {
        actions.push(AgentAction::SelectSession(rec.id.clone()));
        return true;
    }
    false
}

/// Tiny rounded text button used by the dropdown's delete confirmation.
fn chip(ui: &mut Ui, rect: Rect, label: &str, theme: &Theme, danger: bool) -> egui::Response {
    let resp = ui
        .interact(
            rect,
            ui.scope_id()
                .with(("history-chip", label, rect.min.x as i32)),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let hovered = resp.hovered();
    let (fill, edge, fg) = if danger {
        (
            tint(
                theme.surface_hi,
                theme.red,
                if hovered { 0.28 } else { 0.16 },
            ),
            tint(theme.border, theme.red, 0.55),
            if hovered { theme.text } else { theme.red },
        )
    } else {
        (
            if hovered {
                hover_fill()
            } else {
                Color32::TRANSPARENT
            },
            theme.border,
            if hovered { theme.text } else { theme.text_dim },
        )
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(5),
        fill,
        Stroke::new(1.0, edge),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        crate::theme::ui_font(11.0),
        fg,
    );
    resp
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::types::SessionInfo;

    fn context() -> egui::Context {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        crate::theme::apply_style(&ctx, 12.5, 1.0);
        ctx
    }

    fn session(id: &str, title: &str) -> SessionInfo {
        serde_json::from_value(serde_json::json!({
            "id": id,
            "title": title,
            "time": {"created": 1u64, "updated": 2u64}
        }))
        .expect("session json")
    }

    fn sample() -> AgentData {
        let mut data = AgentData::default();
        data.sessions = vec![
            session("a", "First session"),
            session("b", "Second session"),
        ];
        data.store
            .upsert_server(&data.sessions, "C:/work/app", 1000);
        data.active = Some("a".to_string());
        data
    }

    fn click(at: Pos2) -> Vec<egui::Event> {
        vec![
            egui::Event::PointerMoved(at),
            egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    }

    fn run(
        ctx: &egui::Context,
        data: &AgentData,
        state: &mut AgentUi,
        events: Vec<egui::Event>,
    ) -> (egui::FullOutput, Vec<AgentAction>) {
        let size = egui::vec2(600.0, 120.0);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            events,
            ..Default::default()
        };
        let mut actions = Vec::new();
        let mut out = ctx.run_ui(input, |ui| {
            ui.set_min_size(size);
            strip(ui, data, state, &crate::theme::DARK, &mut actions);
        });
        out.textures_delta.clear();
        (out, actions)
    }

    fn texts(out: &egui::FullOutput) -> Vec<(String, egui::Rect)> {
        let mut found = Vec::new();
        for shape in &out.shapes {
            if let egui::epaint::Shape::Text(t) = &shape.shape {
                found.push((
                    t.galley.text().to_string(),
                    egui::Rect::from_min_size(t.pos, t.galley.size()),
                ));
            }
        }
        found
    }

    fn title_pos(out: &egui::FullOutput, needle: &str) -> egui::Pos2 {
        for shape in &out.shapes {
            if let egui::epaint::Shape::Text(t) = &shape.shape {
                if t.galley.text().contains(needle) {
                    return egui::Rect::from_min_size(t.pos, t.galley.size()).center();
                }
            }
        }
        panic!("session tab title {needle:?} not painted");
    }

    fn text_center(out: &egui::FullOutput, label: &str) -> egui::Pos2 {
        texts(out)
            .into_iter()
            .find(|(t, _)| t == label)
            .unwrap_or_else(|| panic!("text {label:?} not painted"))
            .1
            .center()
    }

    /// Centre of the first tab's painted close glyph (the X on tab 0).
    fn close_pos(out: &egui::FullOutput) -> egui::Pos2 {
        let glyph = Icon::Close.glyph();
        for (t, rect) in texts(out) {
            if t == glyph {
                return rect.center();
            }
        }
        panic!("tab close glyph not painted");
    }

    #[test]
    fn session_tab_and_action_buttons_show_pointer() {
        let ctx = context();
        let data = sample();
        let mut state = AgentUi::default();

        let _ = run(&ctx, &data, &mut state, vec![]);
        let (out, _) = run(&ctx, &data, &mut state, vec![]);
        let tab = title_pos(&out, "First sessi");
        let (out, _) = run(
            &ctx,
            &data,
            &mut state,
            vec![egui::Event::PointerMoved(tab)],
        );
        assert_eq!(
            out.platform_output.cursor_icon,
            egui::CursorIcon::PointingHand,
            "session tab must show the pointing hand"
        );

        let close = close_pos(&out);
        let (out, _) = run(
            &ctx,
            &data,
            &mut state,
            vec![egui::Event::PointerMoved(close)],
        );
        assert_eq!(
            out.platform_output.cursor_icon,
            egui::CursorIcon::PointingHand,
            "tab close button must show the pointing hand"
        );

        let plus = egui::pos2(600.0 - 4.0 - 24.0 - 2.0 - 12.0, TAB_H * 0.5);
        let (out, _) = run(
            &ctx,
            &data,
            &mut state,
            vec![egui::Event::PointerMoved(plus)],
        );
        assert_eq!(
            out.platform_output.cursor_icon,
            egui::CursorIcon::PointingHand,
            "new-session + must show the pointing hand"
        );

        let history = egui::pos2(600.0 - 4.0 - 12.0, TAB_H * 0.5);
        let (out, _) = run(
            &ctx,
            &data,
            &mut state,
            vec![egui::Event::PointerMoved(history)],
        );
        assert_eq!(
            out.platform_output.cursor_icon,
            egui::CursorIcon::PointingHand,
            "history button must show the pointing hand"
        );
    }

    #[test]
    fn close_button_closes_the_chat_without_deleting_it() {
        let ctx = context();
        let mut data = sample();
        let mut state = AgentUi::default();
        let _ = run(&ctx, &data, &mut state, vec![]);
        let (out, _) = run(&ctx, &data, &mut state, vec![]);
        let close = close_pos(&out);
        let (_, actions) = run(&ctx, &data, &mut state, click(close));
        assert_eq!(actions.len(), 1, "one action per click");
        assert!(
            matches!(&actions[0], AgentAction::CloseSession(id) if id == "a"),
            "the tab close button closes chat a: {actions:?}"
        );

        // The state transition keeps the saved conversation in the store and
        // moves the active slot to the neighbour.
        let active = super::super::close_session_tab(&mut data, "a");
        assert_eq!(active.as_deref(), Some("b"));
        assert_eq!(data.active.as_deref(), Some("b"));
        assert!(
            data.store.find("a").is_some(),
            "closing a chat never deletes its record"
        );
        let open: Vec<String> = super::super::open_sessions(&data)
            .into_iter()
            .map(|s| s.id.clone())
            .collect();
        assert_eq!(open, vec!["b".to_string()]);
    }

    #[test]
    fn clicking_a_tab_selects_that_chat() {
        let ctx = context();
        let data = sample();
        let mut state = AgentUi::default();
        let _ = run(&ctx, &data, &mut state, vec![]);
        let (out, _) = run(&ctx, &data, &mut state, vec![]);
        let tab = title_pos(&out, "Second sessi");
        let (_, actions) = run(&ctx, &data, &mut state, click(tab));
        assert!(
            matches!(&actions[..], [AgentAction::SelectSession(id)] if id == "b"),
            "clicking a tab selects it: {actions:?}"
        );
    }

    #[test]
    fn history_dropdown_filters_by_title_and_content_and_opens_a_chat() {
        let ctx = context();
        let data = sample();
        let mut state = AgentUi::default();
        state.history_open = true;
        state.history_query = "first".to_string();
        let (_, _) = run(&ctx, &data, &mut state, vec![]);
        let (out, _) = run(&ctx, &data, &mut state, vec![]);
        let painted = texts(&out);
        // The tab strips its title short; the dropdown row carries the full one.
        let rows = painted.iter().filter(|(t, _)| t == "First session").count();
        let second = painted
            .iter()
            .filter(|(t, _)| t == "Second session")
            .count();
        assert_eq!(
            rows, 1,
            "matching chat gets a dropdown row under its tab: {painted:?}"
        );
        assert_eq!(
            second, 1,
            "non-matching chat keeps only its tab, no row: {painted:?}"
        );
        assert!(
            painted.iter().any(|(t, _)| t.starts_with("First sessi")),
            "the matching chat keeps its tab too: {painted:?}"
        );

        // Clicking the dropdown row opens that chat.
        let row = text_center(&out, "First session");
        let (_, actions) = run(&ctx, &data, &mut state, click(row));
        assert!(
            matches!(&actions[..], [AgentAction::SelectSession(id)] if id == "a"),
            "clicking a history row opens the chat: {actions:?}"
        );
        assert!(
            !state.history_open,
            "the popup closes once a chat is chosen"
        );
    }

    #[test]
    fn history_search_matches_message_content() {
        let ctx = context();
        let mut data = sample();
        let mut store = data.store.clone();
        let msg = |role: &str, text: &str| -> crate::agent::types::Message {
            serde_json::from_value(serde_json::json!({
                "info": {"role": role},
                "parts": [{"type": "text", "text": text}]
            }))
            .unwrap()
        };
        store.sync_messages(
            "b",
            &[msg("user", "Please explain the tokenizer quirk in detail")],
            None,
            2000,
        );
        data.store = store;
        let mut state = AgentUi::default();
        state.history_open = true;
        state.history_query = "tokenizer quirk".to_string();
        let (_, _) = run(&ctx, &data, &mut state, vec![]);
        let (out, _) = run(&ctx, &data, &mut state, vec![]);
        let painted = texts(&out);
        let second = painted
            .iter()
            .filter(|(t, _)| t == "Second session")
            .count();
        let first = painted.iter().filter(|(t, _)| t == "First session").count();
        let stamped = painted.iter().filter(|(t, _)| t == "Jan 1, 00:00").count();
        assert_eq!(
            second, 2,
            "content match shows the row under its tab: {painted:?}"
        );
        assert_eq!(
            stamped, 1,
            "exactly one dropdown row is painted: {painted:?}"
        );
        assert_eq!(
            first, 0,
            "title-only chat gets no dropdown row: {painted:?}"
        );
    }

    #[test]
    fn history_delete_waits_for_confirmation() {
        let ctx = context();
        let mut data = sample();
        data.store.rename("a", "Fix parser bug");
        let mut state = AgentUi::default();
        state.history_open = true;
        state.history_confirm = Some("a".to_string());
        let (_, _) = run(&ctx, &data, &mut state, vec![]);
        let (out, _) = run(&ctx, &data, &mut state, vec![]);
        let labels: Vec<String> = texts(&out).into_iter().map(|(t, _)| t).collect();
        assert!(
            labels.iter().any(|t| t == "Delete chat?"),
            "confirm row painted: {labels:?}"
        );

        let cancel = text_center(&out, "Cancel");
        let (_, actions) = run(&ctx, &data, &mut state, click(cancel));
        assert!(actions.is_empty(), "Cancel deletes nothing: {actions:?}");
        assert_eq!(state.history_confirm, None);

        state.history_confirm = Some("a".to_string());
        let (_, _) = run(&ctx, &data, &mut state, vec![]);
        let (out, _) = run(&ctx, &data, &mut state, vec![]);
        let delete = text_center(&out, "Delete");
        let (_, actions) = run(&ctx, &data, &mut state, click(delete));
        assert!(
            matches!(&actions[..], [AgentAction::DeleteSession(id)] if id == "a"),
            "confirmed Delete removes the record: {actions:?}"
        );
    }
}
