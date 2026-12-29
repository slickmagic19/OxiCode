//! Wave 5 terminal seam renders: the terminal docked to the right of the
//! editor with command decorations, a tracked cwd and split panes, at
//! 1280x720 and 1000x620.

use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use egui::epaint::{Mesh, Primitive};
use egui::{pos2, vec2, Context, RawInput, Rect, TextureId};

use oxicode::terminal::{CommandStatus, Terminal};
use oxicode::theme::{self, DARK};
use oxicode::ui::terminal_view::{self, SplitPane, TermTab, TerminalUi};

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
        "C:/Users/Superior/.capy/artifacts/captain-cap-oxi/renders/W5-7".into()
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

fn stub_term(title: &str) -> Terminal {
    let cwd = std::env::temp_dir();
    #[cfg(windows)]
    let term = Terminal::spawn_program(&cwd, title, "cmd", &["/C", "exit"]);
    #[cfg(not(windows))]
    let term = Terminal::spawn_program(&cwd, title, "/bin/sh", &["-c", "exit"]);
    term.expect("stub process starts")
}

fn stub_tab(title: &str) -> TermTab {
    TermTab::new(stub_term(title))
}

/// A terminal pane with two finished commands (one failing, one passing), a
/// running command (grey dot) and a shell hook cwd.
fn decorated_ui() -> TerminalUi {
    let mut ui = TerminalUi::new(190.0);
    ui.visible = true;
    ui.dock_right = true;
    ui.width = 420.0;
    ui.integration = true;
    ui.push_tab(TermTab::new(stub_term("powershell")));
    let term = &mut ui.tabs[0].term;
    term.run("cargo test");
    term.inject_output(
        "   Compiling oxicode v0.1.27\nrunning 14 tests\ntest result: FAILED. 13 passed; 1 failed\n",
    );
    term.record_exit(101);
    term.run("echo build ok");
    term.inject_output("build ok\n");
    term.record_exit(0);
    term.run("git status");
    term.inject_output("On branch main\nnothing to commit, working tree clean\n");
    term.set_tracked_cwd("C:\\work\\oxicode");
    ui
}

fn render_docked(size: egui::Vec2, name: &str, term: &mut TerminalUi, split: bool) {
    capture(size, name, |ui| {
        let width = 420.0;
        egui::Panel::right("terminal-right-render")
            .resizable(false)
            .default_size(width)
            .min_size(width)
            .max_size(width)
            .frame(egui::Frame::NONE.fill(DARK.panel))
            .show(ui, |ui| {
                let _ = terminal_view::show(ui, term, &DARK);
            });
        let rest = ui.available_rect_before_wrap();
        ui.painter().rect_filled(rest, 0.0, DARK.bg);
        ui.painter().text(
            pos2(rest.left() + 24.0, rest.top() + 24.0),
            egui::Align2::LEFT_TOP,
            if split {
                "src/main.rs — editor (terminal docked right, split)"
            } else {
                "src/main.rs — editor (terminal docked right)"
            },
            theme::ui_font(13.0),
            DARK.text_dim,
        );
    });
}

#[test]
fn render_right_docked_terminal_with_decorations() {
    for (label, size) in sizes() {
        let mut term = decorated_ui();
        let name = format!("terminal-right-docked-{label}.png");
        render_docked(size, &name, &mut term, false);
        let (_, text) = term.tabs[0].term.snapshot();
        let analysis = term.tabs[0].term.analyze_output(&text);
        assert_eq!(analysis.decorations.len(), 3, "three commands decorated");
        assert_eq!(analysis.decorations[0].status, CommandStatus::Failure);
        assert_eq!(analysis.decorations[1].status, CommandStatus::Success);
        assert_eq!(analysis.decorations[2].status, CommandStatus::Unknown);
        assert_eq!(analysis.cwd.as_deref(), Some("C:\\work\\oxicode"));
        assert!(term.tabs[0].title().starts_with("powershell"));
    }
}

#[test]
fn render_right_docked_terminal_split_panes() {
    for (label, size) in sizes() {
        let mut term = decorated_ui();
        let mut right_term = stub_tab("powershell 2");
        right_term
            .term
            .inject_output("PS C:\\work> npm run dev\n  vite ready in 320 ms\nPS C:\\work> ");
        term.split = Some(SplitPane::new(vec![right_term]));
        term.focus_pane(1);
        let name = format!("terminal-right-split-{label}.png");
        render_docked(size, &name, &mut term, true);
        assert!(term.split_open());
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
