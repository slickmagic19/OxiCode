//! Integration QA renders for features wave 2: breadcrumbs, merge-conflict
//! strip, Tests panel + gutter markers, terminal tabs, Settings Editor & Fonts,
//! the Ctrl+Tab switcher and the compare view — each captured at 1280x720 and
//! 1000x620 so the suite can spot layout breakage when all six seams meet.

use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use egui::epaint::{Mesh, Primitive};
use egui::{pos2, vec2, Context, RawInput, Rect, TextureId};

use oxicode::agent::types::AgentStatus;
use oxicode::config::Settings;
use oxicode::editor::{Buffer, Pos};
use oxicode::symbols;
use oxicode::terminal::Terminal;
use oxicode::test_runner::{self, MarkState, Summary};
use oxicode::theme::{self, DARK};
use oxicode::ui::diff_view::{self, CompareState};
use oxicode::ui::editor_view::{self, EditorStyle, OpenFile};
use oxicode::ui::palette::{self, SwitcherState};
use oxicode::ui::settings_view::{self, Page, Scope, View};
use oxicode::ui::terminal_view::{self, TermTab, TerminalUi};
use oxicode::ui::tests_view::{self, TestsView};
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

fn render_dir() -> PathBuf {
    let dir = std::env::var("OXIC35_RENDER_DIR").unwrap_or_else(|_| {
        "C:/Users/Superior/.capy/artifacts/captain-cap-oxi/renders/OXIC-35".into()
    });
    fs::create_dir_all(&dir).expect("create render dir");
    PathBuf::from(dir)
}

/// Runs three frames, checks no shape escapes the window, writes a PNG.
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

const SAMPLE_SRC: &str = "\
pub struct Editor {
    lines: Vec<String>,
}

impl Editor {
    pub fn draw(&self) {
        let total = self.lines.len();
        println!(\"drawing {total} lines\");
    }
}

#[test]
fn draw_counts_lines() {
    assert_eq!(1 + 1, 2);
}
";

#[test]
fn render_breadcrumbs() {
    let path = PathBuf::from("src/ui/editor.rs");
    let lines: Vec<&str> = SAMPLE_SRC.lines().collect();
    let outline = palette::file_outline_for(&path, &lines);
    let enclosing = symbols::enclosing_symbols(&outline, 7);
    assert!(enclosing.iter().any(|s| s.name == "draw"));
    let mut crumbs: Vec<(String, Option<usize>)> = vec![
        ("src".into(), None),
        ("ui".into(), None),
        ("editor.rs".into(), None),
    ];
    for sym in enclosing {
        crumbs.push((sym.name, Some(sym.line)));
    }
    for (label, size) in sizes() {
        let mut file = OpenFile::new(Buffer::from_text(Some(path.clone()), SAMPLE_SRC));
        file.buffer.set_cursor(Pos::new(6, 8), false);
        let name = format!("breadcrumbs-{label}.png");
        capture(size, &name, |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(DARK.bg))
                .show(ui, |ui| {
                    let _ = palette::breadcrumb_bar(ui, &crumbs, &DARK);
                    let _ = editor_view::show(ui, &mut file, &DARK, &editor_style());
                });
        });
    }
}

#[test]
fn render_conflict_strip() {
    let text = "fn main() {\n\
<<<<<<< HEAD\n\
    println!(\"ours\");\n\
=======\n\
    println!(\"theirs\");\n\
>>>>>>> feature\n\
}\n";
    for (label, size) in sizes() {
        let mut file = OpenFile::new(Buffer::from_text(
            Some(PathBuf::from("conflict.rs")),
            text,
        ));
        let name = format!("conflict-strip-{label}.png");
        capture(size, &name, |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(DARK.bg))
                .show(ui, |ui| {
                    editor_view::conflict_strip(ui, &mut file, &DARK);
                    let _ = editor_view::show(ui, &mut file, &DARK, &editor_style());
                });
        });
        assert_eq!(file.view.conflict_count(&file.buffer), 1);
    }
}

