//! Headless renders for the terminal tab strip, the Run Task picker and the
//! Settings -> Editor & Fonts section, at 1280x720 and 1000x620. Rasterized
//! with the same tiny software renderer the other wave render tests use.

use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use egui::epaint::{Mesh, Primitive};
use egui::{pos2, vec2, Context, RawInput, Rect, TextureId};

use oxicode::agent::types::AgentStatus;
use oxicode::config::Settings;
use oxicode::tasks;
use oxicode::terminal::Terminal;
use oxicode::theme::{self, DARK};
use oxicode::ui::settings_view::{self, Page, Scope, View};
use oxicode::ui::task_palette::{self, TaskPaletteState};
use oxicode::ui::terminal_view::{self, TermTab, TerminalUi};
use oxicode::update::Updater;

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts_for(&ctx, "system");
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
    let dir = std::env::var("OXIC_RENDER_DIR").unwrap_or_else(|_| {
        "C:/Users/Superior/.capy/artifacts/captain-cap-oxi/renders/OXIC-34".into()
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
    // Hairline strokes can land half a pixel outside the rect they outline, and
    // clipped text galleys keep off-window glyphs behind their clip rect.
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

fn stub_tab(title: &str) -> TermTab {
    let cwd = std::env::temp_dir();
    #[cfg(windows)]
    let term = Terminal::spawn_program(&cwd, title, "cmd", &["/C", "exit"]).unwrap();
    #[cfg(not(windows))]
    let term = Terminal::spawn_program(&cwd, title, "/bin/sh", &["-c", "exit"]).unwrap();
    TermTab::new(term)
}

fn sample_tasks() -> Vec<tasks::Task> {
    let root = std::env::temp_dir().join(format!("oxicode-oxic34-render-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
    fs::write(
        root.join("package.json"),
        r#"{ "scripts": { "dev": "vite", "build": "tsc" } }"#,
    )
    .unwrap();
    fs::write(
        root.join("Makefile"),
        "all:\n\techo hi\nclean:\n\trm -rf target\n",
    )
    .unwrap();
    let found = tasks::detect(&root);
    let _ = fs::remove_dir_all(&root);
    found
}

#[test]
fn render_terminal_tabs() {
    for (label, size) in sizes() {
        let mut term = TerminalUi::new(190.0);
        term.push_tab(stub_tab("powershell"));
        term.push_tab(stub_tab("powershell 2"));
        term.push_tab(stub_tab("cargo test"));
        term.select(2);
        let name = format!("terminal-tabs-{label}.png");
        capture(size, &name, |ui| {
            egui::Panel::bottom("terminal-tabs-render")
                .resizable(false)
                .default_size(200.0)
                .min_size(200.0)
                .max_size(200.0)
                .frame(egui::Frame::NONE.fill(DARK.panel))
                .show(ui, |ui| {
                    let _ = terminal_view::show(ui, &mut term, &DARK);
                });
        });
        assert!(term.visible);
    }
}

#[test]
fn render_terminal_tabs_empty_state() {
    for (label, size) in sizes() {
        let mut term = TerminalUi::new(190.0);
        term.visible = true;
        let name = format!("terminal-empty-{label}.png");
        capture(size, &name, |ui| {
            egui::Panel::bottom("terminal-empty-render")
                .resizable(false)
                .default_size(180.0)
                .min_size(180.0)
                .max_size(180.0)
                .frame(egui::Frame::NONE.fill(DARK.panel))
                .show(ui, |ui| {
                    let _ = terminal_view::show(ui, &mut term, &DARK);
                });
        });
    }
}

#[test]
fn render_run_task_palette() {
    let found = sample_tasks();
    assert!(found.len() >= 6, "cargo + npm + make tasks detected");
    for (label, size) in sizes() {
        let mut state = TaskPaletteState {
            open: true,
            tasks: found.clone(),
            ..Default::default()
        };
        let name = format!("run-task-palette-{label}.png");
        capture(size, &name, |ui| {
            let ctx = ui.ctx().clone();
            let _ = task_palette::show(&ctx, &mut state, &DARK);
        });
    }
}

#[test]
fn render_settings_editor_fonts() {
    let update = Updater::new();
    for (label, size) in sizes() {
        let mut settings = Settings::default();
        settings.set_font_family("consolas");
        settings.mono_size = 14.0;
        settings.indent_width = Some(4);
        settings.set_accent(theme::Accent::Violet);
        let mut page = Page::EditorFonts;
        let mut scope = Scope::User;
        let baseline = Settings::default();
        let name = format!("settings-editor-fonts-{label}.png");
        capture(size, &name, |ui| {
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

#[test]
fn font_options_always_offer_the_system_default() {
    let options = theme::mono_font_options();
    assert!(options.iter().any(|(key, _)| *key == "system"));
    assert!(theme::mono_font_installed("system"));
    let mut settings = Settings::default();
    settings.set_font_family("definitely-not-installed");
    assert_eq!(settings.font_family_key(), "definitely-not-installed");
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
