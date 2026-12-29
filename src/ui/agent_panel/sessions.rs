//! Agent panel chrome for conversations: the slim chat header (title with
//! timestamp, Split toggle, Chats and Templates popup buttons), the two
//! header popups (chat history with search/rename/delete-undo and prompt
//! templates) and the per-pane header used in split view.

use super::style;
use super::{session_label, AgentAction, AgentData, AgentUi, UndoDelete};
use crate::agent::sessions::{session_items, SessionListItem, SessionUsage};
use crate::icons::{self, Icon};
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
const POPUP_W: f32 = 360.0;
const POPUP_MAX_H: f32 = 420.0;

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

/// Timestamp of the active conversation's last update, empty when unknown.
fn active_stamp(data: &AgentData) -> String {
    let Some(id) = data.active.as_deref() else {
        return String::new();
    };
    let updated = data
        .store
        .find(id)
        .map(|r| r.updated_at)
        .or_else(|| {
            data.sessions
                .iter()
                .find(|s| s.id == id)
                .map(|s| s.time.updated)
        })
        .unwrap_or(0);
    crate::agent::sessions::timestamp_label(updated)
}

fn popup_frame(theme: &Theme) -> egui::Frame {
    egui::Frame::new()
        .fill(theme.surface_hi)
        .stroke(Stroke::new(1.0, theme.border_strong))
        .corner_radius(CornerRadius::same(8))
        .shadow(egui::epaint::Shadow {
            offset: [0, 10],
            blur: 26,
            spread: 0,
            color: Color32::from_black_alpha(90),
        })
        .inner_margin(Margin::symmetric(8, 8))
}

/// Left of the popup: right-aligned under its header button, clamped on screen.
fn popup_pos(ctx: &egui::Context, anchor: Rect, width: f32) -> Pos2 {
    let screen = ctx.content_rect();
    let max_left = (screen.right() - width - 4.0).max(screen.left() + 4.0);
    let left = (anchor.right() - width).clamp(screen.left() + 4.0, max_left);
    Pos2::new(left, anchor.bottom() + 4.0)
}

/// Panel header: active chat title with timestamp, Split toggle and the Chats
/// + Templates popup buttons. In split view the top header keeps only the
/// title and Close — each pane header carries its own popups.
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
        Pos2::new(rect.left() + 10.0, rect.top()),
        Pos2::new(rect.right() - 8.0, rect.bottom()),
    );
    let show_popups = !state.split;
    let title = data
        .active_title()
        .map(session_label)
        .unwrap_or_else(|| "New chat".to_string());
    let stamp = active_stamp(data);

    // Width the right-hand controls will take: Split plus (when single pane)
    // the Chats and Templates chips, measured without allocating widgets.
    let split_label = if state.split { "Close" } else { "Split" };
    let mut right_w = ui
        .painter()
        .layout_no_wrap(split_label.to_owned(), theme::ui_font(11.0), theme.text)
        .size()
        .x
        + 20.0;
    if show_popups {
        let chip = |label: &str| {
            ui.painter()
                .layout_no_wrap(label.to_owned(), theme::ui_font(12.0), theme.text)
                .size()
                .x
                .min(200.0)
                + 54.0
        };
        right_w += chip("Chats") + chip("Templates") + 12.0;
    }

    let mut row = child_ui(ui, row_rect, Layout::left_to_right(Align::Center));
    row.spacing_mut().item_spacing.x = 6.0;

    let avail = row.available_width();
    let room = (avail - right_w - 8.0).max(24.0);
    let stamp_w = if stamp.is_empty() {
        0.0
    } else {
        ui.painter()
            .layout_no_wrap(stamp.clone(), theme::ui_font(10.5), theme.text_faint)
            .size()
            .x
            + 10.0
    };
    let max_title = (room - stamp_w).max(24.0);
    let title_text = crate::design::ellipsize(&title, max_title, 6.2);
    let title_w = row
        .painter()
        .layout_no_wrap(title_text.clone(), theme::ui_medium(12.5), theme.text)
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
        &title_text,
        theme::ui_medium(12.5),
        theme.text,
    );
    if !stamp.is_empty() && title_w + 10.0 <= room {
        row.painter().text(
            Pos2::new(trect.left() + title_w + 8.0, trect.center().y),
            Align2::LEFT_CENTER,
            &stamp,
            theme::ui_font(10.5),
            theme.text_faint,
        );
    }

    let mut chats_anchor: Option<Rect> = None;
    let mut templates_anchor: Option<Rect> = None;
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
        if show_popups {
            let templates = style::dd_chip(
                ui,
                Icon::FileText,
                "Templates",
                theme,
                state.templates_popup_open,
            )
            .on_hover_text(
                RichText::new("Prompt templates")
                    .size(11.0)
                    .color(theme.text_dim),
            );
            if templates.clicked() {
                state.toggle_templates_popup();
            }
            templates_anchor = Some(templates.rect);
            let chats = style::dd_chip(ui, Icon::Chat, "Chats", theme, state.chats_popup_open)
                .on_hover_text(
                    RichText::new("Chat history")
                        .size(11.0)
                        .color(theme.text_dim),
                );
            if chats.clicked() {
                state.toggle_chats_popup();
            }
            chats_anchor = Some(chats.rect);
        }
    });
    let _ = prefs;

    let ctx = ui.ctx().clone();
    if show_popups {
        if state.templates_popup_open {
            if let Some(anchor) = templates_anchor {
                templates_popup(&ctx, anchor, state, theme, 0);
            } else {
                state.close_templates_popup();
            }
        }
        if state.chats_popup_open {
            if let Some(anchor) = chats_anchor {
                chats_popup(&ctx, anchor, data, state, theme, actions, None, 0);
            } else {
                state.close_chats_popup();
            }
        }
    }
}

