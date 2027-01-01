//! Editor scrollbar interaction checks: the vertical bar owns the pointer over
//! an adjacent panel's resize handle, shows the pointing hand, scrolls while
//! dragged across the code without selecting text, and both bars stay slim,
//! subtle and wheel-scrollable. The tab strip's horizontal scroller answers
//! the wheel too.

use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use egui::epaint::{Mesh, Primitive};
use egui::{
    pos2, vec2, Context, Event, FullOutput, Modifiers, PointerButton, RawInput, Rect, Shape,
    TextureId, Vec2,
};
use oxicode::app;
use oxicode::config::WhitespaceMode;
use oxicode::editor::Buffer;
use oxicode::theme::{self, DARK, SLIM_SCROLL_WIDTH};
use oxicode::ui;
use oxicode::ui::editor_view::{self, EditorStyle, OpenFile, ScrollDrag};

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    theme::set_mode(theme::Mode::Dark);
    ctx.all_styles_mut(|style| style.animation_time = 0.0);
    ctx
}

fn editor_style() -> EditorStyle {
    EditorStyle {
        font_size: 13.0,
        line_numbers: true,
        show_indents: false,
        wrap: false,
        rainbow: true,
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

fn tall_file() -> OpenFile {
    let mut text = String::new();
    for i in 0..400 {
        text.push_str(&format!(
            "fn line_{i:04}() {{ let value = compute_something({i}); }}\n"
        ));
    }
    OpenFile::new(Buffer::from_text(Some(PathBuf::from("src/main.rs")), &text))
}

fn wide_file() -> OpenFile {
    let long = "x".repeat(400);
    let text = format!("let a = \"{long}\";\nlet b = \"{long}\";\n");
    OpenFile::new(Buffer::from_text(Some(PathBuf::from("src/wide.rs")), &text))
}

fn editor_frame(ctx: &Context, size: Vec2, events: Vec<Event>, file: &mut OpenFile) -> FullOutput {
    let style = editor_style();
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
        focused: true,
        events,
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| {
        let _ = editor_view::show(ui, file, &DARK, &style);
    });
    out.textures_delta.clear();
    out
}

fn settle(ctx: &Context, size: Vec2, file: &mut OpenFile) {
    for _ in 0..2 {
        editor_frame(ctx, size, Vec::new(), file);
    }
}

fn wheel(dy: f32) -> Event {
    Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, dy),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    }
}

