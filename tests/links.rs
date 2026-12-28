//! Clickable links: headless click tests for terminal output and markdown
//! prose, plus software-rendered snapshots at 1280x720 and 1000x620.

use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use egui::epaint::{Mesh, Primitive};
use egui::{
    pos2, vec2, Context, Event, FullOutput, PointerButton, Pos2, RawInput, Rect, Shape, TextureId,
    Vec2,
};

use oxicode::links::{self, LinkAction, LinkTarget};
use oxicode::terminal::Terminal;
use oxicode::theme::{self, DARK};
use oxicode::ui::markdown;
use oxicode::ui::terminal_view::{self, TermTab, TerminalUi};

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts_for(&ctx, "system");
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn raw_input(size: Vec2, events: Vec<Event>) -> RawInput {
    RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
        events,
        focused: true,
        ..Default::default()
    }
}

fn click_events(at: Pos2) -> Vec<Event> {
    vec![
        Event::PointerMoved(at),
        Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
    ]
}

fn stub_tab() -> TermTab {
    let cwd = std::env::temp_dir();
    #[cfg(windows)]
    let term = Terminal::spawn_program(&cwd, "shell", "cmd", &["/C", "exit"]).unwrap();
    #[cfg(not(windows))]
    let term = Terminal::spawn_program(&cwd, "shell", "/bin/sh", &["-c", "exit"]).unwrap();
    TermTab::new(term)
}

fn render_terminal(
    ctx: &Context,
    term: &mut TerminalUi,
    size: Vec2,
    events: Vec<Event>,
) -> (FullOutput, Option<LinkTarget>) {
    let mut clicked = None;
    let mut out = ctx.run_ui(raw_input(size, events), |ui| {
        clicked = terminal_view::show(ui, term, &DARK).open_link;
    });
    out.textures_delta.clear();
    (out, clicked)
}

/// Screen position of the first laid-out link whose target matches `wanted`.
fn link_point(out: &FullOutput, wanted: &LinkTarget) -> Option<Pos2> {
    for clipped in &out.shapes {
        if let Shape::Text(text) = &clipped.shape {
            let links = links::detect_chars(text.galley.text());
            if links.is_empty() {
                continue;
            }
            let rects = links::link_rects(&text.galley, text.pos, &links);
            for (i, link) in links.iter().enumerate() {
                if &link.target == wanted {
                    if let Some(rect) = rects[i].first() {
                        return Some(rect.center());
                    }
                }
            }
        }
    }
    None
}

fn file(path: &str, line: Option<usize>, col: Option<usize>) -> LinkTarget {
    LinkTarget::File {
        path: path.to_string(),
        line,
        col,
    }
}

#[test]
fn clicking_terminal_file_link_emits_open_at_line() {
    let ctx = context();
    let size = vec2(1280.0, 720.0);
    let mut term = TerminalUi::new(200.0);
    term.push_tab(stub_tab());
    term.tabs[0]
        .term
        .inject_output("running tests\nfail at src/main.rs:42:7 here\nok\n");
    let (out, clicked) = render_terminal(&ctx, &mut term, size, Vec::new());
    assert!(clicked.is_none(), "no click yet");
    let wanted = file("src/main.rs", Some(42), Some(7));
    let at = link_point(&out, &wanted).expect("file link is laid out");
    let (_, clicked) = render_terminal(&ctx, &mut term, size, click_events(at));
    assert_eq!(clicked, Some(wanted.clone()));
    let dir = std::env::temp_dir();
    match links::resolve_target(&clicked.unwrap(), &[dir.as_path()]) {
        LinkAction::OpenFile { path, line, col } => {
            assert!(path.ends_with(Path::new("src").join("main.rs")));
            assert_eq!(line, Some(42));
            assert_eq!(col, Some(7));
        }
        other => panic!("expected editor open, got {other:?}"),
    }
}

#[test]
fn clicking_terminal_url_link_emits_browser_open() {
    let ctx = context();
    let size = vec2(1280.0, 720.0);
    let mut term = TerminalUi::new(200.0);
    term.push_tab(stub_tab());
    term.tabs[0]
        .term
        .inject_output("docs: https://example.com/guide?q=1.\n");
    let (out, _) = render_terminal(&ctx, &mut term, size, Vec::new());
    let wanted = LinkTarget::Url("https://example.com/guide?q=1".into());
    let at = link_point(&out, &wanted).expect("url link is laid out");
    let (_, clicked) = render_terminal(&ctx, &mut term, size, click_events(at));
    assert_eq!(clicked, Some(wanted));
    match links::resolve_target(&clicked.unwrap(), &[]) {
        LinkAction::OpenUrl(url) => assert_eq!(url, "https://example.com/guide?q=1"),
        other => panic!("expected browser open, got {other:?}"),
    }
}

