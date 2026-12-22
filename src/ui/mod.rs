pub mod add_model;
pub mod agent_panel;
pub mod editor_view;
pub mod explorer;
pub mod git_view;
pub mod image_view;
pub mod markdown;
pub mod palette;
pub mod settings_view;
pub mod sidebar;
pub mod terminal_view;
pub mod welcome;

use crate::icons::{self, Icon};
use crate::theme::{self, space, Theme};
use egui::{vec2, Color32, CornerRadius, Order, Response, RichText, Sense, Stroke, Ui, Vec2};

/// Width every dropdown row shares, so shortcuts line up in a column.
pub const MENU_W: f32 = 250.0;

/// One row of a dropdown menu: label left, shortcut right, dimmed when the
/// action is not available here.
pub fn menu_item(ui: &mut Ui, theme: &Theme, label: &str, shortcut: &str, enabled: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(MENU_W, 22.0), Sense::click());
    if enabled && resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), theme.wash(14));
    }
    let color = if enabled {
        theme.text
    } else {
        theme.text_disabled
    };
    let painter = ui.painter();
    painter.text(
        egui::pos2(rect.left() + 9.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        theme::ui_font(11.5),
        color,
    );
    if !shortcut.is_empty() {
        painter.text(
            egui::pos2(rect.right() - 9.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            shortcut,
            theme::ui_font(10.5),
            theme.text_faint,
        );
    }
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    enabled && resp.clicked()
}

/// Separator between groups inside a dropdown menu.
pub fn menu_gap(ui: &mut Ui) {
    ui.add_space(5.0);
    ui.separator();
    ui.add_space(5.0);
}

/// Thin scrollbar that only thickens while the pointer is on the bar itself.
///
/// Scrims sit above the app, dialogs above their scrim.
///
/// egui paints areas of the same order in id order, so a dialog that shares
/// its backdrop's order can land underneath it; dialogs therefore use the
/// tooltip layer, which is always painted last.
pub const SCRIM_ORDER: Order = Order::Foreground;
pub const MODAL_ORDER: Order = Order::Tooltip;

pub fn vscroll(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug) -> egui::ScrollArea {
    let rect = ui.available_rect_before_wrap();
    let on_bar = ui
        .input(|i| i.pointer.interact_pos())
        .is_some_and(|p| p.y >= rect.top() && p.y <= rect.bottom() && p.x >= rect.right() - 12.0);
    let scroll = &mut ui.style_mut().spacing.scroll;
    scroll.bar_width = if on_bar { 8.0 } else { 4.0 };
    scroll.bar_inner_margin = 2.0;
    scroll.handle_min_length = 24.0;
    egui::ScrollArea::vertical().id_salt(id)
}

pub fn hscroll(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug) -> egui::ScrollArea {
    let rect = ui.available_rect_before_wrap();
    let on_bar = ui
        .input(|i| i.pointer.interact_pos())
        .is_some_and(|p| p.x >= rect.left() && p.x <= rect.right() && p.y >= rect.bottom() - 12.0);
    let scroll = &mut ui.style_mut().spacing.scroll;
    scroll.bar_width = if on_bar { 8.0 } else { 4.0 };
    scroll.bar_inner_margin = 2.0;
    scroll.handle_min_length = 24.0;
    egui::ScrollArea::horizontal().id_salt(id)
}

pub fn icon_button(ui: &mut Ui, icon: Icon, size: f32, tip: &str, theme: &Theme) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let (fill, color) = if resp.is_pointer_button_down_on() {
        (Color32::from_white_alpha(14), theme.text)
    } else if resp.hovered() {
        (Color32::from_white_alpha(9), theme.text)
    } else {
        (Color32::TRANSPARENT, theme.text_dim)
    };
    if fill != Color32::TRANSPARENT {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(space::RADIUS_S), fill);
    }
    icons::paint(ui.painter(), rect.shrink(size * 0.29), icon, color, 1.4);
    if tip.is_empty() {
        resp
    } else {
        resp.on_hover_text(RichText::new(tip).size(11.5).color(theme.text_dim))
    }
}

/// Animated switch used wherever a boolean is set, in place of a checkbox.
pub fn switch(ui: &mut Ui, on: &mut bool, theme: &Theme) -> Response {
    const W: f32 = 34.0;
    const H: f32 = 18.0;
    const KNOB: f32 = 7.0;
    let (rect, mut resp) = ui.allocate_exact_size(vec2(W, H), Sense::click());
    let hovered = resp.hovered();
    let t = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("knob"), *on, 0.14);
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let track = if *on {
        if resp.is_pointer_button_down_on() {
            theme.accent_pressed
        } else if hovered {
            theme.accent_hover
        } else {
            theme.accent
        }
    } else if resp.is_pointer_button_down_on() {
        theme.border_strong
    } else if hovered {
        theme.surface_hi.gamma_multiply(1.35)
    } else {
        theme.surface_hi
    };
    let radius = CornerRadius::same((H / 2.0) as u8);
    let painter = ui.painter();
    painter.rect_filled(rect, radius, track);
    if !*on {
        let edge = if hovered {
            theme.text_faint
        } else {
            theme.border_strong
        };
        painter.rect_stroke(
            rect.shrink(0.5),
            radius,
            Stroke::new(1.0, edge),
            egui::StrokeKind::Inside,
        );
    }
    let x = egui::lerp((rect.left() + H / 2.0)..=(rect.right() - H / 2.0), t);
    painter.circle_filled(
        egui::pos2(x, rect.center().y),
        KNOB,
        if *on { Color32::WHITE } else { theme.text_dim },
    );
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Borderless low-emphasis button with a hover surface.
pub fn ghost_button(ui: &mut Ui, text: &str, theme: &Theme) -> Response {
    button(ui, text, None, theme, ButtonKind::Ghost)
}

