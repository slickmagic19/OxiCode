//! Multi-caret editing, column (box) selection, and the headless render check
//! for the editor's multi-caret surfaces at 1280x720.

use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use egui::epaint::{ClippedPrimitive, Mesh, Primitive};
use egui::{pos2, vec2, Context, RawInput, Rect, TextureId};

use oxicode::editor::{Buffer, Pos};
use oxicode::theme::{self, DARK};
use oxicode::ui::editor_view::{self, EditorStyle, OpenFile};

// ---- multi-caret ----------------------------------------------------------

#[test]
fn multi_caret_insert_deletes_at_every_caret_and_undoes_as_one_step() {
    let mut b = Buffer::from_text(None, "alpha\nalpha\nalpha");
    b.set_cursor(Pos::new(0, 0), false);
    b.add_caret_line(true);
    b.add_caret_line(true);
    assert_eq!(b.all_ranges().len(), 3, "three stacked carets");
    assert_eq!(b.cursor, Pos::new(0, 0), "primary stays where it started");

    b.insert_all("// ");
    assert_eq!(b.text(), "// alpha\n// alpha\n// alpha");
    assert_eq!(b.all_ranges().len(), 3, "carets survive the edit");
    assert!(b.all_ranges().iter().all(|(p, _)| p.col == 3));
    assert!(b.dirty, "multi-caret typing marks the buffer dirty");

    b.backspace_all();
    assert_eq!(b.text(), "//alpha\n//alpha\n//alpha");
    b.delete_all();
    assert_eq!(b.text(), "//lpha\n//lpha\n//lpha");

    // One undo step per multi-caret edit block.
    assert!(b.undo());
    assert_eq!(b.text(), "//alpha\n//alpha\n//alpha");
    assert!(b.undo());
    assert_eq!(b.text(), "// alpha\n// alpha\n// alpha");
    assert!(b.undo());
    assert_eq!(b.text(), "alpha\nalpha\nalpha");
    assert!(!b.dirty, "undo back to the saved text clears dirty");
    assert!(b.redo());
    assert_eq!(b.text(), "// alpha\n// alpha\n// alpha");
    assert!(b.dirty, "redo dirties again");
}

#[test]
fn multi_caret_edits_replace_each_selection() {
    let mut b = Buffer::from_text(None, "foo bar foo bar foo");
    b.set_cursor(Pos::new(0, 0), false);
    b.select_word();
    while b.add_next_occurrence() {}
    assert_eq!(b.all_ranges().len(), 3, "all three occurrences covered");
    b.insert_all("baz");
    assert_eq!(b.text(), "baz bar baz bar baz");
    assert_eq!(b.all_ranges().len(), 3);
    assert!(
        b.all_ranges().iter().all(|(a, e)| a == e),
        "carets collapse"
    );
}

#[test]
fn ctrl_d_selects_the_word_then_adds_the_next_occurrence() {
    let mut b = Buffer::from_text(None, "let id = id + id;");
    b.set_cursor(Pos::new(0, 4), false);
    b.select_word();
    assert_eq!(b.selected_text(), "id");
    assert!(b.add_next_occurrence());
    assert!(b.add_next_occurrence());
    assert!(!b.add_next_occurrence(), "no occurrences left");
    let starts: Vec<Pos> = b.all_ranges().iter().map(|(s, _)| *s).collect();
    assert_eq!(
        starts,
        vec![Pos::new(0, 4), Pos::new(0, 9), Pos::new(0, 14)]
    );
    assert_eq!(b.selected_text(), "id", "the primary selection stays put");
}