fn press(pos: egui::Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

/// Drives both window sizes through the same pointer script.
const SIZES: [(f32, f32); 2] = [(1280.0, 720.0), (1000.0, 620.0)];

#[test]
fn vertical_bar_hover_drag_scrolls_without_selecting_at_both_sizes() {
    for (w, h) in SIZES {
        let size = vec2(w, h);
        let ctx = context();
        let mut file = tall_file();
        settle(&ctx, size, &mut file);
        let hit = file
            .view
            .scrollbar_hit
            .expect("tall file paints a vertical scrollbar");
        assert!(
            (hit.width() - 12.0).abs() < 0.5,
            "scrollbar claim strip is a tight right-edge band: {hit:?}"
        );
        let bar = pos2(hit.right() - 6.0, hit.top() + 40.0);

        // Hover shows the pointing hand over the text I-beam.
        let over = editor_frame(&ctx, size, vec![Event::PointerMoved(bar)], &mut file);
        assert_eq!(
            over.platform_output.cursor_icon,
            egui::CursorIcon::PointingHand,
            "vertical scrollbar hover must show the pointing hand at {w}x{h}"
        );

        let cursor_before = file.buffer.cursor;
        assert!(file.buffer.selection().is_none());

        // Press on the bar, drag along it, then drag left across the code.
        editor_frame(&ctx, size, vec![press(bar, true)], &mut file);
        assert_eq!(
            file.view.scroll_drag,
            Some(ScrollDrag::Vertical),
            "press on the vertical bar latches the scrollbar drag"
        );
        let down_bar = pos2(hit.right() - 6.0, hit.top() + hit.height() * 0.3);
        editor_frame(&ctx, size, vec![Event::PointerMoved(down_bar)], &mut file);
        assert!(
            file.view.scroll_y > 0.0,
            "dragging the bar scrolled the view"
        );
        assert!(
            file.buffer.selection().is_none(),
            "clicking the scrollbar must not select text"
        );

        let mid = file.view.scroll_y;
        let over_code = pos2(w * 0.45, hit.top() + hit.height() * 0.65);
        editor_frame(&ctx, size, vec![Event::PointerMoved(over_code)], &mut file);
        assert!(
            (file.view.scroll_y - mid).abs() > 1.0,
            "the held bar keeps scrolling after the pointer leaves the strip"
        );
        assert_eq!(
            file.view.scroll_drag,
            Some(ScrollDrag::Vertical),
            "drag stays latched over the code"
        );
        assert!(
            file.buffer.selection().is_none(),
            "dragging the scrollbar across the code must never highlight text at {w}x{h}"
        );
        assert_eq!(
            file.buffer.cursor, cursor_before,
            "the caret stays put while dragging a scrollbar"
        );

        editor_frame(&ctx, size, vec![press(over_code, false)], &mut file);
        assert_eq!(file.view.scroll_drag, None, "release ends the drag");
        assert!(
            file.buffer.selection().is_none(),
            "no selection survives the release"
        );
    }
}

#[test]
fn horizontal_bar_wheel_scrolls_and_hit_zone_stays_off_code_rows() {
    for (w, h) in SIZES {
        let size = vec2(w, h);
        let ctx = context();
        let mut file = wide_file();
        settle(&ctx, size, &mut file);
        assert!(
            file.view.scrollbar_hit.is_none(),
            "a short file has no vertical bar"
        );

        // Wheel right over the horizontal bar: even though the file fits
        // vertically, the bar answers the wheel instead of sitting dead.
        let bar = pos2(w * 0.5, h - 4.0);
        let out = editor_frame(&ctx, size, vec![Event::PointerMoved(bar)], &mut file);
        assert_eq!(
            out.platform_output.cursor_icon,
            egui::CursorIcon::PointingHand,
            "horizontal bar hover must show the pointing hand"
        );
        for _ in 0..3 {
            editor_frame(&ctx, size, vec![wheel(-90.0)], &mut file);
        }
        assert!(
            file.view.scroll_x > 0.0,
            "wheel over the horizontal bar scrolls it at {w}x{h}"
        );

        // A click a few points above the bar still lands on code rows.
        let before = file.view.scroll_x;
        let in_rows = pos2(w * 0.5, h - 14.0);
        editor_frame(&ctx, size, vec![Event::PointerMoved(in_rows)], &mut file);
        editor_frame(&ctx, size, vec![press(in_rows, true)], &mut file);
        editor_frame(&ctx, size, vec![press(in_rows, false)], &mut file);
        assert_eq!(
            file.view.scroll_x, before,
            "clicking the code row just above the bar must not jump the horizontal scroll"
        );
    }
}

#[test]
fn divider_handle_defers_to_the_editor_scrollbar() {
    // An agent panel's resize strip straddles the editor's right edge.
    for (w, h) in SIZES {
        let size = vec2(w, h);
        let editor = Rect::from_min_size(pos2(0.0, 0.0), size);
        let hit = editor_view::vertical_scrollbar_hit(editor);
        let divider_x = editor.right();
        let strip = Rect::from_min_max(
            pos2(divider_x - 4.0, editor.top()),
            pos2(divider_x + 4.0, editor.bottom()),
        );
        let bar_point = pos2(hit.right() - 6.0, editor.center().y);
        assert!(
            app::scrollbar_claims_pointer(&[hit], bar_point),
            "the scrollbar claims its own strip at {w}x{h}"
        );
        // Outside the scrollbar (above the editor view / agent side) the
        // divider still resizes.
        let agent_side = pos2(divider_x + 2.0, editor.center().y);
        assert!(!app::scrollbar_claims_pointer(&[hit], agent_side));

        let narrowed = app::strip_outside_scrollbars(strip, &[hit])
            .expect("the agent side of the divider still resizes");
        assert!(
            !narrowed.intersect(hit).is_positive(),
            "the resize strip must not cover the scrollbar strip: {narrowed:?} vs {hit:?}"
        );
        assert!(
            narrowed.min.x >= divider_x - 0.01,
            "the remaining strip sits on the agent side of the edge"
        );
        assert!(
            narrowed.contains(agent_side),
            "the agent-side divider band remains draggable"
        );
    }
}

#[test]
fn second_pane_scrollbar_drag_never_moves_the_first_pane_or_selects() {
    // Two split panes side by side, drawn with the same editor view; the
    // right pane's bar is dragged while the app divider logic runs beside it.
    let size = vec2(1280.0, 720.0);
    let ctx = context();
    let mut left = tall_file();
    let mut right = tall_file();
    let style = editor_style();
    let divider = Rect::from_min_max(pos2(636.0, 0.0), pos2(644.0, size.y));
    let run = |ctx: &Context, events: Vec<Event>, left: &mut OpenFile, right: &mut OpenFile| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let mut l = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt("pane-left")
                    .max_rect(Rect::from_min_max(pos2(0.0, 0.0), pos2(636.0, size.y))),
            );
            let _ = editor_view::show(&mut l, left, &DARK, &style);
            let _ = divider;
            let mut r = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt("pane-right")
                    .max_rect(Rect::from_min_max(pos2(644.0, 0.0), pos2(size.x, size.y))),
            );
            let _ = editor_view::show(&mut r, right, &DARK, &style);
        });
        out.textures_delta.clear();
        out
    };
    for _ in 0..2 {
        run(&ctx, Vec::new(), &mut left, &mut right);
    }
    let hit = right
        .view
        .scrollbar_hit
        .expect("right pane paints a vertical bar");
    let strip = Rect::from_min_max(pos2(640.0, 0.0), pos2(648.0, size.y));
    assert!(
        !right.view.scrollbar_hit.is_none() && !hit.intersects(divider),
        "the pane scrollbar sits inside its own pane"
    );
    assert!(
        app::strip_outside_scrollbars(strip, &[hit]).is_none_or(|r| !r.intersects(hit)),
        "the split divider never steals the pane scrollbar strip"
    );

    let bar = pos2(hit.right() - 6.0, hit.top() + 40.0);
    run(&ctx, vec![Event::PointerMoved(bar)], &mut left, &mut right);
    run(&ctx, vec![press(bar, true)], &mut left, &mut right);
    let slid = pos2(hit.right() - 6.0, hit.top() + hit.height() * 0.5);
    run(&ctx, vec![Event::PointerMoved(slid)], &mut left, &mut right);
    let code = pos2(800.0, hit.top() + hit.height() * 0.6);
    run(&ctx, vec![Event::PointerMoved(code)], &mut left, &mut right);
    assert!(right.view.scroll_y > 0.0, "right pane scrollbar scrolled");
    assert!(
        right.buffer.selection().is_none(),
        "dragging the right pane scrollbar must not select its text"
    );
    assert!(left.buffer.selection().is_none(), "left pane untouched");
    assert_eq!(left.view.scroll_y, 0.0, "left pane never scrolled");
    run(&ctx, vec![press(code, false)], &mut left, &mut right);
}

