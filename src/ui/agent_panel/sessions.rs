//! Agent panel chrome for conversations: the collapsible session sidebar
//! (search, rename, delete with undo), the header with the split toggle and
//! active-chat usage line, and the per-pane session picker in split mode.

use super::style;
use super::{session_label, AgentAction, AgentData, AgentUi, UndoDelete};
use crate::agent::sessions::{session_items, SessionListItem, SessionUsage};
use crate::icons::Icon;
use crate::theme::{self, Theme};
use egui::{
    Align, Align2, Color32, CornerRadius, Layout, Margin, Pos2, Rect, RichText, Sense, Stroke, Ui,
    Vec2,
};

pub const HEADER_H: f32 = 34.0;
pub const USAGE_H: f32 = 20.0;
pub const PANE_HEADER_H: f32 = 44.0;
pub const ROW_H: f32 = 54.0;
const UNDO_H: f32 = 30.0;

pub fn child_ui(ui: &mut Ui, rect: Rect, layout: Layout) -> Ui {
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(layout));
    child.set_clip_rect(rect);
    child
}

/// Compact usage summary for a chat header line.
pub fn usage_line(usage: &SessionUsage, messages: usize) -> String {
    if usage.is_empty() {
        return String::new();
    }
    let mut out = usage.label();
    if messages > 0 {
        out.push_str(&format!(
            " · {} {}",
            messages,
            if messages == 1 { "message" } else { "messages" }
        ));
    }
    out
}

/// Panel header: sidebar toggle, active chat title, split toggle.
pub fn header(
    ui: &mut Ui,
    data: &AgentData,
    state: &mut AgentUi,
    theme: &Theme,
    prefs: super::AgentPrefs<'_>,
    actions: &mut Vec<AgentAction>,
) {
    let rect = ui.max_rect();
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, theme.surface);
    ui.painter().line_segment(
        [
            Pos2::new(rect.left(), rect.bottom() - 0.5),
            Pos2::new(rect.right(), rect.bottom() - 0.5),
        ],
        Stroke::new(1.0, theme.border),
    );
    let row_rect = Rect::from_min_max(
        Pos2::new(rect.left() + 8.0, rect.top()),
        Pos2::new(rect.right() - 8.0, rect.bottom()),
    );
    let mut row = child_ui(ui, row_rect, Layout::left_to_right(Align::Center));
    row.spacing_mut().item_spacing.x = 6.0;
    if style::icon_button(
        &mut row,
        Icon::PanelLeft,
        24.0,
        "Toggle chat sidebar",
        theme,
    )
    .clicked()
    {
        actions.push(AgentAction::ToggleSessionSidebar);
    }
    if style::icon_button(&mut row, Icon::Plus, 24.0, "New chat", theme).clicked() {
        actions.push(AgentAction::NewSession);
    }

    let title = data
        .active_title()
        .map(session_label)
        .unwrap_or_else(|| "New chat".to_string());
    let avail = row.available_width();
    let split_w = 74.0;
    let max_title = (avail - split_w).max(24.0);
    let title_w = row
        .painter()
        .layout_no_wrap(title.clone(), theme::ui_medium(12.5), theme.text)
        .size()
        .x
        .min(max_title);
    let (trect, _) = row.allocate_exact_size(
        Vec2::new(title_w.max(20.0), row.available_height()),
        Sense::hover(),
    );
    row.painter().text(
        Pos2::new(trect.left(), trect.center().y),
        Align2::LEFT_CENTER,
        crate::design::ellipsize(&title, max_title, 6.2),
        theme::ui_medium(12.5),
        theme.text,
    );
    let mut model_rect: Option<Rect> = None;
    row.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let label = if state.split { "Close" } else { "Split" };
        let resp = style::small_button(ui, label, theme, true).on_hover_text(
            RichText::new("Toggle Split Chat")
                .size(11.0)
                .color(theme.text_dim),
        );
        if resp.clicked() {
            actions.push(AgentAction::ToggleSplit);
        }
        // Compact model picker: lists the configured / available models and
        // switches the active conversation's model.
        let model_label = prefs
            .model
            .map(|m| m.label())
            .filter(|l| !l.is_empty())
            .unwrap_or_else(|| "Auto".to_string());
        let cap = (ui.available_width().max(0.0) - 70.0).clamp(70.0, 180.0);
        let chip = style::dd_chip(
            ui,
            Icon::Cpu,
            &crate::design::ellipsize(&model_label, cap, 6.2),
            theme,
            state.header_model_open,
        )
        .on_hover_text(
            RichText::new("Switch model for this session")
                .size(11.0)
                .color(theme.text_dim),
        );
        if chip.clicked() {
            state.header_model_open = !state.header_model_open;
            state.model_anchor = Some(chip.rect);
        }
        model_rect = Some(chip.rect);
    });
    if state.header_model_open {
        let anchor = state.model_anchor.or(model_rect).unwrap_or(rect);
        header_model_picker(ui.ctx(), anchor, data, state, theme, prefs, actions);
    }
    let _ = model_rect;
}

