//! Headless PNG renders for the integrated features wave: explorer
//! search/replace preview, git view, outline palette, markdown preview split,
//! settings keyboard shortcuts page, and the three-caret editor. Each surface
//! is captured at 1280x720 and 1000x620 for layout inspection.

use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use egui::epaint::{Mesh, Primitive};
use egui::{pos2, vec2, Align, Context, Layout, RawInput, Rect, TextureId};

use oxicode::agent::types::AgentStatus;
use oxicode::config::Settings;
use oxicode::editor::{Buffer, Pos};
use oxicode::fs_ops::{self, ReplaceOptions, SearchHit};
use oxicode::git::{GitCommit, GitEntry, GitInfo, GitStatus};
use oxicode::theme::{self, DARK};
use oxicode::ui::editor_view::{self, EditorStyle, OpenFile};
use oxicode::ui::explorer::{self, SearchState};
use oxicode::ui::git_view::{self, GitUi};
use oxicode::ui::palette::{self, OutlineSymbol, PaletteMode, PaletteState};
use oxicode::ui::preview_view::{self, PreviewState};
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
    let dir = std::env::var("WAVE_RENDER_DIR").unwrap_or_else(|_| {
        r"C:\Users\Superior\.capy\artifacts\captain-cap-oxi\renders\OXIC-28".into()
    });
    fs::create_dir_all(&dir).expect("create render dir");
    PathBuf::from(dir)
}

/// Runs three frames on a fresh context, rasterizes the tessellated output
/// and writes a PNG.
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

// ---- explorer search & replace -------------------------------------------

#[test]
fn render_explorer_search_replace_preview() {
    let root = std::env::temp_dir().join("oxicode-oxic28-render-explorer");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/main.rs"), "let alpha = 1;\nlet alpha = 2;\n").unwrap();
    fs::write(
        root.join("notes.txt"),
        "alpha one\nalpha two\nalpha three\n",
    )
    .unwrap();
    for (label, size) in sizes() {
        let mut state = SearchState {
            query: "alpha".into(),
            replacement: "beta".into(),
            searched: true,
            replace_open: true,
            results: vec![
                SearchHit {
                    path: root.join("src/main.rs"),
                    rel: "src/main.rs".into(),
                    line: 1,
                    col: 4,
                    len: 5,
                    text: "let alpha = 1;".into(),
                },
                SearchHit {
                    path: root.join("notes.txt"),
                    rel: "notes.txt".into(),
                    line: 1,
                    col: 0,
                    len: 5,
                    text: "alpha one".into(),
                },
            ],
            ..Default::default()
        };
        state.preview = Some(fs_ops::preview_replace(
            &root,
            "alpha",
            "beta",
            ReplaceOptions::default(),
        ));
        let name = format!("explorer-replace-{label}.png");
        capture(size, &name, |ui| {
            egui::Panel::left("explorer-render")
                .default_size(300.0)
                .min_size(300.0)
                .max_size(300.0)
                .frame(egui::Frame::NONE.fill(DARK.bg))
                .show(ui, |ui| {
                    let _ = explorer::show_search(ui, &mut state, Some(&root), &DARK);
                });
        });
    }
    let _ = fs::remove_dir_all(&root);
}

// ---- git view -------------------------------------------------------------

fn sample_git(open_menu: bool) -> GitUi {
    GitUi {
        status: GitStatus {
            branch: "integration/features-wave".into(),
            entries: vec![
                GitEntry {
                    path: "src/git.rs".into(),
                    index: ' ',
                    work: 'M',
                },
                GitEntry {
                    path: "src/ui/git_view.rs".into(),
                    index: 'M',
                    work: ' ',
                },
            ],
            repo: true,
            error: None,
        },
        info: GitInfo {
            branches: vec![
                "integration/features-wave".into(),
                "main".into(),
                "release-0.2".into(),
            ],
            commits: (0..12)
                .map(|i| GitCommit {
                    hash: format!("{:07x}", 0xa1b2c30 + i),
                    subject: format!("Commit {i}: merge features wave seams"),
                    author: "Ada Lovelace".into(),
                    when: format!("{} hours ago", i + 1),
                    parents: Vec::new(),
                    refs: Vec::new(),
                })
                .collect(),
            stashes: Vec::new(),
            upstream: Some("origin/integration/features-wave".into()),
            ahead: 2,
            behind: 1,
            error: None,
        },
        branch_menu_open: open_menu,
        ..Default::default()
    }
}

#[test]
fn render_git_view_branches_and_commits() {
    for (label, size) in sizes() {
        for open in [false, true] {
            let mut state = sample_git(open);
            if open {
                state.new_branch = "new-feature".into();
            }
            let name = format!(
                "git-{}-{label}.png",
                if open { "branches" } else { "panel" }
            );
            capture(size, &name, |ui| {
                egui::Panel::left("git-render")
                    .default_size(276.0)
                    .min_size(276.0)
                    .max_size(276.0)
                    .frame(egui::Frame::NONE.fill(DARK.bg))
                    .show(ui, |ui| {
                        let _ = git_view::show(ui, &mut state, &DARK);
                    });
            });
        }
    }
}

