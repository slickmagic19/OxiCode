//! Headless PNG renders and layout checks for the Debug panel (breakpoints,
//! call stack, variables, watch, console and toolbar) and the editor's
//! breakpoint dots / execution line, at 1280x720 and 1000x620.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use egui::epaint::{Mesh, Primitive, Shape};
use egui::{pos2, vec2, Context, RawInput, Rect, TextureId};

use oxicode::dap::{
    Breakpoint, ConsoleKind, ConsoleLine, DebugStatus, Scope, StackFrame, ThreadInfo, Variable,
};
use oxicode::theme::{self, DARK};
use oxicode::ui::debug_view::{self, DebugUi, DebugView};
use oxicode::ui::editor_view::{self, EditorStyle, OpenFile};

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
    let dir = std::env::var("OXIC53_RENDER_DIR").unwrap_or_else(|_| {
        r"C:\Users\Superior\.capy\artifacts\captain-cap-oxi\renders\OXIC-53".into()
    });
    fs::create_dir_all(&dir).expect("create render dir");
    PathBuf::from(dir)
}

struct Captured {
    output: egui::FullOutput,
}

/// Runs three frames, tessellates, checks that no vertex escapes the window
/// and writes a PNG.
fn capture(size: egui::Vec2, name: &str, mut build: impl FnMut(&mut egui::Ui)) -> Captured {
    let ctx = context();
    let mut textures = TexMap::new();
    let mut shapes = Vec::new();
    let mut last = None;
    for _ in 0..3 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| build(ui));
        apply_deltas(&mut textures, &out.textures_delta);
        out.textures_delta.clear();
        shapes = out.shapes.clone();
        last = Some(out);
    }
    let prims = ctx.tessellate(shapes, 1.0);
    for prim in &prims {
        if let Primitive::Mesh(mesh) = &prim.primitive {
            for v in &mesh.vertices {
                assert!(
                    v.pos.x >= -1.0
                        && v.pos.x <= size.x + 1.0
                        && v.pos.y >= -1.0
                        && v.pos.y <= size.y + 1.0,
                    "{name}: shape vertex {:?} escaped the {size:?} window",
                    v.pos
                );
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
    Captured {
        output: last.expect("frames"),
    }
}

fn texts(output: &egui::FullOutput) -> Vec<String> {
    output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect()
}

struct StubState {
    breakpoints: Vec<Breakpoint>,
    threads: Vec<ThreadInfo>,
    frames: Vec<StackFrame>,
    scopes: Vec<Scope>,
    variables: HashMap<i64, Vec<Variable>>,
    watch: Vec<(String, String)>,
    console: Vec<ConsoleLine>,
    ui: DebugUi,
}

fn stub_state() -> StubState {
    let src = PathBuf::from("C:/ws/src/main.py");
    let lib = PathBuf::from("C:/ws/src/util.py");
    let breakpoints = vec![
        Breakpoint {
            path: src.clone(),
            line: 4,
            enabled: true,
            verified: Some(true),
            message: None,
            id: Some(1),
        },
        Breakpoint {
            path: lib.clone(),
            line: 11,
            enabled: false,
            verified: None,
            message: None,
            id: None,
        },
        Breakpoint {
            path: lib,
            line: 3,
            enabled: true,
            verified: Some(false),
            message: Some("unbound".into()),
            id: Some(2),
        },
    ];
    let threads = vec![
        ThreadInfo {
            id: 1,
            name: "main".into(),
        },
        ThreadInfo {
            id: 2,
            name: "worker".into(),
        },
    ];
    let frames = vec![
        StackFrame {
            id: 10,
            name: "main".into(),
            path: Some(src.clone()),
            line: 5,
            column: 1,
        },
        StackFrame {
            id: 11,
            name: "solve".into(),
            path: Some(PathBuf::from("C:/ws/src/util.py")),
            line: 12,
            column: 5,
        },
        StackFrame {
            id: 12,
            name: "run".into(),
            path: None,
            line: 1,
            column: 1,
        },
    ];
    let scopes = vec![
        Scope {
            name: "Locals".into(),
            variables_reference: 100,
            expensive: false,
        },
        Scope {
            name: "Globals".into(),
            variables_reference: 101,
            expensive: true,
        },
    ];
    let mut variables: HashMap<i64, Vec<Variable>> = HashMap::new();
    variables.insert(
        100,
        vec![
            Variable {
                name: "x".into(),
                value: "42".into(),
                kind: Some("int".into()),
                variables_reference: 0,
            },
            Variable {
                name: "items".into(),
                value: "Vec (3)".into(),
                kind: Some("Vec".into()),
                variables_reference: 200,
            },
        ],
    );
    variables.insert(
        200,
        vec![
            Variable {
                name: "[0]".into(),
                value: "\"alpha\"".into(),
                kind: None,
                variables_reference: 0,
            },
            Variable {
                name: "[1]".into(),
                value: "\"beta\"".into(),
                kind: None,
                variables_reference: 0,
            },
        ],
    );
    let watch = vec![
        ("x".to_string(), "42".to_string()),
        ("items.len()".to_string(), "3".to_string()),
    ];
    let console = vec![
        ConsoleLine {
            kind: ConsoleKind::Output,
            text: "starting demo".into(),
        },
        ConsoleLine {
            kind: ConsoleKind::Input,
            text: "> x".into(),
        },
        ConsoleLine {
            kind: ConsoleKind::Output,
            text: "x = 42".into(),
        },
        ConsoleLine {
            kind: ConsoleKind::Error,
            text: "stderr: warning".into(),
        },
    ];
    let mut ui = DebugUi::default();
    ui.expanded.insert(100);
    ui.expanded.insert(200);
    ui.watch_input = String::new();
    ui.console_input = String::new();
    StubState {
        breakpoints,
        threads,
        frames,
        scopes,
        variables,
        watch,
        console,
        ui,
    }
}

const PANEL_H: f32 = 320.0;

fn panel_build<'a>(
    ui: &mut egui::Ui,
    size: egui::Vec2,
    state: &'a mut StubState,
    status: DebugStatus,
    message: Option<&'a str>,
) -> Option<debug_view::DebugOutput> {
    let mut outcome = None;
    egui::Panel::bottom("debug-render-panel")
        .resizable(false)
        .default_size(PANEL_H)
        .min_size(PANEL_H)
        .max_size(PANEL_H)
        .frame(
            egui::Frame::new()
                .fill(DARK.panel)
                .inner_margin(egui::Margin::ZERO),
        )
        .show(ui, |ui| {
            let view = DebugView {
                status,
                stopped_reason: Some("breakpoint"),
                engine: Some("debugpy"),
                breakpoints: &state.breakpoints,
                threads: &state.threads,
                frames: &state.frames,
                scopes: &state.scopes,
                variables: &state.variables,
                watch: &state.watch,
                console: &state.console,
                message,
                selected_frame: Some(10),
            };
            outcome = Some(debug_view::show(ui, &view, &mut state.ui, &DARK));
        });
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(DARK.bg))
        .show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(size.y * 0.18);
                ui.label(
                    egui::RichText::new("OxiCode · Debug")
                        .size(13.0)
                        .color(DARK.text_dim),
                );
            });
        });
    outcome
}

