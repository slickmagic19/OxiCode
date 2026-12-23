//! Shared panel chrome: colours, hairlines, icon buttons and small badges.
//!
//! Values follow Barang's agent panel (`web/src/styles.css`) scaled onto
//! OxiCode's own token palette: near-black surfaces, hairline borders and the
//! brand accent reserved for the user turn, focus and the send control.

use crate::icons::{self, Icon};
use crate::theme::Theme;
use egui::{vec2, Color32, CornerRadius, Response, RichText, Sense, Stroke, Ui, Vec2};

/// Session tab height, the same as the editor's tab so both strips read as one
/// row of chrome that closes on the same hairline — no empty band underneath.
pub const TAB_H: f32 = crate::theme::space::TAB;
/// Tab band plus the hairline that closes it.
pub const STRIP_H: f32 = TAB_H + 1.0;
/// Air between two turns, on top of the padding each turn already carries.
pub const MSG_GAP: f32 = 12.0;
pub const ACTION_ICON: f32 = 22.0;

/// Blend `b` into `a` (gamma space, t in 0..=1).
pub fn tint(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        a.a(),
    )
}

/// The user turn card carries a whisper of the brand, never a foreign accent.
pub fn bubble_fill(theme: &Theme) -> Color32 {
    tint(theme.surface, theme.accent, 0.07)
}

pub fn bubble_stroke(theme: &Theme) -> Color32 {
    tint(theme.border, theme.accent, 0.20)
}

pub fn hover_fill() -> Color32 {
    Color32::from_rgba_unmultiplied(255, 255, 255, 8)
}

/// 24-26 px icon control, dim until hovered.
pub fn icon_button(ui: &mut Ui, icon: Icon, size: f32, tip: &str, theme: &Theme) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), hover_fill());
    }
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(rect.center(), Vec2::splat(13.0)),
        icon,
        if resp.hovered() {
            theme.text
        } else {
            theme.text_dim
        },
        1.1,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if tip.is_empty() {
        resp
    } else {
        resp.on_hover_text(RichText::new(tip).size(11.0).color(theme.text_dim))
    }
}

/// Quiet chip-shaped dropdown (`Code ⌄`, `deepseek-v4.1 ⌄`).
pub fn dd_chip(ui: &mut Ui, icon: Icon, label: &str, theme: &Theme, open: bool) -> Response {
    let text = RichText::new(label).size(12.0).color(theme.text);
    let galley =
        ui.painter()
            .layout_no_wrap(label.to_owned(), crate::theme::ui_font(12.0), theme.text);
    let w = galley.size().x.min(200.0) + 54.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 26.0), Sense::click());
    let fill = if open {
        Color32::from_rgba_unmultiplied(255, 255, 255, 14)
    } else if resp.hovered() {
        Color32::from_rgba_unmultiplied(255, 255, 255, 12)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 8)
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(6),
        fill,
        Stroke::new(1.0, theme.border),
        egui::StrokeKind::Inside,
    );
    icons::paint(
        ui.painter(),
        egui::Rect::from_min_size(rect.left_top() + vec2(9.0, 7.0), Vec2::splat(12.0)),
        icon,
        theme.text_dim,
        1.1,
    );
    let _ = text;
    ui.painter().text(
        egui::pos2(rect.left() + 27.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        crate::design::ellipsize(label, 200.0, 6.2),
        crate::theme::ui_font(12.0),
        theme.text,
    );
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(
            egui::pos2(rect.right() - 11.0, rect.center().y),
            Vec2::splat(9.0),
        ),
        Icon::ChevronDown,
        theme.text_faint,
        1.0,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Language badge in front of a changed file (`JSON`, `TS`, `MD`…).
pub fn ext_badge(ui: &mut Ui, ext: &str, theme: &Theme) -> egui::Rect {
    let (bg, fg) = ext_colors(ext, theme);
    let text = ext.to_uppercase();
    let galley = ui
        .painter()
        .layout_no_wrap(text.clone(), crate::theme::ui_medium(9.0), fg);
    let size = vec2(galley.size().x.max(20.0) + 9.0, 16.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(4), bg);
    ui.painter().galley(
        egui::pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        fg,
    );
    rect
}

fn ext_colors(ext: &str, theme: &Theme) -> (Color32, Color32) {
    let key = ext.to_lowercase();
    match key.as_str() {
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" => (
            Color32::from_rgba_unmultiplied(0x3b, 0x82, 0xf6, 38),
            Color32::from_rgb(0x8f, 0xb6, 0xff),
        ),
        "json" => (
            Color32::from_rgba_unmultiplied(0xf5, 0x9e, 0x0b, 30),
            Color32::from_rgb(0xe8, 0xb2, 0x5a),
        ),
        "css" | "scss" => (
            Color32::from_rgba_unmultiplied(0xa8, 0x55, 0xf7, 38),
            Color32::from_rgb(0xc7, 0x9b, 0xff),
        ),
        "md" => (
            Color32::from_rgba_unmultiplied(0x94, 0xa3, 0xb8, 30),
            Color32::from_rgb(0xb7, 0xc0, 0xcd),
        ),
        "rs" => (
            Color32::from_rgba_unmultiplied(0xf7, 0x76, 0x8e, 30),
            Color32::from_rgb(0xf0, 0x9a, 0xaa),
        ),
        "toml" | "yml" | "yaml" => (
            Color32::from_rgba_unmultiplied(0x9e, 0xce, 0x6a, 30),
            Color32::from_rgb(0xb9, 0xdb, 0x93),
        ),
        _ => (hover_fill(), theme.text_faint),
    }
}