#[test]
fn tab_strip_wheel_scrolls_sideways_with_a_subtle_bar() {
    let size = vec2(640.0, 60.0);
    let ctx = context();
    let mut offset_x = f32::NAN;
    let mut scroll_style = None;
    let run = |ctx: &Context,
               events: Vec<Event>,
               offset_x: &mut f32,
               style: &mut Option<egui::style::ScrollStyle>| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            app::style_tab_strip_scroll(ui);
            *style = Some(ui.style().spacing.scroll);
            let out = ui::hscroll(ui, "tabs-scroll-test")
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for i in 0..40 {
                            let (rect, _) =
                                ui.allocate_exact_size(vec2(90.0, 32.0), egui::Sense::hover());
                            ui.painter().rect_filled(rect, 0.0, DARK.surface);
                            ui.painter().text(
                                pos2(rect.left() + 12.0, rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                format!("tab_{i}"),
                                theme::ui_font(12.0),
                                DARK.text,
                            );
                        }
                    });
                });
            *offset_x = out.state.clamped_offset().x;
        });
        out.textures_delta.clear();
    };
    for _ in 0..2 {
        run(&ctx, Vec::new(), &mut offset_x, &mut scroll_style);
    }
    let style = scroll_style.expect("style captured");
    assert!(
        style.dormant_handle_opacity <= 0.35,
        "tab strip bar is subtler than the global bar: {}",
        style.dormant_handle_opacity
    );
    assert_eq!(style.dormant_background_opacity, 0.0, "no bar track");
    assert_eq!(offset_x, 0.0, "strip starts unscrolled");

    // Wheel over the strip bar scrolls the tabs horizontally.
    let mut moved = false;
    for _ in 0..8 {
        run(
            &ctx,
            vec![Event::PointerMoved(pos2(320.0, 26.0)), wheel(-90.0)],
            &mut offset_x,
            &mut scroll_style,
        );
        if offset_x > 0.0 {
            moved = true;
        }
    }
    assert!(
        moved,
        "mouse wheel over the tab strip must scroll it: {offset_x}"
    );
}