/// Header model dropdown anchored under the model chip.
fn header_model_picker(
    ctx: &egui::Context,
    anchor: Rect,
    data: &AgentData,
    state: &mut AgentUi,
    theme: &Theme,
    prefs: super::AgentPrefs<'_>,
    actions: &mut Vec<AgentAction>,
) {
    let mut close = false;
    let mut chosen: Option<crate::agent::types::ModelRef> = None;
    let mut auto = false;
    let mut popup_rect = Rect::NOTHING;
    egui::Area::new(egui::Id::unique("header-model-picker"))
        .order(crate::ui::MODAL_ORDER)
        .fixed_pos(Pos2::new(anchor.right(), anchor.bottom() + 4.0))
        .pivot(Align2::RIGHT_TOP)
        .show(ctx, |ui| {
            let shown = egui::Frame::new()
                .fill(theme.surface_hi)
                .stroke(Stroke::new(1.0, theme.border_strong))
                .corner_radius(CornerRadius::same(8))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 10],
                    blur: 26,
                    spread: 0,
                    color: Color32::from_black_alpha(90),
                })
                .inner_margin(Margin::symmetric(6, 6))
                .show(ui, |ui| {
                    ui.set_min_width(210.0);
                    ui.set_max_width(290.0);
                    ui.label(
                        RichText::new("Model for this session")
                            .size(10.0)
                            .color(theme.text_faint),
                    );
                    let current_id = prefs.model.map(|m| m.model_id.as_str()).unwrap_or("");
                    let auto_mark = if current_id.is_empty() { "✓ " } else { "" };
                    if model_row(ui, &format!("{auto_mark}Auto (server default)"), theme).clicked()
                    {
                        auto = true;
                    }
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .id_salt("header-model-list")
                        .max_height(240.0)
                        .show(ui, |ui| {
                            if data.models.is_empty() {
                                ui.label(
                                    RichText::new("No models fetched yet")
                                        .size(11.0)
                                        .color(theme.text_faint),
                                );
                            }
                            let mut provider = String::new();
                            for m in &data.models {
                                if m.provider_label != provider {
                                    provider = m.provider_label.clone();
                                    if !provider.is_empty() {
                                        ui.label(
                                            RichText::new(&provider)
                                                .size(10.0)
                                                .color(theme.text_faint),
                                        );
                                    }
                                }
                                let selected = prefs.model.is_some_and(|c| {
                                    c.provider_id == m.provider_id && c.model_id == m.model_id
                                });
                                let label = if selected {
                                    format!("✓ {}", m.label)
                                } else {
                                    m.label.clone()
                                };
                                if model_row(ui, &label, theme).clicked() {
                                    chosen = Some(m.clone());
                                }
                            }
                            if let Some(cur) = prefs.model {
                                let listed = data.models.iter().any(|m| {
                                    m.provider_id == cur.provider_id && m.model_id == cur.model_id
                                });
                                if !listed && !cur.model_id.is_empty() {
                                    ui.separator();
                                    let m = crate::agent::types::ModelRef {
                                        provider_id: cur.provider_id.clone(),
                                        model_id: cur.model_id.clone(),
                                        label: cur.label(),
                                        provider_label: cur.provider_id.clone(),
                                        variants: Vec::new(),
                                        vision: false,
                                    };
                                    if model_row(
                                        ui,
                                        &format!("✓ {} (configured)", cur.label()),
                                        theme,
                                    )
                                    .clicked()
                                    {
                                        chosen = Some(m);
                                    }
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
    if clicked_outside {
        close = true;
    }
    if auto {
        chosen = Some(crate::agent::types::ModelRef {
            provider_id: String::new(),
            model_id: String::new(),
            label: "Auto".into(),
            provider_label: String::new(),
            variants: Vec::new(),
            vision: false,
        });
    }
    if let Some(m) = chosen {
        actions.push(AgentAction::SetModel(m));
        close = true;
    }
    if close || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        state.header_model_open = false;
    }
}

fn model_row(ui: &mut Ui, label: &str, theme: &Theme) -> egui::Response {
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.0), Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(5), style::hover_fill());
    }
    ui.painter().text(
        Pos2::new(rect.left() + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        crate::design::ellipsize(label, rect.width() - 16.0, 6.2),
        crate::theme::ui_font(12.0),
        if resp.hovered() {
            theme.text
        } else {
            theme.text_dim
        },
    );
    resp
}

/// Active conversation's token/cost line below the header (single pane).
pub fn usage_strip(ui: &mut Ui, data: &AgentData, state: &mut AgentUi, theme: &Theme) {
    let rect = ui.max_rect();
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, theme.panel);
    let id = state.pane_sessions[0]
        .clone()
        .or_else(|| data.active.clone());
    let usage = data.session_usage(id.as_deref());
    let count = data.session_message_count(id.as_deref());
    let text = if usage.is_empty() {
        "No token usage recorded".to_string()
    } else {
        usage_line(&usage, count)
    };
    let color = if usage.is_empty() {
        theme.text_faint
    } else {
        theme.text_dim
    };
    ui.painter().text(
        Pos2::new(rect.left() + 14.0, rect.center().y),
        Align2::LEFT_CENTER,
        crate::design::ellipsize(&text, rect.width() - 24.0, 5.8),
        theme::ui_font(10.8),
        color,
    );
    ui.painter().line_segment(
        [
            Pos2::new(rect.left(), rect.bottom() - 0.5),
            Pos2::new(rect.right(), rect.bottom() - 0.5),
        ],
        Stroke::new(1.0, theme.border_soft),
    );
}

/// Split-pane header: focus badge, per-pane session picker and usage line.
pub fn pane_header(
    ui: &mut Ui,
    data: &AgentData,
    state: &mut AgentUi,
    theme: &Theme,
    pane: usize,
    actions: &mut Vec<AgentAction>,
) {
    let rect = ui.max_rect();
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, theme.surface);
    ui.painter().line_segment(
        [
            Pos2::new(rect.left(), rect.bottom() - 0.5),
            Pos2::new(rect.right(), rect.bottom() - 0.5),
        ],
        Stroke::new(1.0, theme.border),
    );
    let top_rect = Rect::from_min_max(rect.min, Pos2::new(rect.right(), rect.top() + 26.0));
    let mut row = child_ui(
        ui,
        top_rect.shrink2(Vec2::new(6.0, 0.0)),
        Layout::left_to_right(Align::Center),
    );
    row.spacing_mut().item_spacing.x = 5.0;

    // Focus badge A / B: the sidebar assigns clicks to the focused pane.
    let focused = state.focused_pane == pane;
    let (badge, resp) = row.allocate_exact_size(Vec2::splat(18.0), Sense::click());
    ui.painter().rect(
        badge,
        CornerRadius::same(5),
        if focused {
            style::tint(theme.surface_hi, theme.accent, 0.28)
        } else {
            theme.surface_hi
        },
        Stroke::new(
            1.0,
            if focused {
                style::tint(theme.border, theme.accent, 0.55)
            } else {
                theme.border
            },
        ),
        egui::StrokeKind::Inside,
    );
    row.painter().text(
        badge.center(),
        Align2::CENTER_CENTER,
        if pane == 0 { "A" } else { "B" },
        theme::ui_medium(10.5),
        if focused { theme.text } else { theme.text_dim },
    );
    if resp.clicked() {
        state.focused_pane = pane;
    }
    if resp.hovered() {
        row.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let items = session_items(&data.store, &data.sessions, &data.titles, "");
    let current = data.active.clone();
    let selected = current
        .as_deref()
        .map(|id| {
            items
                .iter()
                .find(|i| i.id == id)
                .map(|i| i.title.clone())
                .or_else(|| data.titles.get(id).cloned())
                .or_else(|| data.title_for(id).map(session_label))
                .unwrap_or_else(|| "New chat".into())
        })
        .unwrap_or_else(|| "Pick a chat".into());
    let combo_w = (row.available_width() - 8.0).max(60.0);
    egui::ComboBox::from_id_salt(("pane-session", pane))
        .selected_text(
            RichText::new(crate::design::ellipsize(&selected, combo_w - 24.0, 6.0))
                .size(11.5)
                .color(theme.text),
        )
        .width(combo_w)
        .show_ui(&mut row, |ui| {
            for item in &items {
                let is_current = current.as_deref() == Some(item.id.as_str());
                if ui
                    .selectable_label(is_current, item.title.as_str())
                    .clicked()
                {
                    actions.push(AgentAction::SelectInPane {
                        pane,
                        id: item.id.clone(),
                    });
                }
            }
        });

    // Usage line for this pane's conversation.
    let usage = data.session_usage(data.active.as_deref());
    let count = data.session_message_count(data.active.as_deref());
    let line = if usage.is_empty() {
        "No token usage recorded".to_string()
    } else {
        usage_line(&usage, count)
    };
    ui.painter().text(
        Pos2::new(rect.left() + 8.0, rect.top() + 35.0),
        Align2::LEFT_CENTER,
        crate::design::ellipsize(&line, rect.width() - 16.0, 5.8),
        theme::ui_font(10.5),
        if usage.is_empty() {
            theme.text_faint
        } else {
            theme.text_dim
        },
    );
    let _ = state.sidebar_search.len();
}

/// Collapsible conversation sidebar: search, list, new/rename/delete/undo.
pub fn sidebar(
    ui: &mut Ui,
    data: &AgentData,
    state: &mut AgentUi,
    theme: &Theme,
    actions: &mut Vec<AgentAction>,
) {
    let rect = ui.max_rect();
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, theme.surface);
    let now = ui.input(|i| i.time);
    if state.sidebar_undo.as_ref().is_some_and(|u| now > u.expires) {
        state.sidebar_undo = None;
    }
    let mut top = rect.top() + 4.0;

    // Header row: label + new chat.
    let head_rect = Rect::from_min_max(
        Pos2::new(rect.left() + 10.0, top),
        Pos2::new(rect.right() - 6.0, top + 24.0),
    );
    let mut head = child_ui(ui, head_rect, Layout::left_to_right(Align::Center));
    style::section_label(&mut head, "Chats", theme);
    head.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if style::icon_button(ui, Icon::Plus, 22.0, "New chat", theme).clicked() {
            actions.push(AgentAction::NewSession);
        }
    });
    top += 28.0;

    // Search box.
    let search_rect = Rect::from_min_max(
        Pos2::new(rect.left() + 8.0, top),
        Pos2::new(rect.right() - 8.0, top + 26.0),
    );
    let mut search_ui = child_ui(ui, search_rect, Layout::top_down(Align::Min));
    let _ = crate::ui::field(
        &mut search_ui,
        search_rect.width(),
        &mut state.sidebar_search,
        crate::ui::Field::new("session-search", 11.5, theme).hint("Search chats…"),
        theme,
    );
    top += 32.0;

    let undo_h = if state.sidebar_undo.is_some() {
        UNDO_H
    } else {
        0.0
    };
    let list_rect = Rect::from_min_max(
        Pos2::new(rect.left(), top),
        Pos2::new(rect.right(), (rect.bottom() - undo_h).max(top + 20.0)),
    );
    let items = session_items(
        &data.store,
        &data.sessions,
        &data.titles,
        &state.sidebar_search,
    );
    let pane_ids = state.effective_pane_sessions(data.active.as_deref());
    let split = state.split;
    let mut list_ui = child_ui(ui, list_rect, Layout::top_down(Align::Min));
    list_ui.spacing_mut().item_spacing.y = 2.0;
    if items.is_empty() {
        list_ui.add_space(10.0);
        let msg = if state.sidebar_search.trim().is_empty() {
            "No saved chats yet"
        } else {
            "No chats match your search"
        };
        list_ui.painter().text(
            Pos2::new(list_rect.left() + 12.0, list_rect.top() + 12.0),
            Align2::LEFT_CENTER,
            msg,
            theme::ui_font(11.5),
            theme.text_faint,
        );
    }
    egui::ScrollArea::vertical()
        .id_salt("session-sidebar-list")
        .auto_shrink([false, false])
        .show(&mut list_ui, |ui| {
            let w = ui.available_width();
            for item in &items {
                session_row(ui, item, w, data, state, theme, actions, &pane_ids, split);
            }
        });

    // Undo bar.
    if let Some(undo) = state.sidebar_undo.clone() {
        let bar = Rect::from_min_max(
            Pos2::new(rect.left() + 1.0, rect.bottom() - UNDO_H),
            Pos2::new(rect.right() - 1.0, rect.bottom() - 1.0),
        );
        ui.painter().rect_filled(
            bar,
            CornerRadius::same(5),
            style::tint(theme.surface_hi, theme.accent, 0.10),
        );
        let mut row = child_ui(
            ui,
            bar.shrink2(Vec2::new(8.0, 0.0)),
            Layout::left_to_right(Align::Center),
        );
        row.label(
            RichText::new("Chat deleted")
                .size(11.0)
                .color(theme.text_dim),
        );
        row.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if style::small_button(ui, "Undo", theme, true).clicked() {
                actions.push(AgentAction::RestoreSession(Box::new(undo.record.clone())));
                state.sidebar_undo = None;
            }
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn session_row(
    ui: &mut Ui,
    item: &SessionListItem,
    width: f32,
    data: &AgentData,
    state: &mut AgentUi,
    theme: &Theme,
    actions: &mut Vec<AgentAction>,
    pane_ids: &[Option<String>; 2],
    split: bool,
) {
    let w = width.max(80.0);
    // Rename mode: an inline text field in place of the row.
    if state
        .sidebar_renaming
        .as_ref()
        .is_some_and(|(id, _)| id == &item.id)
    {
        let (row_rect, _) = ui.allocate_exact_size(Vec2::new(w, 34.0), Sense::hover());
        let edit_rect = Rect::from_min_max(
            Pos2::new(row_rect.left() + 6.0, row_rect.top() + 4.0),
            Pos2::new(row_rect.right() - 6.0, row_rect.top() + 28.0),
        );
        let (title, _) = state.sidebar_renaming.as_mut().unwrap();
        let resp = crate::ui::field(
            ui,
            (edit_rect.width() - 8.0).max(40.0),
            title,
            crate::ui::Field::new("session-rename", 11.5, theme),
            theme,
        );
        if !resp.has_focus() {
            resp.request_focus();
        }
        let entered = ui.input(|i| i.key_pressed(egui::Key::Enter));
        let escaped = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if escaped {
            state.sidebar_renaming = None;
        } else if entered || resp.lost_focus() {
            let (id, title) = state.sidebar_renaming.take().unwrap();
            let trimmed = title.trim().to_string();
            if !trimmed.is_empty() {
                actions.push(AgentAction::RenameSessionTo { id, title: trimmed });
            }
        }
        return;
    }

    // Delete confirm mode.
    if state
        .sidebar_confirm_delete
        .as_deref()
        .is_some_and(|id| id == item.id)
    {
        let (row_rect, _) = ui.allocate_exact_size(Vec2::new(w, 40.0), Sense::hover());
        ui.painter().rect(
            row_rect.shrink2(Vec2::new(4.0, 2.0)),
            CornerRadius::same(6),
            style::tint(theme.surface_hi, theme.red, 0.10),
            Stroke::new(1.0, style::tint(theme.border, theme.red, 0.35)),
            egui::StrokeKind::Inside,
        );
        let mut row = child_ui(
            ui,
            row_rect.shrink2(Vec2::new(10.0, 4.0)),
            Layout::left_to_right(Align::Center),
        );
        row.label(RichText::new("Delete chat?").size(11.0).color(theme.text));
        row.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if style::small_button(ui, "Cancel", theme, true).clicked() {
                state.sidebar_confirm_delete = None;
            }
            if style::small_button(ui, "Delete", theme, true).clicked() {
                let record =
                    data.store.find(&item.id).cloned().unwrap_or_else(|| {
                        crate::agent::sessions::SessionRecord::new(item.id.clone())
                    });
                state.sidebar_undo = Some(UndoDelete {
                    record,
                    expires: ui.input(|i| i.time) + 6.0,
                });
                state.sidebar_confirm_delete = None;
                if state.pane_sessions[0].as_deref() == Some(item.id.as_str()) {
                    state.pane_sessions[0] = None;
                }
                if state.pane_sessions[1].as_deref() == Some(item.id.as_str()) {
                    state.pane_sessions[1] = None;
                }
                actions.push(AgentAction::DeleteSession(item.id.clone()));
            }
        });
        return;
    }

    let (row_rect, resp) = ui.allocate_exact_size(Vec2::new(w, ROW_H), Sense::click());
    let active = pane_ids
        .iter()
        .any(|p| p.as_deref() == Some(item.id.as_str()));
    let hovered = resp.hovered();
    if active || hovered {
        ui.painter().rect_filled(
            row_rect.shrink2(Vec2::new(4.0, 1.0)),
            CornerRadius::same(6),
            if active {
                style::tint(theme.surface_hi, theme.accent, 0.14)
            } else {
                style::hover_fill()
            },
        );
    }
    if active {
        ui.painter().rect_filled(
            Rect::from_min_size(
                Pos2::new(row_rect.left() + 4.0, row_rect.top() + 5.0),
                Vec2::new(2.0, ROW_H - 12.0),
            ),
            CornerRadius::same(1),
            theme.accent,
        );
    }

    let mut text_left = row_rect.left() + 11.0;
    // Pane badge (A/B) when split.
    if split {
        let tag = if pane_ids[0].as_deref() == Some(item.id.as_str()) {
            Some("A")
        } else if pane_ids[1].as_deref() == Some(item.id.as_str()) {
            Some("B")
        } else {
            None
        };
        if let Some(tag) = tag {
            let badge = Rect::from_min_size(
                Pos2::new(text_left, row_rect.top() + 8.0),
                Vec2::new(14.0, 14.0),
            );
            ui.painter().rect_filled(
                badge,
                CornerRadius::same(4),
                style::tint(theme.surface_hi, theme.accent, 0.35),
            );
            ui.painter().text(
                badge.center(),
                Align2::CENTER_CENTER,
                tag,
                theme::ui_medium(9.5),
                theme.text,
            );
            text_left += 18.0;
        }
    }
    if item.pinned {
        crate::icons::paint(
            ui.painter(),
            Rect::from_min_size(
                Pos2::new(text_left, row_rect.top() + 8.5),
                Vec2::splat(11.0),
            ),
            Icon::Chat,
            theme.accent_text,
            1.1,
        );
        text_left += 15.0;
    }

    let right_reserve = if hovered || active { 48.0 } else { 8.0 };
    let text_w = (row_rect.right() - right_reserve - text_left).max(20.0);
    ui.painter().text(
        Pos2::new(text_left, row_rect.top() + 14.0),
        Align2::LEFT_CENTER,
        crate::design::ellipsize(&item.title, text_w, 6.0),
        theme::ui_medium(11.8),
        if active { theme.text } else { theme.text_dim },
    );

    // Meta line: timestamp · message count · usage summary.
    let mut meta: Vec<String> = Vec::new();
    let stamp = crate::agent::sessions::timestamp_label(item.updated_at.max(0));
    if !stamp.is_empty() {
        meta.push(stamp);
    }
    if item.message_count > 0 {
        meta.push(format!("{} msg", item.message_count));
    }
    let meta_line = meta.join(" · ");
    ui.painter().text(
        Pos2::new(text_left, row_rect.top() + 30.0),
        Align2::LEFT_CENTER,
        crate::design::ellipsize(&meta_line, row_rect.width() - 24.0, 5.8),
        theme::ui_font(10.0),
        theme.text_faint,
    );
    let usage_text = item.usage.label();
    if !usage_text.is_empty() {
        ui.painter().text(
            Pos2::new(text_left, row_rect.top() + 44.0),
            Align2::LEFT_CENTER,
            crate::design::ellipsize(&usage_text, row_rect.width() - 24.0, 5.8),
            theme::ui_font(10.0),
            theme.text_dim,
        );
    }

    // Row action buttons on hover / active rows.
    let mut rename = false;
    let mut delete = false;
    if hovered || active {
        let btn_rect = Rect::from_min_max(
            Pos2::new(row_rect.right() - 48.0, row_rect.top() + 5.0),
            Pos2::new(row_rect.right() - 4.0, row_rect.top() + 29.0),
        );
        let mut btns = child_ui(ui, btn_rect, Layout::right_to_left(Align::Center));
        btns.spacing_mut().item_spacing.x = 1.0;
        if style::icon_button(&mut btns, Icon::Trash, 20.0, "Delete chat", theme).clicked() {
            delete = true;
        }
        if style::icon_button(&mut btns, Icon::Pencil, 20.0, "Rename chat", theme).clicked() {
            rename = true;
        }
    }
    if rename {
        state.sidebar_renaming = Some((item.id.clone(), item.title.clone()));
        state.sidebar_confirm_delete = None;
    } else if delete {
        state.sidebar_confirm_delete = Some(item.id.clone());
        state.sidebar_renaming = None;
    } else if resp.clicked() {
        if split {
            let pane = state.focused_pane.min(1);
            actions.push(AgentAction::SelectInPane {
                pane,
                id: item.id.clone(),
            });
        } else {
            actions.push(AgentAction::SelectSession(item.id.clone()));
        }
    }

    resp.on_hover_ui(|ui| {
        ui.set_max_width(240.0);
        ui.label(RichText::new(&item.title).size(12.0).color(theme.text));
        if !item.snippet.is_empty() {
            ui.label(
                RichText::new(&item.snippet)
                    .size(11.0)
                    .color(theme.text_dim),
            );
        }
        let mut lines: Vec<String> = Vec::new();
        if item.message_count > 0 {
            lines.push(format!("{} messages", item.message_count));
        }
        let u = item.usage.label();
        if !u.is_empty() {
            lines.push(u);
        }
        let stamp = crate::agent::sessions::timestamp_label(item.updated_at);
        if !stamp.is_empty() {
            lines.push(stamp);
        }
        if !lines.is_empty() {
            ui.label(
                RichText::new(lines.join("\n"))
                    .size(11.0)
                    .color(theme.text_dim),
            );
        }
    });
}
