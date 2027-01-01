//! Headless PNG renders for the full-width chatbox at
//! 1280x720 and 1000x620, with a bounds check that nothing paints outside the
//! window.

use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use egui::epaint::{Mesh, Primitive};
use egui::{pos2, vec2, Context, RawInput, Rect, TextureId};

use oxicode::agent::sessions::SessionStore;
use oxicode::agent::types::{AgentStatus, Message, SessionInfo};
use oxicode::theme::{self, DARK};
use oxicode::ui::agent_panel::{self, AgentData, AgentPrefs, AgentUi};

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn prefs() -> AgentPrefs<'static> {
    AgentPrefs {
        model: None,
        agent_name: Some("build"),
        full_auto: false,
        free_only: true,
        reasoning: None,
        pinned: &[],
    }
}

fn message(role: &str, text: &str, input: u64, output: u64, cost: f64) -> Message {
    serde_json::from_value(serde_json::json!({
        "info": {
            "role": role,
            "tokens": {"input": input, "output": output},
            "cost": cost,
        },
        "parts": [{"type": "text", "text": text}],
    }))
    .expect("message json")
}

fn sample_data() -> AgentData {
    let server: Vec<SessionInfo> = serde_json::from_value(serde_json::json!([
        {"id": "ses_a", "title": "Fix parser bug · 2026-12-28T07:00:00", "time": {"created": 1798441000000u64, "updated": 1798444200000u64}},
        {"id": "ses_b", "title": "Draft release notes", "time": {"created": 1798440000000u64, "updated": 1798443600000u64}},
        {"id": "ses_c", "title": "Sidebar search and rename", "time": {"created": 1798439000000u64, "updated": 1798442400000u64}},
    ]))
    .unwrap();
    let mut store = SessionStore::new();
    store.upsert_server(&server, "C:/work/app", 1798444300000);
    store.sync_messages(
        "ses_a",
        &[
            message("user", "Why does the parser choke on tabs?", 1200, 0, 0.0),
            message(
                "assistant",
                "The tokenizer treats tabs as spaces, so the indentation state never closes and the block stays open after the function.\n\nI changed the lexer to emit a Tab token and added a regression test.",
                1800,
                420,
                0.0102,
            ),
        ],
        Some("claude-sonnet-4"),
        1798444400000,
    );
    store.sync_messages(
        "ses_b",
        &[
            message("user", "Draft the release notes for v0.1.26", 800, 0, 0.0),
            message(
                "assistant",
                "Here is a draft:\n\n- Agent session sidebar with search, rename and delete/undo\n- Per-conversation token and cost history\n- Two chats side by side\n\nWant me to expand the upgrade notes?",
                1400,
                360,
                0.008,
            ),
        ],
        Some("gpt-4o-mini"),
        1798444500000,
    );
    store.sync_messages(
        "ses_c",
        &[message(
            "user",
            "Add search filtering to the session list",
            300,
            0,
            0.0,
        )],
        Some("deepseek-chat"),
        1798444300000,
    );
    AgentData {
        status: AgentStatus::Ready {
            version: "7.10.0".into(),
            cli: "kilo".into(),
        },
        connected: true,
        sessions: server,
        active: Some("ses_a".to_string()),
        messages: store.messages_for("ses_a"),
        store,
        ..AgentData::default()
    }
}

