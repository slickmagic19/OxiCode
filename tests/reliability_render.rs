//! Reliability seam renders and checks: the Settings -> Diagnostics & Logs
//! page at 1280x720 and 1000x620 with a seeded log file, plus the diagnostics
//! export redaction and large-file threshold decisions.

use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use egui::epaint::{Mesh, Primitive};
use egui::{pos2, vec2, Context, RawInput, Rect, TextureId};

use oxicode::agent::types::AgentStatus;
use oxicode::config::Settings;
use oxicode::fs_ops::{self, FileSizeClass};
use oxicode::logging;
use oxicode::theme::{self, DARK};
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
    let dir = std::env::var("OXIC50_RENDER_DIR").unwrap_or_else(|_| {
        "C:/Users/Superior/.capy/artifacts/captain-cap-oxi/renders/OXIC-50".into()
    });
    fs::create_dir_all(&dir).expect("create render dir");
    PathBuf::from(dir)
}

/// Runs three frames, checks no shape escapes the window, collects the
/// painted text, and writes a PNG.
fn capture(size: egui::Vec2, name: &str, mut build: impl FnMut(&mut egui::Ui)) -> Vec<String> {
    let ctx = context();
    let mut textures = TexMap::new();
    let mut shapes = Vec::new();
    let mut texts = Vec::new();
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
    for cs in &shapes {
        walk(&cs.shape, &mut texts);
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
    texts
}

fn seeded_log_dir(tag: &str) -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("oxicode-render-{tag}-{stamp}"));
    fs::create_dir_all(&dir).unwrap();
    let now = logging::now_stamp();
    for i in 0..45 {
        let line = logging::format_line(
            &now,
            if i % 9 == 0 {
                logging::Level::Warn
            } else {
                logging::Level::Info
            },
            &format!("sample event {i}: workspace opened C:/work/demo"),
        );
        logging::write_entry(&dir, &now, &line, 1_000_000, 5).unwrap();
    }
    dir
}

fn render_diagnostics_page(size: egui::Vec2, label: &str) -> Vec<String> {
    let update = Updater::new();
    let baseline = Settings::default();
    let mut settings = Settings::default();
    let mut page = Page::EditorFonts;
    let mut scope = Scope::User;
    let name = format!("settings-diagnostics-{label}.png");
    let mut frame = 0;
    capture(size, &name, |ui| {
        if frame > 0 {
            page = Page::Diagnostics;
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
    })
}

/// One test owns the `OXICODE_LOG_DIR` override for its whole run: the
/// variable is process-wide and the other tests in this binary run in
/// parallel, so mutating it from two tests would race.
#[test]
fn diagnostics_page_renders_and_export_redacts_tokens() {
    let dir = seeded_log_dir("diag");
    std::env::set_var("OXICODE_LOG_DIR", &dir);

    for (label, size) in sizes() {
        let texts = render_diagnostics_page(size, label);
        let joined = texts.join("\n");
        assert!(
            joined.contains("Diagnostics & Logs"),
            "{label}: missing page title: {joined}"
        );
        assert!(
            joined.contains("Open Logs Folder"),
            "{label}: missing open button"
        );
        assert!(
            joined.contains("Export Diagnostics"),
            "{label}: missing export button"
        );
        assert!(
            joined.contains(&dir.display().to_string()),
            "{label}: log path should point at the override folder"
        );
        // The preview lists the last 40 lines (events 5..44); the settings
        // list scrolls, so only the newest few are visible at 1280x720.
        assert!(
            joined.contains("sample event 5:"),
            "{label}: log preview missing tail: {joined}"
        );
        assert!(
            !joined.contains("use of widget ID"),
            "{label}: duplicate widget ids"
        );
    }

    let config =
        "api_key: sk-demo-0123456789abcdef\ntoken: gho_demo0123456789abcdef\ntheme: dark\n";
    let tail = logging::tail_lines(40);
    assert!(!tail.is_empty());
    assert!(tail.last().unwrap().contains("sample event 44"));
    let body = logging::build_diagnostics(oxicode::VERSION, &logging::os_name(), config, &tail);
    assert!(body.contains(&format!("Version: {}", oxicode::VERSION)));
    assert!(body.contains("sample event 44"));
    assert!(!body.contains("sk-demo-0123456789abcdef"));
    assert!(!body.contains("gho_demo0123456789abcdef"));
    assert!(body.contains("[redacted]"));

    std::env::remove_var("OXICODE_LOG_DIR");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn big_file_thresholds_are_small_large_huge() {
    assert_eq!(fs_ops::classify_file(10_000, 200), FileSizeClass::Small);
    assert_eq!(
        fs_ops::classify_file(fs_ops::LARGE_FILE_BYTES + 1, 200),
        FileSizeClass::Large
    );
    assert_eq!(
        fs_ops::classify_file(50_000, fs_ops::LARGE_FILE_LINES + 1),
        FileSizeClass::Large
    );
    assert_eq!(
        fs_ops::classify_file(fs_ops::MAX_READ_BYTES + 1, 1),
        FileSizeClass::Huge
    );
    assert!(fs_ops::skip_highlighting(fs_ops::HIGHLIGHT_CAP_BYTES + 1));
    assert!(!fs_ops::skip_highlighting(fs_ops::HIGHLIGHT_CAP_BYTES));
}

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
