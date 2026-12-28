//! Headless PNG renders for the Test Explorer tree inside the Tests panel at
//! 1280x720 and 1000x620, with pass/fail/running marks and an active watch.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use egui::epaint::{Mesh, Primitive};
use egui::{pos2, vec2, Context, RawInput, Rect, TextureId};

use oxicode::test_runner::{self, discover_tree, MarkState, Summary, TestTree};
use oxicode::theme::{self, DARK};
use oxicode::ui::tests_view::{self, ExplorerState, TestsView};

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
    let dir = std::env::var("OXIC37_RENDER_DIR").unwrap_or_else(|_| {
        r"C:\Users\Superior\.capy\artifacts\captain-cap-oxi\renders\OXIC-37".into()
    });
    fs::create_dir_all(&dir).expect("create render dir");
    PathBuf::from(dir)
}

fn fixture_workspace() -> PathBuf {
    let root = std::env::temp_dir().join(format!("oxicode-ox37-render-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("src")).unwrap();
    fs::create_dir_all(root.join("tests")).unwrap();
    fs::write(root.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
    fs::write(
        root.join("src/lib.rs"),
        "fn helper() {}\n\n#[test]\nfn adds_two_numbers() {\n    assert_eq!(1 + 1, 2);\n}\n\n#[tokio::test]\nasync fn streams_events() {\n    let _ = 1;\n}\n\n#[test]\nfn rejects_empty_input() {\n    assert!(\"\".is_empty());\n}\n",
    )
    .unwrap();
    fs::write(
        root.join("tests/math.rs"),
        "#[test]\nfn parses_options() {\n    assert!(true);\n}\n\n#[test]\nfn divides_by_zero() {\n    assert!(false);\n}\n",
    )
    .unwrap();
    fs::write(
        root.join("package.json"),
        r#"{"scripts":{"test":"jest"},"devDependencies":{"jest":"^29"}}"#,
    )
    .unwrap();
    fs::write(
        root.join("src/app.test.ts"),
        "describe(\"app\", () => {\n  it(\"renders the tree\", () => {});\n  test(\"filters by name\", () => {});\n});\n",
    )
    .unwrap();
    root
}

fn sample_output() -> Vec<String> {
    [
        "   Compiling demo v0.1.0",
        "    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.42s",
        "running 4 tests",
        "test adds_two_numbers ... ok",
        "test parses_options ... FAILED",
        "test rejects_empty_input ... ok",
        "test streams_events ... ok",
        "test result: FAILED. 3 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// Runs three frames on a fresh context, rasterizes the tessellated output
/// and writes a PNG. Also asserts every tessellated vertex stays on screen.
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
}

fn render_explorer(tree: &TestTree, label: &str) {
    let src = tree.root.join("src/lib.rs");
    let integration = tree.root.join("tests/math.rs");
    test_runner::clear_marks(&src);
    test_runner::clear_marks(&integration);
    test_runner::set_mark(&src, 3, MarkState::Passed);
    test_runner::set_mark(&src, 7, MarkState::Running);
    test_runner::set_mark(&src, 11, MarkState::Failed);
    test_runner::set_mark(&integration, 1, MarkState::Passed);
    test_runner::set_mark(&integration, 6, MarkState::Failed);

    let output = sample_output();
    for (size_label, size) in sizes() {
        let name = format!("test-explorer-{label}-{size_label}.png");
        let mut filter = String::new();
        let mut collapsed = HashSet::new();
        capture(size, &name, |ui| {
            let view = TestsView {
                label: "parses_options",
                command: "cargo test parses_options -- --nocapture",
                running: false,
                stopped: false,
                success: Some(false),
                exit_code: Some(101),
                summary: Summary {
                    passed: 3,
                    failed: 1,
                    ignored: 0,
                },
                output: &output,
            };
            egui::Panel::bottom("tests-explorer-render")
                .resizable(false)
                .default_size(240.0)
                .min_size(240.0)
                .max_size(240.0)
                .frame(
                    egui::Frame::new()
                        .fill(DARK.panel)
                        .inner_margin(egui::Margin::ZERO),
                )
                .show(ui, |ui| {
                    let mut explorer = ExplorerState {
                        tree,
                        filter: &mut filter,
                        collapsed: &mut collapsed,
                        watch: true,
                        watch_waiting: false,
                    };
                    let _ = tests_view::show_explorer(ui, &view, &mut explorer, &DARK);
                });
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(DARK.bg))
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(120.0);
                        ui.label(
                            egui::RichText::new("Test Explorer")
                                .size(14.0)
                                .color(DARK.text_dim),
                        );
                    });
                });
        });
    }
    test_runner::clear_marks(&src);
    test_runner::clear_marks(&integration);
}

#[test]
fn render_test_explorer_tree_at_both_sizes() {
    let root = fixture_workspace();
    let tree = discover_tree(&root);
    assert!(tree.files.len() >= 3, "fixture should discover tests");
    render_explorer(&tree, "full");
    let _ = fs::remove_dir_all(&root);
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
