//! Wave 5.9 integration renders at 1280x720 and 1000x620: the PHP sample from
//! the highlight seam, an untitled buffer whose language is detected from its
//! HTML content, the same buffer after the formatter's output is applied, and
//! the Formatting rows on the Settings -> Text Editor page.

use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use egui::epaint::{Mesh, Primitive};
use egui::{pos2, vec2, Context, Event, FullOutput, RawInput, Rect, Shape, TextureId, Vec2};

use oxicode::agent::types::AgentStatus;
use oxicode::config::{Settings, WhitespaceMode};
use oxicode::editor::Buffer;
use oxicode::lang::Lang;
use oxicode::theme::{self, DARK};
use oxicode::ui::editor_view::{self, EditorStyle, OpenFile, Sniff};
use oxicode::ui::settings_view::{self, Page, Scope, View};
use oxicode::update::Updater;

const PHP: &str = "<?php\n/**\n * Register sidebars\n */\nfunction register_ai_child_starter_theme_sidebars() {\n    $sidebars = array(\n        'My Custom Sidebar',\n        'Footer Content',\n    );\n\n    foreach ( $sidebars as $sidebar ) {\n        $id = strtolower( str_replace( ' ', '-', $sidebar ) );\n\n        register_sidebar( array(\n            'id'   => sanitize_title( $id ),\n            'name' => $sidebar,\n        ) );\n    }\n}\n\nadd_action( 'widgets_init', 'register_ai_child_starter_theme_sidebars', 11 );\n?>\n<div class=\"<?php echo esc_attr( $key ); ?>\">sidebar</div>\n";

const UNFORMATTED_HTML: &str = "<!DOCTYPE html>\n<html>\n<body>\n<div class=\"card\"><h1>Hello</h1><p>one   two</p></div>\n</body>\n</html>\n";

const FORMATTED_HTML: &str = "<!DOCTYPE html>\n<html>\n  <body>\n    <div class=\"card\">\n      <h1>Hello</h1>\n      <p>one two</p>\n    </div>\n  </body>\n</html>\n";

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn render_dir() -> PathBuf {
    let dir = std::env::var("OXIC_W59_INT_RENDER_DIR").unwrap_or_else(|_| {
        "C:/Users/Superior/.capy/artifacts/captain-cap-oxi/renders/wave59-integration".into()
    });
    fs::create_dir_all(&dir).expect("create render dir");
    PathBuf::from(dir)
}

fn style(show_indents: bool) -> EditorStyle {
    EditorStyle {
        font_size: 12.5,
        line_numbers: true,
        show_indents,
        wrap: false,
        rainbow: false,
        sticky: 0,
        whitespace: WhitespaceMode::Off,
        ruler: 0,
        minimap: false,
        indent: None,
        problems: Vec::new(),
        breakpoints: Vec::new(),
        execution_line: None,
    }
}

const TABS_H: f32 = 36.0;

struct Shot {
    ctx: Context,
    textures: TexMap,
}

impl Shot {
    fn new() -> Self {
        Self {
            ctx: context(),
            textures: TexMap::new(),
        }
    }

    fn frame(
        &mut self,
        size: Vec2,
        events: Vec<Event>,
        mut build: impl FnMut(&mut egui::Ui),
    ) -> FullOutput {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            events,
            ..Default::default()
        };
        let mut out = self.ctx.run_ui(input, |ui| build(ui));
        apply_deltas(&mut self.textures, &out.textures_delta);
        out.textures_delta.clear();
        let bounds = Rect::from_min_size(pos2(0.0, 0.0), size).expand(8.0);
        for shape in &out.shapes {
            let paint = shape
                .shape
                .visual_bounding_rect()
                .intersect(shape.clip_rect);
            if paint.is_positive() {
                assert!(
                    bounds.contains_rect(paint),
                    "shape painted outside the window: {paint:?}"
                );
            }
        }
        out
    }

    fn save(&self, size: Vec2, name: &str, shapes: &[egui::epaint::ClippedShape]) {
        let prims = self.ctx.tessellate(shapes.to_vec(), 1.0);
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
            let Some(tex) = self.textures.get(&mesh.texture_id) else {
                continue;
            };
            paint_mesh(&mut buf, w, h, mesh, prim.clip_rect, tex);
        }
        let path = render_dir().join(name);
        save_png(&path, w, h, &buf);
        println!("wrote {}", path.display());
    }
}

