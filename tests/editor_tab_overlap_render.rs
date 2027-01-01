//! The editor surface must stay under the tab strip: with word wrap on the
//! caret's line tint used to be painted at the caret's row wherever it landed,
//! which put it over the tabs once the caret line scrolled above the view.
//! These renders paint the pane the way `editor_pane` lays it out (strip,
//! hairline, breadcrumbs, editor) and assert the strip rows are untouched.

use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use egui::epaint::{ClippedPrimitive, Mesh, Primitive};
use egui::{
    pos2, vec2, Align, Context, Frame, Layout, Margin, RawInput, Rect, Sense, Shape, TextureId, Ui,
    Vec2,
};

use oxicode::editor::{Buffer, Pos};
use oxicode::theme::{self, DARK};
use oxicode::ui::editor_view::{self, EditorStyle, OpenFile};

const STRIP_H: f32 = 36.0;

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    theme::set_mode(theme::Mode::Dark);
    // Scrollbar animations would move the strip by a row between renders.
    ctx.all_styles_mut(|style| style.animation_time = 0.0);
    ctx
}

fn style(wrap: bool, sticky: usize) -> EditorStyle {
    EditorStyle {
        font_size: 12.5,
        line_numbers: true,
        show_indents: true,
        wrap,
        rainbow: true,
        sticky,
        whitespace: oxicode::config::WhitespaceMode::Off,
        ruler: 0,
        minimap: false,
        indent: None,
        problems: Vec::new(),
        breakpoints: Vec::new(),
        execution_line: None,
    }
}

/// A PHP-ish file whose nested blocks give sticky scroll something to pin and
/// whose lines are long enough to wrap in a narrow pane.
fn fixture() -> String {
    let mut text = String::from("<?php\n");
    for block in 0..8 {
        text.push_str(&format!("function add_actions_{block}() {{\n"));
        for i in 0..14 {
            text.push_str(&format!(
                "    $value_{i} = compute_something_with_a_long_tail({block}, {i}, 'a string long enough to wrap in a narrow pane');\n"
            ));
        }
        text.push_str("}\n\n");
    }
    text
}

/// Short lines: nothing wraps, so a row's top is just `line * row_h`.
fn short_fixture() -> String {
    let mut text = String::from("<?php\n");
    for block in 0..8 {
        text.push_str(&format!("function add_actions_{block}() {{\n"));
        for i in 0..14 {
            text.push_str(&format!("    $value_{i} = compute({block}, {i});\n"));
        }
        text.push_str("}\n\n");
    }
    text
}

fn row_height(ctx: &Context) -> f32 {
    ctx.fonts_mut(|f| f.row_height(&theme::mono_font(12.5)))
}

fn file(name: &str, text: &str) -> OpenFile {
    OpenFile::new(Buffer::from_text(Some(PathBuf::from(name)), text))
}

fn tab_strip(ui: &mut Ui, open: &[OpenFile], active: usize) {
    oxicode::ui::hscroll(ui, "tabs")
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                for (idx, f) in open.iter().enumerate() {
                    let name = f
                        .buffer
                        .path
                        .as_ref()
                        .and_then(|p| p.file_name())
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| "Untitled".into());
                    let width = editor_view::tab_slot_width(f, &name);
                    let (rect, _) = ui.allocate_exact_size(vec2(width, STRIP_H), Sense::hover());
                    let on = idx == active;
                    if on {
                        ui.painter().rect_filled(rect, 0.0, DARK.bg);
                        ui.painter().rect_filled(
                            Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + 2.0)),
                            0.0,
                            DARK.accent,
                        );
                    }
                    editor_view::paint_tab(ui, rect, f, on, &name);
                }
            });
        });
}

/// Mirrors `OxiApp::editor_pane`: the strip and hairline are allocated on the
/// pane UI, then the breadcrumbs and the editor take what is left below them.
/// Returns the y where the strip (with its scrollbar) ends.
fn pane(
    ui: &mut Ui,
    open: &mut [OpenFile],
    active: usize,
    style: &EditorStyle,
    crumbs: &[(String, Option<usize>)],
) -> f32 {
    let rect = ui.available_rect_before_wrap();
    let mut pane_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .id_salt("editor-pane-main")
            .layout(Layout::top_down(Align::Min)),
    );
    let ui = &mut pane_ui;
    let frame = Frame::new()
        .fill(DARK.panel)
        .inner_margin(Margin::symmetric(0, 0));
    frame
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let gap = ui.spacing().item_spacing.y;
            ui.spacing_mut().item_spacing.y = 0.0;
            tab_strip(ui, open, active);
            oxicode::ui::hline(ui, &DARK);
            ui.spacing_mut().item_spacing.y = gap;
            let strip_bottom = ui.available_rect_before_wrap().top();
            ui.spacing_mut().item_spacing.y = 0.0;
            let _ = oxicode::ui::palette::breadcrumb_bar(ui, crumbs, &DARK);
            ui.spacing_mut().item_spacing.y = gap;
            let _ = editor_view::show(ui, &mut open[active], &DARK, style);
            strip_bottom
        })
        .inner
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