// ---- render capture (same headless pipeline as the other render tests) ----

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
    let dir = std::env::var("SCROLLBAR_RENDER_DIR").unwrap_or_else(|_| {
        r"C:\Users\Superior\.capy\artifacts\captain-cap-oxi\renders\OXIC-105".into()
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

fn render_editor(ctx: &Context, size: Vec2, file: &mut OpenFile, name: &str) -> FullOutput {
    let style = editor_style();
    let mut textures = TexMap::new();
    let mut shapes = Vec::new();
    let mut out = None;
    for _ in 0..3 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            ..Default::default()
        };
        let mut frame = ctx.run_ui(input, |ui| {
            let _ = editor_view::show(ui, file, &DARK, &style);
        });
        apply_deltas(&mut textures, &frame.textures_delta);
        frame.textures_delta.clear();
        shapes = frame.shapes.clone();
        out = Some(frame);
    }
    let prims = ctx.tessellate(shapes, 1.0);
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
    out.expect("at least one frame")
}

fn thumb_brightness(out: &FullOutput) -> u32 {
    let mut brightest = 0u32;
    let mut found = false;
    for shape in &out.shapes {
        if let Shape::Rect(r) = &shape.shape {
            let w = r.rect.width();
            let h = r.rect.height();
            let slim = (w - SLIM_SCROLL_WIDTH).abs() < 0.2 || (h - SLIM_SCROLL_WIDTH).abs() < 0.2;
            if r.fill.a() > 0 && slim && w * h > 40.0 {
                found = true;
                let c = r.fill;
                brightest = brightest.max(u32::from(c.r()) + u32::from(c.g()) + u32::from(c.b()));
            }
        }
    }
    assert!(found, "a slim scrollbar thumb is painted");
    brightest
}

#[test]
fn renders_show_slim_subtle_bars_at_both_sizes() {
    for (w, h) in SIZES {
        let size = vec2(w, h);
        let ctx = context();
        let mut file = tall_file();
        // Give the file long lines too, so both bars show in the capture.
        for line in file.buffer.lines.iter_mut() {
            line.push_str(" // padding padding padding padding padding padding padding padding");
        }
        let out = render_editor(
            &ctx,
            size,
            &mut file,
            &format!("editor-scrollbars-{w}x{h}.png"),
        );
        let hit = file
            .view
            .scrollbar_hit
            .expect("vertical scrollbar captured");
        assert!(
            (hit.width() - 12.0).abs() < 0.5,
            "slim claim strip at {w}x{h}"
        );
        let dim = thumb_brightness(&out);
        assert!(
            dim < 180,
            "idle editor scrollbar stays low contrast at {w}x{h}: brightness {dim}"
        );
        // Hover brightens the bar without changing its width.
        let bar = pos2(hit.right() - 6.0, hit.top() + 40.0);
        let hovered = editor_frame(&ctx, size, vec![Event::PointerMoved(bar)], &mut file);
        let bright = thumb_brightness(&hovered);
        assert!(
            bright > dim,
            "hover only brightens the bar at {w}x{h}: {dim} -> {bright}"
        );
    }
}
