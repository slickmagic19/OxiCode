//! Wave 5 seam 8: task output problem matchers, merge/replace semantics,
//! summary footer and renders.

use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use egui::epaint::{Mesh, Primitive};
use egui::{pos2, vec2, Context, RawInput, Rect, TextureId};

use oxicode::diagnostics::{merge_problems, Diagnostic, Severity};
use oxicode::problem_matcher::{scan_output, summary_line, tool_tag};
use oxicode::terminal::Terminal;
use oxicode::theme::{self, DARK};
use oxicode::ui::problems_view;
use oxicode::ui::terminal_view::{self, TaskState, TermTab, TerminalUi};

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn render_dir() -> PathBuf {
    let dir = std::env::var("OXIC_RENDER_DIR").unwrap_or_else(|_| {
        "C:/Users/Superior/.capy/artifacts/captain-cap-oxi/renders/OXIC-64".into()
    });
    fs::create_dir_all(&dir).expect("create render dir");
    PathBuf::from(dir)
}

fn task_terminal() -> (TerminalUi, Vec<Diagnostic>) {
    let cwd = std::env::temp_dir();
    #[cfg(windows)]
    let term = Terminal::spawn_program(&cwd, "npm run build", "cmd", &["/C", "exit"]).unwrap();
    #[cfg(not(windows))]
    let term = Terminal::spawn_program(&cwd, "npm run build", "/bin/sh", &["-c", "exit"]).unwrap();
    let mut tab = TermTab::new(term);
    tab.term.inject_output(
        "src/app.ts(7,3): error TS2322: Type 'string' is not assignable to type 'number'.\n\
         src/lib.ts(1,1): warning TS6133: 'x' is declared but its value is never read.\n",
    );
    let state = TaskState::new("npm run build", "tsc", &cwd);
    tab.task = Some(state);
    let mut ui = TerminalUi::new(190.0);
    ui.push_tab(tab);
    for _ in 0..100 {
        ui.poll_tasks();
        if ui.tabs[0].task.as_ref().is_some_and(|t| t.finished) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    ui.poll_tasks();
    assert!(ui.tabs[0].task.as_ref().unwrap().finished, "task finished");
    let problems = ui.task_problems();
    (ui, problems)
}

#[test]
fn scanned_problems_merge_with_checker_entries() {
    let ws = Path::new("/ws");
    let checker = vec![Diagnostic {
        path: ws.join("src/app.ts"),
        line: 7,
        col: 3,
        severity: Severity::Error,
        message: "Type 'string' is not assignable to type 'number'.".into(),
        source: None,
    }];
    let scan = scan_output(
        "src/app.ts(7,3): error TS2322: Type 'string' is not assignable to type 'number'.\nsrc/lib.ts(1,1): warning TS6133: 'x' is declared but its value is never read.\n",
        "tsc",
        ws,
    );
    let merged = merge_problems([checker.clone(), scan.diagnostics.clone()]);
    assert_eq!(
        merged.len(),
        3,
        "checker entry stays alongside tagged tsc entries"
    );
    assert!(merged.iter().any(|d| d.source.as_deref() == Some("tsc")));
    assert!(merged.iter().any(|d| d.source.is_none()));
    assert_eq!(merged.iter().filter(|d| d.is_error()).count(), 2);
    assert_eq!(merged.iter().filter(|d| !d.is_error()).count(), 1);
    let same_source = merge_problems([scan.diagnostics.clone(), scan.diagnostics.clone()]);
    assert_eq!(same_source.len(), 2, "exact duplicates collapse");
}

#[test]
fn a_new_task_run_replaces_only_that_tasks_problems() {
    let ws = Path::new("/ws");
    let checker = vec![Diagnostic {
        path: ws.join("src/main.rs"),
        line: 1,
        col: 1,
        severity: Severity::Warning,
        message: "checker problem".into(),
        source: None,
    }];
    let first = scan_output("src/a.rs:2:3: error: first\n", "rustc", ws);
    assert_eq!(first.errors, 1);
    let merged_first = merge_problems([checker.clone(), first.diagnostics]);
    assert_eq!(merged_first.len(), 2);

    let second = scan_output("src/b.rs:4:5: error: second\n", "rustc", ws);
    let merged_second = merge_problems([checker.clone(), second.diagnostics]);
    assert_eq!(merged_second.len(), 2);
    assert!(merged_second
        .iter()
        .any(|d| d.message == "second" && d.path == ws.join("src/b.rs")));
    assert!(!merged_second.iter().any(|d| d.message == "first"));
    assert!(merged_second.iter().any(|d| d.message == "checker problem"));
}

#[test]
fn tool_tag_and_summary_line_are_formatted_for_the_footer() {
    assert_eq!(tool_tag("npm run build", "tsc"), "tsc");
    assert_eq!(tool_tag("Serve", "npm run dev"), "Serve");
    assert_eq!(
        summary_line(Some(0), 0, 2),
        "exit 0 · 0 errors · 2 warnings"
    );
    assert_eq!(summary_line(Some(1), 1, 0), "exit 1 · 1 error · 0 warnings");
}

#[test]
fn terminal_footer_renders_and_reports_show_in_problems_click() {
    let (mut term, problems) = task_terminal();
    assert_eq!(problems.len(), 2);
    let size = vec2(1280.0, 720.0);
    let footer = Rect::from_min_max(pos2(0.0, 720.0 - 26.0), pos2(1280.0, 720.0));
    let at = terminal_view::footer_button_rect(footer).center();
    let ctx = context();
    let mut outcome = None;
    let mut last = None;
    for pass in 0..3 {
        let events = if pass >= 1 {
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        } else {
            Vec::new()
        };
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            outcome = Some(terminal_view::show(ui, &mut term, &DARK));
        });
        out.textures_delta.clear();
        last = Some(out);
    }
    let out = last.expect("frame");
    assert!(!out.shapes.is_empty());
    let bounds = Rect::from_min_size(pos2(0.0, 0.0), size);
    for shape in &out.shapes {
        let paint = shape.shape.visual_bounding_rect();
        let visible = paint.intersect(shape.clip_rect);
        if !visible.is_positive() {
            continue;
        }
        assert!(
            bounds.expand(8.0).contains_rect(visible),
            "shape outside window: {visible:?}"
        );
    }
    assert!(
        outcome.expect("outcome").show_problems,
        "clicking Show in Problems reports show_problems"
    );
}

// ---- renders ---------------------------------------------------------------

fn frame_and_png(size: egui::Vec2, name: &str, mut build: impl FnMut(&mut egui::Ui)) {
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

#[test]
fn render_task_footer_and_problems_at_1280x720() {
    let (mut term, problems) = task_terminal();
    let size = vec2(1280.0, 720.0);
    frame_and_png(size, "task-footer-problems-1280x720.png", |ui| {
        let _ = terminal_view::show(ui, &mut term, &DARK);
    });
    let ws = PathBuf::from("/ws");
    frame_and_png(size, "task-problems-panel-1280x720.png", |ui| {
        let _ = problems_view::show(ui, &problems, false, Some(&ws), &DARK);
    });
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