/// Filled accent button for the single primary action on a surface.
pub fn primary_button(ui: &mut Ui, text: &str, icon: Option<Icon>, theme: &Theme) -> Response {
    button(ui, text, icon, theme, ButtonKind::Primary)
}

/// Outlined button for secondary actions.
pub fn secondary_button(ui: &mut Ui, text: &str, theme: &Theme) -> Response {
    button(ui, text, None, theme, ButtonKind::Secondary)
}

/// Outlined button with a leading icon.
pub fn secondary_button_icon(ui: &mut Ui, text: &str, icon: Icon, theme: &Theme) -> Response {
    button(ui, text, Some(icon), theme, ButtonKind::Secondary)
}

enum ButtonKind {
    Primary,
    Secondary,
    Ghost,
}

fn button(
    ui: &mut Ui,
    text: &str,
    icon: Option<Icon>,
    theme: &Theme,
    kind: ButtonKind,
) -> Response {
    let font = theme::ui_medium(12.0);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), theme.text);
    let icon_w = if icon.is_some() { 19.0 } else { 0.0 };
    let pad_x = match kind {
        ButtonKind::Primary => 15.0,
        _ => 11.0,
    };
    let min_h = match kind {
        ButtonKind::Primary => 30.0,
        _ => 28.0,
    };
    let size = vec2(
        galley.size().x + pad_x * 2.0 + icon_w,
        galley.size().y.max(16.0) + 10.0,
    )
    .max(vec2(0.0, min_h));
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter();
    match kind {
        ButtonKind::Primary => {
            let fill = if resp.is_pointer_button_down_on() {
                theme.accent_pressed
            } else if resp.hovered() {
                theme.accent_hover
            } else {
                theme.accent
            };
            painter.rect_filled(rect, CornerRadius::same(space::RADIUS_M), fill);
        }
        ButtonKind::Secondary => {
            let fill = if resp.hovered() {
                theme.surface_hi
            } else {
                theme.surface
            };
            painter.rect_filled(rect, CornerRadius::same(space::RADIUS_M), fill);
            painter.rect_stroke(
                rect,
                CornerRadius::same(space::RADIUS_M),
                Stroke::new(1.0, theme.border_strong),
                egui::StrokeKind::Inside,
            );
        }
        ButtonKind::Ghost => {
            if resp.hovered() {
                painter.rect_filled(rect, CornerRadius::same(space::RADIUS_S), theme.surface_hi);
            }
        }
    }
    let text_color = match kind {
        ButtonKind::Primary => Color32::WHITE,
        _ => theme.text_dim,
    };
    let galley = painter.layout_no_wrap(text.to_owned(), font, text_color);
    let mut x = rect.center().x - (galley.size().x + icon_w) * 0.5;
    if let Some(icon) = icon {
        icons::paint(
            painter,
            egui::Rect::from_center_size(egui::pos2(x + 7.0, rect.center().y), Vec2::splat(14.0)),
            icon,
            text_color,
            1.3,
        );
        x += icon_w;
    }
    painter.galley(
        egui::pos2(x, rect.center().y - galley.size().y * 0.5),
        galley,
        text_color,
    );
    resp
}

pub fn chip(ui: &mut Ui, label: &str, active: bool, theme: &Theme) -> Response {
    let (text_color, fill, stroke) = if active {
        (theme.accent_text, theme.accent_soft, theme.accent_line)
    } else {
        (theme.text_dim, Color32::TRANSPARENT, theme.border_strong)
    };
    ui.add(
        egui::Button::new(RichText::new(label).size(11.0).color(text_color))
            .fill(fill)
            .stroke(Stroke::new(1.0, stroke))
            .corner_radius(CornerRadius::same(12))
            .min_size(vec2(0.0, 24.0)),
    )
}

pub fn hline(ui: &mut Ui, theme: &Theme) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, theme.border_soft);
}

pub fn section_label(ui: &mut Ui, text: &str, theme: &Theme) {
    ui.label(
        RichText::new(text.to_uppercase())
            .size(10.0)
            .font(theme::ui_medium(10.0))
            .color(theme.text_faint)
            .extra_letter_spacing(0.9),
    );
}

pub fn dot(ui: &mut Ui, color: Color32, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    ui.painter().circle_filled(rect.center(), size * 0.5, color);
}

/// Small rounded tag used for statuses and file types.
pub fn badge(ui: &mut Ui, text: &str, color: Color32, theme: &Theme) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), theme::ui_medium(10.0), color);
    let pad = Vec2::new(7.0, 2.5);
    let size = galley.size() + pad * 2.0;
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(5), color.gamma_multiply(0.14));
    ui.painter().galley(rect.min + pad, galley, color);
    let _ = theme;
}
