//! Image preview: decoded once per tab, stored as one GPU texture and drawn
//! fit-to-pane. Decoding is capped so a huge photo cannot blow up memory.

use std::path::Path;

use egui::{pos2, vec2, Color32, CornerRadius, Rect, Sense, Stroke, Ui};

use crate::theme::{self, space, Theme};

/// Longest side kept after decode; larger images are downscaled once.
const MAX_DIM: u32 = 2048;
/// Files bigger than this are refused instead of being decoded.
const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// Extensions the preview claims. SVG stays in the text editor, as in VS Code's
/// default configuration.
pub fn is_image(path: &Path) -> bool {
    matches!(
        path.extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default()
            .as_str(),
        "png" | "jpg" | "jpeg" | "bmp" | "ico"
    )
}

pub struct ImageDoc {
    pub path: std::path::PathBuf,
    /// Pixels after downscaling, kept only until the texture is uploaded.
    pixels: Option<egui::ColorImage>,
    texture: Option<egui::TextureHandle>,
    /// Decoded size in pixels.
    size: (u32, u32),
    /// Size on disk before any downscaling.
    original: (u32, u32),
    bytes: u64,
    transparent: bool,
    /// Multiplier on the fit-to-pane scale, 1.0 = fit.
    zoom: f32,
    /// Drag offset from the pane centre.
    pan: egui::Vec2,
    pub error: Option<String>,
}

impl ImageDoc {
    /// Decode a file for preview. Heavy work happens here, once.
    pub fn load(path: std::path::PathBuf) -> Self {
        let mut doc = Self {
            path,
            pixels: None,
            texture: None,
            size: (0, 0),
            original: (0, 0),
            bytes: 0,
            transparent: false,
            zoom: 1.0,
            pan: egui::Vec2::ZERO,
            error: None,
        };
        let meta = std::fs::metadata(&doc.path).ok();
        doc.bytes = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        if doc.bytes > MAX_BYTES {
            doc.error = Some("Image is too large to preview".into());
            return doc;
        }
        let bytes = match std::fs::read(&doc.path) {
            Ok(bytes) => bytes,
            Err(err) => {
                doc.error = Some(err.to_string());
                return doc;
            }
        };
        let decoded = match image::load_from_memory(&bytes) {
            Ok(img) => img,
            Err(err) => {
                doc.error = Some(format!("Cannot decode image: {err}"));
                return doc;
            }
        };
        doc.original = (decoded.width(), decoded.height());
        // One downscale at load keeps the texture small and the draw cheap.
        let decoded = if decoded.width().max(decoded.height()) > MAX_DIM {
            decoded.resize(MAX_DIM, MAX_DIM, image::imageops::FilterType::Triangle)
        } else {
            decoded
        };
        let rgba = decoded.to_rgba8();
        doc.size = (rgba.width(), rgba.height());
        doc.transparent = rgba.pixels().any(|p| p.0[3] < 255);
        doc.pixels = Some(egui::ColorImage::from_rgba_unmultiplied(
            [doc.size.0 as usize, doc.size.1 as usize],
            rgba.as_raw(),
        ));
        doc
    }

    pub fn dimensions(&self) -> String {
        format!("{} × {} px", self.original.0, self.original.1)
    }

    /// Upload the texture once, then reuse it for every later frame.
    fn texture(&mut self, ctx: &egui::Context) -> Option<&egui::TextureHandle> {
        if self.texture.is_none() {
            let pixels = self.pixels.take()?;
            let options = egui::TextureOptions {
                magnification: egui::TextureFilter::Linear,
                minification: egui::TextureFilter::Linear,
                ..Default::default()
            };
            self.texture =
                Some(ctx.load_texture(format!("image:{}", self.path.display()), pixels, options));
        }
        self.texture.as_ref()
    }
}

