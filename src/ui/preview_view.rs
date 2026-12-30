//! Side-by-side Markdown preview: the rendered form of the active buffer,
//! living beside the editor and following its text as it changes.

use std::path::Path;

use egui::{pos2, vec2, Align, CornerRadius, Layout, Margin, Rect, Sense, Stroke, Ui};

use crate::design;
use crate::icons::{self, Icon};
use crate::theme::{self, space, Theme};
use crate::ui::markdown;

/// Height of the preview's own header strip ("Preview", file name, close).
pub const HEADER_H: f32 = 30.0;
/// Width of the hairline splitting editor and preview.
pub const DIVIDER_W: f32 = 1.0;
/// Horizontal padding inside the rendered document.
const BODY_PAD: i8 = 16;

/// Whether the side-by-side preview is switched on.
#[derive(Clone, Debug, Default)]
pub struct PreviewState {
    pub open: bool,
}

impl PreviewState {
    pub fn toggle(&mut self) {
        self.open = !self.open;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    /// The pane shows only while there is an active tab to preview.
    pub fn visible(&self, has_tab: bool) -> bool {
        self.open && has_tab
    }
}

/// True for the Markdown family the preview renders.
pub fn is_markdown_path(path: Option<&Path>) -> bool {
    let Some(ext) = path.and_then(|p| p.extension()).and_then(|e| e.to_str()) else {
        return false;
    };
    ["md", "markdown", "mdx"]
        .iter()
        .any(|known| ext.eq_ignore_ascii_case(known))
}

/// The two halves of an editor area with the preview open: the editor and the
/// preview share it evenly, with a hairline between them.
pub struct Split {
    pub editor: Rect,
    pub divider: Rect,
    pub preview: Rect,
}

pub fn split(area: Rect) -> Split {
    let half = ((area.width() - DIVIDER_W) * 0.5).max(1.0);
    let mid = area.left() + half;
    let editor = Rect::from_min_max(area.min, pos2(mid, area.bottom()));
    let divider = Rect::from_min_max(pos2(mid, area.top()), pos2(mid + DIVIDER_W, area.bottom()));
    let preview = Rect::from_min_max(pos2(mid + DIVIDER_W, area.top()), area.max);
    Split {
        editor,
        divider,
        preview,
    }
}

pub struct PreviewOutput {
    pub close: bool,
    pub open_link: Option<crate::links::LinkTarget>,
}

/// Draw the preview into `ui` (which should own the preview half of the
/// editor area). The buffer text is read live every frame.
pub fn show(
    ui: &mut Ui,
    file_name: &str,
    path: Option<&Path>,
    text: &str,
    theme: &Theme,
) -> PreviewOutput {
    let rect = ui.max_rect();
    ui.painter().rect_filled(rect, 0.0, theme.panel);
    let mut out = PreviewOutput {
        close: false,
        open_link: None,
    };

    let header = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + HEADER_H));
    ui.painter().line_segment(
        [header.left_bottom(), header.right_bottom()],
        Stroke::new(1.0, theme.border_soft),
    );
    let font = theme::ui_medium(11.5);
    let galley = ui
        .painter()
        .layout_no_wrap("Preview".to_string(), font, theme.text_dim);
    let label_x = header.left() + space::M;
    let label_y = header.center().y - galley.size().y * 0.5;
    ui.painter()
        .galley(pos2(label_x, label_y), galley.clone(), theme.text_dim);

    let close_rect = Rect::from_min_size(
        pos2(header.right() - HEADER_H + 4.0, header.top() + 4.0),
        vec2(HEADER_H - 8.0, HEADER_H - 8.0),
    );
    let name_left = label_x + galley.size().x + space::S + 2.0;
    let name_room = (close_rect.left() - space::XS - name_left).max(24.0);
    let name = design::ellipsize(file_name, name_room, 6.0);
    ui.painter().text(
        pos2(name_left, header.center().y),
        egui::Align2::LEFT_CENTER,
        name,
        theme::ui_font(11.0),
        theme.text_faint,
    );

    let close = crate::ui::pointer(ui.interact(
        close_rect,
        ui.make_persistent_id("preview-close"),
        Sense::click(),
    ));
    if close.hovered() {
        ui.painter().rect_filled(
            close_rect,
            CornerRadius::same(space::RADIUS_S),
            theme.wash(16),
        );
    }
    let close_color = if close.hovered() {
        theme.text
    } else {
        theme.text_dim
    };
    icons::paint(
        ui.painter(),
        close_rect.shrink(6.0),
        Icon::Close,
        close_color,
        1.4,
    );
    if close.clicked() {
        out.close = true;
    }

    let body = Rect::from_min_max(pos2(rect.left(), header.bottom() + 1.0), rect.max);
    if !body.is_positive() {
        return out;
    }
    let mut body_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(body)
            .layout(Layout::top_down(Align::Min))
            .id_salt("preview-body"),
    );
    let body_ui = &mut body_ui;
    if path.is_none_or(|p| !is_markdown_path(Some(p))) && !is_markdown_name(file_name) {
        empty_message(body_ui, body, theme);
        return out;
    }
    let wrap_w = (body.width() - 2.0 * BODY_PAD as f32).max(120.0);
    let mut clicked = None;
    crate::ui::vscroll(body_ui, "preview-scroll")
        .auto_shrink([false, false])
        .show(body_ui, |ui| {
            egui::Frame::new()
                .fill(theme.panel)
                .inner_margin(Margin {
                    left: BODY_PAD,
                    right: BODY_PAD,
                    top: 12,
                    bottom: 16,
                })
                .show(ui, |ui| {
                    ui.set_width(wrap_w);
                    if let Some(target) = markdown::render(ui, text, theme, 13.0, wrap_w) {
                        clicked = Some(target);
                    }
                });
        });
    out.open_link = clicked;
    out
}

fn is_markdown_name(name: &str) -> bool {
    is_markdown_path(Some(Path::new(name)))
}

fn empty_message(ui: &mut Ui, body: Rect, theme: &Theme) {
    let mut ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(body)
            .layout(Layout::top_down(Align::Center)),
    );
    ui.add_space((body.height() * 0.32).max(24.0));
    ui.label(
        egui::RichText::new("No Markdown preview for this file")
            .size(12.0)
            .color(theme.text_dim),
    );
    ui.add_space(space::XS);
    ui.label(
        egui::RichText::new("Open a .md, .markdown or .mdx file to preview it here")
            .size(11.0)
            .color(theme.text_faint),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_extensions_are_recognized() {
        for name in ["README.md", "notes.markdown", "page.mdx", "DOC.MD"] {
            assert!(is_markdown_path(Some(Path::new(name))), "{name}");
        }
        for name in ["main.rs", "data.json", "md", "notes.txt"] {
            assert!(!is_markdown_path(Some(Path::new(name))), "{name}");
        }
        assert!(!is_markdown_path(None));
    }

    #[test]
    fn preview_state_hides_without_tab_and_closes() {
        let mut state = PreviewState::default();
        assert!(!state.visible(true));
        state.toggle();
        assert!(state.visible(true));
        assert!(!state.visible(false));
        state.toggle();
        assert!(!state.visible(true));
        state.toggle();
        state.close();
        assert!(!state.open);
    }
}
