//! Right-side minimap modelled on VS Code's: every source line becomes a thin
//! text-like bar starting at its indentation, coloured by the line's dominant
//! syntax class. A translucent viewport slider tracks the visible region,
//! hovering highlights the nearest line and shows a magnified preview, and the
//! per-line grid is cached against the buffer revision so painting stays cheap
//! while scrolling.

use crate::editor::Buffer;
use crate::highlight::{Span, Tok};
use crate::theme::{self, Theme};
use egui::{pos2, vec2, Align2, Color32, Pos2, Rect, Stroke, Ui};

/// Width of the minimap canvas in points (egui scales points with the DPI).
pub const WIDTH: f32 = 60.0;
/// Alpha applied to the canvas panel so it blends into the editor as a sliver.
pub const CANVAS_ALPHA: f32 = 0.65;
/// Files past this size skip the minimap so a huge log stays cheap to scroll.
pub const MAX_BYTES: usize = 200_000;
/// Tallest a line bar grows, in points.
pub const BAR_HEIGHT: f32 = 1.0;
/// Tallest pitch (line spacing) in the minimap canvas, in points.
pub const MAX_PITCH: f32 = 2.0;
/// Shortest pitch so dense files still resolve every line.
pub const MIN_PITCH: f32 = 1.0;
/// Columns that fit across the minimap width: one point per character.
pub const COLUMNS: f32 = WIDTH;
/// Alpha applied to every bar colour.
pub const BAR_ALPHA: f32 = 0.45;
/// Narrowest a bar can get, so a one-character line stays visible.
pub const MIN_BAR_W: f32 = 1.0;
/// Shortest the viewport slider can get.
pub const SLIDER_MIN_H: f32 = 20.0;
/// Width of the hover preview card in points.
pub const PREVIEW_W: f32 = 240.0;
/// Lines shown in the hover preview.
pub const PREVIEW_LINES: usize = 8;
/// Font scale of the hover preview relative to the editor's 12.5pt default.
pub const PREVIEW_SCALE: f32 = 1.2;
/// Seconds the pointer must rest on the minimap before the preview opens.
pub const HOVER_DELAY: f64 = 0.25;
/// Pointer travel (points) that restarts the hover settle timer.
pub const HOVER_SLOP: f32 = 4.0;

const TOK_KINDS: [Tok; 13] = [
    Tok::Plain,
    Tok::Keyword,
    Tok::Type,
    Tok::Func,
    Tok::Str,
    Tok::Num,
    Tok::Comment,
    Tok::Macro,
    Tok::Attr,
    Tok::Punct,
    Tok::Prop,
    Tok::Heading,
    Tok::Link,
];

fn tok_index(tok: Tok) -> usize {
    TOK_KINDS.iter().position(|&t| t == tok).unwrap_or(0)
}

/// One cached minimap line: indent columns, visible character count and the
/// syntax class that gives the bar its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MinimapLine {
    pub indent: u16,
    pub len: u16,
    pub tok: Tok,
}

/// Per-revision grid of minimap lines.
#[derive(Clone, Default)]
pub struct MinimapCache {
    rev: Option<u64>,
    line_count: usize,
    bytes: usize,
    lines: Vec<MinimapLine>,
}

impl MinimapCache {
    /// Rebuild the per-line grid when the buffer changed.
    pub fn ensure(&mut self, buffer: &Buffer, spans: &[Vec<Span>]) {
        if self.rev == Some(buffer.rev) && self.line_count == buffer.line_count() {
            return;
        }
        self.rev = Some(buffer.rev);
        self.line_count = buffer.line_count();
        self.bytes = buffer.lines.iter().map(|l| l.len() + 1).sum();
        self.lines.clear();
        if self.bytes > MAX_BYTES {
            return;
        }
        self.lines.reserve(buffer.line_count());
        for (i, line) in buffer.lines.iter().enumerate() {
            let line_spans: &[Span] = spans.get(i).map(|s| s.as_slice()).unwrap_or(&[]);
            self.lines.push(classify_line(line, line_spans));
        }
    }

