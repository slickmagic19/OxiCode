//! The OxiCode mark: a dark tile, a white ring and one brand-blue segment on
//! its right shoulder. The same numbers drive the painter (title bar, welcome,
//! settings) and the software rasteriser used for the window icon, so the app
//! never shows two versions of the logo.
//!
//! Geometry lives in a 0..1 unit square; every constant is a fraction of the
//! tile, which keeps the mark crisp from 16 px up to the 512 px icon.

use egui::{Color32, Pos2, Rect};
use std::sync::OnceLock;

/// The mark as shipped: rendered once from the geometry below and embedded,
/// so the window icon and every in-app drawing are the same pixels.
pub const MARK_PNG: &[u8] = include_bytes!("../assets/brand/oxicode-mark.png");

/// Brand blue, the same accent the panel reserves for focus and the send key.
pub const ACCENT: Color32 = Color32::from_rgb(0x00, 0x7A, 0xFF);
/// Ring colour on the tile.
pub const GLYPH: Color32 = Color32::from_rgb(0xEE, 0xF2, 0xF7);
pub const TILE: Color32 = Color32::from_rgb(0x0B, 0x0B, 0x10);
pub const TILE_EDGE: Color32 = Color32::from_rgb(0x26, 0x26, 0x30);

/// Tile corner radius.
pub const TILE_RADIUS: f64 = 0.235;
/// Width of the tile's hairline edge, as a fraction of the tile.
pub const TILE_EDGE_W: f64 = 0.012;
/// Ring centre radius and stroke width.
pub const RING_R: f64 = 0.30;
pub const RING_W: f64 = 0.135;
/// Half-width of the blue segment, in degrees, centred on the right shoulder.
/// A quarter of the ring reads as a deliberate mark down to 16 px; a slimmer
/// sliver turned into an unreadable blob at panel sizes.
pub const SEG_HALF_DEG: f64 = 45.0;

/// Distance from a point to the ring's centreline, and the angle in degrees
/// measured from the right shoulder (positive going down the screen).
fn polar(x: f64, y: f64) -> (f64, f64) {
    let dx = x - 0.5;
    let dy = y - 0.5;
    ((dx * dx + dy * dy).sqrt(), dy.atan2(dx).to_degrees())
}

fn in_tile_inset(x: f64, y: f64, inset: f64) -> bool {
    let r = (TILE_RADIUS - inset).max(0.0);
    let (cx, cy) = (0.5, 0.5);
    let half = 0.5 - inset;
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

fn in_tile(x: f64, y: f64) -> bool {
    in_tile_inset(x, y, 0.0)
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
                    } else if !in_tile_inset(x, y, TILE_EDGE_W) {
                        // A hairline edge so the tile keeps its silhouette on
                        // a background as dark as the tile itself.
                        (TILE_EDGE, 0.55)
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

/// PNG bytes of the mark at `size` square, for regenerating the asset.
pub fn mark_png(size: u32) -> Vec<u8> {
    let (w, h, rgba) = icon_rgba(size);
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, w, h);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("png header");
        writer.write_image_data(&rgba).expect("png data");
    }
    out
}

fn mark_texture(ctx: &egui::Context) -> egui::TextureHandle {
    static MARK: OnceLock<egui::TextureHandle> = OnceLock::new();
    MARK.get_or_init(|| {
        let image = image::load_from_memory(MARK_PNG)
            .expect("the brand mark is a PNG")
            .to_rgba8();
        let size = [image.width() as usize, image.height() as usize];
        let pixels = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
        // Mipmaps: the same 512 px texture is also drawn at ~20 px in the rail,
        // where plain minification would alias the ring into a jagged blob.
        ctx.load_texture(
            "oxicode-mark",
            pixels,
            egui::TextureOptions {
                magnification: egui::TextureFilter::Linear,
                minification: egui::TextureFilter::Linear,
                mipmap_mode: Some(egui::TextureFilter::Linear),
                ..Default::default()
            },
        )
    })
    .clone()
}

/// Paints the mark into `rect`: the shipped PNG, scaled to fit.
pub fn draw(painter: &egui::Painter, rect: Rect, _glyph: Color32) {
    let texture = mark_texture(painter.ctx());
    let s = rect.width().min(rect.height());
    let target = Rect::from_center_size(rect.center(), egui::Vec2::splat(s));
    painter.image(
        texture.id(),
        target,
        Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
        Color32::WHITE,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes the shipped mark from the geometry above:
    /// `OXICODE_WRITE_BRAND=1 cargo test --lib write_brand_mark_png`.
    #[test]
    fn write_brand_mark_png() {
        if std::env::var("OXICODE_WRITE_BRAND").is_err() {
            return;
        }
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/brand/oxicode-mark.png");
        std::fs::write(&path, mark_png(512)).expect("write mark");
    }

    #[test]
    fn the_shipped_mark_is_the_geometry() {
        let image = image::load_from_memory(MARK_PNG).expect("png").to_rgba8();
        let (w, h, rgba) = icon_rgba(image.width());
        assert_eq!((w, h), image.dimensions());
        assert_eq!(&rgba, image.as_raw(), "asset matches the geometry");
    }
}
