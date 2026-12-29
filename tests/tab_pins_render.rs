//! Headless render of the tab strip with a pin glyph on pinned tabs and an
//! italic title on the preview tab, plus painted-shape assertions.

use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use egui::epaint::{Mesh, Primitive};
use egui::{pos2, vec2, Color32, Context, FullOutput, RawInput, Rect, Sense, Shape, TextureId};

use oxicode::editor::Buffer;
use oxicode::theme::{self, DARK};
use oxicode::ui::editor_view::{self, OpenFile};

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn render_dir() -> PathBuf {
    let dir = std::env::var("WAVE_RENDER_DIR").unwrap_or_else(|_| {
        r"C:\Users\Superior\.capy\artifacts\captain-cap-oxi\renders\OXIC-60".into()
    });
    fs::create_dir_all(&dir).expect("create render dir");
    PathBuf::from(dir)
}

fn tab(name: &str, preview: bool, pinned: bool) -> OpenFile {
    let mut file = OpenFile::new(Buffer::from_text(Some(PathBuf::from(name)), ""));
    file.preview = preview;
    file.pinned = pinned;
    file
}

fn collect_shapes<'a>(shape: &'a Shape, out: &mut Vec<&'a Shape>) {
    match shape {
        Shape::Vec(items) => {
            for item in items {
                collect_shapes(item, out);
            }
        }
        other => out.push(other),
    }
}

#[test]
fn tab_strip_draws_pin_glyph_and_italic_preview_at_1280x720() {
    let size = vec2(1280.0, 720.0);
    let ctx = context();
    let tabs = vec![
        tab("pinned.rs", false, true),
        tab("preview.rs", true, false),
        tab("notes.md", false, false),
        tab("app.rs", false, true),
    ];
    let mut rects: Vec<Rect> = Vec::new();
    let mut out: Option<FullOutput> = None;
    let mut textures = TexMap::new();
    for _ in 0..3 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            ..Default::default()
        };
        let mut frame = ctx.run_ui(input, |ui| {
            egui::Panel::top("tabs-render")
                .frame(egui::Frame::NONE.fill(DARK.bg))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        rects.clear();
                        for (idx, file) in tabs.iter().enumerate() {
                            let name = file
                                .buffer
                                .path
                                .as_ref()
                                .and_then(|p| p.file_name())
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_default();
                            let width = editor_view::tab_slot_width(file, &name);
                            let (rect, _) =
                                ui.allocate_exact_size(vec2(width, 34.0), Sense::hover());
                            rects.push(rect);
                            if idx == 0 {
                                ui.painter()
                                    .rect_filled(rect, 0.0, Color32::from_white_alpha(10));
                                ui.painter().rect_filled(
                                    Rect::from_min_max(
                                        rect.min,
                                        pos2(rect.right(), rect.top() + 2.0),
                                    ),
                                    0.0,
                                    DARK.accent,
                                );
                            }
                            editor_view::paint_tab(ui, rect, file, idx == 0, &name);
                        }
                    });
                });
        });
        apply_deltas(&mut textures, &frame.textures_delta);
        frame.textures_delta.clear();
        out = Some(frame);
    }
    let out = out.unwrap();
    let mut shapes = Vec::new();
    for clipped in &out.shapes {
        collect_shapes(&clipped.shape, &mut shapes);
    }

    // Titles painted, preview italic, permanent tabs upright.
    let mut seen = Vec::new();
    let mut preview_italic = false;
    let mut upright_seen = false;
    for shape in &shapes {
        if let Shape::Text(text) = shape {
            let body = text.galley.text().to_string();
            seen.push(body.clone());
            let italic = text.galley.job.sections.iter().any(|s| s.format.italics);
            if body == "preview.rs" {
                preview_italic = italic;
            }
            if body == "notes.md" {
                upright_seen = !italic;
            }
        }
    }
    for name in ["pinned.rs", "preview.rs", "notes.md", "app.rs"] {
        assert!(seen.iter().any(|t| t == name), "missing {name}: {seen:?}");
    }
    assert!(preview_italic, "the preview tab title must be italic");
    assert!(upright_seen, "a permanent tab title stays upright");

    // Pin glyph strokes sit just left of each pinned tab's close control.
    let pin_strokes = |rect: Rect| {
        let center = pos2(rect.right() - 30.0, rect.center().y);
        shapes
            .iter()
            .filter(|shape| match shape {
                Shape::LineSegment { points, .. } => {
                    let mid = pos2(
                        (points[0].x + points[1].x) * 0.5,
                        (points[0].y + points[1].y) * 0.5,
                    );
                    (mid.x - center.x).abs() < 6.0 && (mid.y - center.y).abs() < 8.0
                }
                _ => false,
            })
            .count()
    };
    assert!(
        pin_strokes(rects[0]) >= 2,
        "pinned active tab needs a pin glyph"
    );
    assert!(
        pin_strokes(rects[3]) >= 2,
        "pinned inactive tab needs a pin glyph"
    );
    assert_eq!(pin_strokes(rects[1]), 0, "preview tab is not pinned");
    assert_eq!(pin_strokes(rects[2]), 0, "plain tab is not pinned");

    // Rasterize to PNG for inspection.
    let shapes_out = out.shapes;
    let prims = ctx.tessellate(shapes_out, 1.0);
    let (w, h) = (size.x as usize, size.y as usize);
    let mut buf = vec![0u8; w * h * 4];
    for p in buf.chunks_exact_mut(4) {
        p[0] = DARK.bg.r();
        p[1] = DARK.bg.g();
        p[2] = DARK.bg.b();
        p[3] = 255;
    }
    for prim in &prims {
        let Primitive::Mesh(mesh) = &prim.primitive else {
            continue;
        };
        let Some(tex) = textures.get(&mesh.texture_id) else {
            continue;
        };
        paint_mesh(&mut buf, w, h, mesh, prim.clip_rect, tex);
    }
    let path = render_dir().join("tab-strip-pin-preview-1280x720.png");
    save_png(&path, w, h, &buf);
    println!("wrote {}", path.display());
}

