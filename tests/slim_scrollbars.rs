//! Global slim scrollbars: one constant-width handle for every scroller, with
//! a colour-only hover state that never thickens the bar.

use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use egui::epaint::{Mesh, Primitive};
use egui::{
    pos2, vec2, Color32, Context, Event, FullOutput, RawInput, Rect, Shape, TextureId, Vec2,
};
use oxicode::theme::{self, DARK, SLIM_SCROLL_WIDTH};
use oxicode::ui;

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn file_rows(ui: &mut egui::Ui, prefix: &str, rows: usize) {
    ui::vscroll(ui, ("slim-rows", prefix)).show(ui, |ui| {
        for i in 0..rows {
            ui.label(format!("{prefix}/module_{i:02}.rs"));
        }
    });
}

fn panels(ui: &mut egui::Ui) {
    egui::Panel::left("slim-side")
        .resizable(false)
        .default_size(248.0)
        .min_size(248.0)
        .max_size(248.0)
        .frame(egui::Frame::NONE.fill(DARK.panel))
        .show(ui, |ui| {
            ui.add_space(8.0);
            file_rows(ui, "src", 80);
        });
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(DARK.bg))
        .show(ui, |ui| {
            file_rows(ui, "editor", 120);
        });
}

fn run_frame(
    ctx: &Context,
    size: Vec2,
    time: f64,
    events: Vec<Event>,
) -> (FullOutput, egui::style::ScrollStyle) {
    let seen = Arc::new(Mutex::new(None));
    let slot = Arc::clone(&seen);
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
        time: Some(time),
        events,
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| {
        panels(ui);
        *slot.lock().unwrap() = Some(ui.style().spacing.scroll);
    });
    out.textures_delta.clear();
    let style = seen.lock().unwrap().expect("frame ran");
    (out, style)
}

/// Rects painted in the right-hand gutter of the window, with their fills.
fn gutter_rects(output: &FullOutput, size: Vec2) -> Vec<(Rect, Color32)> {
    output
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Rect(r)
                if r.fill.a() > 0
                    && r.rect.width() > 4.5
                    && r.rect.width() < 8.5
                    && r.rect.height() > 12.0
                    && r.rect.right() < size.x + 1.0 =>
            {
                Some((r.rect, r.fill))
            }
            _ => None,
        })
        .collect()
}

/// Scrollbar handles: the shortest thin rect per gutter (the track spans the
/// whole scroller).
fn handles(output: &FullOutput, size: Vec2) -> Vec<(Rect, Color32)> {
    let mut rects = gutter_rects(output, size);
    rects.sort_by(|a, b| a.0.height().partial_cmp(&b.0.height()).unwrap());
    rects
        .into_iter()
        .filter(|(r, _)| r.height() < size.y * 0.5)
        .collect()
}

fn brightness(c: Color32) -> u32 {
    u32::from(c.r()) + u32::from(c.g()) + u32::from(c.b())
}

#[test]
fn global_style_is_slim_and_never_widens_on_hover() {
    let ctx = context();
    let size = vec2(1280.0, 720.0);
    let expected = theme::slim_scroll_style();
    assert_eq!(
        ctx.style_of(egui::Theme::Dark).spacing.scroll,
        expected
    );
    assert!(
        (5.0..=6.0).contains(&expected.bar_width),
        "bar width {} should be slim (5-6pt)",
        expected.bar_width
    );
    assert_eq!(
        expected.floating_width, expected.bar_width,
        "floating width must equal bar width so hover cannot widen it"
    );
    assert_eq!(expected.floating_allocated_width, expected.bar_width);

    // Idle: settle the bar fade-in.
    let mut idle_out = None;
    for i in 0..30 {
        let (out, style) = run_frame(&ctx, size, i as f64 * 0.05, Vec::new());
        assert_eq!(style, expected, "nothing overrides the global scroll style");
        idle_out = Some(out);
    }
    let idle_out = idle_out.unwrap();
    let idle = handles(&idle_out, size);
    assert!(
        idle.len() >= 2,
        "both panels paint a scrollbar handle, got {}",
        idle.len()
    );
    for (rect, _) in &idle {
        assert!(
            (rect.width() - SLIM_SCROLL_WIDTH).abs() < 0.1,
            "idle handle width {} != {SLIM_SCROLL_WIDTH}",
            rect.width()
        );
    }

    // Hover the sidebar handle with the pointer for a while.
    let target = idle[0].0.center();
    let mut hover_out = None;
    let mut t = 1.5;
    for _ in 0..40 {
        t += 0.05;
        let (out, style) = run_frame(&ctx, size, t, vec![Event::PointerMoved(target)]);
        assert_eq!(style, expected, "hover must not rewrite the scroll style");
        assert_eq!(
            ctx.style_of(egui::Theme::Dark).spacing.scroll,
            expected,
            "ctx style stays slim while hovering"
        );
        hover_out = Some(out);
    }
    let hover_out = hover_out.unwrap();
    let hovered = handles(&hover_out, size);
    let hovered_handle = hovered
        .iter()
        .find(|(r, _)| r.right() >= target.x - 12.0 && r.top() <= target.y && r.bottom() >= target.y)
        .expect("hovered handle painted");
    assert!(
        (hovered_handle.0.width() - SLIM_SCROLL_WIDTH).abs() < 0.1,
        "hovered handle width {} != {SLIM_SCROLL_WIDTH}",
        hovered_handle.0.width()
    );
    let idle_handle = idle
        .iter()
        .find(|(r, _)| r.right() >= target.x - 12.0 && r.top() <= target.y && r.bottom() >= target.y)
        .expect("idle handle painted");
    assert!(
        brightness(hovered_handle.1) > brightness(idle_handle.1),
        "hover brightens the handle colour: {:?} -> {:?}",
        idle_handle.1,
        hovered_handle.1
    );
    assert_eq!(
        hovered_handle.0.width(),
        idle_handle.0.width(),
        "handle width is identical before and after hover"
    );
}

