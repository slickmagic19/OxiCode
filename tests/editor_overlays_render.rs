//! Headless renders for OXIC-59: sticky scroll headers, whitespace glyphs and
//! ruler, and the right-side minimap with click/drag-to-scroll.

use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use egui::epaint::{ClippedPrimitive, Mesh, Primitive};
use egui::{
    pos2, vec2, Color32, Context, Event, PointerButton, Pos2, RawInput, Rect, Shape, TextureId,
    Vec2,
};

use oxicode::config::WhitespaceMode;
use oxicode::editor::{Buffer, Pos};
use oxicode::theme::{self, DARK};
use oxicode::ui::editor_view::{self, sticky_fill, EditorStyle, OpenFile};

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
        sticky: 2,
        whitespace: WhitespaceMode::All,
        ruler: 60,
        minimap: true,
        indent: None,
        problems: Vec::new(),
        breakpoints: Vec::new(),
        execution_line: None,
    }
}

fn fixture() -> String {
    let mut lines = vec!["fn outer_scope() {".to_string()];
    for i in 0..30 {
        lines.push(format!("    let outer_line_{i} = {i};"));
    }
    lines.push("    if condition {".to_string());
    for i in 0..120 {
        lines.push(format!("        let inner_line_{i} = {i} + 1;"));
    }
    lines.push("    }".to_string());
    lines.push("}".to_string());
    lines.join("\n") + "\n"
}

fn editor_file() -> OpenFile {
    OpenFile::new(Buffer::from_text(
        Some(PathBuf::from("overlays.rs")),
        &fixture(),
    ))
}