#[test]
fn render_tests_panel_and_gutter() {
    let root = std::env::temp_dir().join(format!("oxicode-ox35-render-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let file_path = root.join("tests/math.rs");
    fs::create_dir_all(file_path.parent().unwrap()).unwrap();
    fs::write(&file_path, SAMPLE_SRC).unwrap();
    test_runner::clear_marks(&file_path);
    test_runner::set_mark(&file_path, 16, MarkState::Passed);
    test_runner::set_mark(&file_path, 10, MarkState::Running);
    test_runner::set_mark(&file_path, 22, MarkState::Failed);
    let output: Vec<String> = [
        "   Compiling demo v0.1.0",
        "    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.42s",
        "     Running tests/math.rs",
        "running 3 tests",
        "test draw_counts_lines ... ok",
        "test parses_options ... FAILED",
        "test streams_events ... ok",
        "test result: FAILED. 2 passed; 1 failed; 0 ignored",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    for (label, size) in sizes() {
        let mut file = OpenFile::new(Buffer::from_text(Some(file_path.clone()), SAMPLE_SRC));
        file.buffer.set_cursor(Pos::new(17, 8), false);
        let name = format!("tests-panel-gutter-{label}.png");
        capture(size, &name, |ui| {
            let view = TestsView {
                label: "draw_counts_lines",
                command: "cargo test draw_counts_lines -- --nocapture",
                running: false,
                stopped: false,
                success: Some(false),
                exit_code: Some(101),
                summary: Summary {
                    passed: 2,
                    failed: 1,
                    ignored: 0,
                },
                output: &output,
            };
            egui::Panel::bottom("tests-render")
                .resizable(false)
                .default_size(220.0)
                .min_size(220.0)
                .max_size(220.0)
                .frame(
                    egui::Frame::new()
                        .fill(DARK.panel)
                        .inner_margin(egui::Margin::ZERO),
                )
                .show(ui, |ui| {
                    let _ = tests_view::show(ui, &view, &DARK);
                });
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(DARK.bg))
                .show(ui, |ui| {
                    let _ = editor_view::show(ui, &mut file, &DARK, &editor_style());
                });
        });
    }
    test_runner::clear_marks(&file_path);
    let _ = fs::remove_dir_all(&root);
}

fn stub_tab(title: &str) -> TermTab {
    let cwd = std::env::temp_dir();
    #[cfg(windows)]
    let term = Terminal::spawn_program(&cwd, title, "cmd", &["/C", "exit"]).unwrap();
    #[cfg(not(windows))]
    let term = Terminal::spawn_program(&cwd, title, "/bin/sh", &["-c", "exit"]).unwrap();
    TermTab::new(term)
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
fn render_ctrl_tab_switcher() {
    for (label, size) in sizes() {
        let state = SwitcherState {
            open: true,
            order: vec![
                "src/app.rs".to_string(),
                "src/test_runner.rs".to_string(),
                "README.md".to_string(),
            ],
            selected: 1,
        };
        let mut file = OpenFile::new(Buffer::from_text(
            Some(PathBuf::from("src/app.rs")),
            SAMPLE_SRC,
        ));
        let name = format!("ctrl-tab-switcher-{label}.png");
        capture(size, &name, |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(DARK.bg))
                .show(ui, |ui| {
                    let _ = editor_view::show(ui, &mut file, &DARK, &editor_style());
                });
            let ctx = ui.ctx().clone();
            palette::show_switcher(&ctx, &state, &DARK);
        });
    }
}

#[test]
fn render_compare_view() {
    for (label, size) in sizes() {
        let mut state = CompareState::build(
            "src/a.rs",
            "src/b.rs",
            "fn a() {}\nlet x = 1;\n",
            "fn a() {}\nlet x = 2;\nlet y = 3;\n",
        );
        let name = format!("compare-view-{label}.png");
        capture(size, &name, |ui| {
            let ctx = ui.ctx().clone();
            diff_view::show(&ctx, &mut state, &DARK);
        });
    }
}

#[test]
fn settings_editor_fonts_has_no_duplicate_widget_ids() {
    let update = Updater::new();
    let ctx = context();
    let mut settings = Settings::default();
    settings.set_font_family("consolas");
    settings.mono_size = 14.0;
    let mut page = Page::EditorFonts;
    let mut scope = Scope::User;
    let baseline = Settings::default();
    let size = vec2(1000.0, 620.0);
    let mut frame = ctx.run_ui(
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
    frame.textures_delta.clear();
    let mut texts = Vec::new();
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
    for cs in &frame.shapes {
        walk(&cs.shape, &mut texts);
    }
    assert!(
        !texts.iter().any(|t| t.contains("use of widget ID")),
        "duplicate widget ids painted: {texts:?}"
    );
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