#[test]
fn vscroll_and_hscroll_leave_the_global_style_alone() {
    let ctx = context();
    let expected = theme::slim_scroll_style();
    let size = vec2(1000.0, 620.0);
    let mut t = 0.0;
    for events in [
        vec![],
        vec![Event::PointerMoved(pos2(size.x - 2.0, 300.0))],
        vec![Event::PointerMoved(pos2(500.0, size.y - 2.0))],
    ] {
        t += 0.1;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            time: Some(t),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let v = ui::vscroll(ui, "slim-v");
                assert_eq!(ui.style().spacing.scroll, expected);
                v.show(ui, |ui| {
                    for i in 0..60 {
                        ui.label(format!("line {i}"));
                    }
                });
                let h = ui::hscroll(ui, "slim-h");
                assert_eq!(ui.style().spacing.scroll, expected);
                h.show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for i in 0..80 {
                            ui.label(format!("col {i}"));
                        }
                    });
                });
            });
        });
        out.textures_delta.clear();
    }
}

// ---- rasterizer (same headless pipeline as the other render tests) --------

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
                let r = w0 * ca[0] as f32 + w1 * cb[0] as f32 + w2 * cc[0] as f32;
                let g = w0 * ca[1] as f32 + w1 * cb[1] as f32 + w2 * cc[1] as f32;
                let bl = w0 * ca[2] as f32 + w1 * cb[2] as f32 + w2 * cc[2] as f32;
                let al = w0 * ca[3] as f32 + w1 * cb[3] as f32 + w2 * cc[3] as f32;
                let sr = r * t[0] as f32 / 255.0;
                let sg = g * t[1] as f32 / 255.0;
                let sb = bl * t[2] as f32 / 255.0;
                let sa = al * t[3] as f32 / 255.0 / 255.0;
                let idx = (py * width + px) * 4;
                for (k, s) in [(0, sr), (1, sg), (2, sb)] {
                    let dst = buf[idx + k] as f32;
                    buf[idx + k] = (s + dst * (1.0 - sa)).clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
}

fn render_dir() -> PathBuf {
    let dir = std::env::var("SLIM_SCROLLBAR_RENDER_DIR").unwrap_or_else(|_| {
        r"C:\Users\Superior\.capy\artifacts\captain-cap-oxi\renders\OXIC-80".into()
    });
    fs::create_dir_all(&dir).expect("create render dir");
    PathBuf::from(dir)
}

fn save_png(path: &Path, width: usize, height: usize, rgba: &[u8]) {
    let file = fs::File::create(path).expect("create png");
    let mut encoder = png::Encoder::new(BufWriter::new(file), width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("png header");
    writer.write_image_data(rgba).expect("png data");
}

fn capture(ctx: &Context, size: Vec2, pointer: Option<egui::Pos2>, name: &str) -> FullOutput {
    let mut textures = TexMap::new();
    let mut shapes = Vec::new();
    let mut out = None;
    let mut t = 0.0;
    for _ in 0..30 {
        t += 0.05;
        let events = pointer
            .map(|p| vec![Event::PointerMoved(p)])
            .unwrap_or_default();
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            time: Some(t),
            events,
            ..Default::default()
        };
        let mut frame = ctx.run_ui(input, |ui| panels(ui));
        apply_deltas(&mut textures, &frame.textures_delta);
        frame.textures_delta.clear();
        shapes = frame.shapes.clone();
        out = Some(frame);
    }
    let prims = ctx.tessellate(shapes, 1.0);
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
    let path = render_dir().join(name);
    save_png(&path, w, h, &buf);
    println!("wrote {}", path.display());
    out.expect("at least one frame")
}

#[test]
fn render_1280x720_slim_scrollbars() {
    let size = vec2(1280.0, 720.0);
    let ctx = context();
    let idle = capture(&ctx, size, None, "scrollbars-1280x720.png");
    let idle_handles = handles(&idle, size);
    assert!(
        idle_handles.len() >= 2,
        "sidebar + editor panels both paint slim handles, got {}",
        idle_handles.len()
    );
    for (rect, _) in &idle_handles {
        assert!(
            (rect.width() - SLIM_SCROLL_WIDTH).abs() < 0.1,
            "handle width {} != {SLIM_SCROLL_WIDTH}",
            rect.width()
        );
    }

    let target = idle_handles[0].0.center();
    let hovered = capture(
        &ctx,
        size,
        Some(target),
        "scrollbars-1280x720-hovered.png",
    );
    let hovered_handles = handles(&hovered, size);
    for (rect, _) in &hovered_handles {
        assert!(
            (rect.width() - SLIM_SCROLL_WIDTH).abs() < 0.1,
            "hovered handle width {} != {SLIM_SCROLL_WIDTH}",
            rect.width()
        );
    }
}