#[test]
fn debug_panel_renders_stub_session_at_both_sizes() {
    for (label, size) in sizes() {
        let mut state = stub_state();
        let mut outcome = None;
        let captured = capture(size, &format!("debug-panel-full-{label}.png"), |ui| {
            outcome = panel_build(ui, size, &mut state, DebugStatus::Stopped, None);
        });
        assert!(outcome.is_some());
        let out = outcome.unwrap();
        assert_eq!(out, debug_view::DebugOutput::default());
        assert!(!captured.output.shapes.is_empty());
        let painted = texts(&captured.output);
        for needle in [
            "DEBUG",
            "paused · breakpoint",
            "debugpy",
            "BREAKPOINTS",
            "main.py:5",
            "util.py:12",
            "WATCH",
            "x = 42",
            "items.len() = 3",
            "CALL STACK",
            "main  main.py:5",
            "solve  util.py:12",
            "VARIABLES",
            "Locals",
            "Globals",
            "items = Vec (3)",
            "[0] = \"alpha\"",
            "DEBUG CONSOLE",
            "starting demo",
            "! stderr: warning",
        ] {
            assert!(
                painted.iter().any(|t| t.contains(needle)),
                "{label}: expected `{needle}` painted, got {painted:?}"
            );
        }
    }
}

#[test]
fn debug_panel_renders_empty_state_and_launch_prompt_at_both_sizes() {
    for (label, size) in sizes() {
        let mut state = StubState {
            breakpoints: Vec::new(),
            threads: Vec::new(),
            frames: Vec::new(),
            scopes: Vec::new(),
            variables: HashMap::new(),
            watch: Vec::new(),
            console: Vec::new(),
            ui: DebugUi {
                expanded: HashSet::new(),
                ..DebugUi::default()
            },
        };
        let mut outcome = None;
        let captured = capture(size, &format!("debug-panel-empty-{label}.png"), |ui| {
            outcome = panel_build(
                ui,
                size,
                &mut state,
                DebugStatus::Idle,
                Some(oxicode::dap::CONFIGURE_PROMPT),
            );
        });
        let out = outcome.expect("panel rendered");
        assert_eq!(out, debug_view::DebugOutput::default());
        let painted = texts(&captured.output);
        for needle in [
            "DEBUG",
            "not running",
            "Configure launch.json to choose a program to debug",
            "Create launch.json",
            "Click the gutter or press F9 to add a breakpoint",
            "No watch expressions",
            "Paused frames appear here",
            "Variables appear here when paused",
            "Debug adapter output and evaluated expressions appear here",
        ] {
            assert!(
                painted.iter().any(|t| t.contains(needle)),
                "{label}: expected `{needle}` painted, got {painted:?}"
            );
        }
    }
}

