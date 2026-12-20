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
    spans: Vec<Vec<Span>>,
    spans_rev: u64,
    pub view: ViewState,
    pub disk_mtime: Option<std::time::SystemTime>,
}

pub struct ViewState {
    pub scroll_y: f32,
    pub scroll_x: f32,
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
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            scroll_y: 0.0,
            scroll_x: 0.0,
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
        }
    }
}

impl OpenFile {
    pub fn new(buffer: Buffer) -> Self {
        let disk_mtime = buffer
            .path
            .as_ref()
            .and_then(|p| std::fs::metadata(p).ok())
            .and_then(|m| m.modified().ok());
        Self {
            buffer,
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
}

pub struct EditorOutput {
    pub save: bool,
    pub zoom: f32,
}

pub fn show(ui: &mut Ui, file: &mut OpenFile, theme: &Theme, style: &EditorStyle) -> EditorOutput {
    file.ensure_spans();
    let mut out = EditorOutput {
        save: false,
        zoom: 0.0,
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

    let now = ui.input(|i| i.time);
    let focused = ui.memory(|m| m.has_focus(id));
    if resp.clicked() || resp.drag_started() {
        ui.memory_mut(|m| m.request_focus(id));
    }

    let line_h = row_h;
    let line_count = file.buffer.line_count();
    let content_h = line_count as f32 * line_h + PAD_TOP * 2.0 + 24.0;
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
    let content_w = file.view.max_col_cache.1 as f32 * char_w + 48.0;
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
                let pos = hit_test(p, rect, text_rect, view, buffer, row_h, char_w);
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
                    let pos = hit_test(p, rect, text_rect, view, buffer, row_h, char_w);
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
                    let pos = hit_test(p, rect, text_rect, view, buffer, row_h, char_w);
                    buffer.set_cursor(pos, true);
                    view.last_input = now;
                }
            }
        }

        if focused {
            handle_keys(ui, buffer, view, &mut out, view_h, row_h);
        }

        // Keep the caret in view only when it actually moved, so scrolling away
        // from the caret does not snap back.
        let caret_moved = view.seen_cursor != Some(buffer.cursor);
        view.seen_cursor = Some(buffer.cursor);
        if focused && caret_moved && !on_scrollbar && !user_scrolled {
            let cursor_y = buffer.cursor.line as f32 * line_h;
            if cursor_y - view.scroll_y < 0.0 {
                view.scroll_y = cursor_y;
            } else if cursor_y + line_h - view.scroll_y > view_h - 4.0 {
                view.scroll_y = cursor_y + line_h - view_h + 4.0;
            }
            let chars = buffer.line_chars(buffer.cursor.line);
            let map = char_map(&chars, 4);
            let cursor_x = map[buffer.cursor.col.min(chars.len())] as f32 * char_w;
            if cursor_x - view.scroll_x < 0.0 {
                view.scroll_x = cursor_x;
            } else if cursor_x + char_w * 2.0 - view.scroll_x > view_w - 8.0 {
                view.scroll_x = cursor_x + char_w * 2.0 - view_w + 8.0;
            }
        }
        view.scroll_y = view.scroll_y.clamp(0.0, max_scroll_y);
        view.scroll_x = view.scroll_x.max(0.0);

        find_matches(buffer, view);

        paint_editor(
            ui, rect, text_rect, buffer, spans, view, theme, style, &font, char_w, row_h, focused,
            now,
        );

        if view.find_open {
            find_bar(ui, file, theme, rect, text_rect, char_w, row_h, &mut out);
        }
    }

    if content_h > view_h + 1.0 {
        editor_scrollbar(ui, rect, theme, &file.view, content_h, view_h);
    }
    if content_w > view_w + 1.0 {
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
) {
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

fn hit_test(
    pointer: egui::Pos2,
    _rect: Rect,
    text_rect: Rect,
    view: &ViewState,
    buffer: &Buffer,
    row_h: f32,
    char_w: f32,
) -> Pos {
    let local_y = pointer.y - text_rect.top() + view.scroll_y;
    let line = ((local_y / row_h).floor().max(0.0) as usize).min(buffer.line_count() - 1);
    let chars = buffer.line_chars(line);
    let target = ((pointer.x - text_rect.left() + view.scroll_x) / char_w).max(0.0);
    let map = char_map(&chars, 4);
    let mut best = 0usize;
    for (i, &m) in map.iter().enumerate().take(chars.len() + 1) {
        if m as f32 <= target + 0.5 {
            best = i;
        }
    }
    Pos::new(line, best)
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
                match key {
                    Key::Enter => {
                        buffer.newline();
                        touched = true;
                    }
                    Key::Backspace => {
                        buffer.backspace();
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
                    Key::ArrowUp => {
                        if modifiers.alt {
                            buffer.move_lines(false);
                        } else {
                            buffer.move_cursor(Move::Up, shift);
                        }
                        touched = true;
                    }
                    Key::ArrowDown => {
                        if modifiers.alt {
                            buffer.move_lines(true);
                        } else {
                            buffer.move_cursor(Move::Down, shift);
                        }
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
                    Key::A if cmd => {
                        buffer.select_all();
                        touched = true;
                    }
                    Key::C if cmd => {
                        let text = buffer.selected_text();
                        if !text.is_empty() {
                            ui.ctx().copy_text(text);
                        }
                    }
                    Key::X if cmd => {
                        let text = buffer.selected_text();
                        if !text.is_empty() {
                            ui.ctx().copy_text(text);
                            buffer.delete_selection();
                            touched = true;
                        }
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
                    Key::S if cmd => out.save = true,
                    Key::F if cmd => {
                        view.find_open = true;
                        view.replace_open = false;
                        view.find_focus = true;
                    }
                    Key::Slash if cmd => {
                        buffer.toggle_comment();
                        touched = true;
                    }
                    Key::D if cmd && shift => {
                        buffer.duplicate_line();
                        touched = true;
                    }
                    Key::D if cmd => {
                        buffer.select_word();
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
                            if crate::ui::secondary_button(ui, "Replace", theme).clicked() {
                                replace_one = true;
                            }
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
