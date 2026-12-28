//! Headless PNG renders for the AI-depth work: the pending-edit review strip,
//! the header model picker and the prompt templates manager at 1280x720 and
//! 1000x620.

use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use egui::epaint::{Mesh, Primitive};
use egui::{pos2, vec2, Context, RawInput, Rect, TextureId};

use oxicode::agent::pending::{PendingEdit, PendingEdits};
use oxicode::agent::types::{AgentStatus, Message, ModelRef, SessionInfo};
use oxicode::checkpoints::PreTurn;
use oxicode::config::PromptTemplate;
use oxicode::theme::{self, DARK};
use oxicode::ui::agent_panel::{self, AgentData, AgentPrefs, AgentUi, ManagerDraft};

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn model_ref(provider: &str, provider_label: &str, id: &str, label: &str) -> ModelRef {
    ModelRef {
        provider_id: provider.into(),
        model_id: id.into(),
        label: label.into(),
        provider_label: provider_label.into(),
        variants: vec!["low".into(), "high".into()],
        vision: false,
    }
}

fn prefs(model: Option<&'static oxicode::config::ModelChoice>) -> AgentPrefs<'static> {
    AgentPrefs {
        model,
        agent_name: Some("build"),
        full_auto: false,
        free_only: true,
        reasoning: None,
        pinned: &[],
    }
}

fn message(role: &str, text: &str) -> Message {
    serde_json::from_value(serde_json::json!({
        "info": {"role": role},
        "parts": [{"type": "text", "text": text}],
    }))
    .expect("message json")
}

fn sample_pending() -> Vec<PendingEdit> {
    let mut pending = PendingEdits::new();
    let dir = std::env::temp_dir().join(format!("oxicode-aidepth-render-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    let a = dir.join("src").join("main.rs");
    fs::write(&a, "fn main() {}\n").unwrap();
    let b = dir.join("src").join("lib.rs");
    fs::write(&b, "pub fn run() {}\n").unwrap();
    pending.stage(
        Some("ses_a"),
        a,
        "src/main.rs".into(),
        PreTurn::Content(b"fn main() {}\n".to_vec()),
        b"fn main() {\n    greet();\n}\n".to_vec(),
    );
    pending.stage(
        Some("ses_a"),
        b,
        "src/lib.rs".into(),
        PreTurn::Content(b"pub fn run() {}\n".to_vec()),
        b"pub fn run() { println!(\"hi\"); }\npub fn stop() {}\n".to_vec(),
    );
    let c = dir.join("src").join("new_file.rs");
    pending.stage(
        Some("ses_a"),
        c,
        "src/new_file.rs".into(),
        PreTurn::Absent,
        b"pub struct Widget;\n".to_vec(),
    );
    pending.edits().to_vec()
}

fn sample_data() -> AgentData {
    let server: Vec<SessionInfo> = serde_json::from_value(serde_json::json!([
        {"id": "ses_a", "title": "Refactor parser · 2026-12-28T07:00:00", "time": {"created": 1798441000000u64, "updated": 1798444200000u64}},
    ]))
    .unwrap();
    AgentData {
        status: AgentStatus::Ready {
            version: "7.10.0".into(),
            cli: "kilo".into(),
        },
        connected: true,
        sessions: server,
        models: vec![
            model_ref(
                "anthropic",
                "Anthropic",
                "claude-sonnet-4",
                "Claude Sonnet 4",
            ),
            model_ref("openai", "OpenAI", "gpt-4o-mini", "GPT-4o mini"),
            model_ref("deepseek", "DeepSeek", "deepseek-chat", "DeepSeek Chat"),
        ],
        active: Some("ses_a".into()),
        messages: vec![
            message("user", "Refactor the parser and add a review step."),
            message(
                "assistant",
                "I updated the tokenizer and added the review helper.",
            ),
        ],
        ..AgentData::default()
    }
}

fn render_dir() -> PathBuf {
    let dir = std::env::var("AI_DEPTH_RENDER_DIR").unwrap_or_else(|_| {
        "C:/Users/Superior/.capy/artifacts/captain-cap-oxi/renders/W4-7".into()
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
fn render_pending_edit_review_strip_at_both_sizes() {
    for (label, size) in sizes() {
        let data = sample_data();
        let pending = sample_pending();
        let mut state = AgentUi::new();
        state.sidebar_open = false;
        state.pending_edits = pending;
        state.pending_open = true;
        let panel_w = if size.x >= 1200.0 { 560.0 } else { 460.0 };
        let name = format!("ai-depth-review-strip-{label}.png");
        capture(size, &name, |ui| {
            egui::Panel::right("ai-depth-strip-render")
                .resizable(false)
                .default_size(panel_w)
                .min_size(panel_w)
                .max_size(panel_w)
                .frame(egui::Frame::NONE.fill(DARK.panel))
                .show(ui, |ui| {
                    let _ = agent_panel::show(ui, &data, &mut state, &DARK, prefs(None));
                });
        });
    }
}

#[test]
fn render_header_model_picker_at_both_sizes() {
    let chosen: &'static oxicode::config::ModelChoice =
        Box::leak(Box::new(oxicode::config::ModelChoice {
            provider_id: "anthropic".into(),
            model_id: "claude-sonnet-4".into(),
        }));
    for (label, size) in sizes() {
        let data = sample_data();
        let mut state = AgentUi::new();
        state.sidebar_open = false;
        state.header_model_open = true;
        let panel_w = if size.x >= 1200.0 { 560.0 } else { 460.0 };
        let name = format!("ai-depth-header-model-picker-{label}.png");
        capture(size, &name, |ui| {
            egui::Panel::right("ai-depth-header-render")
                .resizable(false)
                .default_size(panel_w)
                .min_size(panel_w)
                .max_size(panel_w)
                .frame(egui::Frame::NONE.fill(DARK.panel))
                .show(ui, |ui| {
                    let _ = agent_panel::show(ui, &data, &mut state, &DARK, prefs(Some(chosen)));
                });
        });
    }
}

#[test]
fn render_prompt_templates_manager_at_both_sizes() {
    for (label, size) in sizes() {
        let mut templates = vec![
            PromptTemplate {
                name: "Explain selection".into(),
                prompt: "Explain this code and call out edge cases.".into(),
            },
            PromptTemplate {
                name: "Review diff".into(),
                prompt: "Review the diff for bugs and missing tests.".into(),
            },
            PromptTemplate {
                name: "Write tests".into(),
                prompt: "Add unit tests covering the new behavior.".into(),
            },
        ];
        let mut draft = ManagerDraft::default();
        let mut open = true;
        let name = format!("ai-depth-templates-manager-{label}.png");
        capture(size, &name, |ui| {
            let ctx = ui.ctx().clone();
            let _ =
                agent_panel::templates_manager(&ctx, &mut templates, &mut draft, &mut open, &DARK);
        });
    }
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