    /// Whether the buffer is small enough for the minimap to draw.
    pub fn within_limit(&self) -> bool {
        self.bytes <= MAX_BYTES && !self.lines.is_empty()
    }

    /// Bytes of buffer text the cache was built from.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Cached line, if built.
    pub fn line(&self, index: usize) -> Option<&MinimapLine> {
        self.lines.get(index)
    }

    /// Number of cached lines.
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    /// Whether nothing has been classified (empty buffer or past the size cap).
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Revision the cache was built for.
    pub fn rev(&self) -> Option<u64> {
        self.rev
    }

    /// Line indices that carry a visible bar, for tests and diagnostics.
    pub fn visible_lines(&self) -> Vec<usize> {
        self.lines
            .iter()
            .enumerate()
            .filter(|(_, l)| l.len > 0)
            .map(|(i, _)| i)
            .collect()
    }
}

/// Classify one source line: leading indent (tabs count as four columns),
/// visible character count after the indent, and the syntax class that covers
/// the most characters (plain text wins when non-plain tokens are a minority).
pub fn classify_line(line: &str, spans: &[Span]) -> MinimapLine {
    let mut indent_chars = 0usize;
    let mut indent_cols = 0u16;
    for ch in line.chars() {
        match ch {
            ' ' => {
                indent_chars += 1;
                indent_cols = indent_cols.saturating_add(1);
            }
            '\t' => {
                indent_chars += 1;
                indent_cols = indent_cols.saturating_add(4);
            }
            _ => break,
        }
    }
    let total = line.chars().count();
    let len = total.saturating_sub(indent_chars).min(u16::MAX as usize) as u16;
    MinimapLine {
        indent: indent_cols,
        len,
        tok: dominant_tok(spans),
    }
}

/// Dominant syntax class of a line from its highlighter spans: the non-plain
/// class covering the most characters, or `Tok::Plain` when there is none or
/// plain text covers more than twice as much.
pub fn dominant_tok(spans: &[Span]) -> Tok {
    let mut weights = [0usize; 13];
    for span in spans {
        if span.end > span.start {
            weights[tok_index(span.tok)] += span.end - span.start;
        }
    }
    let plain = weights[0];
    let mut best = Tok::Plain;
    let mut best_w = 0usize;
    for &tok in TOK_KINDS.iter().skip(1) {
        let w = weights[tok_index(tok)];
        if w > best_w {
            best_w = w;
            best = tok;
        }
    }
    if best_w == 0 || plain > best_w * 2 {
        Tok::Plain
    } else {
        best
    }
}

/// Colour of a line bar: its syntax colour at [`BAR_ALPHA`], or a dim
/// foreground for plain text.
pub fn tok_color(theme: &Theme, tok: Tok) -> Color32 {
    let base = match tok {
        Tok::Plain => theme.text_faint,
        other => theme::syntax_color(theme, other),
    };
    base.gamma_multiply(BAR_ALPHA)
}

/// Translucent canvas colour: the editor background showing through keeps the
/// minimap reading as a slim overlay rather than an opaque panel.
pub fn canvas_color(theme: &Theme) -> Color32 {
    theme.panel_soft.gamma_multiply(CANVAS_ALPHA)
}

/// Width of one character column in a minimap canvas `width` wide.
pub fn col_width(width: f32) -> f32 {
    width.max(0.0) / COLUMNS
}

/// Horizontal offset of a bar starting at `indent` columns, relative to the
/// canvas left edge, never past `width`.
pub fn bar_x(indent: usize, width: f32) -> f32 {
    (indent as f32 * col_width(WIDTH)).clamp(0.0, width.max(0.0))
}

/// Width of a bar for `len` characters, capped to the `avail` space left on
/// the row so long lines stop at the minimap edge.
pub fn bar_width(len: usize, avail: f32) -> f32 {
    let avail = avail.max(0.0);
    (len as f32 * col_width(WIDTH)).clamp(MIN_BAR_W.min(avail), avail)
}

