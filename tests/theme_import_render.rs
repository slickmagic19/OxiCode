//! Headless render check that an imported VS Code theme actually repaints the
//! editor: background surface, syntax colours and the settings Appearance rows
//! at 1280x720. PNGs land in the crew renders folder for visual inspection.

use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use egui::epaint::{Mesh, Primitive};
use egui::{pos2, vec2, Color32, Context, RawInput, Rect, Shape, TextureId, Vec2};

use oxicode::agent::types::AgentStatus;
use oxicode::config::Settings;
use oxicode::editor::Buffer;
use oxicode::theme::{self, DARK};
use oxicode::ui::editor_view::{self, EditorStyle, OpenFile};
use oxicode::ui::palette::{self, PaletteMode, PaletteState};
use oxicode::ui::settings_view::{self, Page, Scope, View};
use oxicode::update::Updater;

const FIXTURE: &str = r##"// Seam Night — imported fixture
{
  "name": "Seam Night",
  "type": "dark",
  "colors": {
    "editor.background": "#1b1d23",
    "editor.foreground": "#e6e8ee",
    "editor.selectionBackground": "#33415c",
    "editor.lineHighlightBackground": "#22252d",
    "sideBar.background": "#15171c",
    "activityBar.background": "#101216",
    "button.background": "#3d7dd8",
    "focusBorder": "#4f8ef7",
    "tab.activeBackground": "#1b1d23",
  },
  "tokenColors": [
    { "scope": "comment", "settings": { "foreground": "#7f848e" } },
    { "scope": "string", "settings": { "foreground": "#e5c07b" } },
    { "scope": "keyword", "settings": { "foreground": "#c678dd" } },
    { "scope": "constant.numeric", "settings": { "foreground": "#d19a66" } },
    { "scope": "entity.name.function", "settings": { "foreground": "#61afef" } },
    { "scope": "entity.name.type", "settings": { "foreground": "#a9b7d0" } },
  ],
}
"##;

const SAMPLE: &str = "// Seam Night render probe\npub fn total(items: &[u32]) -> u32 {\n    let mut sum = 0;\n    for item in items {\n        sum += item;\n    }\n    let label = \"done\";\n    sum\n}\n";

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn editor_style() -> EditorStyle {
    EditorStyle {
        font_size: 12.5,
        line_numbers: true,
        show_indents: true,
        wrap: false,
        rainbow: true,
        sticky: 2,
        whitespace: oxicode::config::WhitespaceMode::All,
        ruler: 60,
        minimap: true,
        indent: None,
        problems: Vec::new(),
        breakpoints: Vec::new(),
        execution_line: None,
    }
}

fn render_dir() -> PathBuf {
    let dir = std::env::var("OXIC_RENDER_DIR").unwrap_or_else(|_| {
        r"C:\Users\Superior\.capy\artifacts\captain-cap-oxi\renders\OXIC-61".into()
    });
    fs::create_dir_all(&dir).expect("create render dir");
    PathBuf::from(dir)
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
                let r = w0 * ca[0] as f32 + w1 * cb[0] as f32 + w2 * cc[0] as f32;
                let g = w0 * ca[1] as f32 + w1 * cb[1] as f32 + w2 * cc[1] as f32;
                let bl = w0 * ca[2] as f32 + w1 * cb[2] as f32 + w2 * cc[2] as f32;
                let al = w0 * ca[3] as f32 + w1 * cb[3] as f32 + w2 * cc[3] as f32;
                let sr = (r * t[0] as f32 / 255.0).round();
                let sg = (g * t[1] as f32 / 255.0).round();
                let sb = (bl * t[2] as f32 / 255.0).round();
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

fn shape_inside(output: &egui::FullOutput, size: Vec2) {
    assert!(!output.shapes.is_empty(), "nothing was painted");
    let bounds = Rect::from_min_size(pos2(0.0, 0.0), size);
    for shape in &output.shapes {
        let paint = shape.shape.visual_bounding_rect();
        let visible = paint.intersect(shape.clip_rect);
        if !visible.is_positive() {
            continue;
        }
        assert!(
            bounds.expand(8.0).contains_rect(visible),
            "shape painted outside the window: {visible:?} not in {bounds:?}"
        );
    }
}

fn text_colors(output: &egui::FullOutput) -> Vec<Color32> {
    let mut out = Vec::new();
    for shape in &output.shapes {
        if let Shape::Text(text) = &shape.shape {
            for section in &text.galley.job.sections {
                out.push(section.format.color);
            }
        }
    }
    out
}

/// Render a frame with rasterization; returns the RGBA buffer and the colours
/// of every painted text section.
fn capture_with_bg(
    ctx: &Context,
    size: Vec2,
    name: &str,
    bg_fill: Color32,
    mut build: impl FnMut(&mut egui::Ui),
) -> (Vec<u8>, Vec<Color32>) {
    let mut textures = TexMap::new();
    let mut shapes = Vec::new();
    let mut colors = Vec::new();
    for _ in 0..3 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| build(ui));
        shape_inside(&out, size);
        apply_deltas(&mut textures, &out.textures_delta);
        out.textures_delta.clear();
        colors = text_colors(&out);
        shapes = out.shapes;
    }
    let prims = ctx.tessellate(shapes, 1.0);
    let (w, h) = (size.x as usize, size.y as usize);
    let mut buf = vec![0u8; w * h * 4];
    for p in buf.chunks_exact_mut(4) {
        p[0] = bg_fill.r();
        p[1] = bg_fill.g();
        p[2] = bg_fill.b();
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
    (buf, colors)
}