pub fn show(ui: &mut Ui, doc: &mut ImageDoc, theme: &Theme) {
    let rect = ui.available_rect_before_wrap().shrink2(vec2(1.0, 1.0));
    let resp = ui.allocate_rect(rect, Sense::click_and_drag());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, theme.bg);

    if let Some(err) = doc.error.clone() {
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            err,
            theme::ui_font(12.0),
            theme.red,
        );
        return;
    }
    let Some(texture) = doc.texture(ui.ctx()) else {
        return;
    };
    let texture = texture.id();
    let (w, h) = (doc.size.0 as f32, doc.size.1 as f32);
    if w <= 0.0 || h <= 0.0 {
        return;
    }

    // Zoom: ctrl+wheel scales, double-click resets, drag pans.
    if resp.hovered() {
        let (dy, ctrl) = ui.input(|i| (i.smooth_scroll_delta.y, i.modifiers.command));
        if ctrl && dy != 0.0 {
            doc.zoom = (doc.zoom * (1.0 + dy * 0.0015)).clamp(0.2, 8.0);
        }
    }
    if resp.double_clicked() {
        doc.zoom = 1.0;
        doc.pan = egui::Vec2::ZERO;
    }
    if resp.dragged() {
        doc.pan += ui.input(|i| i.pointer.delta());
    }

    let fit = (rect.width() / w).min(rect.height() / h).min(1.0);
    let scale = (fit * doc.zoom).max(0.01);
    let size = vec2(w * scale, h * scale);
    let slack = ((rect.size() - size) * 0.5).max(vec2(0.0, 0.0));
    doc.pan = vec2(
        doc.pan.x.clamp(-slack.x, slack.x),
        doc.pan.y.clamp(-slack.y, slack.y),
    );
    let drawn = Rect::from_center_size(rect.center() + doc.pan, size);

    if doc.transparent {
        checkerboard(ui, drawn.intersect(rect), theme);
    }
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    ui.painter()
        .with_clip_rect(rect.intersect(drawn))
        .image(texture, drawn, uv, Color32::WHITE);
    ui.painter().rect_stroke(
        drawn.intersect(rect),
        CornerRadius::ZERO,
        Stroke::new(1.0, theme.border_soft),
        egui::StrokeKind::Inside,
    );

    // Quiet caption, bottom right: pixels, zoom and file size.
    let percent = (scale * 100.0).round() as i32;
    let caption = format!(
        "{}  ·  {percent}%  ·  {}",
        doc.dimensions(),
        humans(doc.bytes)
    );
    let galley = ui
        .painter()
        .layout_no_wrap(caption, theme::ui_font(10.5), theme.text_disabled);
    let pad = space::S;
    let place = Rect::from_min_size(
        pos2(
            rect.right() - galley.size().x - pad * 2.0,
            rect.bottom() - galley.size().y - pad,
        ),
        galley.size() + vec2(pad * 2.0, pad),
    );
    ui.painter()
        .rect_filled(place, CornerRadius::same(space::RADIUS_S), theme.panel);
    ui.painter().galley(
        place.min + vec2(pad, pad * 0.5),
        galley,
        theme.text_disabled,
    );
}

/// Light checkerboard so transparent areas read as transparent.
fn checkerboard(ui: &Ui, rect: Rect, theme: &Theme) {
    if !rect.is_positive() {
        return;
    }
    const CELL: f32 = 8.0;
    let light = theme.surface_hi;
    let dark = theme.surface;
    let painter = ui.painter().with_clip_rect(rect);
    let cols = (rect.width() / CELL).ceil() as i32;
    let rows = (rect.height() / CELL).ceil() as i32;
    for row in 0..rows {
        for col in 0..cols {
            let shade = if (row + col) % 2 == 0 { light } else { dark };
            let cell = Rect::from_min_size(
                pos2(
                    rect.left() + col as f32 * CELL,
                    rect.top() + row as f32 * CELL,
                ),
                vec2(CELL, CELL),
            );
            painter.rect_filled(cell, CornerRadius::ZERO, shade);
        }
    }
}

fn humans(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    if b >= KB * KB {
        format!("{:.1} MB", b / (KB * KB))
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}
