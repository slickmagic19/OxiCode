//! Headless renders for the VS Code-like in-file find/replace card: focus,
//! match counter, replace row, and the vertical centring of the magnifier
//! against the Find text row at both supported window sizes.

use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use egui::epaint::{ClippedPrimitive, Mesh, Primitive};
use egui::{pos2, vec2, Context, Event, RawInput, Rect, Shape, TextureId, Vec2};

use oxicode::editor::Buffer;
use oxicode::theme::{self, DARK};
use oxicode::ui::editor_view::{self, EditorStyle, OpenFile};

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
        show_indents: false,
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
    let dir = std::env::var("W59_RENDER_DIR").unwrap_or_else(|_| {
        r"C:\Users\Superior\.capy\artifacts\captain-cap-oxi\renders\W59-2".into()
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

const TABS_H: f32 = 36.0;

/// Renders the editor under a fake 36px tab strip for three frames, writes the
/// PNG and returns the last frame's output.
fn run_frame(
    ctx: &Context,
    size: Vec2,
    file: &mut OpenFile,
    events: Vec<Event>,
    textures: &mut TexMap,
) -> egui::FullOutput {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
        events,
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| {
        egui::Panel::top("fake-tab-strip")
            .exact_size(TABS_H)
            .frame(egui::Frame::new().fill(DARK.panel))
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new("main.rs")
                        .size(12.0)
                        .color(DARK.text_dim),
                );
            });
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = editor_view::show(ui, file, &DARK, &style());
        });
    });
    apply_deltas(textures, &out.textures_delta);
    out.textures_delta.clear();
    out
}

fn capture(ctx: &Context, size: Vec2, name: &str, file: &mut OpenFile) -> egui::FullOutput {
    let mut textures = TexMap::new();
    let mut shapes = Vec::new();
    for _ in 0..3 {
        shapes = run_frame(ctx, size, file, Vec::new(), &mut textures).shapes;
    }
    let output = egui::FullOutput {
        shapes,
        ..Default::default()
    };
    assert_inside(&output, size);
    let prims = ctx.tessellate(output.shapes.clone(), 1.0);
    let (w, h) = (size.x as usize, size.y as usize);
    let rgba = rasterize(w, h, DARK.bg, &prims, &textures);
    let path = render_dir().join(name);
    save_png(&path, w, h, &rgba);
    println!("wrote {}", path.display());
    output
}

fn text_shape(output: &egui::FullOutput, text: &str) -> Option<egui::epaint::TextShape> {
    output.shapes.iter().find_map(|s| match &s.shape {
        Shape::Text(t) if t.galley.text() == text => Some(t.clone()),
        _ => None,
    })
}

fn all_texts(output: &egui::FullOutput) -> Vec<String> {
    output
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect()
}

/// The painted card background: the surface-filled rounded rect of the find
/// widget near the top-right of the editor.
fn card_rect(output: &egui::FullOutput) -> Option<Rect> {
    let mut best: Option<Rect> = None;
    for shape in &output.shapes {
        if let Shape::Rect(r) = &shape.shape {
            if r.fill.r() == DARK.surface.r()
                && r.fill.g() == DARK.surface.g()
                && r.fill.b() == DARK.surface.b()
                && r.rect.width() >= 300.0
                && r.rect.height() >= 40.0
            {
                best = Some(match best {
                    Some(prev)
                        if prev.width() * prev.height() > r.rect.width() * r.rect.height() =>
                    {
                        prev
                    }
                    _ => r.rect,
                });
            }
        }
    }
    best
}

fn fixture() -> String {
    [
        "fn main() {",
        "    let id = id + id;",
        "    let other = id;",
        "    if id > 0 {",
        "        println!(\"id {id}\");",
        "    }",
        "}",
        "",
    ]
    .join("\n")
}

