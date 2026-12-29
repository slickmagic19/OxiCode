//! Headless renders for the VS Code-style minimap: syntax-coloured line bars,
//! the viewport slider, hover highlight and the magnified hover preview.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use egui::epaint::{Mesh, Primitive};
use egui::{
    pos2, vec2, Color32, Context, Event, PointerButton, Pos2, RawInput, Rect, Shape, TextureId,
    Vec2,
};

use oxicode::config::WhitespaceMode;
use oxicode::editor::Buffer;
use oxicode::highlight::Tok;
use oxicode::theme::{self, DARK};
use oxicode::ui::editor_view::{self, EditorStyle, OpenFile};
use oxicode::ui::minimap;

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
        whitespace: WhitespaceMode::Off,
        ruler: 0,
        minimap: true,
        indent: None,
        problems: Vec::new(),
        breakpoints: Vec::new(),
        execution_line: None,
    }
}

fn fixture() -> String {
    let mut lines = vec![
        "// Minimap render fixture: the line silhouette should read like text.".to_string(),
        "use std::collections::HashMap;".to_string(),
        "".to_string(),
        "pub struct Entry {".to_string(),
        "    pub name: String,".to_string(),
        "    pub score: u32,".to_string(),
        "}".to_string(),
        "".to_string(),
        "fn label_for(index: usize) -> String {".to_string(),
        "    let label = \"a long string literal that dominates its own minimap line\";"
            .to_string(),
        "    format!(\"{label}-{index}\")".to_string(),
        "}".to_string(),
        "".to_string(),
        "pub fn summarize(entries: &[Entry]) -> u32 {".to_string(),
        "    let mut total = 0;".to_string(),
        "    let big = 1234567890123456789012345;".to_string(),
        "    for entry in entries {".to_string(),
        "        if entry.score > 10 {".to_string(),
        "            total += 1234567;".to_string(),
        "        } else {".to_string(),
        "            total += 1;".to_string(),
        "        }".to_string(),
        "    }".to_string(),
        "    total".to_string(),
        "}".to_string(),
        "".to_string(),
    ];
    for i in 0..40 {
        lines.push(format!("fn helper_{i}(value: u32) -> u32 {{"));
        lines.push(format!("    let scaled = value * {i} + 3;"));
        lines.push(format!(
            "    // helper_{i} clamps the scaled value before returning it"
        ));
        lines.push(format!("    scaled.min({})", 100 + i));
        lines.push("}".to_string());
        lines.push(String::new());
    }
    lines.join("\n") + "\n"
}

fn fixture_file() -> OpenFile {
    let mut file = OpenFile::new(Buffer::from_text(
        Some(PathBuf::from("minimap_fixture.rs")),
        &fixture(),
    ));
    file.view.scroll_y = 0.0;
    file
}

// ---- rasterizer (same headless pipeline other render tests use) -----------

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
                let r = w0 * ca[0] as f32 + w1 * cb[0] as f32 + w2 * cc[0] as f32;
                let g = w0 * ca[1] as f32 + w1 * cb[1] as f32 + w2 * cc[1] as f32;
                let bl = w0 * ca[2] as f32 + w1 * cb[2] as f32 + w2 * cc[2] as f32;
                let al = w0 * ca[3] as f32 + w1 * cb[3] as f32 + w2 * cc[3] as f32;
                let sr = r * t[0] as f32 / 255.0;
                let sg = g * t[1] as f32 / 255.0;
                let sb = bl * t[2] as f32 / 255.0;
                let sa = al * t[3] as f32 / 255.0 / 255.0;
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
    let dir = std::env::var("MINIMAP_RENDER_DIR").unwrap_or_else(|_| {
        r"C:\Users\Superior\.capy\artifacts\captain-cap-oxi\renders\OXIC-79".into()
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

fn frame(ctx: &Context, size: Vec2, file: &mut OpenFile, events: Vec<Event>) -> egui::FullOutput {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
        events,
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = editor_view::show(ui, file, &DARK, &style());
        });
    });
    out.textures_delta.clear();
    out
}

fn capture(
    ctx: &Context,
    size: Vec2,
    file: &mut OpenFile,
    events: Vec<Event>,
    name: &str,
) -> egui::FullOutput {
    capture_frames(ctx, size, file, events, name, 3)
}