fn count_exact(buf: &[u8], color: Color32) -> usize {
    buf.chunks_exact(4)
        .filter(|p| p[0] == color.r() && p[1] == color.g() && p[2] == color.b() && p[3] == 255)
        .count()
}

fn count_close(buf: &[u8], color: Color32, tolerance: i32) -> usize {
    buf.chunks_exact(4)
        .filter(|p| {
            let dr = (p[0] as i32 - color.r() as i32).abs();
            let dg = (p[1] as i32 - color.g() as i32).abs();
            let db = (p[2] as i32 - color.b() as i32).abs();
            dr <= tolerance && dg <= tolerance && db <= tolerance
        })
        .count()
}

fn sample_editor() -> OpenFile {
    let mut file = OpenFile::new(Buffer::from_text(
        Some(PathBuf::from("theme_probe.rs")),
        SAMPLE,
    ));
    file.view.want_focus = false;
    file
}

#[test]
fn custom_theme_repaints_the_editor_at_1280x720() {
    let size = vec2(1280.0, 720.0);
    let (_, imported) = oxicode::theme_import::parse_theme(FIXTURE).expect("fixture parses");
    theme::clear_custom();

    // Baseline: built-in dark palette.
    let ctx = context();
    let mut file = sample_editor();
    let (dark_buf, dark_colors) = capture_with_bg(
        &ctx,
        size,
        "theme-dark-default-1280x720.png",
        DARK.bg,
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = editor_view::show(ui, &mut file, theme::active(), &editor_style());
            });
        },
    );
    assert!(
        count_exact(&dark_buf, DARK.bg) > 10_000,
        "built-in background dominates the editor render"
    );
    assert!(
        count_exact(&dark_buf, imported.bg) == 0,
        "the imported background must not appear before the theme is active"
    );
    assert!(
        dark_colors.contains(&DARK.syn_kw),
        "default render paints keywords with the dark base colour"
    );
    assert!(
        !dark_colors.contains(&imported.syn_kw),
        "default render must not use the imported keyword colour"
    );

    // Imported theme active: same fixture file, new palette.
    theme::set_custom(imported, "Seam Night");
    let ctx = context();
    let mut file = sample_editor();
    let (custom_buf, custom_colors) = capture_with_bg(
        &ctx,
        size,
        "theme-import-seam-night-1280x720.png",
        imported.bg,
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = editor_view::show(ui, &mut file, theme::active(), &editor_style());
            });
        },
    );

    assert!(
        count_exact(&custom_buf, imported.bg) > 10_000,
        "imported background (#1b1d23) fills the editor render"
    );
    assert_eq!(
        count_exact(&custom_buf, DARK.bg),
        0,
        "the dark base surface must be gone once the theme is active"
    );
    for (name, color) in [
        ("keyword", imported.syn_kw),
        ("string", imported.syn_str),
        ("number", imported.syn_num),
        ("comment", imported.syn_comment),
        ("function", imported.syn_func),
        ("type", imported.syn_type),
    ] {
        assert!(
            custom_colors.contains(&color),
            "editor paints {name} tokens with the imported colour {color:?}"
        );
        assert!(
            count_close(&custom_buf, color, 28) > 10,
            "{name} glyphs are actually rasterized in {color:?}"
        );
    }

    // Settings → Appearance rows in the imported theme stay inside the window.
    let update = Updater::new();
    let mut settings = Settings::default();
    settings.set_custom_theme(Some("seam-night"));
    let mut page = Page::EditorFonts;
    let mut scope = Scope::User;
    let baseline = Settings::default();
    let ctx = context();
    let (_, _) = capture_with_bg(
        &ctx,
        size,
        "theme-settings-appearance-1280x720.png",
        imported.bg,
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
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
                    theme::active(),
                );
            });
        },
    );

    // Theme palette listing at both window sizes keeps every row inside.
    for size in [vec2(1280.0, 720.0), vec2(1000.0, 620.0)] {
        let ctx = context();
        let mut state = PaletteState {
            open: true,
            mode: PaletteMode::Themes,
            query: String::new(),
            selected: 0,
            focus: false,
        };
        let mut painted = false;
        for _ in 0..2 {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                let _ = palette::show(ui.ctx(), &mut state, &[], &[], &[], &[], theme::active());
            });
            shape_inside(&out, size);
            out.textures_delta.clear();
            painted = true;
        }
        assert!(painted);
    }

    theme::clear_custom();
}