/// Compact icon-only popup trigger used in split pane headers.
fn popup_icon_button(
    ui: &mut Ui,
    icon: Icon,
    tip: &str,
    theme: &Theme,
    open: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
    if open || resp.hovered() {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(6),
            Color32::from_rgba_unmultiplied(255, 255, 255, 14),
        );
    }
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(rect.center(), Vec2::splat(13.0)),
        icon,
        if open || resp.hovered() {
            theme.text
        } else {
            theme.text_dim
        },
        1.1,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.on_hover_text(RichText::new(tip).size(11.0).color(theme.text_dim))
}

/// Row inside a popup: optional icon, label and a muted hint on the right.
fn popup_action_row(
    ui: &mut Ui,
    icon: Option<Icon>,
    label: &str,
    hint: &str,
    theme: &Theme,
) -> egui::Response {
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(5), style::hover_fill());
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let mut text_left = rect.left() + 8.0;
    if let Some(icon) = icon {
        icons::paint(
            ui.painter(),
            egui::Rect::from_min_size(
                Pos2::new(text_left, rect.center().y - 6.0),
                Vec2::splat(12.0),
            ),
            icon,
            if resp.hovered() {
                theme.text
            } else {
                theme.text_dim
            },
            1.1,
        );
        text_left += 19.0;
    }
    ui.painter().text(
        Pos2::new(text_left, rect.center().y),
        Align2::LEFT_CENTER,
        crate::design::ellipsize(label, rect.width() - 24.0, 6.2),
        theme::ui_font(12.0),
        if resp.hovered() {
            theme.text
        } else {
            theme.text_dim
        },
    );
    if !hint.is_empty() {
        ui.painter().text(
            Pos2::new(rect.right() - 8.0, rect.center().y),
            Align2::RIGHT_CENTER,
            hint,
            theme::ui_font(10.5),
            theme.text_faint,
        );
    }
    resp
}

