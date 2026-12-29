//! Integration QA renders for the wave 5 polish batch: chatbox without the
//! usage strip, the Kilo sign-in card inside the chatbox, the minimap with its
//! hover preview, toasts with the progress bar and close button, the
//! keybindings page and the signed-in account card in Settings — captured at
//! 1280x720 and 1000x620.

use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::epaint::{Mesh, Primitive};
use egui::{pos2, vec2, Context, Event, RawInput, Rect, Shape, TextureId, Vec2};

use oxicode::agent::sessions::SessionStore;
use oxicode::agent::types::{
    AgentStatus, Message, Profile, SessionInfo, SignInPhase, SignInState,
};
use oxicode::app::{show_toast_layer, Toast};
use oxicode::config::{Settings, WhitespaceMode};
use oxicode::editor::Buffer;
use oxicode::theme::{self, DARK};
use oxicode::ui::agent_panel::{self, AgentData, AgentPrefs, AgentUi};
use oxicode::ui::editor_view::{self, EditorStyle, OpenFile};
use oxicode::ui::minimap;
use oxicode::ui::settings_view::{self, Page, Scope, View};
use oxicode::update::Updater;

fn sizes() -> [(&'static str, Vec2); 2] {
    [
        ("1280x720", vec2(1280.0, 720.0)),
        ("1000x620", vec2(1000.0, 620.0)),
    ]
}

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn render_dir() -> PathBuf {
    let dir = std::env::var("OXIC_W5_RENDER_DIR").unwrap_or_else(|_| {
        "C:/Users/Superior/.capy/artifacts/captain-cap-oxi/renders/wave5-polish-integration".into()
    });
    fs::create_dir_all(&dir).expect("create render dir");
    PathBuf::from(dir)
}

// ---- render harness --------------------------------------------------------

struct Shot {
    ctx: Context,
    textures: TexMap,
}

impl Shot {
    fn new() -> Self {
        Self {
            ctx: context(),
            textures: TexMap::new(),
        }
    }

    fn frame(
        &mut self,
        size: Vec2,
        events: Vec<Event>,
        mut build: impl FnMut(&mut egui::Ui),
    ) -> egui::FullOutput {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            events,
            ..Default::default()
        };
        let mut out = self.ctx.run_ui(input, |ui| build(ui));
        apply_deltas(&mut self.textures, &out.textures_delta);
        out.textures_delta.clear();
        let bounds = Rect::from_min_size(pos2(0.0, 0.0), size).expand(8.0);
        for shape in &out.shapes {
            let paint = shape
                .shape
                .visual_bounding_rect()
                .intersect(shape.clip_rect);
            if paint.is_positive() {
                assert!(
                    bounds.contains_rect(paint),
                    "shape painted outside the window: {paint:?}"
                );
            }
        }
        out
    }

    fn save(&self, size: Vec2, name: &str, shapes: &[egui::epaint::ClippedShape]) {
        let prims = self.ctx.tessellate(shapes.to_vec(), 1.0);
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
            let Some(tex) = self.textures.get(&mesh.texture_id) else {
                continue;
            };
            paint_mesh(&mut buf, w, h, mesh, prim.clip_rect, tex);
        }
        let path = render_dir().join(name);
        save_png(&path, w, h, &buf);
        println!("wrote {}", path.display());
    }
}

fn texts_of(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
    let mut out = Vec::new();
    fn walk(s: &Shape, out: &mut Vec<String>) {
        match s {
            Shape::Text(t) => out.push(t.galley.text().to_string()),
            Shape::Vec(v) => {
                for x in v {
                    walk(x, out);
                }
            }
            _ => {}
        }
    }
    for cs in shapes {
        walk(&cs.shape, &mut out);
    }
    out
}

fn rects_of(shapes: &[egui::epaint::ClippedShape]) -> Vec<(Rect, egui::Color32)> {
    shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Rect(r) => Some((r.rect, r.fill)),
            _ => None,
        })
        .collect()
}

// ---- agent fixtures --------------------------------------------------------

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