/// A file scrolled into the inner block with the caret there too, so the
/// editor's reveal pass keeps the scroll position we set.
fn scrolled_file(row_h: f32) -> OpenFile {
    let mut file = editor_file();
    file.buffer.set_cursor(Pos::new(90, 0), false);
    file.view.seen_cursor = Some(file.buffer.cursor);
    file.view.scroll_y = 70.0 * row_h;
    file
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

fn render_dir() -> PathBuf {
    let dir = std::env::var("OVERLAY_RENDER_DIR").unwrap_or_else(|_| {
        r"C:\Users\Superior\.capy\artifacts\captain-cap-oxi\renders\W5-3".into()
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

fn capture(
    ctx: &Context,
    size: Vec2,
    background: Color32,
    name: &str,
    mut build: impl FnMut(&mut egui::Ui),
) -> egui::FullOutput {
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
    let prims = ctx.tessellate(output.shapes.clone(), 1.0);
    let (w, h) = (size.x as usize, size.y as usize);
    let rgba = rasterize(w, h, background, &prims, &textures);
    let path = render_dir().join(name);
    save_png(&path, w, h, &rgba);
    output
}

fn run_frame(
    ctx: &Context,
    size: Vec2,
    file: &mut OpenFile,
    style: &EditorStyle,
    events: Vec<Event>,
) -> egui::FullOutput {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
        events,
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = editor_view::show(ui, file, &DARK, style);
        });
    });
    out.textures_delta.clear();
    out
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

fn text_shapes(output: &egui::FullOutput) -> Vec<(String, Pos2)> {
    let mut out = Vec::new();
    for shape in &output.shapes {
        if let Shape::Text(text) = &shape.shape {
            out.push((text.galley.text().to_string(), text.pos));
        }
    }
    out
}

fn rect_shapes(output: &egui::FullOutput) -> Vec<(Rect, Color32)> {
    let mut out = Vec::new();
    for shape in &output.shapes {
        if let Shape::Rect(rect) = &shape.shape {
            out.push((rect.rect, rect.fill));
        }
    }
    out
}

fn circle_count(output: &egui::FullOutput) -> usize {
    output
        .shapes
        .iter()
        .filter(|s| matches!(s.shape, Shape::Circle(_)))
        .count()
}

struct Overlays {
    sticky_texts: Vec<(String, Pos2)>,
    sticky_band: Option<Rect>,
    ruler: Option<Rect>,
    minimap_canvas: Option<Rect>,
    minimap_marks: usize,
    minimap_indicator: Option<Rect>,
    dots: usize,
}

fn find_overlays(output: &egui::FullOutput, size: Vec2) -> Overlays {
    let texts = text_shapes(output);
    let sticky_texts = texts
        .iter()
        .filter(|(t, p)| (t.contains("outer_scope") || t.contains("if condition")) && p.y < 70.0)
        .cloned()
        .collect();
    let rects = rect_shapes(output);
    let band_fill = sticky_fill(&DARK);
    let sticky_band = rects
        .iter()
        .find(|(r, f)| *f == band_fill && r.height() > 5.0 && r.top() < 80.0)
        .map(|(r, _)| *r);
    // Ruler: a one-pixel-wide column running the full text height.
    let ruler = rects
        .iter()
        .find(|(r, _)| r.width() <= 1.6 && r.height() > 120.0 && r.right() < size.x - 100.0)
        .map(|(r, _)| *r);
    let minimap_canvas = rects
        .iter()
        .find(|(r, f)| {
            *f == oxicode::ui::minimap::canvas_color(&DARK)
                && (r.width() - oxicode::ui::minimap::WIDTH).abs() < 1.0
                && r.left() > size.x - 150.0
        })
        .map(|(r, _)| *r);
    let canvas = minimap_canvas.unwrap_or(Rect::NOTHING);
    let bar_alpha = (255.0 * oxicode::ui::minimap::BAR_ALPHA + 0.5) as u8;
    let minimap_marks = rects
        .iter()
        .filter(|(r, f)| {
            f.a() == bar_alpha
                && r.left() >= canvas.left()
                && r.right() <= canvas.right() + 1.0
                && r.top() >= canvas.top() - 1.0
                && r.bottom() <= canvas.bottom() + 1.0
                && r.height() <= oxicode::ui::minimap::BAR_HEIGHT + 0.1
        })
        .count();
    let minimap_indicator = rects
        .iter()
        .find(|(r, f)| *f == DARK.wash(20) && canvas.contains_rect(*r))
        .map(|(r, _)| *r);
    Overlays {
        sticky_texts,
        sticky_band,
        ruler,
        minimap_canvas,
        minimap_marks,
        minimap_indicator,
        dots: circle_count(output),
    }
}

#[test]
fn editor_overlays_render_at_both_window_sizes() {
    for size in [vec2(1280.0, 720.0), vec2(1000.0, 620.0)] {
        let ctx = context();
        let style = style(false);
        let font = theme::mono_font(style.font_size);
        let row_h = ctx.fonts_mut(|f| f.row_height(&font)).max(10.0);
        // Scroll deep into the inner block so both enclosing headers pin.
        let mut file = scrolled_file(row_h);
        let name = format!("overlays-{}x{}.png", size.x as u32, size.y as u32);
        let output = capture(&ctx, size, DARK.bg, &name, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = editor_view::show(ui, &mut file, &DARK, &style);
            });
        });
        let found = find_overlays(&output, size);
        assert!(
            found
                .sticky_texts
                .iter()
                .any(|(t, _)| t.contains("outer_scope")),
            "outer scope header pinned at the top: {:?}",
            found.sticky_texts
        );
        assert!(
            found
                .sticky_texts
                .iter()
                .any(|(t, _)| t.contains("if condition")),
            "inner scope header pinned below it: {:?}",
            found.sticky_texts
        );
        let band = found.sticky_band.expect("sticky band fill painted");
        assert!(
            band.height() >= row_h * 1.5 && band.height() <= row_h * 3.0,
            "band covers the two header rows: {} (row {})",
            band.height(),
            row_h
        );
        for (text, pos) in &found.sticky_texts {
            assert!(
                pos.y >= band.top() - 1.0 && pos.y < band.bottom() + 1.0,
                "pinned header {text:?} sits inside the band: {} outside {:?}",
                pos.y,
                band
            );
        }
        let ruler = found.ruler.expect("ruler painted");
        // The ruler sits at column 60 from the text origin, which is the x of
        // an unindented line's galley.
        let origin = text_shapes(&output)
            .into_iter()
            .find(|(t, _)| t.contains("outer_line_") || t.contains("inner_line_"))
            .map(|(_, p)| p.x);
        let char_w = ctx.fonts_mut(|f| f.glyph_width(&font, '0'));
        if let Some(origin) = origin {
            let expected = origin + 60.0 * char_w;
            assert!(
                (ruler.left() - expected).abs() < 2.5,
                "ruler at {} expected {}",
                ruler.left(),
                expected
            );
        }
        let canvas = found.minimap_canvas.expect("minimap canvas painted");
        assert!(
            (canvas.width() - oxicode::ui::minimap::WIDTH).abs() < 1.0,
            "minimap canvas is {}pt wide",
            oxicode::ui::minimap::WIDTH
        );
        assert!(
            oxicode::ui::minimap::WIDTH <= 60.0 && canvas.width() <= 61.0,
            "minimap stays a 60pt sliver, got {}",
            canvas.width()
        );
        assert!(
            oxicode::ui::minimap::BAR_HEIGHT <= 1.0 && oxicode::ui::minimap::MAX_PITCH <= 2.0,
            "minimap bars stay thin with a 2pt pitch cap"
        );
        assert!(
            found.minimap_marks > 20,
            "minimap line bars painted: {} marks",
            found.minimap_marks
        );
        let indicator = found.minimap_indicator.expect("viewport indicator painted");
        assert!(indicator.height() < canvas.height());
        assert!(found.dots > 50, "whitespace dots painted: {}", found.dots);

        // Click the middle of the minimap: the view scrolls to centre there.
        let mut file = scrolled_file(row_h);
        let _ = run_frame(&ctx, size, &mut file, &style, Vec::new());
        let _ = run_frame(&ctx, size, &mut file, &style, Vec::new());
        let before = file.view.scroll_y;
        // Click the track below the slider thumb (clicking the thumb itself
        // keeps the scroll where it is, like VS Code's slider).
        let mid = pos2(canvas.center().x, canvas.top() + canvas.height() * 0.85);
        let _ = run_frame(&ctx, size, &mut file, &style, click_events(mid));
        let clicked = file.view.scroll_y;
        assert!(
            (clicked - before).abs() > 30.0,
            "minimap click scrolls the view: {before} -> {clicked}"
        );
        assert!(
            clicked > 100.0 && clicked < 4000.0,
            "click lands inside the document: {clicked}"
        );

        // Drag from the middle toward the top: scroll follows the pointer.
        let down = vec![
            Event::PointerMoved(mid),
            Event::PointerButton {
                pos: mid,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let _ = run_frame(&ctx, size, &mut file, &style, down);
        let near_top = pos2(mid.x, canvas.top() + 2.0);
        let _ = run_frame(
            &ctx,
            size,
            &mut file,
            &style,
            vec![Event::PointerMoved(near_top)],
        );
        assert!(
            file.view.scroll_y < 60.0,
            "dragging to the minimap top scrolls to the start: {}",
            file.view.scroll_y
        );
    }
}

