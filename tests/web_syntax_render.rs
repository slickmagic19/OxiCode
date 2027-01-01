//! Headless 1280x720 renders for HTML, CSS, JavaScript and PHP: each file
//! must paint the distinct syntax colours of the theme.

use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use egui::epaint::{ClippedPrimitive, Mesh, Primitive};
use egui::{pos2, vec2, Color32, Context, RawInput, Rect, Shape, TextureId, Vec2};

use oxicode::editor::Buffer;
use oxicode::theme::{self, DARK};
use oxicode::ui::editor_view::{self, EditorStyle, OpenFile};

const HTML: &str = "<!DOCTYPE html>\n<!-- page -->\n<div class=\"box\" id=\"app\">Hello &amp; bye</div>\n<style>\n.box { color: #ff0; margin: 10px; }\n</style>\n<script>\nconst count = 42; // total\n</script>\n";

const CSS: &str = "/* stylesheet */\nbody, .card:hover {\n  color: #fff;\n  margin: 10px 2.5rem;\n  border: 1px solid red;\n  background: url(a.png) no-repeat;\n}\n";

const JS: &str = "// demo\nconst x = 42;\nlet s = \"hi\" + 'there';\nfunction f(a) { return `v=${a}`; }\nclass Foo extends Bar {\n  constructor() { super(); this.y = null; }\n}\n/* block\n   comment */\n";

const PHP: &str = "<?php\n/**\n * Register sidebars\n */\nfunction register_ai_child_starter_theme_sidebars() {\n    $sidebars = array(\n        'My Custom Sidebar',\n        'Footer Content',\n    );\n\n    foreach ( $sidebars as $sidebar ) {\n        $id = strtolower( str_replace( ' ', '-', $sidebar ) );\n\n        register_sidebar( array(\n            'id'   => sanitize_title( $id ),\n            'name' => $sidebar,\n        ) );\n    }\n}\n\nadd_action( 'widgets_init', 'register_ai_child_starter_theme_sidebars', 11 );\n?>\n<div class=\"<?php echo esc_attr( $key ); ?>\">sidebar</div>\n";

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn style() -> EditorStyle {
    EditorStyle {
        font_size: 12.5,
        line_numbers: true,
        show_indents: true,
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
    let dir = std::env::var("WEB_SYNTAX_RENDER_DIR").unwrap_or_else(|_| {
        r"C:\Users\Superior\.capy\artifacts\captain-cap-oxi\renders\w58-3".into()
    });
    fs::create_dir_all(&dir).expect("create render dir");
    PathBuf::from(dir)
}

fn save_png(path: &Path, width: usize, height: usize, rgba: &[u8]) {
    let file = fs::File::create(path).expect("create png");
    let mut encoder = png::Encoder::new(BufWriter::new(file), width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("png header");
    writer.write_image_data(rgba).expect("png data");
}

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

fn rasterize(
    width: usize,
    height: usize,
    background: Color32,
    prims: &[ClippedPrimitive],
    textures: &TexMap,
) -> Vec<u8> {
    let mut buf = vec![0u8; width * height * 4];
    for p in buf.chunks_exact_mut(4) {
        p[0] = background.r();
        p[1] = background.g();
        p[2] = background.b();
        p[3] = 255;
    }
    for prim in prims {
        let Primitive::Mesh(mesh) = &prim.primitive else {
            continue;
        };
        let Some(tex) = textures.get(&mesh.texture_id) else {
            continue;
        };
        paint_mesh(&mut buf, width, height, mesh, prim.clip_rect, tex);
    }
    buf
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

fn painted_text_colours(output: &egui::FullOutput) -> Vec<Color32> {
    let mut out = Vec::new();
    for shape in &output.shapes {
        if let Shape::Text(text) = &shape.shape {
            for section in &text.galley.job.sections {
                out.push(section.format.color);
            }
            if let Some(c) = text.override_text_color {
                out.push(c);
            }
        }
    }
    out
}

fn pixel_count(rgba: &[u8], colour: Color32) -> usize {
    rgba.chunks_exact(4)
        .filter(|p| p[0] == colour.r() && p[1] == colour.g() && p[2] == colour.b())
        .count()
}

fn render_page(name: &str, filename: &str, text: &str) -> (egui::FullOutput, Vec<u8>) {
    let ctx = context();
    let mut file = OpenFile::new(Buffer::from_text(Some(PathBuf::from(filename)), text));
    let style = style();
    let size = vec2(1280.0, 720.0);
    let mut textures = TexMap::new();
    let mut shapes = Vec::new();
    for _ in 0..2 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            ..Default::default()
        };
        let mut frame = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = editor_view::show(ui, &mut file, &DARK, &style);
            });
        });
        apply_deltas(&mut textures, &frame.textures_delta);
        frame.textures_delta.clear();
        shapes = frame.shapes;
    }
    let output = egui::FullOutput {
        shapes,
        ..Default::default()
    };
    let prims = ctx.tessellate(output.shapes.clone(), 1.0);
    let (w, h) = (size.x as usize, size.y as usize);
    let rgba = rasterize(w, h, DARK.bg, &prims, &textures);
    let path = render_dir().join(name);
    save_png(&path, w, h, &rgba);
    println!("wrote {}", path.display());
    (output, rgba)
}

