//! Right-side minimap: a downscaled density map of the whole buffer with a
//! translucent viewport indicator. The map is cached per buffer revision so
//! painting stays cheap while scrolling.

use crate::editor::Buffer;
use crate::highlight::{Span, Tok};
use crate::theme::{self, Theme};
use egui::{pos2, vec2, Color32, Rect, Stroke, Ui};

/// Width of the minimap canvas in points.
pub const WIDTH: f32 = 80.0;
/// Files past this size skip the minimap so a huge log stays cheap to scroll.
pub const MAX_BYTES: usize = 200_000;
/// Vertical resolution of the cached density grid.
const ROWS: usize = 160;
/// Horizontal cells per grid row.
const COLS: usize = 48;

/// Per-revision density grid of the buffer: each cell remembers the most
/// interesting token kind that touched it.
#[derive(Clone)]
pub struct MinimapCache {
    rev: Option<u64>,
    line_count: usize,
    bytes: usize,
    rows: Vec<[Option<Tok>; COLS]>,
}

impl Default for MinimapCache {
    fn default() -> Self {
        Self {
            rev: None,
            line_count: 0,
            bytes: 0,
            rows: Vec::new(),
        }
    }
}

impl MinimapCache {
    /// Rebuild the density grid when the buffer changed.
    pub fn ensure(&mut self, buffer: &Buffer, spans: &[Vec<Span>]) {
        if self.rev == Some(buffer.rev) && self.line_count == buffer.line_count() {
            return;
        }
        self.rev = Some(buffer.rev);
        self.line_count = buffer.line_count();
        self.bytes = buffer.lines.iter().map(|l| l.len() + 1).sum();
        self.rows.clear();
        if self.bytes > MAX_BYTES {
            return;
        }
        let line_count = buffer.line_count().max(1);
        let mut lengths = Vec::with_capacity(buffer.line_count());
        let mut max_col = 0usize;
        for line in &buffer.lines {
            let n = line.chars().count();
            max_col = max_col.max(n);
            lengths.push(n);
        }
        let chars_per_col = max_col.div_ceil(COLS).max(1);
        let mut rows = vec![[None; COLS]; ROWS];
        for (line, &len) in lengths.iter().enumerate() {
            if len == 0 {
                continue;
            }
            let row_index = (line * ROWS / line_count).min(ROWS - 1);
            let row = &mut rows[row_index];
            let line_spans: &[Span] = spans.get(line).map(|s| s.as_slice()).unwrap_or(&[]);
            if line_spans.is_empty() {
                Self::fill(row, 0, len, Tok::Plain, chars_per_col);
            } else {
                for span in line_spans {
                    if span.end > span.start {
                        Self::fill(row, span.start, span.end, span.tok, chars_per_col);
                    }
                }
            }
        }
        self.rows = rows;
    }

    fn fill(
        row: &mut [Option<Tok>; COLS],
        start: usize,
        end: usize,
        tok: Tok,
        chars_per_col: usize,
    ) {
        let first = (start / chars_per_col).min(COLS - 1);
        let last = ((end.saturating_sub(1)) / chars_per_col).min(COLS - 1);
        for cell in row.iter_mut().take(last + 1).skip(first) {
            let keep = matches!(cell, Some(t) if *t != Tok::Plain) && tok == Tok::Plain;
            if !keep {
                *cell = Some(tok);
            }
        }
    }

    /// Whether the buffer is small enough for the minimap to draw.
    pub fn within_limit(&self) -> bool {
        self.bytes <= MAX_BYTES && !self.rows.is_empty()
    }

    /// Bytes of buffer text the cache was built from.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Greyscale density of every grid row, for tests and diagnostics.
    pub fn density(&self) -> Vec<usize> {
        self.rows
            .iter()
            .map(|row| row.iter().filter(|c| c.is_some()).count())
            .collect()
    }
}

/// Horizontal position of a buffer column inside a canvas `width` wide; the
/// buffer's widest line maps onto the full width.
pub fn map_x(column: usize, max_columns: usize, width: f32) -> f32 {
    let span = max_columns.max(1) as f32;
    (column as f32 / span * width).clamp(0.0, width)
}