/// Chats popup: search, "+ New chat", session list and the undo bar.
#[allow(clippy::too_many_arguments)]
fn chats_popup(
    ctx: &egui::Context,
    anchor: Rect,
    data: &AgentData,
    state: &mut AgentUi,
    theme: &Theme,
    actions: &mut Vec<AgentAction>,
    pane: Option<usize>,
    pane_idx: usize,
) {
    let now = ctx.input(|i| i.time);
    if state.chats_undo.as_ref().is_some_and(|u| now > u.expires) {
        state.chats_undo = None;
    }
    let mut popup_rect = Rect::NOTHING;
    let pos = popup_pos(ctx, anchor, POPUP_W);
    egui::Area::new(egui::Id::unique(("agent-chats-popup", pane_idx)))
        .order(crate::ui::MODAL_ORDER)
        .fixed_pos(pos)
        .pivot(Align2::LEFT_TOP)
        .show(ctx, |ui| {
            let shown = popup_frame(theme).show(ui, |ui| {
                ui.set_width(POPUP_W);
                ui.set_min_width(POPUP_W);
                ui.set_max_width(POPUP_W);
                let search = crate::ui::field(
                    ui,
                    ui.available_width(),
                    &mut state.chats_search,
                    crate::ui::Field::new("chats-popup-search", 11.5, theme).hint("Search chats…"),
                    theme,
                );
                if state.chats_focus_search {
                    search.request_focus();
                    state.chats_focus_search = false;
                }
                ui.add_space(4.0);
                if popup_action_row(ui, Some(Icon::Plus), "New chat", "", theme).clicked() {
                    actions.push(AgentAction::NewSession);
                    state.close_chats_popup();
                }
                ui.separator();

                let undo = state.chats_undo.clone();
                if let Some(undo) = undo {
                    let (bar, _) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), UNDO_H),
                        Sense::hover(),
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
                            actions
                                .push(AgentAction::RestoreSession(Box::new(undo.record.clone())));
                            state.chats_undo = None;
                        }
                    });
                }

                let items = state.chat_items(data);
                let pane_ids = state.effective_pane_sessions(data.active.as_deref());
                let split = state.split;
                let list_h = (POPUP_MAX_H - 118.0).clamp(120.0, 290.0);
                if items.is_empty() {
                    ui.add_space(8.0);
                    let msg = if state.chats_search.trim().is_empty() {
                        "No saved chats yet"
                    } else {
                        "No chats match your search"
                    };
                    ui.label(RichText::new(msg).size(11.5).color(theme.text_faint));
                    ui.add_space(8.0);
                }
                egui::ScrollArea::vertical()
                    .id_salt(("chats-popup-list", pane_idx))
                    .max_height(list_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let w = ui.available_width();
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for item in &items {
                            session_row(
                                ui, item, w, data, state, theme, actions, &pane_ids, split, pane,
                            );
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
    if clicked_outside || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        state.close_chats_popup();
    }
}