fn chat_data() -> AgentData {
    let server: Vec<SessionInfo> = serde_json::from_value(serde_json::json!([
        {"id": "ses_a", "title": "Fix parser bug · 2026-12-28T07:00:00", "time": {"created": 1798441000000u64, "updated": 1798444200000u64}},
        {"id": "ses_b", "title": "Draft release notes", "time": {"created": 1798440000000u64, "updated": 1798443600000u64}},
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
        &[message(
            "user",
            "Draft the release notes for v0.1.28",
            800,
            0,
            0.0,
        )],
        Some("gpt-4o-mini"),
        1798444500000,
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

fn render_agent(size: Vec2, name: &str, data: &AgentData, state: &mut AgentUi) -> Vec<String> {
    let panel_w = if size.x >= 1200.0 { 560.0 } else { 480.0 };
    let mut s = Shot::new();
    let mut shapes = Vec::new();
    for _ in 0..3 {
        let out = s.frame(size, Vec::new(), |ui| {
            egui::Panel::right("wave5-integration-agent")
                .resizable(false)
                .default_size(panel_w)
                .min_size(panel_w)
                .max_size(panel_w)
                .frame(egui::Frame::NONE.fill(DARK.panel))
                .show(ui, |ui| {
                    let actions = agent_panel::show(ui, data, state, &DARK, prefs());
                    assert!(actions.is_empty(), "no stray actions on render");
                });
        });
        shapes = out.shapes;
    }
    s.save(size, name, &shapes);
    texts_of(&shapes)
}

// ---- minimap fixture -------------------------------------------------------

fn editor_style() -> EditorStyle {
    EditorStyle {
        font_size: 12.5,
        line_numbers: true,
        show_indents: false,
        wrap: false,
        rainbow: false,
        sticky: 0,
        whitespace: WhitespaceMode::Off,
        ruler: 0,
        minimap: true,
        indent: None,
        problems: Vec::new(),
        breakpoints: Vec::new(),
        execution_line: None,
    }
}

fn minimap_fixture() -> String {
    let mut lines = vec![
        "// Minimap render fixture: the line silhouette should read like text.".to_string(),
        "use std::collections::HashMap;".to_string(),
        String::new(),
        "pub struct Entry {".to_string(),
        "    pub name: String,".to_string(),
        "    pub score: u32,".to_string(),
        "}".to_string(),
        String::new(),
        "pub fn summarize(entries: &[Entry]) -> u32 {".to_string(),
        "    let mut total = 0;".to_string(),
        "    for entry in entries {".to_string(),
        "        if entry.score > 10 {".to_string(),
        "            total += entry.score;".to_string(),
        "        } else {".to_string(),
        "            total += 1;".to_string(),
        "        }".to_string(),
        "    }".to_string(),
        "    total".to_string(),
        "}".to_string(),
        String::new(),
    ];
    for i in 0..40 {
        lines.push(format!("fn helper_{i}(value: u32) -> u32 {{"));
        lines.push(format!("    let scaled = value * {i} + 3;"));
        lines.push(format!(
            "    // helper_{i} clamps the scaled value before returning it"
        ));
        lines.push(format!("    scaled.min({})", 100 + i));
        lines.push("}".to_string());
        lines.push(String::new());
    }
    lines.join("\n") + "\n"
}

fn minimap_file() -> OpenFile {
    let mut file = OpenFile::new(Buffer::from_text(
        Some(PathBuf::from("minimap_fixture.rs")),
        &minimap_fixture(),
    ));
    file.view.scroll_y = 0.0;
    file
}

fn minimap_canvas(shapes: &[egui::epaint::ClippedShape], size: Vec2) -> Rect {
    rects_of(shapes)
        .into_iter()
        .find(|(r, f)| {
            *f == minimap::canvas_color(&DARK)
                && (r.width() - minimap::WIDTH).abs() < 1.0
                && r.left() > size.x - 150.0
                && r.height() > 100.0
        })
        .map(|(r, _)| r)
        .expect("minimap canvas painted")
}

// ---- renders ---------------------------------------------------------------

#[test]
fn render_chatbox_default_at_both_sizes() {
    for (label, size) in sizes() {
        let data = chat_data();
        let mut state = AgentUi::new();
        state.stick_bottom = true;
        let texts = render_agent(
            size,
            &format!("chatbox-default-{label}.png"),
            &data,
            &mut state,
        );
        let joined = texts.join("\n");
        assert!(
            joined.contains("Why does the parser choke on tabs?"),
            "transcript renders: {joined}"
        );
        assert!(
            !joined.contains("No token usage recorded")
                && !joined.contains(" messages")
                && !joined.contains(" in / "),
            "no usage strip under the header at rest: {joined}"
        );
    }
}

#[test]
fn render_chatbox_signin_card_at_both_sizes() {
    for (label, size) in sizes() {
        let mut data = chat_data();
        data.signin = SignInState {
            phase: SignInPhase::Waiting,
            waiting: true,
            url: Some("https://uts.kiloapps.io/device".into()),
            code: Some("DVTT-RMMK".into()),
            error: None,
            browser_error: None,
            succeeded_at: None,
        };
        let mut state = AgentUi::new();
        state.stick_bottom = true;
        let texts = render_agent(
            size,
            &format!("chatbox-signin-card-{label}.png"),
            &data,
            &mut state,
        );
        let joined = texts.join("\n");
        assert!(
            joined.contains("DVTT-RMMK"),
            "sign-in card renders the device code: {joined}"
        );
    }
}

#[test]
fn render_minimap_with_hover_preview_at_both_sizes() {
    for (label, size) in sizes() {
        let mut file = minimap_file();
        let mut s = Shot::new();
        let mut shapes = Vec::new();
        let mut canvas = Rect::NOTHING;
        for warm in 0..2 {
            let out = s.frame(size, Vec::new(), |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let _ = editor_view::show(ui, &mut file, &DARK, &editor_style());
                });
            });
            if warm == 1 {
                canvas = minimap_canvas(&out.shapes, size);
            }
        }
        let hover = pos2(canvas.center().x, canvas.top() + canvas.height() * 0.25);
        for _ in 0..20 {
            shapes = s
                .frame(size, vec![Event::PointerMoved(hover)], |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        let _ = editor_view::show(ui, &mut file, &DARK, &editor_style());
                    });
                })
                .shapes;
        }
        let preview = rects_of(&shapes).into_iter().find(|(r, f)| {
            *f == DARK.panel_soft
                && r.width() >= minimap::PREVIEW_W - 40.0
                && r.width() <= minimap::PREVIEW_W + 1.0
                && (r.right() - (canvas.left() - 8.0)).abs() < 1.0
        });
        assert!(
            preview.is_some(),
            "hover preview card painted left of the minimap"
        );
        s.save(size, &format!("minimap-hover-preview-{label}.png"), &shapes);
    }
}

