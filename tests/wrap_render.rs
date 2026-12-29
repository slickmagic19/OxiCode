//! VS Code-style word wrap: rendered frames at both window sizes plus wrap
//! layout checks (word breaks, caching, indentation, fold interaction).

use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use egui::epaint::{ClippedPrimitive, Mesh, Primitive};
use egui::{pos2, vec2, Context, RawInput, Rect, TextureId, Vec2};

use oxicode::editor::Buffer;
use oxicode::theme::{self, DARK};
use oxicode::ui::editor_view::{self, EditorStyle, OpenFile};

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn style(wrap: bool) -> EditorStyle {
    EditorStyle {
        font_size: 12.5,
        line_numbers: true,
        show_indents: true,
        wrap,
        rainbow: true,
        sticky: 3,
        whitespace: oxicode::config::WhitespaceMode::Off,
        ruler: 0,
        minimap: false,
        indent: None,
        problems: Vec::new(),
        breakpoints: Vec::new(),
        execution_line: None,
    }
}

fn assert_inside(output: &egui::FullOutput, size: Vec2) {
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

/// With word wrap on, no painted line may reach past the pane's right padding.
fn assert_no_text_overflow(output: &egui::FullOutput, size: Vec2) {
    for shape in &output.shapes {
        if let egui::epaint::Shape::Text(text) = &shape.shape {
            let right = text.pos.x + text.galley.size().x;
            assert!(
                right <= size.x - 4.0,
                "wrapped text overflows the right edge: {right} > {} ({:?})",
                size.x - 4.0,
                text.galley.text()
            );
        }
    }
}

fn fixture() -> String {
    [
        "fn main() {",
        "    // A short line that stays on one row.",
        "    let items = load_every_item_from_the_workspace_index_and_filter_the_ones_that_are_stale(arguments_one, arguments_two, arguments_three, arguments_four)?.collect::<Vec<_>>();",
        "\tif items.iter().filter(|item| item.enabled && !item.archived && item.kind != ItemKind::Ignored && item.score() > threshold).count() > 0 {",
        "\t\tprintln!(\"{greeting}: {} items matched the filter and will be written to the report file with all of their diagnostics and metadata attached to each row\", items.len());",
        "\t}",
        "    const SUPER_LONG_IDENTIFIER_WITHOUT_ANY_SPACES_AT_ALL_SO_IT_HAS_TO_BREAK_INSIDE_ITSELF_WHEN_THE_ROW_RUNS_OUT_OF_ROOM = compute_value();",
        "\treturn;",
        "}",
        "",
    ]
    .join("\n")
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
    background: egui::Color32,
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

fn render_dir() -> PathBuf {
    let dir = std::env::var("WRAP_RENDER_DIR").unwrap_or_else(|_| {
        r"C:\Users\Superior\.capy\artifacts\captain-cap-oxi\renders\OXIC-9".into()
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

/// Runs the frame twice, checks bounds, and writes the rasterized frame.
fn capture(
    ctx: &Context,
    size: Vec2,
    background: egui::Color32,
    name: &str,
    mut build: impl FnMut(&mut egui::Ui),
) {
    let mut textures = TexMap::new();
    let mut shapes = Vec::new();
    for _ in 0..2 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| build(ui));
        apply_deltas(&mut textures, &out.textures_delta);
        out.textures_delta.clear();
        shapes = out.shapes;
    }
    let output = egui::FullOutput {
        shapes,
        ..Default::default()
    };
    assert_inside(&output, size);
    assert_no_text_overflow(&output, size);
    let prims = ctx.tessellate(output.shapes, 1.0);
    let (w, h) = (size.x as usize, size.y as usize);
    let rgba = rasterize(w, h, background, &prims, &textures);
    let path = render_dir().join(name);
    save_png(&path, w, h, &rgba);
    println!("wrote {}", path.display());
}

fn editor_frame(
    ctx: &Context,
    size: Vec2,
    file: &mut OpenFile,
    style: &EditorStyle,
) -> egui::FullOutput {
    let mut out = None;
    for _ in 0..2 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            ..Default::default()
        };
        let mut frame = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = editor_view::show(ui, file, &DARK, style);
            });
        });
        frame.textures_delta.clear();
        out = Some(frame);
    }
    out.expect("frame")
}

