//! Headless renders for the inline AI edit popup (prompt box and diff preview)
//! at 1280x720 and 1000x620, plus interaction checks on the popup and the
//! Problems panel "Fix" action.

use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::time::Duration;

use egui::epaint::{Mesh, Primitive};
use egui::{pos2, vec2, Context, RawInput, Rect, TextureId};

use oxicode::ai_edit::{AiEdit, Cancel, Runner, Stage, Target};
use oxicode::config::ModelChoice;
use oxicode::diagnostics::{Diagnostic, Severity};
use oxicode::editor::{Buffer, Pos};
use oxicode::theme::{self, DARK};
use oxicode::ui::{ai_edit_view, problems_view};

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

struct StaticRunner(&'static str);

impl Runner for StaticRunner {
    fn run(
        &self,
        _target: &Target,
        _instruction: &str,
        _model: Option<&ModelChoice>,
        _cancel: &Cancel,
        _id: u64,
    ) -> Result<String, String> {
        Ok(self.0.to_string())
    }
}

const SOURCE: &str = "pub async fn load(url: &str) -> Result<String, Error> {\n    let resp = fetch(url);\n    Ok(resp.body)\n}\n";

fn sample_buffer() -> Buffer {
    Buffer::from_text(Some(PathBuf::from("src/client.rs")), SOURCE)
}

fn anchor(size: egui::Vec2) -> Rect {
    Rect::from_min_size(pos2(size.x * 0.30, size.y * 0.56), vec2(1.0, 18.0))
}

fn prompt_state(size: egui::Vec2) -> AiEdit {
    let mut buf = sample_buffer();
    buf.set_cursor(Pos::new(1, 4), false);
    buf.set_cursor(Pos::new(1, 22), true);
    let mut edit = AiEdit::with_runner(Box::new(StaticRunner("    let resp = fetch(url).await?;")));
    assert!(edit.begin_edit(&buf, Some(anchor(size))));
    edit.instruction = "make this async".into();
    edit
}

fn preview_state(size: egui::Vec2) -> AiEdit {
    let mut edit = prompt_state(size);
    assert!(edit.submit());
    for _ in 0..400 {
        edit.poll();
        if matches!(edit.stage, Stage::Preview(_)) {
            return edit;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("preview never arrived");
}

fn error_state(size: egui::Vec2) -> AiEdit {
    let mut buf = sample_buffer();
    buf.set_cursor(Pos::new(1, 4), false);
    let mut edit = AiEdit::with_runner(Box::new(StaticRunner("unused")));
    assert!(edit.begin_edit(&buf, Some(anchor(size))));
    edit.instruction = "rewrite".into();
    edit.stage = Stage::Error(oxicode::ai_edit::NO_SIGN_IN.into());
    edit
}

fn render_dir() -> PathBuf {
    let dir = std::env::var("AI_EDIT_RENDER_DIR").unwrap_or_else(|_| {
        "C:/Users/Superior/.capy/artifacts/captain-cap-oxi/renders/OXIC-57".into()
    });
    fs::create_dir_all(&dir).expect("create render dir");
    PathBuf::from(dir)
}

fn assert_inside(out: &egui::FullOutput, size: egui::Vec2) {
    assert!(!out.shapes.is_empty(), "nothing was painted");
    let bounds = Rect::from_min_size(pos2(0.0, 0.0), size);
    for shape in &out.shapes {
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

fn capture(size: egui::Vec2, name: &str, mut build: impl FnMut(&mut egui::Ui)) {
    let ctx = context();
    let mut textures = TexMap::new();
    let mut shapes = Vec::new();
    for _ in 0..3 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| build(ui));
        apply_deltas(&mut textures, &out.textures_delta);
        assert_inside(&out, size);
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

fn sizes() -> [(&'static str, egui::Vec2); 2] {
    [
        ("1280x720", vec2(1280.0, 720.0)),
        ("1000x620", vec2(1000.0, 620.0)),
    ]
}

#[test]
fn render_inline_prompt_box_at_both_sizes() {
    for (label, size) in sizes() {
        let mut edit = prompt_state(size);
        let name = format!("ai-edit-prompt-{label}.png");
        capture(size, &name, |ui| {
            let ctx = ui.ctx().clone();
            let action = ai_edit_view::show(&ctx, &mut edit, &DARK);
            assert_eq!(action, ai_edit_view::AiEditAction::None);
        });
    }
}

#[test]
fn render_edit_preview_at_both_sizes() {
    for (label, size) in sizes() {
        let mut edit = preview_state(size);
        let name = format!("ai-edit-preview-{label}.png");
        capture(size, &name, |ui| {
            let ctx = ui.ctx().clone();
            let action = ai_edit_view::show(&ctx, &mut edit, &DARK);
            assert_eq!(action, ai_edit_view::AiEditAction::None);
        });
    }
}

#[test]
fn render_error_state_at_both_sizes() {
    for (label, size) in sizes() {
        let mut edit = error_state(size);
        let name = format!("ai-edit-error-{label}.png");
        capture(size, &name, |ui| {
            let ctx = ui.ctx().clone();
            let _ = ai_edit_view::show(&ctx, &mut edit, &DARK);
        });
    }
}

#[test]
fn popup_actions_drive_the_state_machine() {
    let size = vec2(1280.0, 720.0);
    let ctx = context();
    let mut edit = preview_state(size);
    // Enter accepts the preview.
    let enter = egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
        focused: true,
        events: vec![enter],
        ..Default::default()
    };
    let mut action = ai_edit_view::AiEditAction::None;
    let mut out_frame = ctx.run_ui(input, |ui| {
        let ctx = ui.ctx().clone();
        action = ai_edit_view::show(&ctx, &mut edit, &DARK);
    });
    out_frame.textures_delta.clear();
    assert_eq!(action, ai_edit_view::AiEditAction::Accept);

    // Esc rejects a preview.
    let mut edit = preview_state(size);
    let esc = egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
        focused: true,
        events: vec![esc],
        ..Default::default()
    };
    let mut out_frame = ctx.run_ui(input, |ui| {
        let ctx = ui.ctx().clone();
        action = ai_edit_view::show(&ctx, &mut edit, &DARK);
    });
    out_frame.textures_delta.clear();
    assert_eq!(action, ai_edit_view::AiEditAction::Reject);
}

#[test]
fn hovering_a_problem_row_offers_the_fix_action() {
    let size = vec2(1280.0, 720.0);
    let ctx = context();
    let problems = vec![Diagnostic {
        path: PathBuf::from("/ws/src/main.rs"),
        line: 12,
        col: 5,
        severity: Severity::Error,
        message: "cannot find value `x` in this scope".into(),
        source: None,
    }];
    let workspace = PathBuf::from("/ws");
    // Row 1 sits just below the 30px header: aim at its centre.
    let pointer = pos2(260.0, 30.0 + 24.0 + 12.0);
    let mut seen_fix = None;
    for pass in 0..3 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            events: if pass == 1 {
                vec![egui::Event::PointerMoved(pointer)]
            } else {
                Vec::new()
            },
            ..Default::default()
        };
        let mut out = None;
        let mut frame = ctx.run_ui(input, |ui| {
            out = Some(problems_view::show(
                ui,
                &problems,
                false,
                Some(&workspace),
                &DARK,
            ));
        });
        frame.textures_delta.clear();
        let o = out.unwrap();
        if o.fix.is_some() {
            seen_fix = o.fix;
        }
    }
    // The hover itself painted the pill; check by rendering one more frame
    // with the pointer still over the row and pressing Enter.
    let enter = egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
        focused: true,
        events: vec![egui::Event::PointerMoved(pointer), enter],
        ..Default::default()
    };
    let mut out = None;
    let mut frame = ctx.run_ui(input, |ui| {
        out = Some(problems_view::show(
            ui,
            &problems,
            false,
            Some(&workspace),
            &DARK,
        ));
    });
    frame.textures_delta.clear();
    let o = out.unwrap();
    if o.fix.is_some() {
        seen_fix = o.fix;
    }
    assert_eq!(seen_fix, Some(0), "hovering a problem row should offer Fix");
}

// ---- rasterizer ------------------------------------------------------------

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