// ---- rasterizer (shared shape with the other render suites) ----------------

#[derive(Clone)]
struct Tex {
    w: usize,
    h: usize,
    px: Vec<[u8; 4]>,
}

type TexMap = HashMap<TextureId, Tex>;

fn apply_deltas(textures: &mut TexMap, delta: &egui::TexturesDelta) {
    for (id, deltas) in &delta.set {
        for d in deltas.iter() {
            let egui::ImageData::Color(img) = &d.image;
            let (w, h) = (img.width(), img.height());
            let raw = img.as_raw();
            if d.pos.is_none() {
                let px = raw
                    .chunks_exact(4)
                    .map(|c| [c[0], c[1], c[2], c[3]])
                    .collect();
                textures.insert(*id, Tex { w, h, px });
            } else if let Some(t) = textures.get_mut(id) {
                let [ox, oy] = d.pos.unwrap();
                for y in 0..h {
                    for x in 0..w {
                        if ox + x < t.w && oy + y < t.h {
                            let i = (y * w + x) * 4;
                            t.px[(oy + y) * t.w + (ox + x)] =
                                [raw[i], raw[i + 1], raw[i + 2], raw[i + 3]];
                        }
                    }
                }
            }
        }
    }
}

fn paint_mesh(buf: &mut [u8], width: usize, height: usize, mesh: &Mesh, clip: Rect, tex: &Tex) {
    for tri in mesh.indices.chunks_exact(3) {
        let a = mesh.vertices[tri[0] as usize];
        let b = mesh.vertices[tri[1] as usize];
        let c = mesh.vertices[tri[2] as usize];
        let min_x = a.pos.x.min(b.pos.x).min(c.pos.x).max(clip.min.x).max(0.0);
        let max_x = a
            .pos
            .x
            .max(b.pos.x)
            .max(c.pos.x)
            .min(clip.max.x)
            .min(width as f32);
        let min_y = a.pos.y.min(b.pos.y).min(c.pos.y).max(clip.min.y).max(0.0);
        let max_y = a
            .pos
            .y
            .max(b.pos.y)
            .max(c.pos.y)
            .min(clip.max.y)
            .min(height as f32);
        if max_x <= min_x || max_y <= min_y {
            continue;
        }
        let area =
            (b.pos.x - a.pos.x) * (c.pos.y - a.pos.y) - (c.pos.x - a.pos.x) * (b.pos.y - a.pos.y);
        if area.abs() < 1e-6 {
            continue;
        }
        let inv = 1.0 / area;
        let ca = a.color.to_array();
        let cb = b.color.to_array();
        let cc = c.color.to_array();
        let x0 = min_x.floor() as usize;
        let x1 = (max_x.ceil() as usize).min(width);
        let y0 = min_y.floor() as usize;
        let y1 = (max_y.ceil() as usize).min(height);
        for py in y0..y1 {
            let fy = py as f32 + 0.5;
            for px in x0..x1 {
                let fx = px as f32 + 0.5;
                let w0 = ((b.pos.x - fx) * (c.pos.y - fy) - (c.pos.x - fx) * (b.pos.y - fy)) * inv;
                let w1 = ((c.pos.x - fx) * (a.pos.y - fy) - (a.pos.x - fx) * (c.pos.y - fy)) * inv;
                let w2 = 1.0 - w0 - w1;
                if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                    continue;
                }
                let u = w0 * a.uv.x + w1 * b.uv.x + w2 * c.uv.x;
                let v = w0 * a.uv.y + w1 * b.uv.y + w2 * c.uv.y;
                let tx =
                    ((u * tex.w as f32).floor() as isize).clamp(0, tex.w as isize - 1) as usize;
                let ty =
                    ((v * tex.h as f32).floor() as isize).clamp(0, tex.h as isize - 1) as usize;
                let t = tex.px[ty * tex.w + tx];
                if t[3] == 0 {
                    continue;
                }
                let r = (w0 * ca[0] as f32 + w1 * cb[0] as f32 + w2 * cc[0] as f32) as f32;
                let g = (w0 * ca[1] as f32 + w1 * cb[1] as f32 + w2 * cc[1] as f32) as f32;
                let bl = (w0 * ca[2] as f32 + w1 * cb[2] as f32 + w2 * cc[2] as f32) as f32;
                let al = (w0 * ca[3] as f32 + w1 * cb[3] as f32 + w2 * cc[3] as f32) as f32;
                let sr = (r * t[0] as f32 / 255.0).round() as f32;
                let sg = (g * t[1] as f32 / 255.0).round() as f32;
                let sb = (bl * t[2] as f32 / 255.0).round() as f32;
                let sa = (al * t[3] as f32 / 255.0) / 255.0;
                let idx = (py * width + px) * 4;
                for (k, s) in [(0, sr), (1, sg), (2, sb)] {
                    let dst = buf[idx + k] as f32;
                    buf[idx + k] = (s + dst * (1.0 - sa)).clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
}

fn save_png(path: &Path, width: usize, height: usize, rgba: &[u8]) {
    let file = fs::File::create(path).expect("create png");
    let mut encoder = png::Encoder::new(BufWriter::new(file), width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("png header");
    writer.write_image_data(rgba).expect("png data");
}