#[test]
fn wrapped_editor_keeps_sticky_headers_ruler_and_minimap() {
    let ctx = context();
    let size = vec2(1000.0, 620.0);
    let style = style(true);
    let font = theme::mono_font(style.font_size);
    let row_h = ctx.fonts_mut(|f| f.row_height(&font)).max(10.0);
    let mut file = scrolled_file(row_h);
    let output = capture(&ctx, size, DARK.bg, "overlays-wrap-1000x620.png", |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = editor_view::show(ui, &mut file, &DARK, &style);
        });
    });
    let found = find_overlays(&output, size);
    assert!(
        found
            .sticky_texts
            .iter()
            .any(|(t, _)| t.contains("outer_scope")),
        "wrapped editor pins the enclosing scope: {:?}",
        found.sticky_texts
    );
    assert!(found.ruler.is_some(), "wrapped editor draws the ruler");
    assert!(found.minimap_marks > 20, "wrapped editor draws the minimap");
}

#[test]
fn overlays_disappear_when_switched_off() {
    let ctx = context();
    let size = vec2(1000.0, 620.0);
    let mut plain = style(false);
    plain.sticky = 0;
    plain.whitespace = WhitespaceMode::Off;
    plain.ruler = 0;
    plain.minimap = false;
    let font = theme::mono_font(plain.font_size);
    let row_h = ctx.fonts_mut(|f| f.row_height(&font)).max(10.0);
    let mut file = scrolled_file(row_h);
    let output = capture(&ctx, size, DARK.bg, "overlays-off-1000x620.png", |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = editor_view::show(ui, &mut file, &DARK, &plain);
        });
    });
    let found = find_overlays(&output, size);
    assert!(found.sticky_texts.is_empty(), "no pinned headers when off");
    assert!(found.sticky_band.is_none());
    assert!(found.ruler.is_none(), "no ruler at column 0");
    assert!(found.minimap_canvas.is_none(), "no minimap when disabled");
    assert_eq!(found.dots, 0, "no whitespace marks when off");
}