#[test]
fn render_toast_progress_and_close_at_both_sizes() {
    for (label, size) in sizes() {
        let base = Instant::now() - Duration::from_millis(1600);
        let mut toasts = vec![
            Toast::new("Signed in to Kilo Code", false, None, base),
            Toast::new(
                "Release 0.1.29 is available",
                false,
                Some("https://github.com/slickmagic19/OxiCode/releases".into()),
                base,
            ),
            Toast::new("Could not save file", true, None, base),
        ];
        let mut s = Shot::new();
        let mut shapes = Vec::new();
        for _ in 0..3 {
            shapes = s
                .frame(size, Vec::new(), |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        ui.painter().rect_filled(ui.max_rect(), 0.0, DARK.bg);
                    });
                    show_toast_layer(ui.ctx(), &mut toasts, false);
                })
                .shapes;
        }
        let texts = texts_of(&shapes).join("\n");
        assert!(
            texts.contains("Signed in to Kilo Code"),
            "toast text renders: {texts}"
        );
        assert!(
            toasts
                .iter()
                .any(|t| t.progress() < 1.0 && t.progress() > 0.0),
            "at least one toast is mid-countdown so its progress bar shows"
        );
        s.save(size, &format!("toast-progress-close-{label}.png"), &shapes);
    }
}

// ---- settings renders ------------------------------------------------------

fn render_settings_page(
    size: Vec2,
    name: &str,
    profile: Option<&Profile>,
    target: Page,
    expect: &[&str],
) {
    let update = Updater::new();
    let baseline = Settings::default();
    let mut settings = Settings::default();
    let mut scope = Scope::User;
    let mut page = Page::EditorFonts;
    let mut frame = 0;
    let mut s = Shot::new();
    let mut shapes = Vec::new();
    for _ in 0..4 {
        let out = s.frame(size, Vec::new(), |ui| {
            if frame > 0 {
                page = target;
            }
            frame += 1;
            let _ = settings_view::show(
                ui,
                &mut settings,
                View {
                    status: &AgentStatus::Offline("Kilo Code CLI not found".into()),
                    has_workspace: true,
                    baseline: &baseline,
                    model_label: "kilo-auto/free",
                    usage: Default::default(),
                    profile,
                    update: &update,
                },
                &mut page,
                &mut scope,
                &DARK,
            );
        });
        shapes = out.shapes;
    }
    let texts = texts_of(&shapes).join("\n");
    for needle in expect {
        assert!(
            texts.contains(needle),
            "{name}: expected {needle:?} in rendered settings page"
        );
    }
    s.save(size, name, &shapes);
}

#[test]
fn render_settings_keybindings_at_both_sizes() {
    for (label, size) in sizes() {
        render_settings_page(
            size,
            &format!("settings-keybindings-{label}.png"),
            None,
            Page::Keybindings,
            &["Keyboard Shortcuts", "Rebind"],
        );
    }
}

#[test]
fn render_settings_account_card_at_both_sizes() {
    let profile = Profile {
        name: "Achi".into(),
        email: "achi@example.com".into(),
    };
    for (label, size) in sizes() {
        render_settings_page(
            size,
            &format!("settings-account-card-{label}.png"),
            Some(&profile),
            Page::Application,
            &["Kilo Code: Account", "Sign in again", "Sign out"],
        );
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