/// Vertical pitch between minimap lines: fills the canvas for dense files and
/// stops growing past [`MAX_PITCH`] so short files keep a 2px text look.
pub fn line_pitch(canvas_h: f32, line_count: usize) -> f32 {
    (canvas_h / line_count.max(1) as f32).clamp(MIN_PITCH, MAX_PITCH)
}

/// Height of a single bar for a given line pitch.
pub fn bar_height(pitch: f32) -> f32 {
    (pitch * 0.7).clamp(1.0, BAR_HEIGHT)
}

/// Buffer line nearest to a pointer at `y` inside a minimap canvas.
pub fn line_at_y(y: f32, canvas_top: f32, canvas_h: f32, line_count: usize) -> usize {
    if line_count == 0 || canvas_h <= 0.0 {
        return 0;
    }
    let pitch = line_pitch(canvas_h, line_count);
    let row = ((y - canvas_top) / pitch).floor();
    if row < 0.0 {
        0
    } else {
        (row as usize).min(line_count - 1)
    }
}

/// Horizontal position of a buffer column inside a canvas `width` wide; the
/// buffer's widest line maps onto the full width.
pub fn map_x(column: usize, max_columns: usize, width: f32) -> f32 {
    let span = max_columns.max(1) as f32;
    (column as f32 / span * width).clamp(0.0, width)
}

/// Vertical band `(top, height)` of buffer line `line` relative to the top of
/// a minimap canvas `canvas_h` tall.
pub fn line_band(line: usize, line_count: usize, canvas_h: f32) -> (f32, f32) {
    let count = line_count.max(1) as f32;
    let top = (line as f32 / count * canvas_h).clamp(0.0, canvas_h);
    let height = (canvas_h / count).max(1.0);
    (top, height)
}