#[test]
fn add_caret_above_and_below_stack_on_neighbouring_lines() {
    let mut b = Buffer::from_text(None, "one\ntwo\nthree\nfour");
    b.set_cursor(Pos::new(2, 1), false);
    b.add_caret_line(false);
    let ranges = b.all_ranges();
    assert_eq!(ranges.len(), 2);
    assert_eq!(ranges[0].0, Pos::new(1, 1));
    assert_eq!(ranges[1].0, Pos::new(2, 1));
    b.add_caret_line(true);
    let ranges = b.all_ranges();
    assert_eq!(ranges.len(), 3);
    assert_eq!(ranges[2].0, Pos::new(3, 1));
    // An edge line has no neighbour that way, so nothing is added.
    b.clear_extras();
    b.set_cursor(Pos::new(0, 0), false);
    b.add_caret_line(false);
    assert!(!b.multi(), "no caret above the first line");
    b.set_cursor(Pos::new(3, 0), false);
    b.add_caret_line(true);
    assert!(!b.multi(), "no caret below the last line");
}

#[test]
fn carets_merge_when_an_edit_brings_them_together() {
    let mut b = Buffer::from_text(None, "ab\ncd");
    b.set_cursor(Pos::new(0, 2), false);
    b.add_caret(Pos::new(1, 0), false);
    assert_eq!(b.all_ranges().len(), 2);
    b.delete_all();
    // Deleting the newline and the first letter of the second line makes both
    // carets land on the same spot, which collapses to one primary caret.
    assert_eq!(b.text(), "abd");
    assert_eq!(b.all_ranges().len(), 1);
    assert_eq!(b.cursor, Pos::new(0, 2));
    assert!(!b.multi());
}

#[test]
fn escape_equivalent_clear_keeps_only_the_primary_caret() {
    let mut b = Buffer::from_text(None, "a\nb\nc");
    b.set_cursor(Pos::new(0, 0), false);
    b.add_caret_line(true);
    b.add_caret_line(true);
    assert!(b.multi());
    b.clear_extras();
    assert!(!b.multi());
    assert_eq!(b.cursor, Pos::new(0, 0), "the original caret remains");
}

// ---- column / box selection ----------------------------------------------

#[test]
fn box_selection_typing_replaces_the_rectangle_per_line() {
    let mut b = Buffer::from_text(None, "alpha\nbeta\ngamma");
    b.set_cursor(Pos::new(0, 1), false);
    b.set_box_sel(Pos::new(0, 1), Pos::new(2, 3));
    assert!(b.has_box_sel());
    assert_eq!(b.box_text(), "lp\net\nam");
    b.insert_text("XX");
    assert_eq!(b.text(), "aXXha\nbXXa\ngXXma");
    assert!(!b.has_box_sel(), "typing collapses the rectangle");
    assert!(b.dirty);
    assert_eq!(b.all_ranges().len(), 3, "a caret remains on each row");
    assert!(b.undo());
    assert_eq!(b.text(), "alpha\nbeta\ngamma");
    assert!(!b.dirty);
}

#[test]
fn box_selection_backspace_and_delete_clear_the_rectangle() {
    let mut b = Buffer::from_text(None, "alpha\nbeta\ngamma");
    b.set_box_sel(Pos::new(0, 1), Pos::new(2, 3));
    b.backspace();
    assert_eq!(b.text(), "aha\nba\ngma");
    assert!(!b.has_box_sel());
    assert!(b.undo());
    assert_eq!(b.text(), "alpha\nbeta\ngamma");

    b.set_box_sel(Pos::new(0, 1), Pos::new(2, 3));
    b.delete_forward();
    assert_eq!(b.text(), "aha\nba\ngma");
    assert!(b.undo());
    assert_eq!(b.text(), "alpha\nbeta\ngamma");
}

#[test]
fn box_selection_clamps_on_short_lines_and_normalises_corners() {
    let mut b = Buffer::from_text(None, "abcdef\nx\nabcdef");
    // Dragged bottom-right to top-left; columns ordered and short lines clamp.
    b.set_box_sel(Pos::new(2, 4), Pos::new(0, 1));
    assert_eq!(b.box_text(), "bcd\n\nbcd");
    b.box_delete();
    assert_eq!(b.text(), "aef\nx\naef");
    assert!(b.undo());
    assert_eq!(b.text(), "abcdef\nx\nabcdef");
}

// ---- rendering at 1280x720 ------------------------------------------------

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