/// Templates popup: saved prompt templates (searchable past six) that insert
/// into the composer, plus the manager entry.
fn templates_popup(
    ctx: &egui::Context,
    anchor: Rect,
    state: &mut AgentUi,
    theme: &Theme,
    pane_idx: usize,
) {
    let mut popup_rect = Rect::NOTHING;
    let pos = popup_pos(ctx, anchor, POPUP_W);
    egui::Area::new(egui::Id::unique(("agent-templates-popup", pane_idx)))
        .order(crate::ui::MODAL_ORDER)
        .fixed_pos(pos)
        .pivot(Align2::LEFT_TOP)
        .show(ctx, |ui| {
            let shown = popup_frame(theme).show(ui, |ui| {
                ui.set_width(POPUP_W);
                ui.set_min_width(POPUP_W);
                ui.set_max_width(POPUP_W);
                ui.label(
                    RichText::new("Prompt templates")
                        .size(10.0)
                        .color(theme.text_faint),
                );
                if state.templates.len() > 6 {
                    let search = crate::ui::field(
                        ui,
                        ui.available_width(),
                        &mut state.templates_search,
                        crate::ui::Field::new("template-popup-search", 11.5, theme)
                            .hint("Search templates…"),
                        theme,
                    );
                    if state.templates_focus_search {
                        search.request_focus();
                        state.templates_focus_search = false;
                    }
                    ui.add_space(4.0);
                }
                let matches = state.template_matches();
                if matches.is_empty() {
                    ui.add_space(6.0);
                    let msg = if state.templates.is_empty() {
                        "No saved templates yet"
                    } else {
                        "No templates match your search"
                    };
                    ui.label(RichText::new(msg).size(11.5).color(theme.text_faint));
                    ui.add_space(6.0);
                } else {
                    let picked: Vec<crate::config::PromptTemplate> =
                        matches.into_iter().cloned().collect();
                    egui::ScrollArea::vertical()
                        .id_salt(("templates-popup-list", pane_idx))
                        .max_height((POPUP_MAX_H - 120.0).clamp(120.0, 300.0))
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            for t in &picked {
                                if popup_action_row(ui, Some(Icon::FileText), &t.name, "", theme)
                                    .on_hover_text(
                                        RichText::new(&t.prompt).size(11.0).color(theme.text_dim),
                                    )
                                    .clicked()
                                {
                                    state.composer = t.prompt.clone();
                                    state.focus_composer = true;
                                    state.close_templates_popup();
                                }
                            }
                        });
                }
                ui.separator();
                if popup_action_row(
                    ui,
                    Some(Icon::Pencil),
                    "Manage Prompt Templates…",
                    "",
                    theme,
                )
                .clicked()
                {
                    state.templates_open = true;
                    state.close_templates_popup();
                }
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
    if clicked_outside || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        state.close_templates_popup();
    }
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

/// Split-pane header: focus badge, per-pane session picker, its own Chats
/// and Templates popup buttons, and the pane's usage line.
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

    // Focus badge A / B: the pane a click in the list targets.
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
    let buttons_w = 2.0 * 24.0 + 10.0;
    let combo_w = (row.available_width() - buttons_w - 8.0).max(60.0);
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

    let mut chats_anchor: Option<Rect> = None;
    let mut templates_anchor: Option<Rect> = None;
    row.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let templates = popup_icon_button(
            ui,
            Icon::FileText,
            "Prompt templates",
            theme,
            state.templates_popup_open,
        );
        if templates.clicked() {
            state.toggle_templates_popup();
        }
        templates_anchor = Some(templates.rect);
        let chats = popup_icon_button(
            ui,
            Icon::Chat,
            "Chat history",
            theme,
            state.chats_popup_open,
        );
        if chats.clicked() {
            state.toggle_chats_popup();
        }
        chats_anchor = Some(chats.rect);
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

    let ctx = ui.ctx().clone();
    if state.templates_popup_open {
        if let Some(anchor) = templates_anchor {
            templates_popup(&ctx, anchor, state, theme, pane);
        } else {
            state.close_templates_popup();
        }
    }
    if state.chats_popup_open {
        if let Some(anchor) = chats_anchor {
            chats_popup(&ctx, anchor, data, state, theme, actions, Some(pane), pane);
        } else {
            state.close_chats_popup();
        }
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
    pane: Option<usize>,
) {
    let w = width.max(80.0);
    // Rename mode: an inline text field in place of the row.
    if state
        .chats_renaming
        .as_ref()
        .is_some_and(|(id, _)| id == &item.id)
    {
        let (row_rect, _) = ui.allocate_exact_size(Vec2::new(w, 34.0), Sense::hover());
        let edit_rect = Rect::from_min_max(
            Pos2::new(row_rect.left() + 6.0, row_rect.top() + 4.0),
            Pos2::new(row_rect.right() - 6.0, row_rect.top() + 28.0),
        );
        let (title, _) = state.chats_renaming.as_mut().unwrap();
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
            state.chats_renaming = None;
        } else if entered || resp.lost_focus() {
            let (id, title) = state.chats_renaming.take().unwrap();
            let trimmed = title.trim().to_string();
            if !trimmed.is_empty() {
                actions.push(AgentAction::RenameSessionTo { id, title: trimmed });
            }
        }
        return;
    }

    // Delete confirm mode.
    if state
        .chats_confirm_delete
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
                state.chats_confirm_delete = None;
            }
            if style::small_button(ui, "Delete", theme, true).clicked() {
                let record =
                    data.store.find(&item.id).cloned().unwrap_or_else(|| {
                        crate::agent::sessions::SessionRecord::new(item.id.clone())
                    });
                state.chats_undo = Some(UndoDelete {
                    record,
                    expires: ui.input(|i| i.time) + 6.0,
                });
                state.chats_confirm_delete = None;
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
        state.chats_renaming = Some((item.id.clone(), item.title.clone()));
        state.chats_confirm_delete = None;
    } else if delete {
        state.chats_confirm_delete = Some(item.id.clone());
        state.chats_renaming = None;
    } else if resp.clicked() {
        if let Some(pane) = pane {
            actions.push(AgentAction::SelectInPane {
                pane,
                id: item.id.clone(),
            });
        } else if split {
            let pane = state.focused_pane.min(1);
            actions.push(AgentAction::SelectInPane {
                pane,
                id: item.id.clone(),
            });
        } else {
            actions.push(AgentAction::SelectSession(item.id.clone()));
        }
        state.close_chats_popup();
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
