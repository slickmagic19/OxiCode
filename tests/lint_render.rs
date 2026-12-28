//! Headless render checks: a linter diagnostic shows its source tag in the
//! Problems panel at both QA window sizes, and PNG captures are written for
//! layout inspection.

use egui::epaint::{Mesh, Primitive};
use egui::{pos2, vec2, Context, FullOutput, RawInput, Rect, TextureId};
use oxicode::diagnostics::{Diagnostic, Severity};
use oxicode::theme::{self, DARK};
use oxicode::ui::problems_view;
use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn sample() -> Vec<Diagnostic> {
    vec![
        Diagnostic {
            path: PathBuf::from("/ws/src/main.rs"),
            line: 4,
            col: 9,
            severity: Severity::Warning,
            message: "used `unwrap()` on a `Result` value [clippy::unwrap_used]".into(),
            source: Some("clippy".into()),
        },
        Diagnostic {
            path: PathBuf::from("/ws/src/app.ts"),
            line: 12,
            col: 3,
            severity: Severity::Error,
            message: "Expected '===' and instead saw '=='. (eqeqeq)".into(),
            source: Some("eslint".into()),
        },
        Diagnostic {
            path: PathBuf::from("/ws/src/app.py"),
            line: 7,
            col: 89,
            severity: Severity::Warning,
            message: "Line too long (100 > 88) [E501]".into(),
            source: Some("ruff".into()),
        },
    ]
}

fn frame(
    ctx: &Context,
    size: egui::Vec2,
    problems: &[Diagnostic],
) -> (FullOutput, problems_view::ProblemsOutput) {
    let workspace = PathBuf::from("/ws");
    let mut output = None;
    let mut outcome = None;
    for _ in 0..2 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            outcome = Some(problems_view::show(
                ui,
                problems,
                false,
                Some(&workspace),
                &DARK,
            ));
        });
        out.textures_delta.clear();
        output = Some(out);
    }
    (output.expect("frames"), outcome.expect("outcome"))
}

fn texts(output: &FullOutput) -> Vec<String> {
    output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::epaint::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect()
}

fn assert_inside(output: &FullOutput, size: egui::Vec2) {
    assert!(!output.shapes.is_empty(), "nothing was painted");
    let bounds = Rect::from_min_size(pos2(0.0, 0.0), size);
    for shape in &output.shapes {
        let paint = shape.shape.visual_bounding_rect();
        let visible = paint.intersect(shape.clip_rect);
        if !visible.is_positive() {
            continue;
        }
        assert!(
            bounds.expand(8.0).contains_rect(visible),
            "shape painted outside the window: {visible:?} not in {bounds:?}"
        );
    }
}

#[test]
fn lint_diagnostic_shows_its_source_tag() {
    let problems = sample();
    for size in [vec2(1280.0, 720.0), vec2(1000.0, 620.0)] {
        let ctx = context();
        let (output, outcome) = frame(&ctx, size, &problems);
        assert!(!outcome.close && !outcome.rerun && outcome.jump.is_none());
        assert_inside(&output, size);
        let painted = texts(&output);
        for tag in ["clippy", "eslint", "ruff"] {
            assert!(
                painted.iter().any(|t| t == tag),
                "source tag {tag} missing from painted text: {painted:?}"
            );
        }
        assert!(painted.iter().any(|t| t.contains("unwrap()")));
    }
}

fn render_dir() -> PathBuf {
    let default = if cfg!(windows) {
        r"C:\Users\Superior\.capy\artifacts\captain-cap-oxi\renders\OXIC-46".to_string()
    } else {
        "renders/OXIC-46".to_string()
    };
    let dir = std::env::var("LINT_RENDER_DIR").unwrap_or(default);
    let dir = PathBuf::from(dir);
    fs::create_dir_all(&dir).expect("create render dir");
    dir
}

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
                let sr = (r * t[0] as f32 / 255.0).round();
                let sg = (g * t[1] as f32 / 255.0).round();
                let sb = (bl * t[2] as f32 / 255.0).round();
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

fn capture(size: egui::Vec2, name: &str, problems: &[Diagnostic]) {
    let ctx = context();
    let workspace = PathBuf::from("/ws");
    let mut textures = TexMap::new();
    let mut shapes = Vec::new();
    for _ in 0..3 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let _ = problems_view::show(ui, problems, false, Some(&workspace), &DARK);
        });
        apply_deltas(&mut textures, &out.textures_delta);
        out.textures_delta.clear();
        shapes = out.shapes;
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
}

#[test]
fn render_lint_problems_panel() {
    let problems = sample();
    for (label, size) in [
        ("1280x720", vec2(1280.0, 720.0)),
        ("1000x620", vec2(1000.0, 620.0)),
    ] {
        capture(size, &format!("lint-problems-{label}.png"), &problems);
    }
}