fn render_dir() -> PathBuf {
    let dir = std::env::var("AGENT_RENDER_DIR").unwrap_or_else(|_| {
        r"C:\Users\Superior\.capy\artifacts\captain-cap-oxi\renders\OXIC-66".into()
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
fn render_full_width_chatbox_at_both_sizes() {
    for (label, size) in sizes() {
        let data = sample_data();
        let mut state = AgentUi::new();
        state.stick_bottom = true;
        let name = format!("agent-fullwidth-{label}.png");
        capture(size, &name, |ui| {
            egui::Panel::right("agent-fullwidth-render")
                .resizable(false)
                .default_size(560.0)
                .min_size(560.0)
                .max_size(560.0)
                .frame(egui::Frame::NONE.fill(DARK.panel))
                .show(ui, |ui| {
                    let actions = agent_panel::show(ui, &data, &mut state, &DARK, prefs());
                    assert!(actions.is_empty(), "no stray actions on render");
                });
        });
    }
}

#[test]
fn render_chatbox_default_look_at_both_sizes() {
    for (label, size) in sizes() {
        let data = sample_data();
        let mut state = AgentUi::new();
        state.stick_bottom = true;
        let name = format!("chatbox-default-{label}.png");
        capture(size, &name, |ui| {
            egui::Panel::right("chatbox-default-render")
                .resizable(false)
                .default_size(560.0)
                .min_size(560.0)
                .max_size(560.0)
                .frame(egui::Frame::NONE.fill(DARK.panel))
                .show(ui, |ui| {
                    let _ = agent_panel::show(ui, &data, &mut state, &DARK, prefs());
                });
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

fn collect_texts(shape: &egui::epaint::Shape, out: &mut Vec<(String, Rect)>) {
    match shape {
        egui::epaint::Shape::Text(t) => out.push((
            t.galley.text().to_string(),
            Rect::from_min_size(t.pos, t.galley.size()),
        )),
        egui::epaint::Shape::Vec(v) => {
            for s in v {
                collect_texts(s, out);
            }
        }
        _ => {}
    }
}

#[test]
fn usage_strip_is_not_painted_at_rest_both_sizes() {
    for (label, size) in sizes() {
        let ctx = context();
        let data = sample_data();
        let mut state = AgentUi::new();
        state.stick_bottom = true;
        let panel_w = 560.0;
        let mut last: Vec<(String, Rect)> = Vec::new();
        for _ in 0..3 {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
                focused: true,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                egui::Panel::right("usage-strip-render")
                    .resizable(false)
                    .default_size(panel_w)
                    .min_size(panel_w)
                    .max_size(panel_w)
                    .frame(egui::Frame::NONE.fill(DARK.panel))
                    .show(ui, |ui| {
                        let _ = agent_panel::show(ui, &data, &mut state, &DARK, prefs());
                    });
            });
            out.textures_delta.clear();
            last.clear();
            for s in &out.shapes {
                collect_texts(&s.shape, &mut last);
            }
        }
        let labels: Vec<&str> = last.iter().map(|(t, _)| t.as_str()).collect();
        assert!(
            !labels.iter().any(|t| t.contains(" in / ")),
            "{label}: usage strip text painted: {labels:?}"
        );
        assert!(
            !labels.iter().any(|t| t.contains("No token usage recorded")),
            "{label}: usage placeholder painted: {labels:?}"
        );
    }
}

#[test]
fn chatbox_starts_with_session_tab_strip_and_no_header() {
    for (label, size) in sizes() {
        let data = sample_data();
        let mut state = AgentUi::new();
        state.stick_bottom = true;
        let name = format!("chatbox-tabstrip-first-{label}.png");
        capture(size, &name, |ui| {
            egui::Panel::right("chatbox-tabstrip-first-render")
                .resizable(false)
                .default_size(560.0)
                .min_size(560.0)
                .max_size(560.0)
                .frame(egui::Frame::NONE.fill(DARK.panel))
                .show(ui, |ui| {
                    let _ = agent_panel::show(ui, &data, &mut state, &DARK, prefs());
                });
        });
        let ctx = context();
        let mut state = AgentUi::new();
        state.stick_bottom = true;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            ..Default::default()
        };
        let mut last: Vec<(String, Rect)> = Vec::new();
        for _ in 0..3 {
            let mut out = ctx.run_ui(input.clone(), |ui| {
                egui::Panel::right("chatbox-tabstrip-first-check")
                    .resizable(false)
                    .default_size(560.0)
                    .min_size(560.0)
                    .max_size(560.0)
                    .frame(egui::Frame::NONE.fill(DARK.panel))
                    .show(ui, |ui| {
                        let _ = agent_panel::show(ui, &data, &mut state, &DARK, prefs());
                    });
            });
            out.textures_delta.clear();
            last.clear();
            for s in &out.shapes {
                collect_texts(&s.shape, &mut last);
            }
        }
        let labels: Vec<&str> = last.iter().map(|(t, _)| t.as_str()).collect();
        for gone in ["Chats", "Templates", "Split"] {
            assert!(
                !labels.iter().any(|t| *t == gone),
                "{label}: chatbox header control {gone:?} must be gone: {labels:?}"
            );
        }
        let tab = last
            .iter()
            .find(|(t, _)| t == "Fix parser bug")
            .unwrap_or_else(|| panic!("{label}: session tab painted: {labels:?}"));
        assert!(
            tab.1.top() < 16.0,
            "{label}: session tab sits at the top of the chatbox: top {}",
            tab.1.top()
        );
        let msg = last
            .iter()
            .find(|(t, _)| t.contains("Why does the parser choke on tabs?"))
            .unwrap_or_else(|| panic!("{label}: transcript painted: {labels:?}"));
        assert!(
            msg.1.top() < 100.0,
            "{label}: transcript starts right under the tab strip: top {}",
            msg.1.top()
        );
    }
}

#[test]
fn tab_strip_close_buttons_and_history_dropdown_at_both_sizes() {
    for (label, size) in sizes() {
        // 1) Tab strip with a close button on every tab.
        let data = sample_data();
        let mut state = AgentUi::new();
        state.stick_bottom = true;
        let name = format!("chatbox-tabs-close-{label}.png");
        capture(size, &name, |ui| {
            egui::Panel::right("chatbox-tabs-close-render")
                .resizable(false)
                .default_size(560.0)
                .min_size(560.0)
                .max_size(560.0)
                .frame(egui::Frame::NONE.fill(DARK.panel))
                .show(ui, |ui| {
                    let _ = agent_panel::show(ui, &data, &mut state, &DARK, prefs());
                });
        });

        // 2) Open history dropdown filtered by a search term.
        let data = sample_data();
        let mut state = AgentUi::new();
        state.stick_bottom = true;
        state.history_open = true;
        state.history_query = "parser".to_string();
        let name = format!("chatbox-history-search-{label}.png");
        capture(size, &name, |ui| {
            egui::Panel::right("chatbox-history-search-render")
                .resizable(false)
                .default_size(560.0)
                .min_size(560.0)
                .max_size(560.0)
                .frame(egui::Frame::NONE.fill(DARK.panel))
                .show(ui, |ui| {
                    let _ = agent_panel::show(ui, &data, &mut state, &DARK, prefs());
                });
        });

        // The dropdown list is filtered to the matching conversation only.
        let ctx = context();
        let mut state = AgentUi::new();
        state.stick_bottom = true;
        state.history_open = true;
        state.history_query = "parser".to_string();
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            ..Default::default()
        };
        let mut texts: Vec<(String, Rect)> = Vec::new();
        for _ in 0..3 {
            let mut out = ctx.run_ui(input.clone(), |ui| {
                egui::Panel::right("chatbox-history-search-check")
                    .resizable(false)
                    .default_size(560.0)
                    .min_size(560.0)
                    .max_size(560.0)
                    .frame(egui::Frame::NONE.fill(DARK.panel))
                    .show(ui, |ui| {
                        let _ = agent_panel::show(ui, &data, &mut state, &DARK, prefs());
                    });
            });
            out.textures_delta.clear();
            texts.clear();
            for s in &out.shapes {
                collect_texts(&s.shape, &mut texts);
            }
        }
        let labels: Vec<&str> = texts.iter().map(|(t, _)| t.as_str()).collect();
        let parser_hits = labels.iter().filter(|t| **t == "Fix parser bug").count();
        assert!(
            parser_hits >= 2,
            "{label}: matching history row painted alongside its tab: {labels:?}"
        );
        let rows: Vec<&str> = labels
            .iter()
            .copied()
            .filter(|t| t.contains(" in / "))
            .collect();
        assert_eq!(
            rows.len(),
            1,
            "{label}: only the matching chat gets a dropdown row: {rows:?}"
        );
        assert!(
            rows[0].contains("3.0k in"),
            "{label}: the matching row carries its token summary: {rows:?}"
        );
        assert!(
            labels.iter().any(|t| *t == "parser"),
            "{label}: search term painted in the dropdown input: {labels:?}"
        );
    }
}
