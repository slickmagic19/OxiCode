//! Layout math shared by the surfaces, kept free of egui state so it can be
//! tested headlessly. Every value here is derived from `theme::space`.

use crate::theme::space;

/// Width the chat column should use inside a panel of `panel_w`.
pub fn chat_width(panel_w: f32) -> f32 {
    (panel_w - space::XXL).clamp(180.0, 720.0)
}

/// Width of one tab, growing with the file name up to a ceiling.
pub fn tab_width(name: &str) -> f32 {
    let chars = name.chars().count() as f32;
    (chars * 7.0 + 58.0).clamp(96.0, 216.0)
}

/// Truncate with an ellipsis so a label never overflows its slot.
pub fn ellipsize(text: &str, max_px: f32, char_px: f32) -> String {
    let max = (max_px / char_px.max(1.0)).floor().max(1.0) as usize;
    let count = text.chars().count();
    if count <= max {
        return text.to_string();
    }
    if max <= 1 {
        return "…".to_string();
    }
    let mut out: String = text.chars().take(max - 1).collect();
    out.push('…');
    out
}

/// The ink a laid-out run of text actually paints, relative to its top left.
/// A galley box carries the font's full ascent and descent, so centring boxes
/// leaves digits (which have no descenders) and icon glyphs sitting a couple
/// of pixels high; this rect is what the eye reads as the mark.
pub fn ink_bounds(galley: &egui::Galley) -> Option<egui::Rect> {
    let mut bounds: Option<egui::Rect> = None;
    for row in &galley.rows {
        for glyph in &row.glyphs {
            if glyph.chr.is_whitespace() || glyph.uv_rect.size.x <= 0.0 {
                continue;
            }
            let ink =
                egui::Rect::from_min_size(glyph.pos + glyph.uv_rect.offset, glyph.uv_rect.size);
            bounds = Some(match bounds {
                Some(b) => b.union(ink),
                None => ink,
            });
        }
    }
    bounds
}

/// Where to place `galley` so the ink it paints is centred on `center`.
pub fn ink_centered_pos(galley: &egui::Galley, center: egui::Pos2) -> egui::Pos2 {
    match ink_bounds(galley) {
        Some(ink) => center - ink.center().to_vec2(),
        None => center - galley.size() * 0.5,
    }
}

/// Bounds for the agent panel: wide enough for tool output, narrow enough to
/// leave the editor usable next to the sidebar at the minimum window width.
pub fn clamp_agent_width(width: f32) -> f32 {
    width.clamp(380.0, 560.0)
}

pub fn clamp_sidebar_width(width: f32) -> f32 {
    width.clamp(220.0, 320.0)
}

/// Height of the composer card itself.
pub const COMPOSER_HEIGHT: f32 = 106.0;

/// Height of the agent composer stack (error, permission, todos, sign-in, input).
pub fn composer_stack_height(
    todo_rows: usize,
    has_todos: bool,
    has_permission: bool,
    has_error: bool,
    has_signin: bool,
    ready: bool,
) -> f32 {
    let _ = ready;
    let mut h = COMPOSER_HEIGHT + space::S;
    if has_signin {
        h += 190.0;
    }
    if has_todos {
        h += if todo_rows == 0 {
            44.0
        } else {
            64.0 + todo_rows as f32 * 36.0
        };
    }
    if has_permission {
        h += 176.0;
    }
    if has_error {
        h += 56.0;
    }
    h.min(420.0)
}

/// Content height of the editor viewport must never go negative on tiny
/// windows (egui would panic or clip the caret).
pub fn viewport_height(height: f32) -> f32 {
    (height - space::TITLEBAR - space::STATUSBAR - space::TAB).max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_column_never_exceeds_panel() {
        for panel in [200.0, 340.0, 420.0, 560.0] {
            let w = chat_width(panel);
            assert!(w <= panel, "{w} > {panel}");
            assert!(w >= 180.0);
        }
    }

    #[test]
    fn tabs_grow_then_clamp() {
        assert!(tab_width("a") < tab_width("main.rs"));
        assert_eq!(tab_width(&"x".repeat(200)), 216.0);
        assert_eq!(tab_width("a"), 96.0);
    }

    #[test]
    fn ellipsis_respects_budget() {
        let out = ellipsize("a_very_long_file_name.rs", 60.0, 7.0);
        assert!(out.chars().count() <= 9);
        assert!(out.ends_with('…'));
        assert_eq!(ellipsize("short.rs", 120.0, 7.0), "short.rs");
    }

    #[test]
    fn composer_stack_is_bounded() {
        let bare = composer_stack_height(0, false, false, false, false, true);
        assert_eq!(bare, COMPOSER_HEIGHT + space::S);
        let busy = composer_stack_height(6, true, true, true, false, true);
        assert!(busy <= 420.0);
        assert!(busy > bare);
        assert_eq!(
            composer_stack_height(0, false, false, false, false, false),
            COMPOSER_HEIGHT + space::S
        );
        assert!(composer_stack_height(0, false, false, false, true, false) > bare);
        assert!(composer_stack_height(3, true, false, false, false, true) >= 260.0);
    }

    #[test]
    fn viewport_height_stays_positive() {
        assert_eq!(viewport_height(100.0), 1.0);
        assert_eq!(
            viewport_height(200.0),
            200.0 - space::TITLEBAR - space::STATUSBAR - space::TAB
        );
        assert!(viewport_height(800.0) > 600.0);
    }

    #[test]
    fn agent_width_fits_minimum_window() {
        let min_window = 1000.0;
        let sidebar = space::SIDEBAR_WIDTH;
        let agent = clamp_agent_width(space::AGENT_WIDTH);
        assert!(min_window - sidebar - agent >= 300.0);
    }
}
