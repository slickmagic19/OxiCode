//! Headless renders for the visual editor upgrades: indent guides, rainbow
//! brackets with pair highlighting, and code folding (chevrons, pill, folds).

use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use egui::epaint::{ClippedPrimitive, Mesh, Primitive};
use egui::{
    pos2, vec2, Color32, Context, Event, PointerButton, Pos2, RawInput, Rect, Shape, TextureId,
    Vec2,
};

use oxicode::editor::{Buffer, Pos};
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

fn fixture() -> String {
    [
        "/// Loads the workspace summary.",
        "/// Returns the cached value when fresh.",
        "/// Otherwise recomputes it.",
        "pub fn summary(items: &[Item]) -> u32 {",
        "    let total = items.iter().map(|item| {",
        "        let weight = item.weight();",
        "        weight.max(1)",
        "    }).sum();",
        "    /* Multi-line note:",
        "       explains the fold above. */",
        "    if total > 0 {",
        "        let nested = (total + 1);",
        "        nested",
        "    } else {",
        "        0",
        "    }",
        "}",
        "",
    ]
    .join("\n")
}

const FOLD_LINE: usize = 4;

/// The fixture with the closure block folded and the caret beside a paren.
fn folded_file(text: &str) -> OpenFile {
    let mut file = OpenFile::new(Buffer::from_text(Some(PathBuf::from("visuals.rs")), text));
    file.view.folds.ensure(&file.buffer);
    file.view.folds.toggle(FOLD_LINE);
    file.buffer.set_cursor(Pos::new(11, 22), false);
    file
}

fn text_shapes<'a>(output: &'a egui::FullOutput) -> Vec<(String, Pos2, Color32, Option<Color32>)> {
    let mut out = Vec::new();
    for shape in &output.shapes {
        if let Shape::Text(text) = &shape.shape {
            let section_color = text
                .galley
                .job
                .sections
                .first()
                .map(|s| s.format.color)
                .unwrap_or(Color32::PLACEHOLDER);
            out.push((
                text.galley.text().to_string(),
                text.pos,
                section_color,
                text.override_text_color,
            ));
        }
    }
    out
}

fn shape_visible(shape: &egui::epaint::ClippedShape) -> bool {
    shape
        .shape
        .visual_bounding_rect()
        .intersect(shape.clip_rect)
        .is_positive()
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
    let dir = std::env::var("VISUAL_RENDER_DIR").unwrap_or_else(|_| {
        r"C:\Users\Superior\.capy\artifacts\captain-cap-oxi\renders\OXIC-48".into()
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
    assert_inside(&output, size);
    let prims = ctx.tessellate(output.shapes.clone(), 1.0);
    let (w, h) = (size.x as usize, size.y as usize);
    let rgba = rasterize(w, h, background, &prims, &textures);
    let path = render_dir().join(name);
    save_png(&path, w, h, &rgba);
    println!("wrote {}", path.display());
    output
}

fn render_direct(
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
fn visual_upgrades_render_at_both_window_sizes() {
    for size in [vec2(1280.0, 720.0), vec2(1000.0, 620.0)] {
        let ctx = context();
        let mut file = folded_file(&fixture());
        let style = style(false);
        let name = format!("visuals-{}x{}.png", size.x as u32, size.y as u32);
        let output = capture(&ctx, size, DARK.bg, &name, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = editor_view::show(ui, &mut file, &DARK, &style);
            });
        });

        // Folding hid the closure body and shows a count pill on its opener.
        assert!(file.view.folds.is_folded(FOLD_LINE), "fold applied");
        assert!(file.view.folds.hidden(5) && file.view.folds.hidden(7));
        assert!(
            !file.view.folds.hidden(8),
            "lines after the fold stay visible"
        );
        let texts = text_shapes(&output);
        let pill = texts
            .iter()
            .find(|(t, ..)| t.contains("⋯") && t.contains("3 lines"))
            .unwrap_or_else(|| {
                panic!(
                    "fold pill missing; texts: {:?}",
                    texts.iter().take(40).map(|t| &t.0).collect::<Vec<_>>()
                )
            });
        assert!(
            pill.1.y > 0.0 && pill.1.y < size.y,
            "pill sits inside the window at {:?}",
            pill.1
        );
        assert!(
            !texts.iter().any(|(t, ..)| t.contains("weight.max(1)")),
            "hidden fold lines are not painted"
        );

        // Indent guides: thin vertical border_soft lines inside the text pane.
        let guides = output
            .shapes
            .iter()
            .filter(|s| shape_visible(s))
            .filter(|s| match &s.shape {
                Shape::LineSegment { points, stroke } => {
                    stroke.color == DARK.border_soft
                        && (points[0].x - points[1].x).abs() < 0.01
                        && (points[1].y - points[0].y).abs() > 8.0
                }
                _ => false,
            })
            .count();
        assert!(guides >= 4, "indent guides painted, found {guides}");

        // Rainbow brackets: brace/paren glyphs painted in at least two
        // depth colours from the theme.
        let hues = [DARK.syn_num, DARK.syn_kw, DARK.blue, DARK.green];
        let mut depth_colors = std::collections::HashSet::new();
        for shape in &output.shapes {
            if let Shape::Text(text) = &shape.shape {
                let glyph = text.galley.text();
                if !matches!(glyph, "(" | ")" | "{" | "}" | "[" | "]") {
                    continue;
                }
                let color = text
                    .override_text_color
                    .or_else(|| text.galley.job.sections.first().map(|s| s.format.color));
                if let Some(c) = color {
                    for (i, h) in hues.iter().enumerate() {
                        if c == *h || c == h.gamma_multiply(1.0) {
                            depth_colors.insert(i);
                        }
                    }
                }
            }
        }
        assert!(
            depth_colors.len() >= 2,
            "brackets should cycle through depth colours, saw {depth_colors:?}"
        );

        // Matching-bracket highlight: selection-filled boxes with an accent
        // outline around the two parens next to the caret.
        let filled = output.shapes.iter().any(|s| match &s.shape {
            Shape::Rect(r) => {
                r.fill == DARK.selection && r.rect.width() < 40.0 && r.rect.height() < 30.0
            }
            _ => false,
        });
        let outlined = output.shapes.iter().any(|s| match &s.shape {
            Shape::Rect(r) => {
                r.stroke.width > 0.0
                    && r.stroke.color == DARK.accent.gamma_multiply(0.55)
                    && r.rect.width() < 40.0
                    && r.rect.height() < 30.0
            }
            _ => false,
        });
        assert!(filled && outlined, "bracket pair highlight painted");
    }
}

