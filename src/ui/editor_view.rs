use crate::editor::{Buffer, Move, Pos};
use crate::highlight::{Highlighter, Span};
use crate::theme::{self, Theme};
use egui::{
    pos2, vec2, Color32, CornerRadius, CursorIcon, Event, FontId, Key, Margin, PointerButton, Rect,
    RichText, Sense, Stroke, Ui,
};

const PAD_TOP: f32 = 8.0;

pub struct OpenFile {
    pub buffer: Buffer,
    /// Set for image tabs, which skip text rendering entirely.
    pub image: Option<crate::ui::image_view::ImageDoc>,
    /// Preview tabs are replaced by the next single-clicked file, until the
    /// person edits them or opens them deliberately.
    pub preview: bool,
    spans: Vec<Vec<Span>>,
    spans_rev: u64,
    pub view: ViewState,
    pub disk_mtime: Option<std::time::SystemTime>,
}

/// Slot a new tab in: it takes over the preview slot when one is open, and
/// appends otherwise — the rule VS Code uses for both click kinds.
pub fn place_tab(open: &mut Vec<OpenFile>, active: &mut Option<usize>, tab: OpenFile) {
    if let Some(idx) = open.iter().position(|f| f.preview) {
        open[idx] = tab;
        *active = Some(idx);
        return;
    }
    open.push(tab);
    *active = Some(open.len() - 1);
}

pub struct ViewState {
    pub scroll_y: f32,
    pub scroll_x: f32,
    /// Set when code wants the caret scrolled into view without focus.
    pub reveal: bool,
    /// Set when a jump should centre the target instead of nudging it in.
    pub center: bool,
    pub find_open: bool,
    pub find_query: String,
    pub find_case: bool,
    pub find_index: usize,
    find_matches: Vec<(Pos, Pos)>,
    find_rev: u64,
    find_query_cache: String,
    find_case_cache: bool,
    last_click: Option<(f64, Pos)>,
    last_input: f64,
    seen_cursor: Option<Pos>,
    pub find_focus: bool,
    pub replace_open: bool,
    pub replace_text: String,
    pub replace_focus: bool,
    max_col_cache: (u64, usize),
    pub wrap_layout: Option<WrapLayout>,
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            scroll_y: 0.0,
            scroll_x: 0.0,
            reveal: false,
            center: false,
            find_open: false,
            find_query: String::new(),
            find_case: false,
            find_index: 0,
            find_matches: Vec::new(),
            find_rev: 0,
            find_query_cache: String::new(),
            find_case_cache: false,
            last_click: None,
            last_input: -10.0,
            seen_cursor: None,
            find_focus: false,
            replace_open: false,
            replace_text: String::new(),
            replace_focus: false,
            max_col_cache: (u64::MAX, 0),
            wrap_layout: None,
        }
    }
}

impl OpenFile {
    /// A tab that shows an image instead of text.
    pub fn from_image(path: std::path::PathBuf) -> Self {
        let mut file = Self::new(Buffer::from_text(Some(path.clone()), ""));
        file.image = Some(crate::ui::image_view::ImageDoc::load(path));
        file
    }

    pub fn new(buffer: Buffer) -> Self {
        let disk_mtime = buffer
            .path
            .as_ref()
            .and_then(|p| std::fs::metadata(p).ok())
            .and_then(|m| m.modified().ok());
        Self {
            buffer,
            image: None,
            preview: false,
            spans: Vec::new(),
            spans_rev: 0,
            view: ViewState::default(),
            disk_mtime,
        }
    }

    pub fn ensure_spans(&mut self) {
        if self.spans_rev == self.buffer.rev && self.spans.len() == self.buffer.lines.len() {
            return;
        }
        let highlighter = Highlighter::new(self.buffer.lang);
        self.spans = highlighter.highlight(&self.buffer.lines);
        self.spans_rev = self.buffer.rev;
    }
}

pub struct EditorStyle {
    pub font_size: f32,
    pub line_numbers: bool,
    pub show_indents: bool,
    /// Soft wrap long lines to the viewport (`Alt+Z`).
    pub wrap: bool,
}

/// Soft-wrap geometry for the whole buffer: where each line starts and how
/// tall it is once wrapped, cached against the buffer revision and width.
pub struct WrapLayout {
    rev: u64,
    width: f32,
    size: f32,
    tops: Vec<f32>,
    heights: Vec<f32>,
    total: f32,
}

impl WrapLayout {
    /// Rows the wrapped buffer occupies, for tests and metrics.
    pub fn heights(&self) -> &[f32] {
        &self.heights
    }
}

impl WrapLayout {
    fn line_at(&self, y: f32) -> usize {
        if self.tops.is_empty() {
            return 0;
        }
        match self
            .tops
            .binary_search_by(|t| t.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal))
        {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        }
    }
}

/// Lay out every line at `width` and remember where each one starts.
fn build_wrap(
    ctx: &egui::Context,
    buffer: &Buffer,
    font: &FontId,
    width: f32,
    size: f32,
    row_h: f32,
) -> WrapLayout {
    let mut tops = Vec::with_capacity(buffer.line_count());
    let mut heights = Vec::with_capacity(buffer.line_count());
    let mut y = 0.0f32;
    for line in 0..buffer.line_count() {
        let chars = buffer.line_chars(line);
        let text = expand_tabs(&chars, 4);
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = width;
        job.append(
            &text,
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color: egui::Color32::WHITE,
                line_height: Some(row_h),
                ..Default::default()
            },
        );
        let galley = ctx.fonts_mut(|f| f.layout_job(job));
        let h = galley.size().y.max(row_h);
        tops.push(y);
        heights.push(h);
        y += h;
    }
    WrapLayout {
        rev: buffer.rev,
        width,
        size,
        tops,
        heights,
        total: y,
    }
}

/// Galley for one line, wrapped to `width` with syntax colours applied.
#[allow(clippy::too_many_arguments)]
fn line_galley(
    ctx: &egui::Context,
    buffer: &Buffer,
    spans: &[Vec<Span>],
    line: usize,
    theme: &Theme,
    font: &FontId,
    row_h: f32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let chars = buffer.line_chars(line);
    let map = char_map(&chars, 4);
    let expanded = expand_tabs(&chars, 4);
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = width;
    job.first_row_min_height = row_h;
    let mut cursor = 0usize;
    let push = |job: &mut egui::text::LayoutJob, text: &str, color: egui::Color32| {
        job.append(
            text,
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color,
                line_height: Some(row_h),
                ..Default::default()
            },
        );
    };
    for span in spans.get(line).map(|s| s.as_slice()).unwrap_or(&[]) {
        if span.start >= chars.len() || span.end <= span.start {
            continue;
        }
        let start = span.start.max(cursor).min(chars.len());
        let end = span.end.min(chars.len());
        if end <= start {
            continue;
        }
        let s = map[start];
        let e = if end >= chars.len() {
            expanded.len()
        } else {
            map[end]
        };
        if s > cursor {
            let plain: String = expanded.chars().skip(cursor).take(s - cursor).collect();
            push(&mut job, &plain, theme.text);
        }
        let text: String = expanded.chars().skip(s).take(e.saturating_sub(s)).collect();
        push(&mut job, &text, theme::syntax_color(theme, span.tok));
        cursor = e;
    }
    if cursor < expanded.len() {
        let rest: String = expanded.chars().skip(cursor).collect();
        push(&mut job, &rest, theme.text);
    }
    ctx.fonts_mut(|f| f.layout_job(job))
}

