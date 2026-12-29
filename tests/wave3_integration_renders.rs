//! Integration QA renders for features wave 3: the combined Settings pages
//! (Features with ghost-text rows, Workspace & Files, System Integration), the
//! combined command palette, and the Tab precedence between snippets and
//! ghost-text completion — captured at 1280x720 and 1000x620.

use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use egui::epaint::{Mesh, Primitive};
use egui::{pos2, vec2, Context, Key, Modifiers, RawInput, Rect, TextureId};

use oxicode::agent::types::AgentStatus;
use oxicode::completion::Caret;
use oxicode::config::Settings;
use oxicode::editor::{Buffer, Pos};
use oxicode::theme::{self, DARK};
use oxicode::ui::editor_view::{self, EditorStyle, OpenFile};
use oxicode::ui::palette::{self, PaletteMode, PaletteState};
use oxicode::ui::settings_view::{self, Page, Scope, View};
use oxicode::update::Updater;

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn sizes() -> [(&'static str, egui::Vec2); 2] {
    [
        ("1280x720", vec2(1280.0, 720.0)),
        ("1000x620", vec2(1000.0, 620.0)),
    ]
}

fn render_dir() -> PathBuf {
    let dir = std::env::var("OXIC45_RENDER_DIR").unwrap_or_else(|_| {
        "C:/Users/Superior/.capy/artifacts/captain-cap-oxi/renders/wave3-integration".into()
    });
    fs::create_dir_all(&dir).expect("create render dir");
    PathBuf::from(dir)
}

/// Runs three frames, checks no shape escapes the window, and writes a PNG.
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
        out.textures_delta.clear();
        shapes = out.shapes;
    }
    let prims = ctx.tessellate(shapes, 1.0);
    let bounds = Rect::from_min_size(pos2(0.0, 0.0), size).expand(2.0);
    for prim in &prims {
        if let Primitive::Mesh(mesh) = &prim.primitive {
            for v in &mesh.vertices {
                if prim.clip_rect.contains(v.pos) {
                    assert!(
                        bounds.contains(v.pos),
                        "{name}: vertex {:?} escaped {size:?}",
                        v.pos
                    );
                }
            }
        }
    }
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

fn configured_settings() -> Settings {
    let mut settings = Settings::default();
    settings.set_font_family("consolas");
    settings.mono_size = 13.0;
    settings
        .file_associations
        .insert(".oxi".into(), "Rust".into());
    settings
        .file_associations
        .insert(".log".into(), "Plain Text".into());
    settings.exclude_patterns.push("dist/**".into());
    settings.exclude_patterns.push("*.min.js".into());
    settings.ghost_text_disabled_languages.push("Python".into());
    settings.restore_session = true;
    settings
}

#[test]
fn render_settings_features_workspace_and_system_pages() {
    let update = Updater::new();
    let baseline = Settings::default();
    let cases = [
        ("settings-features", Page::Features),
        ("settings-workspace", Page::Workspace),
        ("settings-system-integration", Page::SystemIntegration),
    ];
    for (stem, target) in cases {
        for (label, size) in sizes() {
            let mut settings = configured_settings();
            let mut page = Page::EditorFonts;
            let mut scope = Scope::User;
            let name = format!("{stem}-{label}.png");
            let mut frame = 0;
            capture(size, &name, |ui| {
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
                        profile: None,
                        update: &update,
                    },
                    &mut page,
                    &mut scope,
                    &DARK,
                );
            });
        }
    }
}

#[test]
fn every_settings_page_has_no_duplicate_widget_ids() {
    let update = Updater::new();
    let baseline = Settings::default();
    let size = vec2(1000.0, 620.0);
    let pages = [
        Page::EditorFonts,
        Page::TextEditor,
        Page::Workbench,
        Page::Window,
        Page::Features,
        Page::Application,
        Page::SystemIntegration,
        Page::Workspace,
        Page::Keybindings,
    ];
    for (idx, target) in pages.into_iter().enumerate() {
        let ctx = context();
        let mut settings = configured_settings();
        let mut page = if idx == 0 { Page::EditorFonts } else { target };
        let mut scope = Scope::User;
        let mut texts = Vec::new();
        for frame in 0..2 {
            if frame == 1 && idx != 0 {
                page = target;
            }
            let mut out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
                    focused: true,
                    ..Default::default()
                },
                |ui| {
                    let _ = settings_view::show(
                        ui,
                        &mut settings,
                        View {
                            status: &AgentStatus::Offline("Kilo Code CLI not found".into()),
                            has_workspace: true,
                            baseline: &baseline,
                            model_label: "kilo-auto/free",
                            usage: Default::default(),
                            profile: None,
                            update: &update,
                        },
                        &mut page,
                        &mut scope,
                        &DARK,
                    );
                },
            );
            out.textures_delta.clear();
            texts.clear();
            fn walk(s: &egui::epaint::Shape, out: &mut Vec<String>) {
                match s {
                    egui::epaint::Shape::Text(t) => out.push(t.galley.text().to_string()),
                    egui::epaint::Shape::Vec(v) => {
                        for x in v {
                            walk(x, out);
                        }
                    }
                    _ => {}
                }
            }
            for cs in &out.shapes {
                walk(&cs.shape, &mut texts);
            }
        }
        assert!(
            !texts.iter().any(|t| t.contains("use of widget ID")),
            "duplicate widget ids painted on settings page {idx}: {texts:?}"
        );
    }
}