#[test]
fn find_card_centres_the_magnifier_with_the_find_text() {
    for (label, size) in [
        ("1280x720", vec2(1280.0, 720.0)),
        ("1000x620", vec2(1000.0, 620.0)),
    ] {
        let mut file = OpenFile::new(Buffer::from_text(
            Some(PathBuf::from("main.rs")),
            &fixture(),
        ));
        file.view.open_find(&file.buffer, false);
        file.view.find_query.clear();
        let ctx = context();
        let name = format!("find-bar-{label}.png");
        let output = capture(&ctx, size, &name, &mut file);
        assert!(
            ctx.memory(|m| m.focused()).is_some(),
            "{label}: the Find field holds keyboard focus"
        );
        // Typing goes straight into the Find field, not the editor.
        let mut textures = TexMap::new();
        let _ = run_frame(
            &ctx,
            size,
            &mut file,
            vec![Event::Text("id".into())],
            &mut textures,
        );
        assert_eq!(
            file.view.find_query, "id",
            "{label}: typing without clicking lands in the Find box"
        );
        assert!(
            file.buffer.text().contains("let id = id + id;"),
            "{label}: the buffer text is untouched"
        );

        let icon = text_shape(&output, oxicode::icons::Icon::Search.glyph())
            .expect("the magnifier glyph is painted");
        let icon_ink = oxicode::design::ink_bounds(&icon.galley).expect("magnifier ink");
        let icon_cy = icon.pos.y + icon_ink.center().y;
        let hint = text_shape(&output, "Find").expect("the Find placeholder is painted");
        let text_cy = hint.pos.y + hint.galley.size().y * 0.5;
        assert!(
            (icon_cy - text_cy).abs() <= 1.0,
            "{label}: magnifier ink centre {icon_cy} vs Find text centre {text_cy}"
        );

        let card = card_rect(&output).expect("the find card is drawn");
        assert!(
            card.top() >= TABS_H,
            "{label}: card top {} overlaps the tab strip ending at {TABS_H}",
            card.top()
        );
        assert!(
            card.right() <= size.x - 4.0,
            "{label}: card stays inside the window"
        );
        assert!(file.view.find_open, "the widget stays open after focusing");
    }
}

#[test]
fn find_card_shows_count_and_replace_row() {
    for (label, size) in [
        ("1280x720", vec2(1280.0, 720.0)),
        ("1000x620", vec2(1000.0, 620.0)),
    ] {
        let mut file = OpenFile::new(Buffer::from_text(
            Some(PathBuf::from("main.rs")),
            &fixture(),
        ));
        file.view.open_find(&file.buffer, true);
        file.view.find_query = "id".into();
        file.view.replace_text.clear();
        let ctx = context();
        let name = format!("find-replace-{label}.png");
        let output = capture(&ctx, size, &name, &mut file);
        // Ctrl+H puts the caret in the Replace field, so typing lands there.
        let mut textures = TexMap::new();
        let _ = run_frame(
            &ctx,
            size,
            &mut file,
            vec![Event::Text("key".into())],
            &mut textures,
        );
        assert_eq!(
            file.view.replace_text, "key",
            "{label}: typing lands in the Replace box"
        );
        assert_eq!(
            file.view.find_query, "id",
            "{label}: Find query is unchanged"
        );
        let texts = all_texts(&output);
        assert!(
            texts.iter().any(|t| t == "1 of 7"),
            "{label}: the counter reads the current match of the total: {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t == "Replace"),
            "single Replace button"
        );
        assert!(
            texts.iter().any(|t| t == "Replace All"),
            "Replace All button"
        );
        assert!(texts.iter().any(|t| t == "Aa"), "case toggle");
        assert!(texts.iter().any(|t| t == "ab"), "whole-word toggle");
        assert!(texts.iter().any(|t| t == ".*"), "regex toggle");
        let card = card_rect(&output).expect("the find card is drawn");
        assert!(card.top() >= TABS_H, "{label}: card below the tab strip");
        assert!(
            card.height() >= 60.0,
            "{label}: the replace row expands the card ({} tall)",
            card.height()
        );
    }
}

#[test]
fn find_card_says_no_results_when_nothing_matches() {
    let size = vec2(1280.0, 720.0);
    let mut file = OpenFile::new(Buffer::from_text(
        Some(PathBuf::from("main.rs")),
        &fixture(),
    ));
    file.view.open_find(&file.buffer, false);
    file.view.find_query = "zzz".into();
    file.view.find_focus = false;
    let ctx = context();
    let output = capture(&ctx, size, "find-no-results-1280x720.png", &mut file);
    let texts = all_texts(&output);
    assert!(
        texts.iter().any(|t| t == "No results"),
        "empty matches show No results: {texts:?}"
    );
}

#[test]
fn ctrl_f_prefills_the_word_under_the_caret_selected_for_replacement() {
    let size = vec2(1280.0, 720.0);
    let mut file = OpenFile::new(Buffer::from_text(
        Some(PathBuf::from("main.rs")),
        &fixture(),
    ));
    file.buffer
        .set_cursor(oxicode::editor::Pos::new(1, 9), false);
    file.view.open_find(&file.buffer, false);
    assert_eq!(
        file.view.find_query, "id",
        "the word under the caret prefills Find"
    );
    let ctx = context();
    let mut textures = TexMap::new();
    for _ in 0..3 {
        let _ = run_frame(&ctx, size, &mut file, Vec::new(), &mut textures);
    }
    // Typing replaces the prefilled query instead of appending to it.
    let _ = run_frame(
        &ctx,
        size,
        &mut file,
        vec![Event::Text("key".into())],
        &mut textures,
    );
    assert_eq!(
        file.view.find_query, "key",
        "the prefilled query is selected, so typing swaps it out"
    );
}