fn capture_frames(
    ctx: &Context,
    size: Vec2,
    file: &mut OpenFile,
    events: Vec<Event>,
    name: &str,
    frames: usize,
) -> egui::FullOutput {
    let mut textures = TexMap::new();
    let mut shapes = Vec::new();
    for _ in 0..frames {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            events: events.clone(),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = editor_view::show(ui, file, &DARK, &style());
            });
        });
        apply_deltas(&mut textures, &out.textures_delta);
        out.textures_delta.clear();
        shapes = out.shapes;
    }
    let bounds = Rect::from_min_size(pos2(0.0, 0.0), size);
    for shape in &shapes {
        let paint = shape
            .shape
            .visual_bounding_rect()
            .intersect(shape.clip_rect);
        if paint.is_positive() {
            assert!(
                bounds.expand(8.0).contains_rect(paint),
                "shape painted outside the window: {paint:?}"
            );
        }
    }
    let prims = ctx.tessellate(shapes.clone(), 1.0);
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
    egui::FullOutput {
        shapes,
        ..Default::default()
    }
}

// ---- shape helpers ----------------------------------------------------------

fn rect_shapes(output: &egui::FullOutput) -> Vec<(Rect, Color32)> {
    output
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Rect(r) => Some((r.rect, r.fill)),
            _ => None,
        })
        .collect()
}

fn minimap_canvas(output: &egui::FullOutput, size: Vec2) -> Rect {
    rect_shapes(output)
        .into_iter()
        .find(|(r, f)| {
            *f == minimap::canvas_color(&DARK)
                && (r.width() - minimap::WIDTH).abs() < 1.0
                && r.left() > size.x - 150.0
                && r.height() > 100.0
        })
        .map(|(r, _)| r)
        .expect("minimap canvas painted")
}

fn bar_shapes(output: &egui::FullOutput, canvas: Rect) -> Vec<(Rect, Color32)> {
    rect_shapes(output)
        .into_iter()
        .filter(|(r, f)| {
            f.a() == (255.0 * minimap::BAR_ALPHA).round() as u8
                && r.left() >= canvas.left()
                && r.right() <= canvas.right() + 0.5
                && r.top() >= canvas.top()
                && r.bottom() <= canvas.bottom() + 0.5
        })
        .collect()
}

fn slider_of(output: &egui::FullOutput, canvas: Rect) -> Option<Rect> {
    rect_shapes(output)
        .into_iter()
        .find(|(r, f)| *f == DARK.wash(20) && canvas.contains_rect(*r) && r.width() > 50.0)
        .map(|(r, _)| r)
}

fn text_shapes(output: &egui::FullOutput) -> Vec<(String, Pos2, f32)> {
    output
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Text(t) => Some((
                t.galley.text().to_string(),
                t.pos,
                t.galley
                    .job
                    .sections
                    .first()
                    .map(|sec| sec.format.font_id.size)
                    .unwrap_or(0.0),
            )),
            _ => None,
        })
        .collect()
}

// ---- tests -------------------------------------------------------------------

