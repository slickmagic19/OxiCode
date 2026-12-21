//! Sidebar chrome in the Visual Studio Code idiom: a narrow activity rail, a
//! header that names the view and carries its actions, and collapsible section
//! titles. Explorer, Search and Source Control all sit on these primitives so
//! the three views read as one panel.

use egui::{pos2, vec2, CornerRadius, Response, RichText, Sense, Stroke, Ui};

use crate::icons::{self, Icon};
use crate::theme::{self, space, Theme};

/// Width of the icon rail on the left edge of the sidebar.
pub const RAIL_W: f32 = 44.0;
/// Height of a view header ("EXPLORER", "SEARCH", …).
pub const HEADER_H: f32 = 36.0;
/// Height of a tree row or a collapsible section title.
pub const ROW_H: f32 = 22.0;
/// Left padding shared by headers, sections and rows.
pub const PAD: f32 = 12.0;
/// Width of the trailing action zone on a section header.
pub const ACTION_ZONE: f32 = 28.0;

/// Which view the sidebar is showing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum View {
    #[default]
    Files,
    Search,
    Git,
}

impl View {
    const ALL: [View; 3] = [View::Files, View::Search, View::Git];

    pub fn title(self) -> &'static str {
        match self {
            View::Files => "Explorer",
            View::Search => "Search",
            View::Git => "Source Control",
        }
    }

    fn icon(self) -> Icon {
        match self {
            View::Files => Icon::Files,
            View::Search => Icon::Search,
            View::Git => Icon::GitBranch,
        }
    }

    fn tip(self) -> &'static str {
        match self {
            View::Files => "Explorer (Ctrl+Shift+E)",
            View::Search => "Search (Ctrl+Shift+F)",
            View::Git => "Source Control (Ctrl+Shift+G)",
        }
    }
}

/// The activity rail: brand mark, the three views, and the folder action.
pub fn rail(ui: &mut Ui, current: View, theme: &Theme) -> Option<View> {
    let mut picked = None;
    let (rect, _) = ui.allocate_exact_size(vec2(RAIL_W, ui.available_height()), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, theme.bg);
    ui.painter().line_segment(
        [rect.right_top(), rect.right_bottom()],
        Stroke::new(1.0, theme.border_soft),
    );

    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Center)),
    );
    child.spacing_mut().item_spacing = vec2(0.0, 2.0);
    child.add_space(space::S);

    let (mark, _) = child.allocate_exact_size(vec2(RAIL_W, 30.0), Sense::hover());
    icons::logo(
        child.painter(),
        egui::Rect::from_center_size(mark.center(), vec2(20.0, 20.0)),
        theme.text,
    );
    child.add_space(space::S);

    for view in View::ALL {
        if rail_button(&mut child, view.icon(), view == current, view.tip(), theme).clicked() {
            picked = Some(view);
        }
    }

    child.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
        ui.add_space(space::S);
        if chrome_button(ui, Icon::Folder, "Open folder (Ctrl+O)", theme).clicked() {
            ui.ctx()
                .memory_mut(|m| m.data.insert_temp(rail_action_id(), 1u8));
        }
    });
    picked
}

fn rail_action_id() -> egui::Id {
    egui::Id::unique("sidebar-rail-open-folder")
}

/// `true` once after the rail's folder button was pressed.
pub fn take_open_folder(ctx: &egui::Context) -> bool {
    ctx.memory_mut(|m| m.data.remove_temp::<u8>(rail_action_id()))
        .is_some()
}

fn rail_button(ui: &mut Ui, icon: Icon, active: bool, tip: &str, theme: &Theme) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(RAIL_W, 38.0), Sense::click());
    if active {
        ui.painter().rect_filled(
            egui::Rect::from_min_max(
                pos2(rect.left(), rect.top() + 7.0),
                pos2(rect.left() + 2.0, rect.bottom() - 7.0),
            ),
            CornerRadius::same(1),
            theme.accent,
        );
    }
    let color = if active {
        theme.text
    } else if resp.hovered() {
        theme.text_dim
    } else {
        theme.text_faint
    };
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(rect.center(), vec2(20.0, 20.0)),
        icon,
        color,
        1.2,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.on_hover_text(RichText::new(tip).size(11.0).color(theme.text_dim))
}

/// A 24 px rail-style chrome button (used at the foot of the rail).
fn chrome_button(ui: &mut Ui, icon: Icon, tip: &str, theme: &Theme) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(RAIL_W, 32.0), Sense::click());
    let color = if resp.hovered() {
        theme.text
    } else {
        theme.text_faint
    };
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(rect.center(), vec2(18.0, 18.0)),
        icon,
        color,
        1.1,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.on_hover_text(RichText::new(tip).size(11.0).color(theme.text_dim))
}

/// The view header: an uppercase title with room for actions on the right.
///
/// Returns the rect the caller can paint action buttons into (right to left).
pub fn header(ui: &mut Ui, title: &str, theme: &Theme) -> egui::Rect {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEADER_H), Sense::hover());
    let galley =
        ui.painter()
            .layout_no_wrap(title.to_uppercase(), theme::ui_medium(10.5), theme.text_dim);
    ui.painter().galley(
        pos2(rect.left() + PAD, rect.center().y - galley.size().y * 0.5),
        galley,
        theme.text_dim,
    );
    rect
}