fn assert_colours(
    name: &str,
    output: &egui::FullOutput,
    pixels: &[u8],
    expected: &[(&str, Color32)],
) {
    let painted = painted_text_colours(output);
    for (label, colour) in expected {
        assert!(
            painted.iter().any(|c| *c == *colour),
            "{name}: no text painted in {label} colour {colour:?}"
        );
        let count = pixel_count(pixels, *colour);
        assert!(
            count >= 10,
            "{name}: only {count} pixels of {label} colour {colour:?} in the rendered image"
        );
    }
}

#[test]
fn html_file_renders_with_syntax_colours() {
    let (output, pixels) = render_page("syntax-html.png", "index.html", HTML);
    assert_colours(
        "html",
        &output,
        &pixels,
        &[
            ("doctype", DARK.syn_macro),
            ("tag keyword", DARK.syn_kw),
            ("attribute", DARK.syn_prop),
            ("string", DARK.syn_str),
            ("comment", DARK.syn_comment),
            ("number", DARK.syn_num),
            ("css selector", DARK.syn_type),
        ],
    );
}

#[test]
fn css_file_renders_with_syntax_colours() {
    let (output, pixels) = render_page("syntax-css.png", "styles.css", CSS);
    assert_colours(
        "css",
        &output,
        &pixels,
        &[
            ("selector", DARK.syn_kw),
            ("class selector", DARK.syn_type),
            ("property", DARK.syn_prop),
            ("number/unit", DARK.syn_num),
            ("comment", DARK.syn_comment),
        ],
    );
}

#[test]
fn javascript_file_renders_with_syntax_colours() {
    let (output, pixels) = render_page("syntax-js.png", "app.js", JS);
    assert_colours(
        "js",
        &output,
        &pixels,
        &[
            ("keyword", DARK.syn_kw),
            ("function", DARK.syn_func),
            ("string", DARK.syn_str),
            ("number", DARK.syn_num),
            ("comment", DARK.syn_comment),
            ("class", DARK.syn_type),
        ],
    );
}

#[test]
fn php_file_renders_with_syntax_colours() {
    let (output, pixels) = render_page("syntax-php.png", "index.php", PHP);
    assert_colours(
        "php",
        &output,
        &pixels,
        &[
            ("tag", DARK.syn_macro),
            ("variable", DARK.syn_prop),
            ("keyword", DARK.syn_kw),
            ("function", DARK.syn_func),
            ("string", DARK.syn_str),
            ("number", DARK.syn_num),
            ("comment", DARK.syn_comment),
        ],
    );
}

#[test]
fn syntax_render_stays_inside_the_window() {
    let (output, _) = render_page("syntax-php-bounds.png", "bounds.php", PHP);
    let bounds = Rect::from_min_size(pos2(0.0, 0.0), Vec2::new(1280.0, 720.0));
    for shape in &output.shapes {
        let paint = shape.shape.visual_bounding_rect();
        let visible = paint.intersect(shape.clip_rect);
        if !visible.is_positive() {
            continue;
        }
        assert!(
            bounds.expand(8.0).contains_rect(visible),
            "shape painted outside the window: {visible:?}"
        );
    }
}