#[test]
fn visual_upgrades_render_wrapped() {
    for size in [vec2(1280.0, 720.0), vec2(1000.0, 620.0)] {
        let ctx = context();
        let mut file = folded_file(&fixture());
        let style = style(true);
        let name = format!("visuals-wrap-{}x{}.png", size.x as u32, size.y as u32);
        let output = capture(&ctx, size, DARK.bg, &name, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = editor_view::show(ui, &mut file, &DARK, &style);
            });
        });
        let texts = text_shapes(&output);
        assert!(
            texts
                .iter()
                .any(|(t, ..)| t.contains("⋯") && t.contains("3 lines")),
            "wrapped layout shows the fold pill"
        );
        let layout = file.view.wrap_layout.as_ref().expect("wrap layout");
        assert_eq!(
            layout.heights()[5],
            0.0,
            "folded lines take no wrapped space"
        );
        assert!(
            layout.heights()[8] > 0.0,
            "lines after the fold keep their space"
        );
    }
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

#[test]
fn clicking_the_fold_pill_unfolds_the_block() {
    let ctx = context();
    let size = vec2(900.0, 620.0);
    let mut file = folded_file(&fixture());
    let style = style(false);
    let first = render_direct(&ctx, size, &mut file, &style);
    let pill = text_shapes(&first)
        .into_iter()
        .find(|(t, ..)| t.contains("⋯"))
        .expect("fold pill painted");
    // Click the pill centre once (pointer press and release in one frame).
    let at = pill.1 + vec2(24.0, 6.0);
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
        events: click_events(at),
        focused: true,
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = editor_view::show(ui, &mut file, &DARK, &style);
        });
    });
    out.textures_delta.clear();
    assert!(
        !file.view.folds.is_folded(FOLD_LINE),
        "clicking the pill unfolds the region"
    );
    assert!(!file.view.folds.hidden(5));
    assert_eq!(
        file.buffer.cursor,
        Pos::new(11, 22),
        "the pill click does not move the caret"
    );
}

#[test]
fn clicking_a_collapsed_chevron_toggles_the_fold() {
    let ctx = context();
    let size = vec2(900.0, 620.0);
    let mut file = OpenFile::new(Buffer::from_text(
        Some(PathBuf::from("visuals.rs")),
        &fixture(),
    ));
    file.view.folds.ensure(&file.buffer);
    file.view.folds.toggle(FOLD_LINE);
    let style = style(false);
    let frame = render_direct(&ctx, size, &mut file, &style);
    let font = theme::mono_font(style.font_size);
    let (row_h, char_w) = ctx.fonts_mut(|f| (f.row_height(&font), f.glyph_width(&font, '0')));
    // The gutter carries the digits, the fold column and the breakpoint column.
    let gutter_w = 2.0 * char_w + 24.0 + 14.0;
    let separator = frame
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::LineSegment { points, stroke }
                if stroke.color == DARK.border_soft
                    && (points[0].x - points[1].x).abs() < 0.01
                    && (points[1].y - points[0].y).abs() > 100.0 =>
            {
                Some(points[0].x)
            }
            _ => None,
        })
        .next()
        .expect("gutter separator painted");
    let pill = text_shapes(&frame)
        .into_iter()
        .find(|(t, ..)| t.contains("⋯"))
        .expect("pill painted");
    let row_center = pill.1.y + 7.5;
    let at = pos2(separator - gutter_w + 9.0, row_center);
    assert!(row_h > 0.0);
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
        events: click_events(at),
        focused: true,
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = editor_view::show(ui, &mut file, &DARK, &style);
        });
    });
    out.textures_delta.clear();
    assert!(
        !file.view.folds.is_folded(FOLD_LINE),
        "clicking the chevron unfolds the region"
    );
}