fn editor_style() -> EditorStyle {
    EditorStyle {
        font_size: 13.0,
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
        breakpoints: vec![(1, true), (2, true), (4, false)],
        execution_line: Some(2),
    }
}

#[test]
fn editor_paints_breakpoint_dots_and_the_execution_line() {
    for (label, size) in sizes() {
        let mut file = OpenFile::new(oxicode::editor::Buffer::from_text(
            Some(PathBuf::from("C:/ws/src/main.rs")),
            "fn main() {\n    let x = 1;\n    println!(\"{x}\");\n    helper();\n}\n",
        ));
        let style = editor_style();
        let mut captured = None;
        let ctx = context();
        let mut textures = TexMap::new();
        let mut shapes = Vec::new();
        for _ in 0..3 {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
                focused: true,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                let _ = editor_view::show(ui, &mut file, &DARK, &style);
            });
            apply_deltas(&mut textures, &out.textures_delta);
            out.textures_delta.clear();
            shapes = out.shapes.clone();
            captured = Some(out);
        }
        let prims = ctx.tessellate(shapes.clone(), 1.0);
        for prim in &prims {
            if let Primitive::Mesh(mesh) = &prim.primitive {
                for v in &mesh.vertices {
                    assert!(
                        v.pos.x >= -1.0
                            && v.pos.x <= size.x + 1.0
                            && v.pos.y >= -1.0
                            && v.pos.y <= size.y + 1.0,
                        "editor vertex escaped {size:?}: {:?}",
                        v.pos
                    );
                }
            }
        }
        let red_dots = shapes
            .iter()
            .filter(
                |s| matches!(&s.shape, Shape::Circle(c) if c.fill == DARK.red && c.radius > 4.0),
            )
            .count();
        assert!(
            red_dots >= 2,
            "{label}: expected filled red breakpoint dots, found {red_dots}"
        );
        let exec_tint = shapes.iter().any(|s| {
            matches!(
                &s.shape,
                Shape::Rect(r) if r.fill == DARK.yellow.gamma_multiply(0.14)
            )
        });
        assert!(exec_tint, "{label}: execution line tint missing");
        let arrow = shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Path(p) if p.fill == DARK.yellow));
        assert!(arrow, "{label}: execution arrow missing");
        // Rasterize the editor too so the render folder shows the gutter.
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
        let path = render_dir().join(format!("debug-editor-gutter-{label}.png"));
        save_png(&path, w, h, &buf);
        println!("wrote {}", path.display());
        let _ = captured;
    }
}

#[test]
fn gutter_click_reports_the_line_to_toggle_a_breakpoint() {
    use egui::{Event, Modifiers, PointerButton};
    let ctx = context();
    let size = vec2(900.0, 420.0);
    let mut file = OpenFile::new(oxicode::editor::Buffer::from_text(
        Some(PathBuf::from("C:/ws/src/main.rs")),
        "fn main() {\n    let x = 1;\n    println!(\"{x}\");\n    helper();\n}\n",
    ));
    let style = editor_style();
    let mut out = editor_view::EditorOutput {
        save: false,
        zoom: 0.0,
        command: None,
        selection_action: None,
        run_test: None,
        toggle_breakpoint: None,
        selection_anchor: None,
    };
    // Two frames first so the layout settles, then click in the gutter on the
    // breakpoint-dot column of the third text row (0-based line 2).
    for _ in 0..2 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            ..Default::default()
        };
        let mut frame = ctx.run_ui(input, |ui| {
            let _ = editor_view::show(ui, &mut file, &DARK, &style);
        });
        frame.textures_delta.clear();
    }
    let line_h = 18.0;
    let click_pos = pos2(18.0 + 7.0, 8.0 + line_h * 2.5);
    let press = Event::PointerButton {
        pos: click_pos,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    };
    let release = Event::PointerButton {
        pos: click_pos,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    };
    for events in [vec![Event::PointerMoved(click_pos), press], vec![release]] {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            events,
            ..Default::default()
        };
        let mut frame = ctx.run_ui(input, |ui| {
            out = editor_view::show(ui, &mut file, &DARK, &style);
        });
        frame.textures_delta.clear();
    }
    assert_eq!(
        out.toggle_breakpoint,
        Some(2),
        "clicking the gutter on line 3 reports 0-based line 2"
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