/// Small icon button for a header lane, right-aligned by the caller.
pub fn action(ui: &mut Ui, icon: Icon, tip: &str, theme: &Theme) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
    let color = if resp.hovered() {
        theme.text
    } else {
        theme.text_faint
    };
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(space::RADIUS_S), theme.wash(10));
    }
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(rect.center(), vec2(14.0, 14.0)),
        icon,
        color,
        1.1,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.on_hover_text(RichText::new(tip).size(11.0).color(theme.text_dim))
}

/// Collapsible section title, like VS Code's "OPEN EDITORS" and folder rows.
/// Returns `true` when the section was toggled this frame.
pub fn section_title(
    ui: &mut Ui,
    label: &str,
    open: bool,
    hovered_icon: bool,
    theme: &Theme,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, theme.wash(6));
    }
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(
            pos2(rect.left() + PAD + 3.0, rect.center().y),
            vec2(12.0, 12.0),
        ),
        if open {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        },
        if resp.hovered() || hovered_icon {
            theme.text_dim
        } else {
            theme.text_faint
        },
        1.0,
    );
    let galley =
        ui.painter()
            .layout_no_wrap(label.to_uppercase(), theme::ui_medium(10.5), theme.text_dim);
    ui.painter().galley(
        pos2(
            rect.left() + PAD + 18.0,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        theme.text_dim,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

/// Result of clicking a counted section header.
pub struct SectionResponse {
    pub clicked: bool,
    pub secondary: bool,
}

/// Section header with a count and an optional trailing action, like VS Code's
/// "Changes (3)" with its "Stage All" button.
pub fn section_title_with_count(
    ui: &mut Ui,
    label: &str,
    count: usize,
    open: bool,
    action: Option<(Icon, &str)>,
    theme: &Theme,
) -> SectionResponse {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, theme.wash(6));
    }
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(
            pos2(rect.left() + PAD + 3.0, rect.center().y),
            vec2(12.0, 12.0),
        ),
        if open {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        },
        if resp.hovered() {
            theme.text_dim
        } else {
            theme.text_faint
        },
        1.0,
    );
    let galley =
        ui.painter()
            .layout_no_wrap(label.to_uppercase(), theme::ui_medium(10.5), theme.text_dim);
    let label_x = rect.left() + PAD + 18.0;
    let label_w = galley.size().x;
    ui.painter().galley(
        pos2(label_x, rect.center().y - galley.size().y * 0.5),
        galley,
        theme.text_dim,
    );
    let count_galley =
        ui.painter()
            .layout_no_wrap(count.to_string(), theme::ui_font(10.0), theme.text_disabled);
    ui.painter().galley(
        pos2(
            label_x + label_w + 5.0,
            rect.center().y - count_galley.size().y * 0.5,
        ),
        count_galley,
        theme.text_disabled,
    );

    // The action zone is resolved from the click position rather than a nested
    // widget, so pressing it never also toggles the section.
    let mut secondary = false;
    if let Some((icon, tip)) = action {
        let zone = egui::Rect::from_min_max(
            pos2(rect.right() - ACTION_ZONE, rect.top()),
            rect.right_bottom(),
        );
        let hovering = resp.hovered()
            && ui
                .ctx()
                .pointer_hover_pos()
                .is_some_and(|p| zone.contains(p));
        if resp.hovered() || hovering {
            if hovering {
                ui.painter().rect_filled(
                    zone.shrink2(vec2(4.0, 3.0)),
                    CornerRadius::same(4),
                    theme.wash(10),
                );
            }
            icons::paint(
                ui.painter(),
                egui::Rect::from_center_size(zone.center(), vec2(12.0, 12.0)),
                icon,
                if hovering {
                    theme.text
                } else {
                    theme.text_faint
                },
                1.0,
            );
            if hovering {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                resp.clone().on_hover_text(tip);
            }
        }
        if resp.clicked()
            && resp
                .interact_pointer_pos()
                .is_some_and(|p| p.x > rect.right() - ACTION_ZONE)
        {
            secondary = true;
        }
    }
    SectionResponse {
        clicked: resp.clicked() && !secondary,
        secondary,
    }
}

/// A row highlight for lists: selection tint or hover wash.
pub fn row_background(ui: &Ui, rect: egui::Rect, selected: bool, hovered: bool, theme: &Theme) {
    if selected {
        ui.painter().rect_filled(
            rect,
            CornerRadius::ZERO,
            theme::tint_alpha(theme.accent, 0.16, theme.surface),
        );
    } else if hovered {
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, theme.wash(6));
    }
}

/// Compact styling for context menus, so they read like a native menu rather
/// than a stack of default buttons.
pub fn style_menu(ui: &mut Ui, theme: &Theme) {
    let style = ui.style_mut();
    style.spacing.button_padding = vec2(10.0, 4.0);
    style.spacing.item_spacing = vec2(0.0, 1.0);
    style.spacing.menu_margin = egui::Margin::same(4);
    style.visuals.widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
    style.visuals.widgets.hovered.weak_bg_fill = theme.wash(12);
    style.visuals.widgets.active.weak_bg_fill = theme.wash(18);
    style.visuals.widgets.inactive.bg_stroke = Stroke::NONE;
    style
        .text_styles
        .insert(egui::TextStyle::Button, theme::ui_font(12.0));
}

/// Empty view message, centred and quiet.
pub fn empty(ui: &mut Ui, text: &str, theme: &Theme) {
    ui.add_space(space::XL);
    ui.vertical_centered(|ui| {
        ui.add(
            egui::Label::new(RichText::new(text).size(11.5).color(theme.text_faint))
                .wrap_mode(egui::TextWrapMode::Wrap),
        );
    });
}