fn rasterize(
    width: usize,
    height: usize,
    prims: &[ClippedPrimitive],
    textures: &TexMap,
) -> Vec<u8> {
    let mut buf = vec![0u8; width * height * 4];
    for p in buf.chunks_exact_mut(4) {
        p[0] = DARK.bg.r();
        p[1] = DARK.bg.g();
        p[2] = DARK.bg.b();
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

fn render_dir() -> PathBuf {
    let dir = std::env::var("W59_RENDER_DIR").unwrap_or_else(|_| {
        r"C:\Users\Superior\.capy\artifacts\captain-cap-oxi\renders\W59-3".into()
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

struct Shot {
    pixels: Vec<u8>,
    shapes: Vec<egui::epaint::ClippedShape>,
    strip_bottom: f32,
    size: Vec2,
}

impl Shot {
    /// The rasterized rows of the tab row itself (its scrollbar animates, so
    /// the comparison stops at the tab height).
    fn strip_rows(&self) -> Vec<u8> {
        let w = self.size.x as usize;
        let h = (STRIP_H as usize).min(self.size.y as usize);
        self.pixels[..w * h * 4].to_vec()
    }

    fn texts(&self) -> Vec<(String, Rect)> {
        fn walk(shape: &Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                Shape::Text(t) => out.push((
                    t.galley.text().to_string(),
                    Rect::from_min_size(t.pos, t.galley.size()),
                )),
                Shape::Vec(items) => {
                    for item in items {
                        walk(item, out);
                    }
                }
                _ => {}
            }
        }
        let mut texts = Vec::new();
        for shape in &self.shapes {
            walk(&shape.shape, &mut texts);
        }
        texts
    }
}

/// Runs `build` for two frames so scroll areas settle, rasterizes the last one.
fn capture(
    ctx: &Context,
    textures: &mut TexMap,
    size: Vec2,
    mut build: impl FnMut(&mut egui::Ui) -> f32,
) -> Shot {
    let mut out = None;
    let mut strip_bottom = 0.0;
    for _ in 0..2 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            ..Default::default()
        };
        let mut frame = ctx.run_ui(input, |ui| strip_bottom = build(ui));
        apply_deltas(textures, &frame.textures_delta);
        frame.textures_delta.clear();
        out = Some(frame);
    }
    let out = out.expect("at least one frame");
    let shapes = out.shapes;
    let prims = ctx.tessellate(shapes.clone(), 1.0);
    let (w, h) = (size.x as usize, size.y as usize);
    Shot {
        pixels: rasterize(w, h, &prims, textures),
        shapes,
        strip_bottom,
        size,
    }
}

/// Like `pane`, but draws into `rect` so the pane can be narrow the way the
/// app's editor pane is between the sidebar and the agent panel.
fn pane_in(
    ui: &mut Ui,
    rect: Option<Rect>,
    open: &mut [OpenFile],
    active: usize,
    style: &EditorStyle,
    crumbs: &[(String, Option<usize>)],
) -> f32 {
    match rect {
        None => pane(ui, open, active, style, crumbs),
        Some(rect) => {
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(rect)
                    .layout(Layout::top_down(Align::Min)),
            );
            pane(&mut child, open, active, style, crumbs)
        }
    }
}

const NAMES: [&str; 14] = [
    "functions.php",
    "add_actions.php",
    "theme.php",
    "legacy.php",
    "index.php",
    "header.php",
    "footer.php",
    "single.php",
    "archive.php",
    "comments.php",
    "sidebar.php",
    "searchform.php",
    "customizer.php",
    "widgets.php",
];

fn open_files(text: &str) -> Vec<OpenFile> {
    NAMES
        .iter()
        .map(|n| file(&format!("wp-content/themes/legacy/{n}"), text))
        .collect()
}

fn crumbs() -> Vec<(String, Option<usize>)> {
    vec![
        ("themes".into(), None),
        ("legacy".into(), None),
        ("functions.php".into(), None),
        ("add_actions".into(), Some(0)),
    ]
}

fn tab_titles() -> Vec<String> {
    NAMES.iter().map(|n| n.to_string()).collect()
}

/// Every painted text below the strip must sit at or under the strip's bottom;
/// only the tab titles belong inside it.
fn assert_text_below_strip(frame: &Shot, label: &str) {
    let titles = tab_titles();
    for (text, rect) in frame.texts() {
        if rect.top() >= frame.strip_bottom - 0.5 {
            continue;
        }
        // Tab titles and the single-glyph file icons belong in the strip.
        let words = text.split_whitespace().count();
        let glyphs = text.chars().filter(|c| c.is_alphanumeric()).count();
        if glyphs <= 1 || words == 0 {
            continue;
        }
        let trimmed = text.trim();
        assert!(
            titles
                .iter()
                .any(|t| trimmed == t || t.starts_with(trimmed)),
            "{label}: {text:?} was painted inside the tab strip at {rect:?} (strip ends at {})",
            frame.strip_bottom
        );
    }
}

/// The strip of two renders of the same pane differs only if the editor leaked
/// into it: the tab row, its scrollbar and the hairline are the same in both.
fn assert_same_strip(a: &Shot, b: &Shot, label: &str) {
    let (got, want) = (a.strip_rows(), b.strip_rows());
    assert_eq!(
        got.len(),
        want.len(),
        "{label}: the strip changed height between renders"
    );
    let w = a.size.x as usize;
    let differs = |x: &[u8], y: &[u8]| x.iter().zip(y).any(|(p, q)| p.abs_diff(*q) > 2);
    if let Some(i) = got
        .chunks_exact(4)
        .zip(want.chunks_exact(4))
        .position(|(x, y)| differs(x, y))
    {
        panic!(
            "{label}: the editor painted over the tab strip at ({}, {}): {:?} instead of {:?}",
            i % w,
            i / w,
            &got[i * 4..i * 4 + 3],
            &want[i * 4..i * 4 + 3]
        );
    }
}

fn frame_png(name: &str, frame: &Shot) {
    let path = render_dir().join(name);
    save_png(
        &path,
        frame.size.x as usize,
        frame.size.y as usize,
        &frame.pixels,
    );
    println!("wrote {}", path.display());
}

const CARET_ABOVE_VIEW: usize = 20;

/// The bug the owner hit: with word wrap on the caret's line tint was painted
/// at the caret's row even after that line had scrolled above the view, so it
/// landed on the tab strip. The sticky header and the scrolled body followed.
#[test]
fn wrapped_caret_above_the_view_never_tints_the_tab_strip() {
    for (label, size) in [
        ("1280x720", vec2(1280.0, 720.0)),
        ("1000x620", vec2(1000.0, 620.0)),
    ] {
        for wrap in [true, false] {
            let ctx = context();
            let mut textures = TexMap::new();
            let text = short_fixture();
            let mut open = open_files(&text);
            let active = 0;
            let st = style(wrap, 3);
            let crumbs = crumbs();
            let title = format!("{label} wrap={wrap}");

            // Let the pane settle with the caret on a visible line.
            open[active]
                .buffer
                .set_cursor(Pos::new(CARET_ABOVE_VIEW, 0), false);
            let control = capture(&ctx, &mut textures, size, |ui| {
                pane(ui, &mut open, active, &st, &crumbs)
            });
            assert_text_below_strip(&control, &title);

            // Scroll the caret line three rows out of the top of the view: the
            // editor now lays out rows above its own rect unless its painting
            // is clipped to it.
            let row_h = row_height(&ctx);
            let mut scrolled = None;
            for step in 1..=6 {
                open[active].view.scroll_y = (CARET_ABOVE_VIEW as f32 + step as f32) * row_h;
                let shot = capture(&ctx, &mut textures, size, |ui| {
                    pane(ui, &mut open, active, &st, &crumbs)
                });
                assert_same_strip(&shot, &control, &format!("{title} caret {step} rows above"));
                assert_text_below_strip(&shot, &format!("{title} caret {step} rows above"));
                scrolled = Some(shot);
            }
            let scrolled = scrolled.expect("at least one scroll step");
            let sticky = scrolled
                .texts()
                .into_iter()
                .find(|(t, _)| t.starts_with("function add_actions_"))
                .unwrap_or_else(|| panic!("{title}: the sticky header did not render"));
            assert!(
                sticky.1.top() >= scrolled.strip_bottom,
                "{title}: the sticky header sits on the tab strip: {:?} vs {}",
                sticky.1,
                scrolled.strip_bottom
            );
            frame_png(
                &format!("caret-above-view-{label}-wrap-{wrap}.png"),
                &scrolled,
            );
        }
    }
}

/// The owner's pane is narrow (the sidebar and the agent panel take the rest):
/// the same scrolled, sticky-scroll render there must keep the strip clean too.
#[test]
fn narrow_scrolled_pane_keeps_the_tab_strip_clear() {
    let size = vec2(1279.0, 754.0);
    let pane_rect = Some(Rect::from_min_max(pos2(240.0, 36.0), pos2(900.0, 730.0)));
    for wrap in [true, false] {
        let ctx = context();
        let mut textures = TexMap::new();
        let text = fixture();
        let mut open = open_files(&text);
        let active = 0;
        let st = style(wrap, 3);
        let crumbs = crumbs();
        let label = format!("narrow pane 660x694 wrap={wrap}");
        open[active]
            .buffer
            .set_cursor(Pos::new(CARET_ABOVE_VIEW, 0), false);
        let control = capture(&ctx, &mut textures, size, |ui| {
            pane_in(ui, pane_rect, &mut open, active, &st, &crumbs)
        });
        open[active].view.scroll_y = 640.0;
        let scrolled = capture(&ctx, &mut textures, size, |ui| {
            pane_in(ui, pane_rect, &mut open, active, &st, &crumbs)
        });
        assert_same_strip(&scrolled, &control, &label);
        assert_text_below_strip(&scrolled, &label);
        frame_png(&format!("narrow-scrolled-wrap-{wrap}.png"), &scrolled);
    }
}

/// Scrolling and then resizing the window must not push editor paint into the
/// strip either: the pane is laid out again with the same scrolled file.
#[test]
fn scrolled_then_resized_pane_keeps_the_tab_strip_clear() {
    let ctx = context();
    let mut textures = TexMap::new();
    let text = fixture();
    let mut open = open_files(&text);
    let active = 0;
    let st = style(true, 3);
    let crumbs = crumbs();
    open[active].buffer.set_cursor(Pos::new(24, 0), false);
    let _ = capture(&ctx, &mut textures, vec2(1280.0, 720.0), |ui| {
        pane(ui, &mut open, active, &st, &crumbs)
    });
    open[active].view.scroll_y = 560.0;
    let _ = capture(&ctx, &mut textures, vec2(1280.0, 720.0), |ui| {
        pane(ui, &mut open, active, &st, &crumbs)
    });

    for (label, size) in [
        ("1280x720", vec2(1280.0, 720.0)),
        ("1000x620", vec2(1000.0, 620.0)),
    ] {
        // Same scrolled file, resized window: the caret is above the view.
        let resized = capture(&ctx, &mut textures, size, |ui| {
            pane(ui, &mut open, active, &st, &crumbs)
        });
        assert_text_below_strip(&resized, &format!("scrolled+resized {label}"));

        // The same pane with the caret brought back into the view is the
        // control: its strip must be identical to the scrolled one.
        open[active].buffer.set_cursor(Pos::new(24, 0), false);
        open[active].view.scroll_y = 0.0;
        let control = capture(&ctx, &mut textures, size, |ui| {
            pane(ui, &mut open, active, &st, &crumbs)
        });
        assert_same_strip(&resized, &control, &format!("scrolled+resized {label}"));
        frame_png(&format!("scrolled-resized-{label}.png"), &resized);
        open[active].buffer.set_cursor(Pos::new(24, 0), false);
        open[active].view.scroll_y = 560.0;
    }
}

/// The find bar is an overlay and the breadcrumbs sit under the strip: neither
/// may reach up into the tab row.
#[test]
fn find_bar_and_sticky_header_stay_below_the_tab_strip() {
    let size = vec2(1000.0, 620.0);
    let ctx = context();
    let mut textures = TexMap::new();
    let text = fixture();
    let mut open = open_files(&text);
    let active = 0;
    let st = style(true, 3);
    let crumbs = crumbs();
    open[active]
        .buffer
        .set_cursor(Pos::new(CARET_ABOVE_VIEW, 0), false);
    let control = capture(&ctx, &mut textures, size, |ui| {
        pane(ui, &mut open, active, &st, &crumbs)
    });
    open[active].view.scroll_y = 520.0;
    open[active].view.find_open = true;
    open[active].view.find_query = "compute".into();
    let frame = capture(&ctx, &mut textures, size, |ui| {
        pane(ui, &mut open, active, &st, &crumbs)
    });
    assert_same_strip(&frame, &control, "find bar open");
    assert_text_below_strip(&frame, "find bar open");
    let texts = frame.texts();
    let find = texts
        .iter()
        .find(|(t, _)| t == "Aa")
        .unwrap_or_else(|| panic!("the find bar did not render"));
    assert!(
        find.1.top() >= frame.strip_bottom,
        "the find bar overlaps the strip: {:?} vs {}",
        find.1,
        frame.strip_bottom
    );
    let crumb = texts
        .iter()
        .find(|(t, _)| t == "themes")
        .unwrap_or_else(|| panic!("the breadcrumbs did not render"));
    assert!(
        crumb.1.top() >= frame.strip_bottom,
        "the breadcrumbs overlap the strip: {:?} vs {}",
        crumb.1,
        frame.strip_bottom
    );
    frame_png("find-bar-sticky-1000x620.png", &frame);
}