/// Uppercase section label ("CHANGES", "TODOS").
/// One loading bone: a soft block with a highlight sweeping across it, used
/// while a folder's sessions and transcript are fetched.
pub fn shimmer(ui: &Ui, rect: egui::Rect, radius: f32, theme: &Theme, time: f64) {
    if rect.width() < 1.0 || rect.height() < 1.0 {
        return;
    }
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(
        rect,
        CornerRadius::same(radius.clamp(0.0, 255.0) as u8),
        theme.surface_hi,
    );
    let band = (rect.width() * 0.7).max(28.0);
    let phase = ((time * 0.5) % 1.0) as f32;
    let x = rect.left() - band + (rect.width() + band) * phase;
    let hi = theme.text_dim.gamma_multiply(0.13);
    let mut mesh = egui::Mesh::default();
    let idx = mesh.vertices.len() as u32;
    for (dx, color) in [
        (0.0, Color32::TRANSPARENT),
        (band * 0.5, hi),
        (band, Color32::TRANSPARENT),
    ] {
        mesh.colored_vertex(egui::pos2(x + dx, rect.top()), color);
        mesh.colored_vertex(egui::pos2(x + dx, rect.bottom()), color);
    }
    for tri in [[0, 2, 3], [0, 3, 1], [2, 4, 5], [2, 5, 3]] {
        mesh.add_triangle(idx + tri[0], idx + tri[1], idx + tri[2]);
    }
    painter.add(mesh);
}

pub fn section_label(ui: &mut Ui, text: &str, theme: &Theme) {
    ui.label(
        RichText::new(text.to_uppercase())
            .font(crate::theme::ui_medium(10.5))
            .size(10.5)
            .color(theme.text_faint)
            .extra_letter_spacing(1.1),
    );
}

/// Small rounded counter badge next to a section label.
pub fn count_badge(ui: &mut Ui, n: usize, theme: &Theme) {
    let text = n.to_string();
    let galley = ui
        .painter()
        .layout_no_wrap(text, crate::theme::ui_medium(10.5), theme.text);
    let (rect, _) = ui.allocate_exact_size(vec2(galley.size().x + 16.0, 18.0), Sense::hover());
    ui.painter().rect(
        rect,
        CornerRadius::same(9),
        tint(theme.surface_hi, theme.accent, 0.10),
        Stroke::new(1.0, tint(theme.border, theme.accent, 0.28)),
        egui::StrokeKind::Inside,
    );
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, theme.text);
}

/// Compact secondary button (`Keep all`, `Reject all`).
pub fn small_button(ui: &mut Ui, label: &str, theme: &Theme, enabled: bool) -> Response {
    let galley =
        ui.painter()
            .layout_no_wrap(label.to_owned(), crate::theme::ui_font(11.0), theme.text);
    let size = vec2(galley.size().x + 20.0, 22.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let hovered = resp.hovered() && enabled;
    let (fg, edge) = if !enabled {
        (theme.text_faint, theme.border)
    } else if hovered {
        (theme.text, theme.border_strong)
    } else {
        (theme.text_dim, theme.border)
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(6),
        if hovered {
            Color32::from_rgba_unmultiplied(255, 255, 255, 12)
        } else {
            Color32::TRANSPARENT
        },
        Stroke::new(1.0, edge),
        egui::StrokeKind::Inside,
    );
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, fg);
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if enabled {
        resp
    } else {
        resp.on_hover_text("")
    }
}

/// Discreet row action strip under a turn (copy / feedback / retry).
pub fn action_row(ui: &mut Ui, theme: &Theme, actions: &[(Icon, &str)]) -> Option<usize> {
    let mut clicked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 1.0;
        for (i, (icon, tip)) in actions.iter().enumerate() {
            if icon_button(ui, *icon, ACTION_ICON, tip, theme).clicked() {
                clicked = Some(i);
            }
        }
    });
    clicked
}