/// Track `(top, height)` of the viewport slider inside a canvas of height
/// `canvas_h` starting at `canvas_top`.
pub fn slider_band(
    canvas_top: f32,
    canvas_h: f32,
    scroll_y: f32,
    content_h: f32,
    view_h: f32,
) -> (f32, f32) {
    if canvas_h <= 0.0 || content_h <= 0.0 {
        return (canvas_top, 0.0);
    }
    let visible = (view_h / content_h).clamp(0.0, 1.0);
    let h = (visible * canvas_h).clamp(SLIDER_MIN_H.min(canvas_h), canvas_h);
    let max_scroll = (content_h - view_h).max(0.0);
    let frac = if max_scroll > 0.0 {
        (scroll_y / max_scroll).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (canvas_top + frac * (canvas_h - h), h)
}

/// Translucent slider rect for the visible fraction of the buffer, or `None`
/// when there is nothing to map.
pub fn slider_rect(canvas: Rect, scroll_y: f32, content_h: f32, view_h: f32) -> Option<Rect> {
    if canvas.height() <= 0.0 || content_h <= 0.0 {
        return None;
    }
    let (top, h) = slider_band(canvas.top(), canvas.height(), scroll_y, content_h, view_h);
    Some(Rect::from_min_size(
        pos2(canvas.left() + 1.0, top),
        vec2((canvas.width() - 2.0).max(1.0), h),
    ))
}

/// Scroll offset that centres the viewport on a pointer at `y` inside the
/// minimap canvas.
pub fn scroll_for_pointer(
    y: f32,
    canvas_top: f32,
    canvas_h: f32,
    content_h: f32,
    view_h: f32,
) -> f32 {
    if canvas_h <= 0.0 {
        return 0.0;
    }
    let frac = ((y - canvas_top) / canvas_h).clamp(0.0, 1.0);
    let max_scroll = (content_h - view_h).max(0.0);
    (frac * content_h - view_h * 0.5).clamp(0.0, max_scroll)
}

/// Offset from the pointer to the slider's top edge when a drag starts. A
/// grab inside the slider keeps it from jumping; a grab outside centres it.
pub fn drag_grab(
    y: f32,
    canvas_top: f32,
    canvas_h: f32,
    scroll_y: f32,
    content_h: f32,
    view_h: f32,
) -> f32 {
    let (top, h) = slider_band(canvas_top, canvas_h, scroll_y, content_h, view_h);
    if h > 0.0 && y >= top && y <= top + h {
        (y - top).clamp(0.0, h)
    } else {
        h * 0.5
    }
}

/// Scroll offset while dragging the slider with the pointer at `y` and the
/// pointer-to-slider offset `grab`.
pub fn scroll_for_drag(
    y: f32,
    grab: f32,
    canvas_top: f32,
    canvas_h: f32,
    content_h: f32,
    view_h: f32,
) -> f32 {
    let max_scroll = (content_h - view_h).max(0.0);
    if canvas_h <= 0.0 || max_scroll <= 0.0 {
        return 0.0;
    }
    let (_, h) = slider_band(canvas_top, canvas_h, 0.0, content_h, view_h);
    let travel = (canvas_h - h).max(1.0);
    let top = (y - grab - canvas_top).clamp(0.0, travel);
    top / travel * max_scroll
}

/// Scroll offset for a click on the minimap: dragging the slider when the
/// click lands on it, otherwise centring the viewport on the pointer.
pub fn scroll_for_click(
    y: f32,
    canvas_top: f32,
    canvas_h: f32,
    scroll_y: f32,
    content_h: f32,
    view_h: f32,
) -> f32 {
    let (top, h) = slider_band(canvas_top, canvas_h, scroll_y, content_h, view_h);
    if h > 0.0 && y >= top && y <= top + h {
        scroll_for_drag(y, y - top, canvas_top, canvas_h, content_h, view_h)
    } else {
        scroll_for_pointer(y, canvas_top, canvas_h, content_h, view_h)
    }
}

fn expand_tabs(line: &str) -> String {
    if line.contains('\t') {
        line.replace('\t', "    ")
    } else {
        line.to_string()
    }
}

/// Inner drawing rect of the minimap canvas, inside its padding.
pub fn inner_rect(canvas: Rect) -> Rect {
    Rect::from_min_max(
        pos2(canvas.left() + 2.0, canvas.top() + 3.0),
        pos2(canvas.right() - 2.0, canvas.bottom() - 3.0),
    )
}

/// Paint the minimap: background, separator, syntax-coloured line bars, hover
/// highlight, viewport slider and the magnified hover preview. `hover` is the
/// pointer position while it is over the minimap (suppressed while dragging);
/// `show_preview` is set once the pointer has rested long enough to open the
/// preview card. Returns the line the pointer is over, if any.
#[allow(clippy::too_many_arguments)]
pub fn paint(
    ui: &Ui,
    canvas: Rect,
    cache: &MinimapCache,
    buffer: &Buffer,
    theme: &Theme,
    scroll_y: f32,
    content_h: f32,
    view_h: f32,
    hover: Option<Pos2>,
    show_preview: bool,
) -> Option<usize> {
    if !cache.within_limit() {
        return None;
    }
    let painter = ui.painter();
    painter.rect_filled(canvas, 3.0, canvas_color(theme));
    painter.line_segment(
        [canvas.left_top(), canvas.left_bottom()],
        Stroke::new(1.0, theme.border_soft),
    );
    let inner = inner_rect(canvas);
    let clipped = painter.with_clip_rect(inner.intersect(ui.clip_rect()));
    let count = cache.lines.len();
    let pitch = line_pitch(inner.height(), count);
    let bar_h = bar_height(pitch);
    let inner_w = inner.width();
    for (i, line) in cache.lines.iter().enumerate() {
        if line.len == 0 {
            continue;
        }
        let top = inner.top() + i as f32 * pitch;
        if top > inner.bottom() {
            break;
        }
        let x = bar_x(line.indent as usize, inner_w);
        if x >= inner_w - 0.5 {
            continue;
        }
        let width = bar_width(line.len as usize, inner_w - x);
        let rect = Rect::from_min_size(
            pos2(inner.left() + x, top + (pitch - bar_h) * 0.5),
            vec2(width, bar_h),
        );
        clipped.rect_filled(rect, 0.5, tok_color(theme, line.tok));
    }

    let hover_line = hover
        .filter(|p| canvas.contains(*p))
        .map(|p| line_at_y(p.y, inner.top(), inner.height(), count));
    if let Some(line) = hover_line {
        let top = inner.top() + line as f32 * pitch;
        let band = Rect::from_min_size(
            pos2(inner.left(), top),
            vec2(inner_w, pitch.max(bar_h + 1.0)),
        );
        clipped.rect_filled(band, 2.0, theme.wash(22));
    }

    if let Some(slider) = slider_rect(canvas, scroll_y, content_h, view_h) {
        painter.rect_filled(slider, 3.0, theme.wash(20));
        painter.rect_stroke(
            slider,
            3.0,
            Stroke::new(1.0, theme.wash(38)),
            egui::StrokeKind::Inside,
        );
    }

    if show_preview {
        if let (Some(p), Some(line)) = (hover, hover_line) {
            paint_preview(ui, canvas, p, line, cache, buffer, theme, inner);
        }
    }
    hover_line
}

#[allow(clippy::too_many_arguments)]
fn paint_preview(
    ui: &Ui,
    canvas: Rect,
    pointer: Pos2,
    hover_line: usize,
    cache: &MinimapCache,
    buffer: &Buffer,
    theme: &Theme,
    inner: Rect,
) {
    let font = theme::mono_font(12.5 * PREVIEW_SCALE);
    let row_h = ui.ctx().fonts_mut(|f| f.row_height(&font)).max(12.0);
    let count = PREVIEW_LINES.min(
        buffer
            .line_count()
            .saturating_sub(hover_line.saturating_sub(PREVIEW_LINES / 2 - 1)),
    );
    if count == 0 {
        return;
    }
    let start = hover_line.saturating_sub(PREVIEW_LINES / 2 - 1);
    let pad = 8.0;
    let bounds = ui.clip_rect();
    let w = PREVIEW_W.min((canvas.left() - bounds.left() - 16.0).max(120.0));
    let h = count as f32 * row_h + pad * 2.0;
    let right = canvas.left() - 8.0;
    let left = (right - w).max(bounds.left() + 4.0);
    let top = (pointer.y - h * 0.5).clamp(
        bounds.top() + 4.0,
        (bounds.bottom() - h - 4.0).max(bounds.top() + 4.0),
    );
    let rect = Rect::from_min_size(pos2(left, top), vec2(w, h));
    let painter = ui.painter();
    painter.rect_filled(rect, 6.0, theme.panel_soft);
    painter.rect_stroke(
        rect,
        6.0,
        Stroke::new(1.0, theme.border),
        egui::StrokeKind::Inside,
    );
    let clipped = painter.with_clip_rect(rect.shrink(1.0).intersect(bounds));
    for i in 0..count {
        let line_no = start + i;
        let y = top + pad + i as f32 * row_h;
        if line_no == hover_line {
            clipped.rect_filled(
                Rect::from_min_size(pos2(left + 1.0, y), vec2(w - 2.0, row_h)),
                2.0,
                theme.wash(18),
            );
        }
        let tok = cache.line(line_no).map(|l| l.tok).unwrap_or(Tok::Plain);
        let color = match tok {
            Tok::Plain => theme.text,
            other => theme::syntax_color(theme, other),
        };
        let text = expand_tabs(buffer.line(line_no).trim_end());
        clipped.text(
            pos2(left + pad, y + row_h * 0.5),
            Align2::LEFT_CENTER,
            text,
            font.clone(),
            color,
        );
    }
    let _ = inner;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::DARK;

    fn span(tok: Tok, start: usize, end: usize) -> Span {
        Span { tok, start, end }
    }

    #[test]
    fn columns_scale_onto_the_minimap_width() {
        assert_eq!(map_x(0, 100, 76.0), 0.0);
        assert!((map_x(50, 100, 76.0) - 38.0).abs() < 0.01);
        assert!((map_x(100, 100, 76.0) - 76.0).abs() < 0.01);
        assert_eq!(map_x(200, 100, 76.0), 76.0, "never past the canvas");
        assert_eq!(
            map_x(5, 0, 40.0),
            40.0,
            "an empty line still spans the width"
        );
    }

    #[test]
    fn lines_map_into_the_canvas_band() {
        let (top, h) = line_band(0, 100, 200.0);
        assert_eq!(top, 0.0);
        assert!((h - 2.0).abs() < 0.01);
        let (top, _) = line_band(50, 100, 200.0);
        assert!((top - 100.0).abs() < 0.01);
        let (_, h) = line_band(0, 1000, 50.0);
        assert!(h >= 1.0, "tiny rows keep a visible pixel");
    }

    #[test]
    fn minimap_is_a_sixty_point_sliver() {
        assert!(
            (WIDTH - 60.0).abs() < 0.01,
            "minimap width stays a slim 60pt sliver"
        );
        assert_eq!(COLUMNS, WIDTH);
        assert!((col_width(WIDTH) - 1.0).abs() < 0.01);
        // The canvas is translucent so the editor shows through it.
        let bg = canvas_color(&DARK);
        assert_eq!(bg, DARK.panel_soft.gamma_multiply(CANVAS_ALPHA));
        assert!(
            bg.a() < 255 && bg.a() > 100,
            "canvas alpha {} is softly transparent",
            bg.a()
        );
    }

    #[test]
    fn bars_start_at_their_indent_and_cap_at_the_edge() {
        // One point per character across the 60pt minimap.
        assert_eq!(bar_x(0, WIDTH), 0.0);
        assert!((bar_x(4, WIDTH) - 4.0).abs() < 0.01);
        assert!((bar_x(12, WIDTH) - 12.0).abs() < 0.01);
        assert_eq!(bar_x(400, WIDTH), WIDTH, "deep indent stops at the edge");

        // Width tracks character count and never passes the space left.
        assert!((bar_width(30, WIDTH) - 30.0).abs() < 0.01);
        let x = bar_x(8, WIDTH);
        assert!((bar_width(500, WIDTH - x) - (WIDTH - x)).abs() < 0.01);
        assert!(
            (bar_width(1, WIDTH) - MIN_BAR_W).abs() < 0.01,
            "single chars stay a 1px sliver"
        );
        assert_eq!(bar_width(10, 0.0), 0.0);
    }

    #[test]
    fn line_pitch_caps_at_two_points() {
        // A handful of lines settles at the 2pt max pitch and 1px bars.
        assert_eq!(MAX_PITCH, 2.0);
        assert_eq!(line_pitch(600.0, 10), MAX_PITCH);
        assert_eq!(bar_height(MAX_PITCH), BAR_HEIGHT);
        assert_eq!(BAR_HEIGHT, 1.0, "bars stay a thin one-point line");
        // Dense files squeeze into the canvas at the 1pt floor.
        let dense = line_pitch(600.0, 1000);
        assert!(dense >= MIN_PITCH && dense < MAX_PITCH);
        assert!(bar_height(dense) >= 1.0);
        assert!(bar_height(dense) <= BAR_HEIGHT + 0.01);
    }

    #[test]
    fn dominant_class_picks_the_biggest_non_plain_token() {
        let comment = [span(Tok::Comment, 0, 24)];
        assert_eq!(dominant_tok(&comment), Tok::Comment);

        let string_line = [
            span(Tok::Keyword, 0, 3),
            span(Tok::Plain, 3, 10),
            span(Tok::Str, 10, 30),
        ];
        assert_eq!(dominant_tok(&string_line), Tok::Str);

        let code = [
            span(Tok::Keyword, 0, 3),
            span(Tok::Plain, 3, 7),
            span(Tok::Func, 7, 13),
            span(Tok::Punct, 13, 15),
        ];
        assert_eq!(dominant_tok(&code), Tok::Func);

        let mostly_plain = [span(Tok::Plain, 0, 40), span(Tok::Punct, 40, 42)];
        assert_eq!(
            dominant_tok(&mostly_plain),
            Tok::Plain,
            "punctuation alone stays plain"
        );
        assert_eq!(dominant_tok(&[]), Tok::Plain);
    }

    #[test]
    fn bar_colours_use_soft_syntax_hues() {
        let comment = tok_color(&DARK, Tok::Comment);
        let expected = DARK.syn_comment.gamma_multiply(BAR_ALPHA);
        assert_eq!(comment, expected);
        let alpha = (255.0 * BAR_ALPHA + 0.5) as u8;
        assert_eq!(comment.a(), alpha, "alpha ~0.45");
        assert!(comment.a() < 128, "comments stay softer than half alpha");
        let keyword = tok_color(&DARK, Tok::Keyword);
        assert_ne!(keyword, tok_color(&DARK, Tok::Str), "classes stay distinct");
        let plain = tok_color(&DARK, Tok::Plain);
        assert_eq!(plain, DARK.text_faint.gamma_multiply(BAR_ALPHA));
    }

    #[test]
    fn cache_classifies_lines_and_invalidates_on_edit() {
        let mut buffer = Buffer::from_text(
            Some(std::path::PathBuf::from("a.rs")),
            "fn main() {\n    let x = 1;\n}\n",
        );
        let spans = vec![
            vec![span(Tok::Keyword, 0, 2), span(Tok::Func, 3, 7)],
            vec![span(Tok::Keyword, 4, 7), span(Tok::Num, 8, 9)],
            vec![span(Tok::Punct, 0, 1)],
        ];
        let mut cache = MinimapCache::default();
        cache.ensure(&buffer, &spans);
        assert!(cache.within_limit());
        assert_eq!(cache.len(), buffer.line_count());
        assert_eq!(cache.visible_lines(), vec![0, 1, 2]);
        let first = *cache.line(0).unwrap();
        assert_eq!((first.indent, first.len, first.tok), (0, 11, Tok::Func));
        let second = *cache.line(1).unwrap();
        assert_eq!(
            (second.indent, second.len, second.tok),
            (4, 10, Tok::Keyword)
        );
        let rev = cache.rev();
        // A revision bump alone rebuilds; same revision is a no-op.
        cache.ensure(&buffer, &spans);
        assert_eq!(cache.rev(), rev);
        buffer.set_cursor(crate::editor::Pos::new(0, 0), false);
        buffer.insert_text("\n");
        cache.ensure(&buffer, &[]);
        assert_ne!(cache.rev(), rev, "cache follows the buffer revision");
        assert_eq!(cache.len(), buffer.line_count());
        assert_eq!(
            cache.line(1).unwrap().indent,
            0,
            "rebuilt from the new text"
        );
    }

    #[test]
    fn tabs_expand_when_measuring_indent() {
        let line = classify_line("\t\tfn x() {}", &[]);
        assert_eq!(line.indent, 8);
        assert_eq!(line.len, 9);
        let blank = classify_line("        ", &[]);
        assert_eq!(blank.len, 0, "whitespace-only lines draw nothing");
    }

    #[test]
    fn slider_math_follows_the_visible_fraction() {
        // 2000px buffer in a 500px view: visible half, max scroll 1500.
        let (top, h) = slider_band(100.0, 500.0, 0.0, 2000.0, 500.0);
        assert!((top - 100.0).abs() < 0.01);
        assert!((h - 125.0).abs() < 0.01);
        let (top, _) = slider_band(100.0, 500.0, 1500.0, 2000.0, 500.0);
        assert!((top - 475.0).abs() < 0.01, "slider rests at the bottom");

        // A 200-line view in a 20,000px buffer is pinned to the 20px minimum.
        let (_, h) = slider_band(0.0, 500.0, 0.0, 20_000.0, 200.0);
        assert_eq!(h, SLIDER_MIN_H);

        // A buffer that fits keeps a full-height slider.
        let (top, h) = slider_band(0.0, 500.0, 0.0, 300.0, 500.0);
        assert_eq!((top, h), (0.0, 500.0));

        let rect = slider_rect(
            Rect::from_min_size(pos2(10.0, 100.0), vec2(WIDTH, 500.0)),
            750.0,
            2000.0,
            500.0,
        )
        .unwrap();
        assert!((rect.top() - 287.5).abs() < 0.01, "mid-scroll centres it");
        assert!((rect.height() - 125.0).abs() < 0.01);
        assert_eq!(rect.width(), WIDTH - 2.0);
        assert!((rect.width() - 58.0).abs() < 0.01);
    }

    #[test]
    fn drag_and_click_map_the_pointer_to_scroll() {
        // Grabbing the slider at mid-scroll keeps the pointer offset, and
        // dragging to the bottom reaches max scroll.
        let grab = drag_grab(300.0, 0.0, 500.0, 750.0, 2000.0, 500.0);
        assert!(
            (grab - 112.5).abs() < 0.01,
            "pointer keeps its offset inside the slider: {grab}"
        );
        let mid = scroll_for_drag(300.0, grab, 0.0, 500.0, 2000.0, 500.0);
        assert!((mid - 750.0).abs() < 0.01);
        let bottom = scroll_for_drag(900.0, grab, 0.0, 500.0, 2000.0, 500.0);
        assert!((bottom - 1500.0).abs() < 0.01);
        let top = scroll_for_drag(-50.0, grab, 0.0, 500.0, 2000.0, 500.0);
        assert_eq!(top, 0.0);
        // A grab outside the slider centres on the pointer instead.
        assert_eq!(drag_grab(300.0, 0.0, 500.0, 0.0, 2000.0, 500.0), 62.5);

        let centred = scroll_for_pointer(250.0, 0.0, 500.0, 2000.0, 500.0);
        assert!(
            (centred - 750.0).abs() < 0.01,
            "midpoint centres the viewport"
        );
        assert_eq!(scroll_for_pointer(-10.0, 0.0, 500.0, 2000.0, 500.0), 0.0);
        assert!((scroll_for_pointer(900.0, 0.0, 500.0, 2000.0, 500.0) - 1500.0).abs() < 0.01);
        assert_eq!(scroll_for_pointer(250.0, 0.0, 500.0, 300.0, 500.0), 0.0);

        // Clicking the slider itself does not jump; clicking the track centres.
        let (top, h) = slider_band(0.0, 500.0, 750.0, 2000.0, 500.0);
        let on_slider = scroll_for_click(top + h * 0.5, 0.0, 500.0, 750.0, 2000.0, 500.0);
        assert!(
            (on_slider - 750.0).abs() < 0.01,
            "slider click holds position"
        );
        let on_track = scroll_for_click(100.0, 0.0, 500.0, 750.0, 2000.0, 500.0);
        assert!(on_track < 500.0, "track click jumps toward the pointer");
    }

    #[test]
    fn hover_maps_to_the_nearest_line() {
        // 100 lines at the 2pt pitch occupy 200pt of the 500pt canvas.
        assert_eq!(line_at_y(0.0, 0.0, 500.0, 100), 0);
        assert_eq!(line_at_y(2.5, 0.0, 500.0, 100), 1);
        assert_eq!(line_at_y(199.0, 0.0, 500.0, 100), 99);
        assert_eq!(
            line_at_y(480.0, 0.0, 500.0, 100),
            99,
            "clamped to the last line"
        );
        assert_eq!(line_at_y(-20.0, 0.0, 500.0, 100), 0);
        assert_eq!(line_at_y(10.0, 0.0, 500.0, 0), 0);
    }

    #[test]
    fn large_buffers_skip_the_minimap() {
        let text = "x".repeat(MAX_BYTES + 10);
        let buffer = Buffer::from_text(None, &text);
        let mut cache = MinimapCache::default();
        cache.ensure(&buffer, &[]);
        assert!(!cache.within_limit());
        assert!(cache.bytes() > MAX_BYTES);
        assert!(cache.is_empty(), "no per-line work past the cap");
    }
}
