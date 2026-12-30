//! Full-bleed session tab strip: one tab per chat session, plus new/delete.
//!
//! Chrome, not a card: the strip spans the panel edge to edge, tabs fill it
//! edge to edge in the editor's tab language (hairline separators, brand top
//! line on the active tab) and the action lane on the right is fixed so a
//! clipped tab can never run under the buttons. Scrolling is done by hand so
//! the band never grows a scrollbar and the brand line sits exactly on the
//! strip's top edge.

use super::style::{hover_fill, icon_button, shimmer, STRIP_H, TAB_H};
use super::{session_label, AgentAction, AgentData, AgentUi};
use crate::icons::Icon;
use crate::theme::Theme;
use egui::{Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Ui, Vec2};

const ACTIONS_W: f32 = 64.0;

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

    let tabs: Vec<(String, bool)> = data
        .sessions
        .iter()
        .map(|sess| {
            let title = data
                .title_for(&sess.id)
                .map(session_label)
                .unwrap_or_else(|| "New session".to_string());
            (title, data.active.as_deref() == Some(sess.id.as_str()))
        })
        .collect();
    let widths: Vec<f32> = tabs.iter().map(|(t, _)| tab_width(ui, t)).collect();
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
    for (i, ((title, active), w)) in tabs.iter().zip(widths.iter()).enumerate() {
        let tab = Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(*w, TAB_H));
        let hit = ui.interact(
            tab.intersect(clip),
            ui.scope_id().with(("session-tab", i)),
            Sense::click(),
        );
        if hit.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        paint_tab(&painter, tab, title, *active, hit.hovered(), theme);
        if hit.clicked() {
            if let Some(sess) = data.sessions.get(i) {
                actions.push(AgentAction::SelectSession(sess.id.clone()));
            }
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

    // Action lane, pinned to the panel's right edge.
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
    if icon_button(&mut row, Icon::Trash, 24.0, "Delete session", theme).clicked() {
        if let Some(id) = data.active.clone() {
            actions.push(AgentAction::DeleteSession(id));
        }
    }
    if icon_button(&mut row, Icon::Plus, 24.0, "New session", theme).clicked() {
        actions.push(AgentAction::NewSession);
    }
    let _ = state;
}

fn tab_width(ui: &Ui, title: &str) -> f32 {
    let galley = ui.painter().layout_no_wrap(
        title.to_owned(),
        crate::theme::ui_font(12.5),
        Color32::WHITE,
    );
    (galley.size().x + 24.0).clamp(48.0, 190.0)
}

fn paint_tab(
    painter: &egui::Painter,
    rect: Rect,
    title: &str,
    active: bool,
    hovered: bool,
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
        crate::design::ellipsize(title, rect.width() - 22.0, 6.2),
        crate::theme::ui_font(12.5),
        if active { theme.text } else { theme.text_dim },
    );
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

    fn run(
        ctx: &egui::Context,
        data: &AgentData,
        state: &mut AgentUi,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let size = egui::vec2(600.0, 120.0);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            ui.set_min_size(size);
            let mut actions = Vec::new();
            strip(ui, data, state, &crate::theme::DARK, &mut actions);
        });
        out.textures_delta.clear();
        out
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

    #[test]
    fn session_tab_and_action_buttons_show_pointer() {
        let ctx = context();
        let mut data = AgentData::default();
        data.sessions = vec![
            session("a", "First session"),
            session("b", "Second session"),
        ];
        data.active = Some("a".to_string());
        let mut state = AgentUi::default();

        let _ = run(&ctx, &data, &mut state, vec![]);
        let out = run(&ctx, &data, &mut state, vec![]);
        let tab = title_pos(&out, "First sessi");
        let out = run(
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

        let plus = egui::pos2(600.0 - 4.0 - 24.0 - 2.0 - 12.0, TAB_H * 0.5);
        let out = run(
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

        let trash = egui::pos2(600.0 - 4.0 - 12.0, TAB_H * 0.5);
        let out = run(
            &ctx,
            &data,
            &mut state,
            vec![egui::Event::PointerMoved(trash)],
        );
        assert_eq!(
            out.platform_output.cursor_icon,
            egui::CursorIcon::PointingHand,
            "delete-session button must show the pointing hand"
        );
    }
}