// ---- outline palette -------------------------------------------------------

fn sample_symbols() -> Vec<OutlineSymbol> {
    let lines = [
        "pub struct OxiApp {",
        "    pub open: Vec<OpenFile>,",
        "}",
        "impl OxiApp {",
        "    pub fn new(cc: &CreationContext) -> Self {",
        "    }",
        "    fn handle_shortcuts(&mut self, ctx: &egui::Context) {",
        "    }",
        "    fn toggle_problems(&mut self) {",
        "    }",
        "}",
        "pub fn launch() {}",
    ];
    palette::file_outline_for(Path::new("src/app.rs"), &lines)
}

#[test]
fn render_outline_palette() {
    let symbols = sample_symbols();
    for (label, size) in sizes() {
        let mut state = PaletteState {
            open: true,
            mode: PaletteMode::Symbols,
            query: String::new(),
            selected: 1,
            focus: false,
        };
        let name = format!("outline-palette-{label}.png");
        capture(size, &name, |ui| {
            let _ = palette::show(ui.ctx(), &mut state, &[], &[], &symbols, &[], &DARK);
        });
    }
}

// ---- markdown preview split ------------------------------------------------

const SAMPLE_MD: &str = "# Features Wave Preview\n\nSome **bold** prose and `inline code`.\n\n\
```rust\nfn main() { println!(\"hi\"); }\n```\n\n\
| Feature | Status |\n| --- | --- |\n| Problems | done |\n| Outline | done |\n\n\
- first item\n- second item\n";

#[test]
fn render_markdown_preview_split() {
    for (label, size) in sizes() {
        let mut state = PreviewState::default();
        state.toggle();
        let mut file = OpenFile::new(Buffer::from_text(Some("README.md".into()), SAMPLE_MD));
        let path = Some(Path::new("README.md"));
        let name = format!("markdown-preview-{label}.png");
        capture(size, &name, |ui| {
            let whole = ui.available_rect_before_wrap();
            let split = preview_view::split(whole);
            let mut ed = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(split.editor)
                    .layout(Layout::top_down(Align::Min)),
            );
            let _ = editor_view::show(&mut ed, &mut file, &DARK, &editor_style());
            let text = file.buffer.text();
            let mut right = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(split.preview)
                    .layout(Layout::top_down(Align::Min)),
            );
            let _ = preview_view::show(&mut right, "README.md", path, &text, &DARK);
        });
    }
}

// ---- settings keyboard shortcuts -------------------------------------------

#[test]
fn render_settings_keybindings() {
    let update = Updater::new();
    for (label, size) in sizes() {
        let mut settings = Settings::default();
        let mut page = Page::TextEditor;
        let mut scope = Scope::User;
        let baseline = Settings::default();
        let name = format!("settings-keybindings-{label}.png");
        capture(size, &name, |ui| {
            let _ = settings_view::show(
                ui,
                &mut settings,
                View {
                    status: &AgentStatus::Offline("Kilo Code CLI not found".into()),
                    has_workspace: false,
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
            if page == Page::TextEditor {
                page = Page::Keybindings;
            }
        });
    }
}

// ---- three-caret editor ----------------------------------------------------

#[test]
fn render_three_caret_editor() {
    for (label, size) in sizes() {
        let mut file = OpenFile::new(Buffer::from_text(
            Some(PathBuf::from("multi.rs")),
            "let id = id + id;\nlet other = id;\nlet third = id;\n",
        ));
        {
            let b = &mut file.buffer;
            b.set_cursor(Pos::new(0, 4), false);
            b.select_word();
            assert!(b.add_next_occurrence());
            assert!(b.add_next_occurrence());
        }
        file.view.want_focus = true;
        file.view.find_open = true;
        file.view.find_query = "id".into();
        let name = format!("editor-three-carets-{label}.png");
        capture(size, &name, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = editor_view::show(ui, &mut file, &DARK, &editor_style());
            });
        });
    }
}

// ---- keymap wiring smoke check ---------------------------------------------

#[test]
fn problems_shortcut_is_in_the_keymap() {
    let settings = Settings::default();
    let action = oxicode::keymap::action("problems").expect("problems action is listed");
    assert_eq!(
        oxicode::keymap::chord_text(&settings, action),
        "Ctrl+Shift+M"
    );
    let keys = oxicode::keymap::Keymap::from_settings(&settings);
    let chord = keys.chord("problems").expect("problems binds by default");
    assert!(chord.ctrl && chord.shift && !chord.alt);
    assert!(oxicode::keymap::conflicts(&settings, "problems").is_empty());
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
