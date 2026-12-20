//! The OxiCode mark: a dark tile, a white ring and one brand-blue segment on
//! its right shoulder. The same numbers drive the painter (title bar, welcome,
//! settings) and the software rasteriser used for the window icon, so the app
//! never shows two versions of the logo.
//!
//! Geometry lives in a 0..1 unit square; every constant is a fraction of the
//! tile, which keeps the mark crisp from 16 px up to the 512 px icon.

use egui::{Color32, CornerRadius, Pos2, Rect, Stroke};

/// Brand blue, the same accent the panel reserves for focus and the send key.
pub const ACCENT: Color32 = Color32::from_rgb(0x00, 0x7A, 0xFF);
/// Ring colour on the tile.
pub const GLYPH: Color32 = Color32::from_rgb(0xEE, 0xF2, 0xF7);
pub const TILE: Color32 = Color32::from_rgb(0x0B, 0x0B, 0x10);
pub const TILE_EDGE: Color32 = Color32::from_rgb(0x26, 0x26, 0x30);

/// Tile corner radius.
pub const TILE_RADIUS: f64 = 0.235;
/// Ring centre radius and stroke width.
pub const RING_R: f64 = 0.30;
pub const RING_W: f64 = 0.135;
/// Half-width of the blue segment, in degrees, centred on the right shoulder.
pub const SEG_HALF_DEG: f64 = 26.0;

fn rad(deg: f64) -> f64 {
    deg * std::f64::consts::PI / 180.0
}

/// Distance from a point to the ring's centreline, and the angle in degrees
/// measured from the right shoulder (positive going down the screen).
fn polar(x: f64, y: f64) -> (f64, f64) {
    let dx = x - 0.5;
    let dy = y - 0.5;
    ((dx * dx + dy * dy).sqrt(), dy.atan2(dx).to_degrees())
}

fn in_tile(x: f64, y: f64) -> bool {
    let r = TILE_RADIUS;
    let (cx, cy) = (0.5, 0.5);
    let half = 0.5;
    let qx = (x - cx).abs() - (half - r);
    let qy = (y - cy).abs() - (half - r);
    if qx <= 0.0 && qy <= 0.0 {
        return true;
    }
    if qx > 0.0 && qy > 0.0 {
        return (qx * qx + qy * qy).sqrt() <= r;
    }
    true
}

fn in_ring(x: f64, y: f64) -> bool {
    let (d, _) = polar(x, y);
    (d - RING_R).abs() <= RING_W * 0.5
}

fn in_segment(x: f64, y: f64) -> bool {
    let (d, a) = polar(x, y);
    let inside = (d - RING_R).abs() <= RING_W * 0.5;
    // Wrap the angle into -180..180 so the segment can straddle the shoulder.
    let a = if a > 180.0 { a - 360.0 } else { a };
    inside && a.abs() <= SEG_HALF_DEG
}

/// RGBA pixels for the mark at `size` square, 4×4 supersampled.
pub fn icon_rgba(size: u32) -> (u32, u32, Vec<u8>) {
    const SS: u32 = 4;
    let mut out = vec![0u8; (size * size * 4) as usize];
    for py in 0..size {
        for px in 0..size {
            let (mut r, mut g, mut b, mut a) = (0f64, 0f64, 0f64, 0f64);
            for sy in 0..SS {
                for sx in 0..SS {
                    let x = (px as f64 + (sx as f64 + 0.5) / SS as f64) / size as f64;
                    let y = (py as f64 + (sy as f64 + 0.5) / SS as f64) / size as f64;
                    if !in_tile(x, y) {
                        continue;
                    }
                    let (c, alpha) = if in_segment(x, y) {
                        (ACCENT, 1.0)
                    } else if in_ring(x, y) {
                        (GLYPH, 1.0)
                    } else {
                        (TILE, 1.0)
                    };
                    r += c.r() as f64 * alpha;
                    g += c.g() as f64 * alpha;
                    b += c.b() as f64 * alpha;
                    a += alpha;
                }
            }
            let n = (SS * SS) as f64;
            let idx = ((py * size + px) * 4) as usize;
            if a > 0.0 {
                // Un-premultiply so the tile edge stays a clean alpha ramp.
                out[idx] = (r / a).round().clamp(0.0, 255.0) as u8;
                out[idx + 1] = (g / a).round().clamp(0.0, 255.0) as u8;
                out[idx + 2] = (b / a).round().clamp(0.0, 255.0) as u8;
                out[idx + 3] = (a / n * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    (size, size, out)
}

/// Paints the mark into `rect`: tile, edge, ring, blue segment.
pub fn draw(painter: &egui::Painter, rect: Rect, glyph: Color32) {
    let s = rect.width().min(rect.height());
    let at = |x: f64, y: f64| Pos2::new(rect.left() + (x as f32) * s, rect.top() + (y as f32) * s);
    let radius = (TILE_RADIUS as f32 * s).round() as u8;
    painter.rect_filled(rect, CornerRadius::same(radius), TILE);
    if s >= 12.0 {
        painter.rect_stroke(
            rect,
            CornerRadius::same(radius),
            Stroke::new(1.0, TILE_EDGE),
            egui::StrokeKind::Inside,
        );
    }
    let ring = Stroke::new((RING_W as f32 * s).max(1.0), glyph);
    let seg = Stroke::new((RING_W as f32 * s).max(1.0), ACCENT);
    painter.add(egui::Shape::circle_stroke(
        rect.center(),
        RING_R as f32 * s,
        ring,
    ));
    let steps = 12;
    let mut points = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let deg = -SEG_HALF_DEG + (2.0 * SEG_HALF_DEG) * (i as f64 / steps as f64);
        points.push(at(
            0.5 + RING_R * rad(deg).cos(),
            0.5 + RING_R * rad(deg).sin(),
        ));
    }
    painter.add(egui::Shape::line(points, seg));
}