/// Rectangles covering `from..to` (buffer columns) inside a wrapped galley.
fn range_rows(
    galley: &egui::Galley,
    chars: &[char],
    from: usize,
    to: usize,
) -> Vec<(f32, f32, f32, f32)> {
    let map = char_map(chars, 4);
    let from_c = map[from.min(chars.len())];
    let to_c = map[to.min(chars.len())];
    let mut out = Vec::new();
    let mut index = 0usize;
    for row in &galley.rows {
        let start = index;
        let end = index + row.glyphs.len();
        index = end;
        let a = from_c.max(start);
        let b = to_c.min(end);
        if b > a {
            let x0 = row.glyphs[a - start].pos.x;
            let last = &row.glyphs[b - start - 1];
            let x1 = last.pos.x + last.advance_width;
            let y0 = row.glyphs[a - start].pos.y - last.font_ascent;
            let y1 = y0 + row.glyphs[a - start].line_height;
            out.push((x0, x1.max(x0 + 1.0), y0, y1));
        }
    }
    out
}

pub struct EditorOutput {
    pub save: bool,
    pub zoom: f32,
    /// Something the editor menu asked for that only the app can carry out.
    pub command: Option<EditorCommand>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EditorCommand {
    Palette,
    Goto,
    SplitEditor,
    CloseTab,
    Revert,
    CopyPath,
    ToggleTerminal,
}

pub fn show(ui: &mut Ui, file: &mut OpenFile, theme: &Theme, style: &EditorStyle) -> EditorOutput {
    file.ensure_spans();
    let mut out = EditorOutput {
        save: false,
        zoom: 0.0,
        command: None,
    };
    let font = theme::mono_font(style.font_size);
    let (row_h, char_w) = ui
        .ctx()
        .fonts_mut(|f| (f.row_height(&font), f.glyph_width(&font, '0')));
    let row_h = row_h.max(10.0);
    let char_w = char_w.max(4.0);
    let digits = file.buffer.line_count().max(1).to_string().len().max(2);
    let gutter_w = if style.line_numbers {
        digits as f32 * char_w + 24.0
    } else {
        16.0
    };

    let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    let resp = resp.on_hover_cursor(CursorIcon::Text);
    let id = resp.id;
    ui.painter().rect_filled(rect, 0.0, theme.bg);

    let text_rect = Rect::from_min_max(
        pos2(rect.left() + gutter_w, rect.top() + PAD_TOP),
        pos2(rect.right() - 16.0, rect.bottom() - 6.0),
    );
    let view_h = text_rect.height().max(1.0);
    let view_w = text_rect.width().max(1.0);
    let wrap_w = (view_w - 18.0).max(120.0);
    let mut wrap = file.view.wrap_layout.take();
    if style.wrap {
        let stale = match &wrap {
            Some(w) => {
                w.rev != file.buffer.rev
                    || (w.width - wrap_w).abs() > 0.5
                    || w.size != style.font_size
            }
            None => true,
        };
        if stale {
            wrap = Some(build_wrap(
                ui.ctx(),
                &file.buffer,
                &font,
                wrap_w,
                style.font_size,
                row_h,
            ));
        }
    } else {
        wrap = None;
    }

    let now = ui.input(|i| i.time);
    let focused = ui.memory(|m| m.has_focus(id));
    if resp.clicked() || resp.drag_started() {
        ui.memory_mut(|m| m.request_focus(id));
    }

    let line_h = row_h;
    let line_count = file.buffer.line_count();
    let content_h = match &wrap {
        Some(w) => w.total + PAD_TOP * 2.0 + 24.0,
        None => line_count as f32 * line_h + PAD_TOP * 2.0 + 24.0,
    };
    let max_scroll_y = (content_h - view_h).max(0.0);
    if file.view.max_col_cache.0 != file.buffer.rev {
        let max_col = file
            .buffer
            .lines
            .iter()
            .map(|l| l.chars().count())
            .max()
            .unwrap_or(0);
        file.view.max_col_cache = (file.buffer.rev, max_col);
    }
    let content_w = if wrap.is_some() {
        view_w
    } else {
        file.view.max_col_cache.1 as f32 * char_w + 48.0
    };
    let max_scroll_x = (content_w - view_w).max(0.0);
    let mut user_scrolled = false;

    {
        let OpenFile {
            buffer,
            spans,
            view,
            ..
        } = file;
        if resp.hovered() {
            let (dx, dy, shift) = ui.input(|i| {
                (
                    i.smooth_scroll_delta.x,
                    i.smooth_scroll_delta.y,
                    i.modifiers.shift,
                )
            });
            if ui.input(|i| i.modifiers.command) && dy != 0.0 {
                out.zoom += dy.signum() * 0.5;
            } else if dy != 0.0 || dx != 0.0 {
                user_scrolled = true;
                if shift && dx == 0.0 {
                    view.scroll_x = (view.scroll_x - dy).max(0.0);
                } else {
                    view.scroll_y = (view.scroll_y - dy).max(0.0);
                    view.scroll_x = (view.scroll_x - dx).max(0.0);
                }
            }
        }

        let pointer = resp.interact_pointer_pos();
        let on_scrollbar = pointer.is_some_and(|p| p.x > rect.right() - 16.0);
        if resp.double_clicked() && !on_scrollbar {
            if let Some(p) = pointer {
                let pos = hit_test(
                    ui,
                    p,
                    text_rect,
                    view,
                    buffer,
                    spans,
                    theme,
                    &font,
                    row_h,
                    char_w,
                    wrap.as_ref(),
                    wrap_w,
                );
                buffer.set_cursor(pos, false);
                buffer.select_word();
                view.last_input = now;
            }
        } else if resp.clicked() {
            if let Some(p) = pointer {
                if p.x > rect.right() - 16.0 && content_h > view_h {
                    let frac = ((p.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
                    view.scroll_y = frac * max_scroll_y;
                } else if p.y > rect.bottom() - 16.0 && max_scroll_x > 0.0 {
                    let frac =
                        ((p.x - text_rect.left()) / text_rect.width().max(1.0)).clamp(0.0, 1.0);
                    view.scroll_x = frac * max_scroll_x;
                } else {
                    let pos = hit_test(
                        ui,
                        p,
                        text_rect,
                        view,
                        buffer,
                        spans,
                        theme,
                        &font,
                        row_h,
                        char_w,
                        wrap.as_ref(),
                        wrap_w,
                    );
                    let shift = ui.input(|i| i.modifiers.shift);
                    buffer.set_cursor(pos, shift);
                    let dbl = view
                        .last_click
                        .map(|(t, prev)| now - t < 0.35 && prev == pos)
                        .unwrap_or(false);
                    if dbl {
                        buffer.select_word();
                    }
                    view.last_click = Some((now, pos));
                    view.last_input = now;
                }
            }
        } else if resp.dragged_by(PointerButton::Primary) {
            if let Some(p) = pointer {
                if p.x > rect.right() - 16.0 && content_h > view_h {
                    let frac = ((p.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
                    view.scroll_y = frac * max_scroll_y;
                } else if p.y > rect.bottom() - 16.0 && max_scroll_x > 0.0 {
                    let frac =
                        ((p.x - text_rect.left()) / text_rect.width().max(1.0)).clamp(0.0, 1.0);
                    view.scroll_x = frac * max_scroll_x;
                } else {
                    let pos = hit_test(
                        ui,
                        p,
                        text_rect,
                        view,
                        buffer,
                        spans,
                        theme,
                        &font,
                        row_h,
                        char_w,
                        wrap.as_ref(),
                        wrap_w,
                    );
                    buffer.set_cursor(pos, true);
                    view.last_input = now;
                }
            }
        }

        // A right-click drops the caret where the pointer is, unless it landed
        // inside the current selection, then opens the editor menu.
        if resp.secondary_clicked() {
            if let Some(p) = ui.input(|i| i.pointer.interact_pos()) {
                let pos = hit_test(
                    ui,
                    p,
                    text_rect,
                    view,
                    buffer,
                    spans,
                    theme,
                    &font,
                    row_h,
                    char_w,
                    wrap.as_ref(),
                    wrap_w,
                );
                let inside_selection = buffer.selection().is_some_and(|(a, b)| {
                    let (lo, hi) = if (a.line, a.col) <= (b.line, b.col) {
                        (a, b)
                    } else {
                        (b, a)
                    };
                    let after = pos.line > lo.line || (pos.line == lo.line && pos.col >= lo.col);
                    let before = pos.line < hi.line || (pos.line == hi.line && pos.col <= hi.col);
                    after && before
                });
                if !inside_selection {
                    buffer.set_cursor(pos, false);
                }
                ui.memory_mut(|m| m.request_focus(id));
                view.last_input = now;
            }
        }
        resp.context_menu(|ui| {
            crate::ui::sidebar::style_menu(ui, theme);
            ui.spacing_mut().item_spacing = vec2(0.0, 1.0);
            let has_sel = buffer.has_selection();
            if menu_item(ui, theme, "Undo", "Ctrl+Z", true) {
                buffer.undo();
                ui.close();
            }
            if menu_item(ui, theme, "Redo", "Ctrl+Y", true) {
                buffer.redo();
                ui.close();
            }
            menu_gap(ui);
            if menu_item(ui, theme, "Cut", "Ctrl+X", has_sel) {
                let text = buffer.selected_text();
                ui.ctx().copy_text(text);
                buffer.delete_selection();
                ui.close();
            }
            if menu_item(ui, theme, "Copy", "Ctrl+C", has_sel) {
                let text = buffer.selected_text();
                ui.ctx().copy_text(text);
                ui.close();
            }
            if menu_item(ui, theme, "Paste", "Ctrl+V", true) {
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                ui.close();
            }
            if menu_item(ui, theme, "Select All", "Ctrl+A", true) {
                buffer.select_all();
                ui.close();
            }
            menu_gap(ui);
            if menu_item(ui, theme, "Toggle Comment", "Ctrl+/", true) {
                buffer.toggle_comment();
                ui.close();
            }
            if menu_item(ui, theme, "Duplicate Line", "Shift+Alt+Down", true) {
                buffer.duplicate_line();
                ui.close();
            }
            if menu_item(ui, theme, "Delete Line", "Ctrl+Shift+K", true) {
                buffer.delete_line();
                ui.close();
            }
            if menu_item(ui, theme, "Move Line Up", "Alt+Up", true) {
                buffer.move_lines(false);
                ui.close();
            }
            if menu_item(ui, theme, "Move Line Down", "Alt+Down", true) {
                buffer.move_lines(true);
                ui.close();
            }
            menu_gap(ui);
            if menu_item(ui, theme, "Find", "Ctrl+F", true) {
                view.find_open = true;
                view.replace_open = false;
                view.find_focus = true;
                ui.close();
            }
            if menu_item(ui, theme, "Replace", "Ctrl+H", true) {
                view.find_open = true;
                view.replace_open = true;
                view.find_focus = true;
                ui.close();
            }
            if menu_item(ui, theme, "Go to Line", "Ctrl+G", true) {
                out.command = Some(EditorCommand::Goto);
                ui.close();
            }
            menu_gap(ui);
            if menu_item(ui, theme, "Split Editor", "Ctrl+\\", true) {
                out.command = Some(EditorCommand::SplitEditor);
                ui.close();
            }
            if menu_item(ui, theme, "Close Editor", "Ctrl+W", true) {
                out.command = Some(EditorCommand::CloseTab);
                ui.close();
            }
            menu_gap(ui);
            if menu_item(ui, theme, "Save", "Ctrl+S", true) {
                out.save = true;
                ui.close();
            }
            if menu_item(ui, theme, "Revert File", "", true) {
                out.command = Some(EditorCommand::Revert);
                ui.close();
            }
            if menu_item(ui, theme, "Copy Path", "", true) {
                out.command = Some(EditorCommand::CopyPath);
                ui.close();
            }
            menu_gap(ui);
            if menu_item(ui, theme, "Toggle Terminal", "Ctrl+J", true) {
                out.command = Some(EditorCommand::ToggleTerminal);
                ui.close();
            }
            if menu_item(ui, theme, "Command Palette", "Ctrl+Shift+P", true) {
                out.command = Some(EditorCommand::Palette);
                ui.close();
            }
        });

        if focused {
            handle_keys(ui, buffer, view, &mut out, view_h, row_h);
        }

        // Keep the caret in view only when it actually moved, so scrolling away
        // from the caret does not snap back.
        let caret_moved = view.seen_cursor != Some(buffer.cursor);
        view.seen_cursor = Some(buffer.cursor);
        if (focused || view.reveal) && caret_moved && !on_scrollbar && !user_scrolled {
            let cursor_y = match &wrap {
                Some(w) => w.tops[buffer.cursor.line.min(w.tops.len().saturating_sub(1))],
                None => buffer.cursor.line as f32 * line_h,
            };
            let cursor_span = match &wrap {
                Some(w) => w.heights[buffer.cursor.line.min(w.heights.len().saturating_sub(1))],
                None => line_h,
            };
            if view.center {
                // Jumps from search, go-to-line and the palette land the target
                // in the middle of the view, the way VS Code reveals them.
                view.scroll_y = (cursor_y + cursor_span * 0.5 - view_h * 0.5).max(0.0);
            } else if cursor_y - view.scroll_y < 0.0 {
                view.scroll_y = cursor_y;
            } else if cursor_y + cursor_span - view.scroll_y > view_h - 4.0 {
                view.scroll_y = cursor_y + cursor_span - view_h + 4.0;
            }
            if wrap.is_none() {
                let chars = buffer.line_chars(buffer.cursor.line);
                let map = char_map(&chars, 4);
                let cursor_x = map[buffer.cursor.col.min(chars.len())] as f32 * char_w;
                if view.center {
                    view.scroll_x = (cursor_x - view_w * 0.5).max(0.0);
                } else if cursor_x - view.scroll_x < 0.0 {
                    view.scroll_x = cursor_x;
                } else if cursor_x + char_w * 2.0 - view.scroll_x > view_w - 8.0 {
                    view.scroll_x = cursor_x + char_w * 2.0 - view_w + 8.0;
                }
            } else {
                view.scroll_x = 0.0;
            }
        }
        view.reveal = false;
        view.center = false;
        view.scroll_y = view.scroll_y.clamp(0.0, max_scroll_y);
        view.scroll_x = view.scroll_x.max(0.0);

        find_matches(buffer, view);

        paint_editor(
            ui,
            rect,
            text_rect,
            buffer,
            spans,
            view,
            theme,
            style,
            &font,
            char_w,
            row_h,
            focused,
            now,
            wrap.as_ref(),
            wrap_w,
        );
        view.wrap_layout = wrap;

        if view.find_open {
            find_bar(ui, file, theme, rect, text_rect, char_w, row_h, &mut out);
        }
    }

    if content_h > view_h + 1.0 {
        editor_scrollbar(ui, rect, theme, &file.view, content_h, view_h);
    }
    if content_w > view_w + 1.0 && file.view.wrap_layout.is_none() {
        editor_hscrollbar(ui, rect, text_rect, theme, &file.view, content_w, view_w);
    }

    out
}

fn editor_scrollbar(
    ui: &Ui,
    rect: Rect,
    theme: &Theme,
    view: &ViewState,
    content_h: f32,
    view_h: f32,
) {
    let track = Rect::from_min_max(
        pos2(rect.right() - 16.0, rect.top() + 6.0),
        pos2(rect.right() - 2.0, rect.bottom() - 6.0),
    );
    let hovered = ui
        .input(|i| i.pointer.interact_pos())
        .is_some_and(|p| p.x > rect.right() - 10.0 && p.y >= rect.top() && p.y <= rect.bottom());
    let max_scroll = (content_h - view_h).max(1.0);
    let thumb_h = (view_h / content_h * track.height()).clamp(24.0, track.height());
    let travel = (track.height() - thumb_h).max(0.0);
    let t = (view.scroll_y / max_scroll).clamp(0.0, 1.0);
    let width = if hovered { 7.0 } else { 4.0 };
    let x = track.right() - width;
    let thumb = Rect::from_min_size(pos2(x, track.top() + t * travel), vec2(width, thumb_h));
    ui.painter().rect_filled(
        thumb,
        CornerRadius::same((width * 0.5) as u8),
        if hovered {
            theme.text_faint
        } else {
            theme.text_faint.gamma_multiply(0.45)
        },
    );
}

fn editor_hscrollbar(
    ui: &Ui,
    rect: Rect,
    text_rect: Rect,
    theme: &Theme,
    view: &ViewState,
    content_w: f32,
    view_w: f32,
) {
    let track = Rect::from_min_max(
        pos2(text_rect.left(), rect.bottom() - 10.0),
        pos2(text_rect.right(), rect.bottom() - 2.0),
    );
    let hovered = ui
        .input(|i| i.pointer.interact_pos())
        .is_some_and(|p| p.y > rect.bottom() - 14.0 && p.x >= rect.left() && p.x <= rect.right());
    let max_scroll = (content_w - view_w).max(1.0);
    let thumb_w = (view_w / content_w * track.width()).clamp(24.0, track.width());
    let travel = (track.width() - thumb_w).max(0.0);
    let t = (view.scroll_x / max_scroll).clamp(0.0, 1.0);
    let height = if hovered { 7.0 } else { 4.0 };
    let y = track.bottom() - height;
    let thumb = Rect::from_min_size(pos2(track.left() + t * travel, y), vec2(thumb_w, height));
    ui.painter().rect_filled(
        thumb,
        CornerRadius::same((height * 0.5) as u8),
        if hovered {
            theme.text_faint
        } else {
            theme.text_faint.gamma_multiply(0.45)
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_editor(
    ui: &Ui,
    rect: Rect,
    text_rect: Rect,
    buffer: &Buffer,
    spans: &[Vec<Span>],
    view: &ViewState,
    theme: &Theme,
    style: &EditorStyle,
    font: &FontId,
    char_w: f32,
    row_h: f32,
    focused: bool,
    now: f64,
    wrap: Option<&WrapLayout>,
    wrap_w: f32,
) {
    if let Some(wrap) = wrap {
        paint_wrapped(
            ui, rect, text_rect, buffer, spans, view, theme, style, font, wrap, wrap_w, char_w,
            focused, now,
        );
        return;
    }
    let painter = ui.painter();
    let line_h = row_h;
    let text_painter = painter.with_clip_rect(text_rect);

    let first = ((view.scroll_y - PAD_TOP) / line_h).floor().max(0.0) as usize;
    let last = (((view.scroll_y + text_rect.height()) / line_h).ceil() as usize + 1)
        .min(buffer.line_count());

    // Active line tint.
    if focused {
        let cy = text_rect.top() + buffer.cursor.line as f32 * line_h - view.scroll_y;
        if cy + line_h > text_rect.top() && cy < text_rect.bottom() {
            painter.rect_filled(
                Rect::from_min_max(pos2(text_rect.left(), cy), pos2(rect.right(), cy + line_h)),
                0.0,
                theme.line_hl,
            );
        }
    }

    // Bracket matching on the bracket next to the caret.
    if let Some((a, b)) = bracket_pair(buffer, buffer.cursor.line, buffer.cursor.col) {
        for p in [a, b] {
            let chars = buffer.line_chars(p.line);
            let map = char_map(&chars, 4);
            let x = text_rect.left() + map[p.col.min(chars.len())] as f32 * char_w - view.scroll_x;
            let cy = text_rect.top() + p.line as f32 * line_h - view.scroll_y;
            if cy + line_h < text_rect.top() || cy > text_rect.bottom() {
                continue;
            }
            let r = Rect::from_min_size(pos2(x - 1.0, cy + 1.0), vec2(char_w + 2.0, line_h - 2.0));
            painter.rect_filled(r, 2.0, theme.selection);
            painter.rect_stroke(
                r,
                2.0,
                Stroke::new(1.0, theme.accent.gamma_multiply(0.55)),
                egui::StrokeKind::Inside,
            );
        }
    }

    let selection = buffer.selection();
    if let Some((start, end)) = selection {
        for line in start.line..=end.line.min(buffer.line_count().saturating_sub(1)) {
            if line < first.saturating_sub(1) || line > last + 1 {
                continue;
            }
            let chars = buffer.line_chars(line);
            let map = char_map(&chars, 4);
            let from = if line == start.line { start.col } else { 0 };
            let to = if line == end.line {
                end.col
            } else {
                chars.len()
            };
            let x0 = text_rect.left() + map[from.min(chars.len())] as f32 * char_w - view.scroll_x;
            let mut x1 =
                text_rect.left() + map[to.min(chars.len())] as f32 * char_w - view.scroll_x;
            if line == end.line && to < chars.len() {
                x1 += char_w;
            }
            let x1 = x1.max(x0 + 2.0);
            let cy = text_rect.top() + line as f32 * line_h - view.scroll_y;
            painter.rect_filled(
                Rect::from_min_max(pos2(x0, cy), pos2(x1, cy + line_h)),
                2.0,
                theme.selection,
            );
        }
    }

    // Search highlights.
    if view.find_open && !view.find_query.is_empty() {
        for (idx, (start, end)) in view.find_matches.iter().enumerate() {
            if start.line < first || start.line > last {
                continue;
            }
            let chars = buffer.line_chars(start.line);
            let map = char_map(&chars, 4);
            let x0 =
                text_rect.left() + map[start.col.min(chars.len())] as f32 * char_w - view.scroll_x;
            let x1 =
                text_rect.left() + map[end.col.min(chars.len())] as f32 * char_w - view.scroll_x;
            let cy = text_rect.top() + start.line as f32 * line_h - view.scroll_y;
            let is_current = idx == view.find_index;
            painter.rect_filled(
                Rect::from_min_max(pos2(x0, cy), pos2(x1.max(x0 + char_w), cy + line_h)),
                2.0,
                if is_current {
                    Color32::from_rgba_unmultiplied(0x00, 0x7a, 0xff, 90)
                } else {
                    Color32::from_rgba_unmultiplied(0x00, 0x7a, 0xff, 32)
                },
            );
        }
    }

    // Indent guides.
    if style.show_indents {
        let guide = theme.border_soft;
        #[allow(clippy::needless_range_loop)]
        for line in first..last {
            let chars = buffer.line_chars(line);
            let lead = chars
                .iter()
                .take_while(|c| **c == ' ' || **c == '\t')
                .count();
            let map = char_map(&chars, 4);
            let width = map[lead];
            let cy = text_rect.top() + line as f32 * line_h - view.scroll_y;
            let mut col = 4;
            while col < width {
                let x = text_rect.left() + col as f32 * char_w - view.scroll_x;
                painter.line_segment(
                    [pos2(x, cy + 2.0), pos2(x, cy + line_h - 2.0)],
                    Stroke::new(1.0, guide),
                );
                col += 4;
            }
        }
    }

    // Text.
    for line in first..last {
        let cy = text_rect.top() + line as f32 * line_h - view.scroll_y;
        if cy + line_h < text_rect.top() || cy > text_rect.bottom() {
            continue;
        }
        let chars = buffer.line_chars(line);
        if chars.is_empty() {
            continue;
        }
        let map = char_map(&chars, 4);
        let expanded = expand_tabs(&chars, 4);
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = f32::INFINITY;
        job.first_row_min_height = line_h;
        let line_spans = spans.get(line).map(|s| s.as_slice()).unwrap_or(&[]);
        let mut cursor = 0usize;
        for span in line_spans {
            if span.start >= chars.len() || span.end <= span.start {
                continue;
            }
            let start = span.start.max(cursor).min(chars.len());
            let end = span.end.min(chars.len());
            if end <= start {
                continue;
            }
            let s = map[start];
            let e = if end >= chars.len() {
                expanded.len()
            } else {
                map[end]
            };
            if s > cursor {
                let plain: String = expanded.chars().skip(cursor).take(s - cursor).collect();
                job.append(
                    &plain,
                    0.0,
                    egui::TextFormat {
                        font_id: font.clone(),
                        color: theme.text,
                        ..Default::default()
                    },
                );
            }
            let text: String = expanded.chars().skip(s).take(e.saturating_sub(s)).collect();
            job.append(
                &text,
                0.0,
                egui::TextFormat {
                    font_id: font.clone(),
                    color: theme::syntax_color(theme, span.tok),
                    ..Default::default()
                },
            );
            cursor = e;
        }
        if cursor < expanded.len() {
            let rest: String = expanded.chars().skip(cursor).collect();
            job.append(
                &rest,
                0.0,
                egui::TextFormat {
                    font_id: font.clone(),
                    color: theme.text,
                    ..Default::default()
                },
            );
        }
        let galley = ui.painter().layout_job(job);
        text_painter.galley(
            pos2(text_rect.left() - view.scroll_x, cy),
            galley,
            theme.text,
        );
    }

    // Gutter.
    let gutter_rect = Rect::from_min_max(rect.min, pos2(text_rect.left(), rect.bottom()));
    let gutter_painter = painter.with_clip_rect(gutter_rect);
    gutter_painter.line_segment(
        [
            pos2(text_rect.left() - 0.5, rect.top()),
            pos2(text_rect.left() - 0.5, rect.bottom()),
        ],
        Stroke::new(1.0, theme.border_soft),
    );
    if style.line_numbers {
        for line in first..last {
            let cy = text_rect.top() + line as f32 * line_h - view.scroll_y;
            let is_current = line == buffer.cursor.line;
            let color = if is_current {
                theme.text_dim
            } else {
                theme.text_faint
            };
            let nf = theme::mono_font(style.font_size - 1.0);
            let galley = gutter_painter.layout_no_wrap((line + 1).to_string(), nf, color);
            let pos = pos2(
                text_rect.left() - 10.0 - galley.size().x,
                cy + (line_h - galley.size().y) * 0.5,
            );
            gutter_painter.galley(pos, galley, color);
        }
    }

    // Caret.
    if focused {
        let blink = ((now - view.last_input) % 1.15) < 0.68;
        if blink {
            let chars = buffer.line_chars(buffer.cursor.line);
            let map = char_map(&chars, 4);
            let x = text_rect.left() + map[buffer.cursor.col.min(chars.len())] as f32 * char_w
                - view.scroll_x;
            let cy = text_rect.top() + buffer.cursor.line as f32 * line_h - view.scroll_y;
            text_painter.rect_filled(
                Rect::from_min_size(
                    pos2(x, cy + 1.0),
                    vec2((char_w * 0.14).max(1.6), line_h - 2.0),
                ),
                1.0,
                theme.accent,
            );
        }
    }
}

/// Painting for soft-wrapped buffers: every line is placed at its cached top,
/// so selection, search hits, the caret and the gutter follow the wrapped rows.
#[allow(clippy::too_many_arguments)]
fn paint_wrapped(
    ui: &Ui,
    rect: Rect,
    text_rect: Rect,
    buffer: &Buffer,
    spans: &[Vec<Span>],
    view: &ViewState,
    theme: &Theme,
    style: &EditorStyle,
    font: &FontId,
    wrap: &WrapLayout,
    wrap_w: f32,
    char_w: f32,
    focused: bool,
    now: f64,
) {
    if wrap.tops.is_empty() {
        return;
    }
    let painter = ui.painter();
    let text_painter = painter.with_clip_rect(text_rect);
    let row_h = ui.ctx().fonts_mut(|f| f.row_height(font)).max(10.0);
    let first = wrap.line_at(view.scroll_y);
    let last = (wrap.line_at(view.scroll_y + text_rect.height()) + 1).min(buffer.line_count());
    let selection = buffer.selection();
    let caret = buffer.cursor;
    let brackets = bracket_pair(buffer, caret.line, caret.col);
    let top_of = |line: usize| text_rect.top() + wrap.tops[line] - view.scroll_y;

    if focused {
        let top = top_of(caret.line);
        let h = wrap.heights[caret.line];
        painter.rect_filled(
            Rect::from_min_max(pos2(text_rect.left(), top), pos2(rect.right(), top + h)),
            0.0,
            theme.line_hl,
        );
    }

    for line in first..last {
        let galley = line_galley(ui.ctx(), buffer, spans, line, theme, font, row_h, wrap_w);
        let top = top_of(line);
        let chars = buffer.line_chars(line);

        if let Some((start, end)) = selection {
            if line >= start.line && line <= end.line {
                let from = if line == start.line { start.col } else { 0 };
                let to = if line == end.line {
                    end.col
                } else {
                    chars.len()
                };
                for (x0, x1, y0, y1) in range_rows(&galley, &chars, from, to) {
                    painter.rect_filled(
                        Rect::from_min_max(
                            pos2(text_rect.left() + x0, top + y0),
                            pos2(text_rect.left() + x1, top + y1),
                        ),
                        2.0,
                        theme.selection,
                    );
                }
            }
        }

        if view.find_open && !view.find_query.is_empty() {
            for (idx, (start, end)) in view.find_matches.iter().enumerate() {
                if start.line != line {
                    continue;
                }
                let from = start.col;
                let to = if end.line == line {
                    end.col
                } else {
                    chars.len()
                };
                let color = if idx == view.find_index {
                    Color32::from_rgba_unmultiplied(0x00, 0x7a, 0xff, 90)
                } else {
                    Color32::from_rgba_unmultiplied(0x00, 0x7a, 0xff, 32)
                };
                for (x0, x1, y0, y1) in range_rows(&galley, &chars, from, to) {
                    painter.rect_filled(
                        Rect::from_min_max(
                            pos2(text_rect.left() + x0, top + y0),
                            pos2(text_rect.left() + x1, top + y1),
                        ),
                        2.0,
                        color,
                    );
                }
            }
        }

        if let Some((a, b)) = brackets {
            for p in [a, b] {
                if p.line != line {
                    continue;
                }
                for (x0, x1, y0, y1) in range_rows(&galley, &chars, p.col, p.col + 1) {
                    let r = Rect::from_min_max(
                        pos2(text_rect.left() + x0 - 1.0, top + y0),
                        pos2(text_rect.left() + x1 + 1.0, top + y1),
                    );
                    painter.rect_filled(r, 2.0, theme.selection);
                    painter.rect_stroke(
                        r,
                        2.0,
                        Stroke::new(1.0, theme.accent.gamma_multiply(0.55)),
                        egui::StrokeKind::Inside,
                    );
                }
            }
        }

        text_painter.galley(pos2(text_rect.left(), top), galley.clone(), theme.text);

        if focused && caret.line == line {
            let blink = ((now - view.last_input) % 1.15) < 0.68;
            if blink {
                let map = char_map(&chars, 4);
                let idx = map[caret.col.min(chars.len())];
                let r = galley.pos_from_cursor(egui::text::CCursor::new(idx));
                text_painter.rect_filled(
                    Rect::from_min_size(
                        pos2(text_rect.left() + r.min.x, top + r.min.y + 1.0),
                        vec2(r.width().max(1.6), r.height() - 2.0),
                    ),
                    1.0,
                    theme.accent,
                );
            }
        }

        if style.line_numbers {
            let is_current = line == caret.line;
            let color = if is_current {
                theme.text_dim
            } else {
                theme.text_faint
            };
            let nf = theme::mono_font(style.font_size - 1.0);
            let galley = painter.layout_no_wrap((line + 1).to_string(), nf, color);
            let pos = pos2(
                text_rect.left() - 10.0 - galley.size().x,
                top + (row_h - galley.size().y) * 0.5,
            );
            painter
                .with_clip_rect(Rect::from_min_max(
                    rect.min,
                    pos2(text_rect.left(), rect.bottom()),
                ))
                .galley(pos, galley, color);
        }
    }

    if style.show_indents {
        let guide = theme.border_soft;
        for (line, height) in (first..last).zip(wrap.heights.iter().skip(first)) {
            let chars = buffer.line_chars(line);
            let lead = chars
                .iter()
                .take_while(|c| **c == ' ' || **c == '\t')
                .count();
            let map = char_map(&chars, 4);
            let width = map[lead];
            let top = top_of(line);
            let mut col = 4;
            while col < width {
                let x = text_rect.left() + col as f32 * char_w;
                painter.line_segment(
                    [pos2(x, top + 2.0), pos2(x, top + height - 2.0)],
                    Stroke::new(1.0, guide),
                );
                col += 4;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn hit_test(
    ui: &Ui,
    pointer: egui::Pos2,
    text_rect: Rect,
    view: &ViewState,
    buffer: &Buffer,
    spans: &[Vec<Span>],
    theme: &Theme,
    font: &FontId,
    row_h: f32,
    char_w: f32,
    wrap: Option<&WrapLayout>,
    wrap_w: f32,
) -> Pos {
    let local_y = pointer.y - text_rect.top() + view.scroll_y;
    let line = match wrap {
        Some(w) => w.line_at(local_y),
        None => (local_y / row_h).floor().max(0.0) as usize,
    }
    .min(buffer.line_count().saturating_sub(1));
    let chars = buffer.line_chars(line);
    let map = char_map(&chars, 4);
    if let Some(w) = wrap {
        let galley = line_galley(ui.ctx(), buffer, spans, line, theme, font, row_h, wrap_w);
        let local = egui::vec2(
            pointer.x - text_rect.left(),
            local_y - w.tops.get(line).copied().unwrap_or(0.0),
        );
        let target: usize = galley.cursor_from_pos(local).index.into();
        let mut best = 0usize;
        for (i, &m) in map.iter().enumerate().take(chars.len() + 1) {
            if m <= target {
                best = i;
            }
        }
        return Pos::new(line, best);
    }
    let target = ((pointer.x - text_rect.left() + view.scroll_x) / char_w).max(0.0);
    let mut best = 0usize;
    for (i, &m) in map.iter().enumerate().take(chars.len() + 1) {
        if m as f32 <= target + 0.5 {
            best = i;
        }
    }
    Pos::new(line, best)
}

/// One row of the editor context menu: label on the left, shortcut on the right.
fn menu_item(ui: &mut Ui, theme: &Theme, label: &str, shortcut: &str, enabled: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(232.0, 22.0), Sense::click());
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
        pos2(rect.left() + 9.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        theme::ui_font(11.5),
        color,
    );
    if !shortcut.is_empty() {
        painter.text(
            pos2(rect.right() - 9.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            shortcut,
            theme::ui_font(10.5),
            theme.text_faint,
        );
    }
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    enabled && resp.clicked()
}

fn menu_gap(ui: &mut Ui) {
    ui.add_space(5.0);
    ui.separator();
    ui.add_space(5.0);
}

/// Ctrl+D: select the word under the caret, then step to its next occurrence
/// each time it is pressed again, the way VS Code walks matches.
fn select_next_occurrence(buffer: &mut Buffer) {
    let selected = buffer.selection().map(|(a, b)| {
        if (a.line, a.col) <= (b.line, b.col) {
            (a, b)
        } else {
            (b, a)
        }
    });
    let needle = match selected {
        Some((start, end)) if start != end => {
            let text = buffer.selected_text();
            let from = end;
            match buffer
                .find_after(&text, from)
                .or_else(|| buffer.find_after(&text, Pos::new(0, 0)))
            {
                Some(found) => {
                    buffer.anchor = Some(found);
                    buffer.cursor = Pos::new(found.line, found.col + text.chars().count());
                    return;
                }
                None => text,
            }
        }
        _ => {
            let chars = buffer.line_chars(buffer.cursor.line);
            let mut a = buffer.cursor.col.min(chars.len());
            let mut b = a;
            while a > 0 && crate::util::is_word_char(chars[a - 1]) {
                a -= 1;
            }
            while b < chars.len() && crate::util::is_word_char(chars[b]) {
                b += 1;
            }
            if a == b {
                // Between words: take the one the caret just left, as VS Code does.
                let mut end = a;
                while end > 0 && !crate::util::is_word_char(chars[end - 1]) {
                    end -= 1;
                }
                let mut start = end;
                while start > 0 && crate::util::is_word_char(chars[start - 1]) {
                    start -= 1;
                }
                if start == end {
                    return;
                }
                a = start;
                b = end;
            }
            let text: String = chars[a..b].iter().collect();
            buffer.set_cursor(Pos::new(buffer.cursor.line, a), false);
            buffer.anchor = Some(Pos::new(buffer.cursor.line, a));
            buffer.cursor = Pos::new(buffer.cursor.line, b);
            text
        }
    };
    let _ = needle;
}

fn handle_keys(
    ui: &Ui,
    buffer: &mut Buffer,
    view: &mut ViewState,
    out: &mut EditorOutput,
    view_h: f32,
    row_h: f32,
) {
    let events = ui.input(|i| i.events.clone());
    let page = ((view_h / row_h) as usize).saturating_sub(1).max(1);
    let mut touched = false;
    for ev in events {
        match ev {
            Event::Text(text) => {
                if !text.is_empty() {
                    let mut handled = false;
                    if text.chars().count() == 1 {
                        handled = buffer.auto_pair(text.chars().next().unwrap_or(' '));
                    }
                    if !handled {
                        buffer.insert_text(&text);
                    }
                    touched = true;
                }
            }
            Event::Paste(text) => {
                buffer.insert_text(&text);
                touched = true;
            }
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                let cmd = modifiers.command;
                let shift = modifiers.shift;
                let alt = modifiers.alt;
                match key {
                    Key::Enter if cmd && shift => {
                        buffer.insert_line_above();
                        touched = true;
                    }
                    Key::Enter if cmd => {
                        buffer.insert_line_below();
                        touched = true;
                    }
                    Key::Enter => {
                        buffer.newline();
                        touched = true;
                    }
                    Key::Backspace if cmd => {
                        buffer.delete_word_back();
                        touched = true;
                    }
                    Key::Backspace => {
                        buffer.backspace();
                        touched = true;
                    }
                    Key::Delete if cmd => {
                        buffer.delete_word_forward();
                        touched = true;
                    }
                    Key::Delete => {
                        buffer.delete_forward();
                        touched = true;
                    }
                    Key::Tab => {
                        if shift {
                            buffer.outdent();
                        } else {
                            buffer.indent();
                        }
                        touched = true;
                    }
                    Key::ArrowLeft => {
                        buffer.move_cursor(if cmd { Move::WordLeft } else { Move::Left }, shift);
                        touched = true;
                    }
                    Key::ArrowRight => {
                        buffer.move_cursor(if cmd { Move::WordRight } else { Move::Right }, shift);
                        touched = true;
                    }
                    Key::ArrowUp if cmd => {
                        // Ctrl+Up scrolls the view without moving the caret.
                        view.scroll_y = (view.scroll_y - row_h).max(0.0);
                    }
                    Key::ArrowDown if cmd => {
                        view.scroll_y += row_h;
                    }
                    Key::ArrowUp if alt && shift => {
                        buffer.duplicate_line_up();
                        touched = true;
                    }
                    Key::ArrowUp if alt => {
                        buffer.move_lines(false);
                        touched = true;
                    }
                    Key::ArrowUp => {
                        buffer.move_cursor(Move::Up, shift);
                        touched = true;
                    }
                    Key::ArrowDown if alt && shift => {
                        buffer.duplicate_line();
                        touched = true;
                    }
                    Key::ArrowDown if alt => {
                        buffer.move_lines(true);
                        touched = true;
                    }
                    Key::ArrowDown => {
                        buffer.move_cursor(Move::Down, shift);
                        touched = true;
                    }
                    Key::Home => {
                        buffer.move_cursor(if cmd { Move::DocStart } else { Move::Home }, shift);
                        touched = true;
                    }
                    Key::End => {
                        buffer.move_cursor(if cmd { Move::DocEnd } else { Move::End }, shift);
                        touched = true;
                    }
                    Key::PageUp => {
                        buffer.move_cursor(Move::PageUp(page), shift);
                        touched = true;
                    }
                    Key::PageDown => {
                        buffer.move_cursor(Move::PageDown(page), shift);
                        touched = true;
                    }
                    Key::F3 => {
                        if !view.find_matches.is_empty() {
                            let n = view.find_matches.len() as i32;
                            let step = if shift { -1 } else { 1 };
                            let next = ((view.find_index as i32 + step) % n + n) % n;
                            view.find_index = next as usize;
                            let (start, end) = view.find_matches[view.find_index];
                            buffer.anchor = Some(start);
                            buffer.cursor = end;
                            touched = true;
                        }
                    }
                    Key::A if cmd => {
                        buffer.select_all();
                        touched = true;
                    }
                    Key::C if cmd => {
                        let text = if buffer.has_selection() {
                            buffer.selected_text()
                        } else {
                            format!("{}\n", buffer.line(buffer.cursor.line))
                        };
                        if !text.is_empty() {
                            ui.ctx().copy_text(text);
                        }
                    }
                    Key::X if cmd => {
                        if buffer.has_selection() {
                            let text = buffer.selected_text();
                            if !text.is_empty() {
                                ui.ctx().copy_text(text);
                                buffer.delete_selection();
                            }
                        } else {
                            let text = buffer.line(buffer.cursor.line).to_string();
                            ui.ctx().copy_text(format!("{text}\n"));
                            buffer.delete_line();
                        }
                        touched = true;
                    }
                    Key::Z if cmd => {
                        if shift {
                            buffer.redo();
                        } else {
                            buffer.undo();
                        }
                        touched = true;
                    }
                    Key::Y if cmd => {
                        buffer.redo();
                        touched = true;
                    }
                    Key::F if cmd => {
                        view.find_open = true;
                        view.replace_open = false;
                        view.find_focus = true;
                    }
                    Key::Slash if cmd => {
                        buffer.toggle_comment();
                        touched = true;
                    }
                    Key::OpenBracket if cmd => {
                        buffer.outdent();
                        touched = true;
                    }
                    Key::CloseBracket if cmd => {
                        buffer.indent();
                        touched = true;
                    }
                    Key::Backslash if cmd && shift => {
                        if let Some((other, _)) =
                            bracket_pair(buffer, buffer.cursor.line, buffer.cursor.col)
                        {
                            buffer.set_cursor(other, false);
                            touched = true;
                        }
                    }
                    Key::L if cmd => {
                        buffer.select_line();
                        touched = true;
                    }
                    Key::D if cmd && shift => {
                        buffer.duplicate_line();
                        touched = true;
                    }
                    Key::D if cmd => {
                        select_next_occurrence(buffer);
                        touched = true;
                    }
                    Key::K if cmd && shift => {
                        buffer.delete_line();
                        touched = true;
                    }
                    Key::H if cmd => {
                        view.find_open = true;
                        view.replace_open = true;
                        view.find_focus = true;
                    }
                    Key::Equals | Key::Plus if cmd => {
                        out.zoom += 0.5;
                    }
                    Key::Minus if cmd => {
                        out.zoom -= 0.5;
                    }
                    Key::Num0 if cmd => {
                        out.zoom = -1000.0;
                    }
                    Key::Escape => {
                        if view.find_open {
                            view.find_open = false;
                        } else {
                            buffer.anchor = None;
                        }
                        touched = true;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    if touched {
        view.last_input = ui.input(|i| i.time);
    }
}

fn find_matches(buffer: &Buffer, view: &mut ViewState) -> Vec<(Pos, Pos)> {
    if view.find_query.is_empty() {
        view.find_matches.clear();
        view.find_rev = buffer.rev;
        view.find_query_cache.clear();
        return Vec::new();
    }
    if view.find_rev != buffer.rev
        || view.find_query_cache != view.find_query
        || view.find_case_cache != view.find_case
    {
        let mut matches = Vec::new();
        for (line, text) in buffer.lines.iter().enumerate() {
            for (start, end) in crate::fs_ops::find_in_line(text, &view.find_query, view.find_case)
            {
                matches.push((Pos::new(line, start), Pos::new(line, end)));
            }
        }
        view.find_matches = matches;
        view.find_rev = buffer.rev;
        view.find_query_cache = view.find_query.clone();
        view.find_case_cache = view.find_case;
        view.find_index = view
            .find_index
            .min(view.find_matches.len().saturating_sub(1));
    }
    view.find_matches.clone()
}

#[allow(clippy::too_many_arguments)]
fn find_bar(
    ui: &mut Ui,
    file: &mut OpenFile,
    theme: &Theme,
    rect: Rect,
    text_rect: Rect,
    char_w: f32,
    row_h: f32,
    _out: &mut EditorOutput,
) {
    let OpenFile { buffer, view, .. } = file;
    let id = ui.scope_id().with("findbar");
    let width = 348.0;
    let pos = pos2(text_rect.right() - width - 12.0, rect.top() + 8.0);
    let mut navigate = 0i32;
    let mut close = false;
    let mut replace_one = false;
    let mut replace_all = false;
    egui::Area::new(id)
        .fixed_pos(pos)
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(theme.surface)
                .stroke(Stroke::new(1.0, theme.border_strong))
                .corner_radius(CornerRadius::same(crate::theme::space::RADIUS_M))
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        crate::icons::paint(
                            ui.painter(),
                            Rect::from_min_size(ui.cursor().min + vec2(2.0, 4.0), vec2(14.0, 14.0)),
                            crate::icons::Icon::Search,
                            theme.text_faint,
                            1.3,
                        );
                        ui.add_space(20.0);
                        let edit = ui.add(
                            egui::TextEdit::singleline(&mut view.find_query)
                                .id(id.with("input"))
                                .desired_width(190.0)
                                .frame(egui::Frame::NONE)
                                .hint_text(RichText::new("Find").size(12.0).color(theme.text_faint))
                                .text_color(theme.text)
                                .font(egui::TextStyle::Monospace),
                        );
                        if view.find_focus {
                            edit.request_focus();
                            view.find_focus = false;
                        }
                        if edit.changed() {
                            view.find_index = 0;
                        }
                        if edit.has_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                            navigate = if ui.input(|i| i.modifiers.shift) {
                                -1
                            } else {
                                1
                            };
                        }
                        ui.label(
                            RichText::new(format!(
                                "{}/{}",
                                if view.find_matches.is_empty() {
                                    0
                                } else {
                                    view.find_index + 1
                                },
                                view.find_matches.len()
                            ))
                            .size(11.0)
                            .color(theme.text_faint),
                        );
                        let case = ui.add(
                            egui::Button::new(RichText::new("Aa").size(11.0).color(
                                if view.find_case {
                                    theme.accent
                                } else {
                                    theme.text_faint
                                },
                            ))
                            .frame(false),
                        );
                        if case.clicked() {
                            view.find_case = !view.find_case;
                        }
                        if crate::ui::icon_button(
                            ui,
                            crate::icons::Icon::ChevronUp,
                            20.0,
                            "Previous",
                            theme,
                        )
                        .clicked()
                        {
                            navigate = -1;
                        }
                        if crate::ui::icon_button(
                            ui,
                            crate::icons::Icon::ChevronDown,
                            20.0,
                            "Next",
                            theme,
                        )
                        .clicked()
                        {
                            navigate = 1;
                        }
                        if crate::ui::icon_button(
                            ui,
                            crate::icons::Icon::Close,
                            20.0,
                            "Close",
                            theme,
                        )
                        .clicked()
                        {
                            close = true;
                        }
                    });
                    if view.replace_open {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            let edit = ui.add(
                                egui::TextEdit::singleline(&mut view.replace_text)
                                    .id(id.with("replace"))
                                    .desired_width(190.0)
                                    .frame(egui::Frame::NONE)
                                    .hint_text(
                                        RichText::new("Replace").size(12.0).color(theme.text_faint),
                                    )
                                    .text_color(theme.text)
                                    .font(egui::TextStyle::Monospace),
                            );
                            if view.replace_focus {
                                edit.request_focus();
                                view.replace_focus = false;
                            }
                            if edit.has_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                                replace_one = true;
                            }
                            ui.add_space(4.0);
                            if crate::ui::secondary_button(ui, "Replace", theme).clicked() {
                                replace_one = true;
                            }
                            ui.add_space(4.0);
                            if crate::ui::secondary_button(ui, "All", theme).clicked() {
                                replace_all = true;
                            }
                        });
                    }
                });
        });
    if close {
        view.find_open = false;
        view.replace_open = false;
        return;
    }
    if replace_one {
        if let Some(&m) = view.find_matches.get(view.find_index) {
            buffer.replace_ranges(&[m], &view.replace_text);
        }
    }
    if replace_all && !view.find_matches.is_empty() {
        let all = view.find_matches.clone();
        buffer.replace_ranges(&all, &view.replace_text);
    }
    if ui.input(|i| i.key_pressed(Key::Escape)) {
        view.find_open = false;
    }
    if navigate != 0 && !view.find_matches.is_empty() {
        let n = view.find_matches.len() as i32;
        let next = ((view.find_index as i32 + navigate) % n + n) % n;
        view.find_index = next as usize;
        let (start, end) = view.find_matches[view.find_index];
        buffer.anchor = Some(start);
        buffer.cursor = end;
        let target = start.line as f32 * row_h - text_rect.height() * 0.4;
        view.scroll_y = target.max(0.0);
    }
    let _ = char_w;
}

fn expand_tabs(chars: &[char], tab: usize) -> String {
    let mut out = String::with_capacity(chars.len());
    let mut col = 0usize;
    for ch in chars {
        if *ch == '\t' {
            let next = (col / tab + 1) * tab;
            for _ in col..next {
                out.push(' ');
            }
            col = next;
        } else {
            out.push(*ch);
            col += 1;
        }
    }
    out
}

fn is_bracket(ch: char) -> bool {
    matches!(ch, '(' | ')' | '[' | ']' | '{' | '}')
}

/// Finds the bracket at or just before the caret and its partner, scanning the
/// whole buffer so matches across lines work. Strings and comments are not
/// skipped, which keeps this allocation-free and predictable on every frame.
fn bracket_pair(buffer: &Buffer, line: usize, col: usize) -> Option<(Pos, Pos)> {
    let chars = buffer.line_chars(line);
    let (bl, bc, ch) = if col < chars.len() && is_bracket(chars[col]) {
        (line, col, chars[col])
    } else if col > 0 && is_bracket(chars[col - 1]) {
        (line, col - 1, chars[col - 1])
    } else {
        return None;
    };
    let want = match ch {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        ')' => '(',
        ']' => '[',
        '}' => '{',
        _ => return None,
    };
    let forward = matches!(ch, '(' | '[' | '{');
    let mut depth = 0i32;
    if forward {
        for l in bl..buffer.line_count() {
            let cs = buffer.line_chars(l);
            let start = if l == bl { bc + 1 } else { 0 };
            for (c, x) in cs.iter().enumerate().skip(start) {
                if *x == ch {
                    depth += 1;
                } else if *x == want {
                    if depth == 0 {
                        return Some((Pos::new(bl, bc), Pos::new(l, c)));
                    }
                    depth -= 1;
                }
            }
        }
    } else {
        for l in (0..=bl).rev() {
            let cs = buffer.line_chars(l);
            let end = if l == bl { bc } else { cs.len() };
            for c in (0..end).rev() {
                let x = cs[c];
                if x == ch {
                    depth += 1;
                } else if x == want {
                    if depth == 0 {
                        return Some((Pos::new(bl, bc), Pos::new(l, c)));
                    }
                    depth -= 1;
                }
            }
        }
    }
    None
}

fn char_map(chars: &[char], tab: usize) -> Vec<usize> {
    let mut map = Vec::with_capacity(chars.len() + 1);
    let mut col = 0usize;
    for ch in chars {
        map.push(col);
        if *ch == '\t' {
            col = (col / tab + 1) * tab;
        } else {
            col += 1;
        }
    }
    map.push(col);
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(name: &str, preview: bool) -> OpenFile {
        let mut file = OpenFile::new(Buffer::from_text(Some(std::path::PathBuf::from(name)), ""));
        file.preview = preview;
        file
    }

    fn names(open: &[OpenFile]) -> Vec<String> {
        open.iter()
            .map(|f| {
                f.buffer
                    .path
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default()
            })
            .collect()
    }

    #[test]
    fn a_preview_tab_is_replaced_in_place() {
        let mut open = vec![tab("a.rs", false), tab("b.rs", true)];
        let mut active = Some(1);
        place_tab(&mut open, &mut active, tab("c.rs", true));
        assert_eq!(names(&open), ["a.rs", "c.rs"]);
        assert_eq!(active, Some(1));
        assert!(!open[0].preview);
        assert!(open[1].preview);
    }

    #[test]
    fn a_permanent_open_also_takes_the_preview_slot() {
        let mut open = vec![tab("a.rs", false), tab("b.rs", true)];
        let mut active = Some(0);
        place_tab(&mut open, &mut active, tab("c.rs", false));
        assert_eq!(names(&open), ["a.rs", "c.rs"]);
        assert_eq!(active, Some(1));
        assert!(!open[1].preview);
    }

    #[test]
    fn without_a_preview_tabs_append() {
        let mut open = vec![tab("a.rs", false)];
        let mut active = Some(0);
        place_tab(&mut open, &mut active, tab("b.rs", true));
        assert_eq!(names(&open), ["a.rs", "b.rs"]);
        assert_eq!(active, Some(1));
    }

    #[test]
    fn ctrl_d_walks_through_occurrences() {
        let mut b = Buffer::from_text(None, "let id = id + id;");
        b.set_cursor(Pos::new(0, 4), false);
        select_next_occurrence(&mut b);
        assert_eq!(
            b.selected_text(),
            "id",
            "the word under the caret is picked"
        );
        let first = b.selection().unwrap().0;
        select_next_occurrence(&mut b);
        assert_eq!(b.selected_text(), "id");
        let second = b.selection().unwrap().0;
        assert!(second.col > first.col, "the selection steps forward");
        select_next_occurrence(&mut b);
        assert_eq!(b.selected_text(), "id");
        assert!(b.selection().unwrap().0.col > second.col);
    }

    #[test]
    fn tabs_expand_to_stops() {
        let chars: Vec<char> = "\tx\ty".chars().collect();
        assert_eq!(expand_tabs(&chars, 4), "    x   y");
        assert_eq!(char_map(&chars, 4), vec![0, 4, 5, 8, 9]);
    }

    #[test]
    fn matches_brackets_on_the_same_line() {
        let buffer = Buffer::from_text(
            None,
            "fn main() {}
",
        );
        let pair = bracket_pair(&buffer, 0, 7).expect("paren at col 7");
        assert_eq!(pair.0, Pos::new(0, 7));
        assert_eq!(pair.1, Pos::new(0, 8));
    }

    #[test]
    fn matches_nested_brackets_across_lines() {
        let buffer = Buffer::from_text(
            None,
            "fn f() {
    g(1);
}
",
        );
        let pair = bracket_pair(&buffer, 0, 8).expect("outer brace");
        assert_eq!(pair.1, Pos::new(2, 0));
        let inner = bracket_pair(&buffer, 1, 5).expect("inner paren");
        assert_eq!(inner.1, Pos::new(1, 7));
    }

    #[test]
    fn ignores_non_bracket_carets() {
        let buffer = Buffer::from_text(
            None,
            "let x = 1;
",
        );
        assert!(bracket_pair(&buffer, 0, 4).is_none());
    }
}