#[test]
fn minimap_bars_read_like_text_with_syntax_colours() {
    for (label, size) in [
        ("1280x720", vec2(1280.0, 720.0)),
        ("1000x620", vec2(1000.0, 620.0)),
    ] {
        let ctx = context();
        let mut file = fixture_file();
        let name = format!("minimap-{label}.png");
        let output = capture(&ctx, size, &mut file, Vec::new(), &name);
        let canvas = minimap_canvas(&output, size);
        let inner = minimap::inner_rect(canvas);
        assert!(
            (canvas.width() - minimap::WIDTH).abs() < 0.6,
            "{label}: minimap is ~60pt wide, got {}",
            canvas.width()
        );
        assert!(
            canvas.width() <= 61.0,
            "{label}: minimap reads as a slim sliver ({}pt)",
            canvas.width()
        );
        assert!(
            canvas.right() <= size.x - 10.0 && canvas.right() >= size.x - 40.0,
            "{label}: minimap sits just left of the scrollbar gutter, right = {}",
            canvas.right()
        );

        let bars = bar_shapes(&output, canvas);
        assert!(
            bars.len() >= 150,
            "{label}: one bar per non-empty line (fixture has 200+), painted {}",
            bars.len()
        );
        // Thin bars, text-like heights.
        for (r, _) in &bars {
            assert!(
                r.height() >= 1.0 && r.height() <= minimap::BAR_HEIGHT + 0.05,
                "{label}: bar height {} out of text-like range",
                r.height()
            );
        }
        // Bars start at an indentation-proportional x: both flush-left and
        // indented lines exist, and an indent-4 line is offset ~4pt.
        let mut xs: Vec<f32> = bars.iter().map(|(r, _)| r.left() - inner.left()).collect();
        xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert!(
            xs.iter().any(|&x| x.abs() < 0.05),
            "{label}: top-level lines start flush with the canvas"
        );
        let indented = xs.iter().filter(|&&x| x > 3.0 && x < 9.0).count();
        assert!(
            indented >= 40,
            "{label}: indented lines shift right (found {indented} with x in 4..8)"
        );
        // Widths vary with line length and never pass the right edge.
        let widths: HashSet<i32> = bars
            .iter()
            .map(|(r, _)| (r.width() * 10.0).round() as i32)
            .collect();
        assert!(
            widths.len() >= 10,
            "{label}: bar widths track character counts, only {} distinct widths",
            widths.len()
        );
        for (r, _) in &bars {
            assert!(
                r.right() <= inner.right() + 0.51,
                "{label}: bar {r:?} passes the minimap right edge {:?}",
                inner.right()
            );
        }

        // Syntax colours: comments, keywords, strings and plain text all show up.
        let fills: HashSet<[u8; 4]> = bars.iter().map(|(_, f)| f.to_array()).collect();
        for tok in [Tok::Comment, Tok::Keyword, Tok::Str, Tok::Num, Tok::Plain] {
            let want = minimap::tok_color(&DARK, tok);
            assert!(
                fills.contains(&want.to_array()),
                "{label}: no minimap bars in {:?} colour {want:?}",
                tok
            );
        }
        assert!(
            !fills.contains(&DARK.syn_kw.to_array()),
            "{label}: bars are dimmed to ~0.45 alpha, not full syntax colour"
        );
        let alpha = (255.0 * minimap::BAR_ALPHA + 0.5) as u8;
        assert!(
            fills.iter().all(|f| f[3] == alpha),
            "{label}: every bar uses the soft {alpha} alpha"
        );

        // Left separator: a 1px vertical line on the canvas edge.
        let separator = output.shapes.iter().any(|s| match &s.shape {
            Shape::LineSegment { points, stroke } => {
                stroke.color == DARK.border_soft
                    && (points[0].x - canvas.left()).abs() < 0.6
                    && (points[1].y - points[0].y).abs() > canvas.height() - 1.0
            }
            _ => false,
        });
        assert!(separator, "{label}: left separator line painted");

        // Viewport slider at the top of the document.
        let slider = slider_of(&output, canvas).expect("viewport slider painted");
        assert!(
            (slider.top() - canvas.top()).abs() < 1.0,
            "{label}: slider starts at the top when scroll is 0"
        );
        assert!(
            slider.height() >= minimap::SLIDER_MIN_H && slider.height() < canvas.height(),
            "{label}: slider height {} reflects the visible fraction",
            slider.height()
        );

        // Scrolling the buffer moves the slider down by the scroll fraction.
        file.view.scroll_y = 900.0;
        file.view.seen_cursor = Some(file.buffer.cursor);
        let out2 = frame(&ctx, size, &mut file, Vec::new());
        let _ = out2;
        let out2 = frame(&ctx, size, &mut file, Vec::new());
        let again = minimap_canvas(&out2, size);
        let slider2 = slider_of(&out2, again).expect("slider repainted");
        let frac = (slider2.top() - again.top()) / (again.height() - slider2.height());
        assert!(
            frac > 0.02,
            "{label}: scrolling moves the slider down (frac {frac:.3})"
        );
        let scrolled = file.view.scroll_y;
        let _ = scrolled;
    }
}