fn render_markdown(
    ctx: &Context,
    text: &str,
    size: Vec2,
    events: Vec<Event>,
) -> (FullOutput, Option<LinkTarget>) {
    let mut hit = None;
    let mut out = ctx.run_ui(raw_input(size, events), |ui| {
        ui.allocate_ui_with_layout(
            vec2(size.x - 40.0, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(size.x - 40.0);
                hit = markdown::render(ui, text, &DARK, 13.0, size.x - 60.0);
            },
        );
    });
    out.textures_delta.clear();
    (out, hit)
}

#[test]
fn clicking_markdown_prose_file_link_emits_open_at_line() {
    let ctx = context();
    let size = vec2(900.0, 400.0);
    let prose = "I changed `src/app.rs:120` and the docs at https://example.com/x are live.";
    let (out, hit) = render_markdown(&ctx, prose, size, Vec::new());
    assert!(hit.is_none());
    let wanted = file("src/app.rs", Some(120), None);
    let at = link_point(&out, &wanted).expect("file ref in prose is laid out");
    let (_, hit) = render_markdown(&ctx, prose, size, click_events(at));
    assert_eq!(hit, Some(wanted));
}

#[test]
fn clicking_markdown_prose_url_emits_browser_open() {
    let ctx = context();
    let size = vec2(900.0, 400.0);
    let prose = "Read https://example.com/x for more.";
    let (out, _) = render_markdown(&ctx, prose, size, Vec::new());
    let wanted = LinkTarget::Url("https://example.com/x".into());
    let at = link_point(&out, &wanted).expect("url in prose is laid out");
    let (_, hit) = render_markdown(&ctx, prose, size, click_events(at));
    assert_eq!(hit, Some(wanted));
}

fn sizes() -> [(&'static str, Vec2); 2] {
    [
        ("1280x720", vec2(1280.0, 720.0)),
        ("1000x620", vec2(1000.0, 620.0)),
    ]
}

fn render_dir() -> PathBuf {
    let dir = std::env::var("OXIC_RENDER_DIR").unwrap_or_else(|_| {
        "C:/Users/Superior/.capy/artifacts/captain-cap-oxi/renders/OXIC-38".into()
    });
    fs::create_dir_all(&dir).expect("create render dir");
    PathBuf::from(dir)
}

/// Three frames, overflow check, and a PNG snapshot.
fn capture(size: Vec2, name: &str, mut build: impl FnMut(&mut egui::Ui)) {
    let ctx = context();
    let mut textures = TexMap::new();
    let mut shapes = Vec::new();
    for _ in 0..3 {
        let mut out = ctx.run_ui(raw_input(size, Vec::new()), |ui| build(ui));
        apply_deltas(&mut textures, &out.textures_delta);
        out.textures_delta.clear();
        shapes = out.shapes;
    }
    assert!(!shapes.is_empty(), "{name}: nothing painted");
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

fn escaping_ui(ui: &mut egui::Ui) {
    const OUTPUT: &str = "PS C:\\Users\\me\\project> cargo test\n\
error at src/main.rs:42:7: assertion failed\n\
see also C:\\Users\\me\\project\\src\\lib.rs:10:3\n\
open https://example.com/docs/getting-started for details\n\
./foo/bar.ts:5:1 warning\n";
    let mut term = TerminalUi::new(200.0);
    term.push_tab(stub_tab());
    term.tabs[0].term.inject_output(OUTPUT);
    egui::Panel::bottom("links-terminal-render")
        .resizable(false)
        .default_size(200.0)
        .min_size(200.0)
        .max_size(200.0)
        .frame(egui::Frame::NONE.fill(DARK.panel))
        .show(ui, |ui| {
            let _ = terminal_view::show(ui, &mut term, &DARK);
        });
}

fn agent_prose_ui(ui: &mut egui::Ui) {
    const PROSE: &str = "I updated `src/app.rs:120` to accept both links.\n\n\
- See https://example.com/guide and [docs](https://example.com/docs).\n\
- Failure path is `C:\\Users\\me\\project\\src\\lib.rs:10:3`.\n";
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(DARK.panel))
        .show(ui, |ui| {
            ui.add_space(16.0);
            let w = (ui.available_width() - 80.0).max(200.0);
            ui.horizontal(|ui| {
                ui.add_space(24.0);
                ui.allocate_ui_with_layout(
                    vec2(w, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(w);
                        let _ = markdown::render(ui, PROSE, &DARK, 13.0, w);
                        ui.add_space(12.0);
                        let base = egui::TextFormat {
                            font_id: theme::mono_font(10.5),
                            color: DARK.text_faint,
                            ..Default::default()
                        };
                        let (job, _) = links::linkified_job(
                            "step output: src/ui/terminal_view.rs:61:9 https://example.com/ref",
                            base,
                            DARK.accent,
                            w,
                        );
                        let galley = ui.painter().layout_job(job);
                        ui.add(egui::Label::new(galley).selectable(true));
                    },
                );
            });
        });
}

#[test]
fn render_terminal_links_at_both_sizes() {
    for (label, size) in sizes() {
        capture(size, &format!("terminal-links-{label}.png"), escaping_ui);
    }
    for (label, size) in sizes() {
        capture(size, &format!("agent-links-{label}.png"), agent_prose_ui);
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