#[test]
fn palette_lists_every_wave3_command() {
    let names: Vec<&'static str> = palette::commands().iter().map(|c| c.0).collect();
    for want in [
        "Show Hover",
        "Rename Symbol…",
        "Quick Fix…",
        "Signature Help",
        "Toggle Ghost-Text Completion",
        "Suggest Completion",
        "Open Trash…",
        "File History…",
        "Open Recent Workspace…",
    ] {
        assert!(names.contains(&want), "palette missing {want}");
    }
}

#[test]
fn render_combined_palette_commands() {
    for (label, size) in sizes() {
        for (stem, query) in [("palette-commands", ""), ("palette-ghost", "ghost")] {
            let name = format!("{stem}-{label}.png");
            capture(size, &name, |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::new().fill(DARK.bg))
                    .show(ui, |ui| {
                        ui.label("OxiCode wave 3 integration");
                    });
                let ctx = ui.ctx().clone();
                let mut state = PaletteState {
                    open: true,
                    mode: PaletteMode::Commands,
                    query: query.to_string(),
                    selected: 0,
                    focus: false,
                };
                let _ = palette::show(&ctx, &mut state, &[], &[], &[], &[], &DARK);
            });
        }
    }
}

fn editor_style() -> EditorStyle {
    EditorStyle {
        font_size: 12.5,
        line_numbers: true,
        show_indents: false,
        wrap: false,
        rainbow: false,
        sticky: 0,
        whitespace: oxicode::config::WhitespaceMode::Off,
        ruler: 0,
        minimap: false,
        indent: None,
        problems: Vec::new(),
        breakpoints: Vec::new(),
        execution_line: None,
    }
}

fn press(ctx: &Context, size: egui::Vec2, file: &mut OpenFile, events: Vec<egui::Event>) {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
        focused: true,
        events,
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| {
        let _ = editor_view::show(ui, file, &DARK, &editor_style());
    });
    out.textures_delta.clear();
}

fn tab_event() -> egui::Event {
    egui::Event::Key {
        key: Key::Tab,
        physical_key: Some(Key::Tab),
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

fn rust_file_with_ghost(text: &str, caret: Pos, ghost: &str) -> OpenFile {
    let mut buf = Buffer::from_text(Some(PathBuf::from("src/main.rs")), text);
    buf.set_cursor(caret, false);
    let caret = Caret::of(&buf);
    let mut file = OpenFile::new(buf);
    file.view.ghost.show(ghost, caret);
    file.view.want_focus = true;
    file
}

#[test]
fn snippet_prefix_tab_beats_ghost_text_accept() {
    let ctx = context();
    let size = vec2(900.0, 400.0);
    // Typed "fn" matches the Rust `fn` snippet; a ghost suggestion is showing.
    let mut file = rust_file_with_ghost("fn", Pos::new(0, 2), " XYZ");
    press(&ctx, size, &mut file, Vec::new());
    press(&ctx, size, &mut file, vec![tab_event()]);
    let text = file.buffer.text();
    assert!(
        text.starts_with("fn "),
        "Tab expands the snippet, not the ghost: {text:?}"
    );
    assert!(
        !text.contains("XYZ"),
        "ghost text was not accepted: {text:?}"
    );
    assert!(file.view.snippet.is_some(), "snippet session is live");
}

#[test]
fn live_snippet_tab_advances_stop_before_ghost_accept() {
    let ctx = context();
    let size = vec2(900.0, 400.0);
    let snippet = oxicode::snippets::builtin(oxicode::lang::Lang::Rust)
        .into_iter()
        .find(|s| s.prefix == "if")
        .expect("if snippet");
    let mut buf = Buffer::from_text(Some(PathBuf::from("src/main.rs")), "if");
    buf.set_cursor(Pos::new(0, 2), false);
    let mut file = OpenFile::new(buf);
    file.view.want_focus = true;
    file.view.insert_snippet(&mut file.buffer, &snippet);
    // Put a ghost suggestion on the first stop.
    let caret = Caret::of(&file.buffer);
    file.view.ghost.show(" // ghost", caret);
    press(&ctx, size, &mut file, Vec::new());
    press(&ctx, size, &mut file, vec![tab_event()]);
    let text = file.buffer.text();
    assert!(text.contains("if "), "snippet inserted: {text:?}");
    assert!(
        !text.contains("// ghost"),
        "ghost was accepted instead of advancing the stop: {text:?}"
    );
}

#[test]
fn ghost_tab_accept_still_works_without_a_snippet_match() {
    let ctx = context();
    let size = vec2(900.0, 400.0);
    let mut file = rust_file_with_ghost("let total = ", Pos::new(0, 12), " 1 + 2;");
    press(&ctx, size, &mut file, Vec::new());
    press(&ctx, size, &mut file, vec![tab_event()]);
    assert_eq!(file.buffer.text(), "let total =  1 + 2;");
    assert!(!file.view.ghost.visible());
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