#[test]
fn minimap_hover_highlights_line_and_shows_preview() {
    let size = vec2(1280.0, 720.0);
    let scratch = context();
    let mut scratch_file = fixture_file();
    let _ = frame(&scratch, size, &mut scratch_file, Vec::new());
    let out = frame(&scratch, size, &mut scratch_file, Vec::new());
    let canvas = minimap_canvas(&out, size);

    let hover = pos2(canvas.center().x, canvas.top() + canvas.height() * 0.25);
    // The preview waits for the pointer to settle: a quick pass-through keeps
    // the line highlight but must not open the preview card.
    let early = frame(
        &scratch,
        size,
        &mut scratch_file,
        vec![Event::PointerMoved(hover)],
    );
    let early_card = rect_shapes(&early).into_iter().any(|(r, f)| {
        f == DARK.panel_soft && r.width() >= 190.0 && r.right() < canvas.left() + 1.0
    });
    assert!(
        !early_card,
        "preview stays hidden while the pointer is still settling"
    );
    // Resting on the minimap for longer than HOVER_DELAY opens the preview.
    let ctx = context();
    let mut file = fixture_file();
    let out = capture_frames(
        &ctx,
        size,
        &mut file,
        vec![Event::PointerMoved(hover)],
        "minimap-hover-1280x720.png",
        24,
    );
    // Hover band: a wash(22) rect inside the canvas covering one line row.
    let band = rect_shapes(&out).into_iter().find(|(r, f)| {
        *f == DARK.wash(22) && canvas.contains_rect(*r) && r.width() > 50.0 && r.height() <= 4.0
    });
    assert!(
        band.is_some(),
        "hovering the minimap highlights the nearest line"
    );

    // Preview card sits left of the minimap, trimmed to ~240pt and shows
    // fixture source lines.
    let preview_rect = rect_shapes(&out).into_iter().find(|(r, f)| {
        *f == DARK.panel_soft
            && r.width() >= minimap::PREVIEW_W - 40.0
            && r.width() <= minimap::PREVIEW_W + 1.0
            && (r.right() - (canvas.left() - 8.0)).abs() < 1.0
    });
    assert!(
        preview_rect.is_some(),
        "hover preview card painted left of the minimap"
    );
    let preview = preview_rect.unwrap().0;
    assert!(
        (preview.width() - minimap::PREVIEW_W).abs() < 1.0,
        "preview card is trimmed to {}pt, got {}",
        minimap::PREVIEW_W,
        preview.width()
    );
    assert!(
        minimap::PREVIEW_W <= 240.0,
        "preview stays compact left of the minimap"
    );
    let texts = text_shapes(&out);
    let inside: Vec<&(String, Pos2, f32)> = texts
        .iter()
        .filter(|(_, p, sz)| {
            *sz > 13.5
                && p.x >= preview.left()
                && p.x <= preview.right()
                && p.y >= preview.top()
                && p.y <= preview.bottom()
        })
        .collect();
    assert_eq!(
        inside.len(),
        minimap::PREVIEW_LINES,
        "preview shows 8 magnified source lines, found {:?}",
        inside.iter().map(|(t, _, _)| t).collect::<Vec<_>>()
    );
    assert!(
        inside
            .iter()
            .any(|(t, _, _)| t.contains("helper_") || t.contains("Entry") || t.contains("minimap")),
        "preview shows source text: {:?}",
        inside.iter().map(|(t, _, _)| t).collect::<Vec<_>>()
    );

    // Moving off the minimap clears the hover state.
    let out = frame(
        &ctx,
        size,
        &mut file,
        vec![Event::PointerMoved(pos2(40.0, 40.0))],
    );
    let band_gone = !rect_shapes(&out)
        .into_iter()
        .any(|(r, f)| f == DARK.wash(22) && canvas.contains_rect(r) && r.width() > 50.0);
    assert!(band_gone, "hover highlight clears when the pointer leaves");
}

#[test]
fn minimap_click_and_drag_scroll_the_editor() {
    let ctx = context();
    let size = vec2(1000.0, 620.0);
    let mut file = fixture_file();
    let _ = frame(&ctx, size, &mut file, Vec::new());
    let out = frame(&ctx, size, &mut file, Vec::new());
    let canvas = minimap_canvas(&out, size);

    // Click low on the track: the view jumps to centre there.
    let target = pos2(canvas.center().x, canvas.top() + canvas.height() * 0.7);
    let click = vec![
        Event::PointerMoved(target),
        Event::PointerButton {
            pos: target,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        Event::PointerButton {
            pos: target,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
    ];
    let out = frame(&ctx, size, &mut file, click);
    let after_click = file.view.scroll_y;
    assert!(
        after_click > 100.0,
        "clicking low on the minimap scrolls down, got {after_click}"
    );
    let slider = slider_of(&out, canvas).expect("slider after click");
    assert!(
        slider.top() > canvas.top() + 5.0,
        "slider moved down after click: {slider:?} in {canvas:?}"
    );

    // Press on the slider, drag to the bottom: scroll follows live.
    let grab = slider.center();
    let down = vec![
        Event::PointerMoved(grab),
        Event::PointerButton {
            pos: grab,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
    ];
    let _ = frame(&ctx, size, &mut file, down);
    let low = pos2(grab.x, canvas.bottom() - 2.0);
    let _ = frame(&ctx, size, &mut file, vec![Event::PointerMoved(low)]);
    let after_drag = file.view.scroll_y;
    assert!(
        after_drag > after_click + 100.0,
        "dragging the slider down scrolls further: {after_click} -> {after_drag}"
    );

    // Drag back to the top: scroll returns to the start.
    let top = pos2(grab.x, canvas.top() + 1.0);
    let _ = frame(&ctx, size, &mut file, vec![Event::PointerMoved(top)]);
    let released = vec![Event::PointerButton {
        pos: top,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    }];
    let _ = frame(&ctx, size, &mut file, released);
    assert!(
        file.view.scroll_y <= 1.0,
        "dragging the slider to the top scrolls to the start: {}",
        file.view.scroll_y
    );
}