fn texts_of(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
    let mut out = Vec::new();
    fn walk(s: &Shape, out: &mut Vec<String>) {
        match s {
            Shape::Text(t) => out.push(t.galley.text().to_string()),
            Shape::Vec(v) => {
                for x in v {
                    walk(x, out);
                }
            }
            _ => {}
        }
    }
    for cs in shapes {
        walk(&cs.shape, &mut out);
    }
    out
}

const SIZES: [(&str, Vec2); 2] = [
    ("1280x720", vec2(1280.0, 720.0)),
    ("1000x620", vec2(1000.0, 620.0)),
];

fn capture_editor(size: Vec2, name: &str, file: &mut OpenFile, show_indents: bool) -> Vec<String> {
    let mut shot = Shot::new();
    let mut shapes = Vec::new();
    let mut texts = Vec::new();
    for _ in 0..3 {
        let out = shot.frame(size, Vec::new(), |ui| {
            egui::Panel::top("fake-tab-strip")
                .exact_size(TABS_H)
                .frame(egui::Frame::new().fill(DARK.panel))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(match &file.buffer.path {
                            Some(p) => p
                                .file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_else(|| "untitled".into()),
                            None => "untitled".into(),
                        })
                        .size(12.0)
                        .color(DARK.text_dim),
                    );
                });
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = editor_view::show(ui, file, &DARK, &style(show_indents));
            });
        });
        shapes = out.shapes.clone();
        texts = texts_of(&out.shapes);
    }
    shot.save(size, name, &shapes);
    texts
}

#[test]
fn php_sample_renders_highlighted_at_both_sizes() {
    for (label, size) in SIZES {
        let mut file = OpenFile::new(Buffer::from_text(Some(PathBuf::from("index.php")), PHP));
        assert_eq!(
            file.buffer.lang,
            Lang::Php,
            "{label}: the .php name selects PHP"
        );
        let texts = capture_editor(size, &format!("php-sample-{label}.png"), &mut file, true);
        assert!(
            texts.iter().any(|t| t.contains("register_sidebar")),
            "{label}: the PHP sample is on screen"
        );
    }
}

#[test]
fn untitled_html_is_detected_and_formatted_at_both_sizes() {
    for (label, size) in SIZES {
        let mut file = OpenFile::new(Buffer::from_text(None, UNFORMATTED_HTML));
        assert_eq!(
            file.buffer.lang,
            Lang::Plain,
            "{label}: untitled starts Plain"
        );
        assert_eq!(
            editor_view::sniff_language(&mut file, 1.0),
            Sniff::Waiting,
            "{label}: the first look marks the revision and waits for the typing pause"
        );
        assert_eq!(
            editor_view::sniff_language(&mut file, 2.0),
            Sniff::Changed,
            "{label}: after the pause the content decides the language"
        );
        assert_eq!(
            file.buffer.lang,
            Lang::Html,
            "{label}: the untitled HTML buffer detects as Html"
        );
        let texts = capture_editor(
            size,
            &format!("untitled-html-detected-{label}.png"),
            &mut file,
            true,
        );
        assert!(
            texts.iter().any(|t| t.contains("DOCTYPE html")),
            "{label}: the untitled HTML content is on screen"
        );

        let mut formatted = OpenFile::new(Buffer::from_text(None, FORMATTED_HTML));
        formatted.buffer.lang = Lang::Html;
        let texts = capture_editor(
            size,
            &format!("untitled-html-formatted-{label}.png"),
            &mut formatted,
            true,
        );
        assert!(
            texts.iter().any(|t| t.contains("<div class=\"card\">")),
            "{label}: the formatted HTML content is on screen"
        );
    }
}

#[test]
fn settings_formatting_rows_render_at_both_sizes() {
    for (label, size) in SIZES {
        let update = Updater::new();
        let baseline = Settings::default();
        let mut settings = Settings::default();
        let mut scope = Scope::User;
        let mut page = Page::EditorFonts;
        let mut shot = Shot::new();
        let mut shapes = Vec::new();
        for frame in 0..4 {
            let out = shot.frame(size, Vec::new(), |ui| {
                if frame > 0 {
                    page = Page::TextEditor;
                }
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
            shapes = out.shapes;
        }
        let texts = texts_of(&shapes).join("\n");
        for needle in [
            "Editor: Format On Save",
            "Editor: Trim Trailing Whitespace On Save",
            "Formatting: Rust",
            "Formatting: Web Files",
            "Formatting: Python",
            "Formatting: Go",
            "Formatting: C and C++",
        ] {
            assert!(
                texts.contains(needle),
                "{label}: the Text Editor page shows {needle:?}"
            );
        }
        shot.save(size, &format!("settings-formatting-{label}.png"), &shapes);
    }
}

// ---- pixel helpers ---------------------------------------------------------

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