#[test]
fn wrap_renders_word_wrapped_editor_at_both_sizes() {
    for size in [vec2(1280.0, 720.0), vec2(1000.0, 620.0)] {
        // A fresh context per size so the software renderer sees the glyph
        // atlas deltas it needs to rasterize the frame.
        let ctx = context();
        let mut file = OpenFile::new(Buffer::from_text(
            Some(PathBuf::from("wrap_fixture.rs")),
            &fixture(),
        ));
        let style = style(true);
        let name = format!("wrap-on-{}x{}.png", size.x as u32, size.y as u32);
        capture(&ctx, size, DARK.bg, &name, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = editor_view::show(ui, &mut file, &DARK, &style);
            });
        });
        let layout = file.view.wrap_layout.as_ref().expect("wrap layout");
        let heights = layout.heights();
        assert_eq!(heights.len(), 10);
        assert!(
            heights[2] > heights[0] + 5.0,
            "the long call wraps into several rows: {:?}",
            heights
        );
        assert!(
            heights[4] > heights[0] + 5.0,
            "the deeply indented line wraps: {:?}",
            heights
        );
        assert!(
            (heights[0] - 16.0).abs() < 10.0,
            "a short line stays one row: {}",
            heights[0]
        );
    }
}

#[test]
fn wrap_layout_invalidates_on_edit_resize_font_and_folds() {
    let ctx = context();
    let size = vec2(900.0, 620.0);
    let mut file = OpenFile::new(Buffer::from_text(
        Some(PathBuf::from("cache.rs")),
        &fixture(),
    ));
    let mut style = style(true);
    let _ = editor_frame(&ctx, size, &mut file, &style);
    let base = file.view.wrap_layout.as_ref().unwrap().heights().to_vec();
    assert!(base[2] > base[0] + 5.0, "wrap layout: {base:?}");

    // An edit must lay the buffer out again.
    file.buffer.insert_text(" extra words that make the first line much longer than the pane and force it to wrap onto another row as well");
    let _ = editor_frame(&ctx, size, &mut file, &style);
    let edited = file.view.wrap_layout.as_ref().unwrap().heights().to_vec();
    assert!(
        edited[0] > base[0] + 10.0,
        "edited line rewrapped: {} -> {}",
        base[0],
        edited[0]
    );

    // A narrower viewport wraps more.
    let narrow = vec2(460.0, 620.0);
    let _ = editor_frame(&ctx, narrow, &mut file, &style);
    let narrow_h = file.view.wrap_layout.as_ref().unwrap().heights().to_vec();
    assert!(
        narrow_h[2] >= edited[2],
        "narrower pane wraps the long line further: {} -> {}",
        edited[2],
        narrow_h[2]
    );
    let _ = editor_frame(&ctx, size, &mut file, &style);

    // A bigger font makes every row taller.
    style.font_size = 18.0;
    let _ = editor_frame(&ctx, size, &mut file, &style);
    let big = file.view.wrap_layout.as_ref().unwrap().heights().to_vec();
    assert!(
        big[0] > edited[0] + 3.0,
        "row height follows the font size: {} -> {}",
        edited[0],
        big[0]
    );
    style.font_size = 12.5;
    let _ = editor_frame(&ctx, size, &mut file, &style);

    // Folding hides the rows of the folded block from the wrap layout.
    file.buffer
        .set_cursor(oxicode::editor::Pos::new(0, 0), false);
    file.view.folds.ensure(&file.buffer);
    file.view.folds.toggle(0);
    let _ = editor_frame(&ctx, size, &mut file, &style);
    let folded = file.view.wrap_layout.as_ref().unwrap().heights().to_vec();
    assert_eq!(folded[1], 0.0, "folded lines take no wrapped space");
    assert!(folded[9] > 0.0, "lines after the fold keep their rows");

    // Moving the caret into a folded block opens it again under wrap.
    file.buffer
        .set_cursor(oxicode::editor::Pos::new(3, 0), false);
    let _ = editor_frame(&ctx, size, &mut file, &style);
    assert!(
        !file.view.folds.hidden(3),
        "the caret reveals its folded line"
    );
    let opened = file.view.wrap_layout.as_ref().unwrap().heights().to_vec();
    assert!(opened[3] > 0.0, "the revealed line is laid out again");
}

#[test]
fn wrap_turned_off_keeps_horizontal_layout() {
    let ctx = context();
    let size = vec2(1000.0, 620.0);
    let mut file = OpenFile::new(Buffer::from_text(
        Some(PathBuf::from("nowrap.rs")),
        &fixture(),
    ));
    let style = style(false);
    let _ = editor_frame(&ctx, size, &mut file, &style);
    assert!(file.view.wrap_layout.is_none(), "word wrap stays opt-in");
    let output = editor_frame(&ctx, size, &mut file, &style);
    assert_inside(&output, size);
}