/// Vertical band `(top, height)` of buffer line `line` relative to the top of
/// a minimap canvas `canvas_h` tall: the whole buffer is squeezed into the
/// canvas, and every line keeps at least one pixel.
pub fn line_band(line: usize, line_count: usize, canvas_h: f32) -> (f32, f32) {
    let count = line_count.max(1) as f32;
    let top = (line as f32 / count * canvas_h).clamp(0.0, canvas_h);
    let height = (canvas_h / count).max(1.0);
    (top, height)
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

fn tok_color(theme: &Theme, tok: Tok) -> Color32 {
    match tok {
        Tok::Plain => theme.text_faint.gamma_multiply(0.45),
        other => theme::syntax_color(theme, other).gamma_multiply(0.55),
    }
}

/// Paint the cached density map and the translucent viewport indicator.
pub fn paint(
    ui: &Ui,
    canvas: Rect,
    cache: &MinimapCache,
    theme: &Theme,
    scroll_y: f32,
    content_h: f32,
    view_h: f32,
) {
    if !cache.within_limit() {
        return;
    }
    let painter = ui.painter();
    painter.rect_filled(canvas, 0.0, theme.bg);
    painter.line_segment(
        [canvas.left_top(), canvas.left_bottom()],
        Stroke::new(1.0, theme.border_soft),
    );
    let clipped = painter.with_clip_rect(canvas);
    let inner_w = (canvas.width() - 4.0).max(1.0);
    let x0 = canvas.left() + 2.0;
    let row_h = (canvas.height() / ROWS as f32).max(1.0);
    for (r, row) in cache.rows.iter().enumerate() {
        let top = canvas.top() + (r as f32 / ROWS as f32) * canvas.height();
        let mut c = 0usize;
        while c < COLS {
            let Some(tok) = row[c] else {
                c += 1;
                continue;
            };
            let start = c;
            while c < COLS && row[c] == Some(tok) {
                c += 1;
            }
            let rx0 = x0 + map_x(start, COLS, inner_w);
            let rx1 = (x0 + map_x(c, COLS, inner_w)).max(rx0 + 0.8);
            clipped.rect_filled(
                Rect::from_min_max(pos2(rx0, top), pos2(rx1, top + row_h)),
                0.0,
                tok_color(theme, tok),
            );
        }
    }
    if content_h > 0.0 {
        let canvas_h = canvas.height();
        let vh = (view_h / content_h * canvas_h).clamp(6.0, canvas_h);
        let max_scroll = (content_h - view_h).max(0.0);
        let frac = if max_scroll > 0.0 {
            (scroll_y / max_scroll).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let top = canvas.top() + frac * (canvas_h - vh);
        let indicator = Rect::from_min_size(
            pos2(canvas.left() + 0.5, top),
            vec2(canvas.width() - 1.0, vh),
        );
        painter.rect_filled(indicator, 0.0, theme.wash(34));
        painter.rect_stroke(
            indicator,
            0.0,
            Stroke::new(1.0, theme.wash(110)),
            egui::StrokeKind::Inside,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn pointer_position_maps_to_centred_scroll() {
        // A 2000px buffer in a 500px view: max scroll is 1500.
        let mid = scroll_for_pointer(250.0, 0.0, 500.0, 2000.0, 500.0);
        assert!(
            (mid - 750.0).abs() < 0.01,
            "midpoint centres the viewport: {mid}"
        );
        let top = scroll_for_pointer(-10.0, 0.0, 500.0, 2000.0, 500.0);
        assert_eq!(top, 0.0);
        let bottom = scroll_for_pointer(900.0, 0.0, 500.0, 2000.0, 500.0);
        assert!((bottom - 1500.0).abs() < 0.01);
        // A buffer that fits leaves nothing to scroll.
        assert_eq!(scroll_for_pointer(250.0, 0.0, 500.0, 300.0, 500.0), 0.0);
    }

    #[test]
    fn cache_builds_density_per_revision() {
        let buffer = Buffer::from_text(
            Some(std::path::PathBuf::from("a.rs")),
            "fn main() {\n    let x = 1;\n}\n",
        );
        let spans = vec![Vec::new(), Vec::new(), Vec::new()];
        let mut cache = MinimapCache::default();
        cache.ensure(&buffer, &spans);
        assert!(cache.within_limit());
        let density = cache.density();
        assert_eq!(density.len(), ROWS);
        assert!(density.iter().any(|&d| d > 0), "lines show up in the grid");
    }

    #[test]
    fn large_buffers_skip_the_minimap() {
        let text = "x".repeat(MAX_BYTES + 10);
        let buffer = Buffer::from_text(None, &text);
        let mut cache = MinimapCache::default();
        cache.ensure(&buffer, &[]);
        assert!(!cache.within_limit());
        assert!(cache.bytes() > MAX_BYTES);
    }
}