fn assert_inside(output: &egui::FullOutput, size: egui::Vec2) {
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

fn caret_rects(frame: &egui::FullOutput) -> Vec<Rect> {
    let accent = DARK.accent;
    frame
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::epaint::Shape::Rect(r)
                if r.fill == accent && r.rect.width() <= 4.0 && r.rect.height() > 6.0 =>
            {
                Some(r.rect)
            }
            _ => None,
        })
        .collect()
}

fn selection_rects(frame: &egui::FullOutput) -> Vec<Rect> {
    let selection = DARK.selection;
    frame
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::epaint::Shape::Rect(r) if r.fill == selection => Some(r.rect),
            _ => None,
        })
        .collect()
}

fn draw_editor(
    ctx: &Context,
    size: egui::Vec2,
    file: &mut OpenFile,
    wrap: bool,
) -> (egui::FullOutput, TexMap) {
    let mut textures = TexMap::new();
    let mut out = None;
    for _ in 0..2 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            ..Default::default()
        };
        let mut frame = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = editor_view::show(ui, file, &DARK, &style(wrap));
            });
        });
        apply_deltas(&mut textures, &frame.textures_delta);
        frame.textures_delta.clear();
        out = Some(frame);
    }
    (out.expect("frame"), textures)
}

#[test]
fn multi_caret_renders_three_carets_at_1280x720() {
    let ctx = context();
    let size = vec2(1280.0, 720.0);
    let mut file = OpenFile::new(Buffer::from_text(
        Some(PathBuf::from("multi.rs")),
        "let id = id + id;\nlet other = id;\nlet third = id;\n",
    ));
    {
        let b = &mut file.buffer;
        b.set_cursor(Pos::new(0, 4), false);
        b.select_word();
        assert!(b.add_next_occurrence());
        assert!(b.add_next_occurrence());
    }
    file.view.want_focus = true;
    file.view.find_open = true;
    file.view.find_query = "id".into();
    let (frame, textures) = draw_editor(&ctx, size, &mut file, false);
    assert_inside(&frame, size);
    let carets = caret_rects(&frame);
    assert!(
        carets.len() >= 3,
        "all three carets are painted, found {}",
        carets.len()
    );
    let selections = selection_rects(&frame);
    assert!(
        selections.len() >= 3,
        "every selected occurrence is highlighted, found {}",
        selections.len()
    );
    save_frame(&ctx, frame, textures, size, "multi-caret-1280x720.png");
}

#[test]
fn box_selection_and_find_in_selection_render_at_1280x720() {
    let ctx = context();
    let size = vec2(1280.0, 720.0);
    let mut file = OpenFile::new(Buffer::from_text(
        Some(PathBuf::from("columns.rs")),
        "    let alpha = 1;\n    let beta = 2;\n    let gamma = 3;\n    let delta = 4;\n",
    ));
    {
        let b = &mut file.buffer;
        b.set_cursor(Pos::new(0, 4), false);
        b.set_box_sel(Pos::new(0, 4), Pos::new(3, 11));
    }
    file.view.want_focus = true;
    file.view.find_open = true;
    file.view.find_query = "let".into();
    for wrap in [false, true] {
        let (frame, textures) = draw_editor(&ctx, size, &mut file, wrap);
        assert_inside(&frame, size);
        let selections = selection_rects(&frame);
        assert!(
            selections.len() >= 4,
            "one highlight per selected row (wrap={wrap}), found {}",
            selections.len()
        );
        if !wrap {
            save_frame(&ctx, frame, textures, size, "box-selection-1280x720.png");
        }
    }
}

// ---- rasterizer for the render evidence -----------------------------------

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

fn render_dir() -> PathBuf {
    let dir = std::env::var("MULTICURSOR_RENDER_DIR").unwrap_or_else(|_| {
        r"C:\Users\Superior\.capy\artifacts\captain-cap-oxi\renders\OXIC-24".into()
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

fn save_frame(
    ctx: &Context,
    frame: egui::FullOutput,
    textures: TexMap,
    size: egui::Vec2,
    name: &str,
) {
    let prims: Vec<ClippedPrimitive> = ctx.tessellate(frame.shapes, 1.0);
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
