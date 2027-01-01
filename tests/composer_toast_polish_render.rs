//! Wave 5.10 / OXIC-107: the agent composer's inner padding and the polished
//! toast card, checked at 1280x720 and 1000x620 with PNG renders.

use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::epaint::{Mesh, Primitive, Shape};
use egui::{pos2, vec2, Context, Event, FullOutput, Pos2, RawInput, Rect, TextureId, Vec2};

use oxicode::agent::types::AgentStatus;
use oxicode::app::{show_toast_layer, Toast, ToastLayer};
use oxicode::theme::{self, DARK};
use oxicode::ui::agent_panel::composer;
use oxicode::ui::agent_panel::{self, AgentData, AgentPrefs, AgentUi};

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn prefs() -> AgentPrefs<'static> {
    AgentPrefs {
        reasoning: None,
        pinned: &[],
        model: None,
        agent_name: Some("build"),
        full_auto: false,
        free_only: true,
    }
}

fn ready_data() -> AgentData {
    AgentData {
        status: AgentStatus::Ready {
            version: "7.10.0".into(),
            cli: "kilo".into(),
        },
        connected: true,
        ..AgentData::default()
    }
}

fn render_dir() -> PathBuf {
    let dir = std::env::var("OXIC_W510_5_RENDER_DIR").unwrap_or_else(|_| {
        "C:/Users/Superior/.capy/artifacts/captain-cap-oxi/renders/W510-5".into()
    });
    fs::create_dir_all(&dir).expect("create render dir");
    PathBuf::from(dir)
}

fn assert_inside(out: &FullOutput, size: Vec2) {
    let bounds = Rect::from_min_size(Pos2::ZERO, size);
    for shape in &out.shapes {
        let paint = shape
            .shape
            .visual_bounding_rect()
            .intersect(shape.clip_rect);
        if !paint.is_positive() {
            continue;
        }
        assert!(
            bounds.expand(8.0).contains_rect(paint),
            "shape painted outside the window: {paint:?} not in {bounds:?}"
        );
    }
}

fn flat_shapes<'a>(shapes: &'a [egui::epaint::ClippedShape], out: &mut Vec<&'a Shape>) {
    fn walk<'a>(s: &'a Shape, out: &mut Vec<&'a Shape>) {
        match s {
            Shape::Vec(v) => {
                for x in v {
                    walk(x, out);
                }
            }
            other => out.push(other),
        }
    }
    for clipped in shapes {
        walk(&clipped.shape, out);
    }
}

// ---- composer ---------------------------------------------------------------

fn panel_rect(size: Vec2, panel_w: f32) -> Rect {
    Rect::from_min_size(pos2(size.x - panel_w, 0.0), vec2(panel_w, size.y))
}

fn run_composer(ctx: &Context, size: Vec2, panel: Rect, state: &mut AgentUi) -> FullOutput {
    let data = ready_data();
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| {
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(panel)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let mut actions = Vec::new();
        let _ = composer::composer(&mut child, &data, state, &DARK, prefs(), &mut actions);
    });
    output.textures_delta.clear();
    output
}

fn card_rect(ctx: &Context, state: &AgentUi, panel: Rect) -> Rect {
    let card_top = panel.top() + 6.0;
    let card_h = composer::card_height(ctx, state, panel.width());
    Rect::from_min_max(
        pos2(panel.left() + 14.0, card_top),
        pos2(panel.right() - 14.0, card_top + card_h),
    )
}

const COMPOSER_PAD: f32 = 12.0;

#[test]
fn composer_card_insets_are_uniform_at_both_sizes() {
    for (size, panel_w) in [(vec2(1280.0, 720.0), 440.0), (vec2(1000.0, 620.0), 400.0)] {
        let ctx = context();
        let panel = panel_rect(size, panel_w);
        let mut state = AgentUi::new();
        for _ in 0..3 {
            let out = run_composer(&ctx, size, panel, &mut state);
            assert_inside(&out, size);
        }
        let out = run_composer(&ctx, size, panel, &mut state);

        let card = card_rect(&ctx, &state, panel);
        let text = composer::text_area(&ctx, &state, panel, panel.top() + 6.0);

        // 12 px of air on every inner edge of the card.
        assert!(
            (text.top() - card.top() - COMPOSER_PAD).abs() < 0.01,
            "top padding {} for {size:?}",
            text.top() - card.top()
        );
        assert!(
            (text.left() - card.left() - COMPOSER_PAD).abs() < 0.01,
            "left padding {} for {size:?}",
            text.left() - card.left()
        );
        assert!(
            (card.right() - text.right() - COMPOSER_PAD).abs() < 0.01,
            "right padding {} for {size:?}",
            card.right() - text.right()
        );
        // The text block starts at the card top padding; the footer lane keeps
        // a 6 px gap under it and 12 px to the card bottom.
        assert!((text.top() - card.top()) >= 10.0);
        assert!(text.bottom() < card.bottom() - 38.0);

        // Empty card: 12 top + two rows + 6 gap + 32 footer + 12 bottom.
        assert!(
            (card.height() - (COMPOSER_PAD + 2.0 * 19.5 + 6.0 + 32.0 + COMPOSER_PAD)).abs() < 0.01,
            "card height {} for {size:?}",
            card.height()
        );

        let shapes = {
            let mut v = Vec::new();
            flat_shapes(&out.shapes, &mut v);
            v
        };

        // The placeholder sits comfortably inside the top padding.
        let hint = shapes
            .iter()
            .find_map(|s| match s {
                Shape::Text(t) if t.galley.text().contains("Ask, build, refactor") => Some(t.pos),
                _ => None,
            })
            .unwrap_or_else(|| panic!("placeholder painted at {size:?}"));
        let hint_gap = hint.y - card.top();
        assert!(
            (COMPOSER_PAD..COMPOSER_PAD + 8.0).contains(&hint_gap),
            "placeholder top gap {hint_gap} for {size:?}"
        );

        // The send control sits on the same 12 px bottom and right padding.
        let send = shapes
            .iter()
            .find_map(|s| match s {
                Shape::Rect(r)
                    if (r.rect.width() - 32.0).abs() < 0.01
                        && (r.rect.height() - 32.0).abs() < 0.01 =>
                {
                    Some(r.rect)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("send button painted at {size:?}"));
        assert!(
            (card.bottom() - send.bottom() - COMPOSER_PAD).abs() < 0.01,
            "send bottom padding {} for {size:?}",
            card.bottom() - send.bottom()
        );
        assert!(
            (card.right() - send.right() - COMPOSER_PAD).abs() < 0.01,
            "send right padding {} for {size:?}",
            card.right() - send.right()
        );

        // Multi-line drafts grow by whole rows without eating the padding.
        state.composer = "line one\nline two\nline three".to_string();
        for _ in 0..2 {
            run_composer(&ctx, size, panel, &mut state);
        }
        let grown = card_rect(&ctx, &state, panel);
        let grown_text = composer::text_area(&ctx, &state, panel, panel.top() + 6.0);
        assert!((grown_text.top() - grown.top() - COMPOSER_PAD).abs() < 0.01);
        assert!(
            (grown.height() - (card.height() + 19.5)).abs() < 0.01,
            "three rows add exactly one row"
        );
    }
}

#[test]
fn composer_scroll_cap_still_holds_with_the_new_padding() {
    let ctx = context();
    let size = vec2(1280.0, 720.0);
    let panel = panel_rect(size, 440.0);
    let mut state = AgentUi::new();
    state.composer = "draft\n".repeat(30);
    for _ in 0..3 {
        run_composer(&ctx, size, panel, &mut state);
    }
    let card = card_rect(&ctx, &state, panel);
    let text = composer::text_area(&ctx, &state, panel, panel.top() + 6.0);
    assert!((text.height() - 8.0 * 19.5).abs() < 0.01, "eight-row cap");
    assert!((card.height() - (COMPOSER_PAD + 8.0 * 19.5 + 6.0 + 32.0 + COMPOSER_PAD)).abs() < 0.01);
}

// ---- toasts -----------------------------------------------------------------

fn toast_frame(
    ctx: &Context,
    size: Vec2,
    toasts: &mut Vec<Toast>,
    events: Vec<Event>,
) -> (FullOutput, ToastLayer) {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        focused: true,
        events,
        ..Default::default()
    };
    let mut layer = ToastLayer::default();
    let mut out = ctx.run_pass(input, |ctx| {
        layer = show_toast_layer(ctx, toasts, false);
    });
    out.textures_delta.clear();
    (out, layer)
}

fn settle_toast(ctx: &Context, size: Vec2, toasts: &mut Vec<Toast>) -> Rect {
    toast_frame(ctx, size, toasts, vec![]);
    let (_, layer) = toast_frame(ctx, size, toasts, vec![]);
    layer.rects[0]
}

fn toast_copy(toast: &Toast) -> String {
    toast.text().to_string()
}

fn mix(a: egui::Color32, b: egui::Color32, t: f32) -> egui::Color32 {
    let lerp = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    egui::Color32::from_rgba_unmultiplied(
        lerp(a.r(), b.r()),
        lerp(a.g(), b.g()),
        lerp(a.b(), b.b()),
        lerp(a.a(), b.a()),
    )
}

#[test]
fn polished_toast_cards_have_kind_dot_subtle_border_and_progress() {
    let theme = *theme::active();
    let size = vec2(1280.0, 720.0);
    let base = Instant::now() - Duration::from_millis(1000);
    for (error, link) in [(false, false), (true, false), (false, true)] {
        let ctx = context();
        let url = link.then(|| "https://example.com/release".to_string());
        let mut toasts = vec![Toast::new("Saved settings.json", error, url, base)];
        let rect = settle_toast(&ctx, size, &mut toasts);
        let (out, layer) = toast_frame(&ctx, size, &mut toasts, vec![]);
        assert_eq!(layer.rects, vec![rect]);
        let mut shapes = Vec::new();
        flat_shapes(&out.shapes, &mut shapes);

        // Rounded 10 px card with a subtle 1 px border and a stronger shadow.
        let card = shapes
            .iter()
            .find_map(|s| match s {
                Shape::Rect(r) if r.rect == rect && r.stroke.width == 1.0 => Some(r),
                _ => None,
            })
            .expect("card rect painted");
        assert_eq!(card.corner_radius.nw, 10);
        assert_eq!(card.corner_radius.se, 10);
        let expected_fill = if error {
            mix(theme.surface_hi, theme.red, 0.07)
        } else {
            theme.surface_hi
        };
        assert_eq!(card.fill, expected_fill, "card fill error={error}");
        assert_eq!(card.stroke.color.a(), 255);

        // Leading status dot, 7 px, coloured by kind and ringed by a halo.
        let dot_color = if error { theme.red } else { theme.accent };
        let center = pos2(rect.left() + 12.0 + 3.5, rect.center().y);
        let dot = shapes
            .iter()
            .find_map(|s| match s {
                Shape::Circle(c) if (c.radius - 3.5).abs() < 0.01 => Some(c),
                _ => None,
            })
            .expect("status dot painted");
        assert_eq!(dot.center, center);
        assert_eq!(dot.fill, dot_color);
        let halo = shapes
            .iter()
            .find_map(|s| match s {
                Shape::Circle(c) if (c.radius - 6.5).abs() < 0.01 => Some(c),
                _ => None,
            })
            .expect("dot halo painted");
        assert_eq!(halo.center, center);
        assert_eq!(halo.fill.a(), 36);

        // Body text starts after the dot and keeps a 12 px right inset from the
        // close control.
        let text = shapes
            .iter()
            .find_map(|s| match s {
                Shape::Text(t) if t.galley.text().contains("Saved settings.json") => Some(t),
                _ => None,
            })
            .expect("toast text painted");
        assert!((text.pos.x - (rect.left() + 28.0)).abs() < 0.01);
        assert!(
            text.pos.x + text.galley.size().x <= rect.right() - 34.0 + 0.5,
            "text clears the close control"
        );

        // Countdown track spans the card with rounded caps and a 2 px bottom
        // inset, filled by the kind colour.
        let track = shapes
            .iter()
            .find_map(|s| match s {
                Shape::Rect(r)
                    if (r.rect.width() - (rect.width() - 12.0)).abs() < 0.01
                        && (r.rect.height() - 2.0).abs() < 0.01
                        && r.stroke.width == 0.0 =>
                {
                    Some(r)
                }
                _ => None,
            })
            .expect("countdown track painted");
        assert!((track.rect.bottom() - (rect.bottom() - 2.0)).abs() < 0.01);
        assert_eq!(track.corner_radius.nw, 1);
        let filled = shapes
            .iter()
            .find_map(|s| match s {
                Shape::Rect(r)
                    if r.fill == dot_color
                        && (r.rect.height() - 2.0).abs() < 0.01
                        && (r.rect.left() - track.rect.left()).abs() < 0.01
                        && r.rect.width() < track.rect.width() =>
                {
                    Some(r)
                }
                _ => None,
            })
            .expect("countdown fill painted");
        assert_eq!(filled.corner_radius.se, 1);
    }
}

#[test]
fn stacked_toasts_share_width_across_kinds() {
    let ctx = context();
    let size = vec2(1000.0, 620.0);
    let base = Instant::now() - Duration::from_millis(1000);
    let mut toasts = vec![
        Toast::new("Saved", false, None, base),
        Toast::new(
            "A longer release announcement that pushes the stack width",
            false,
            Some("https://example.com/release".into()),
            base,
        ),
        Toast::new("Build failed: 3 errors, 1 warning", true, None, base),
    ];
    let mut rects = Vec::new();
    for _ in 0..2 {
        let (_, layer) = toast_frame(&ctx, size, &mut toasts, vec![]);
        rects = layer.rects;
    }
    assert_eq!(rects.len(), 3);
    for pair in rects.windows(2) {
        assert_eq!(pair[0].width(), pair[1].width(), "equal stacked widths");
        let gap = pair[1].top() - pair[0].bottom();
        assert!((gap - 8.0).abs() < 0.05, "8 px gap, got {gap}");
    }
    let labels: Vec<String> = toasts.iter().map(toast_copy).collect();
    assert_eq!(labels.len(), 3);
    assert!(labels[0].starts_with("Saved"));
}

// ---- renders ----------------------------------------------------------------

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
                let sr = (r * t[0] as f32 / 255.0).round();
                let sg = (g * t[1] as f32 / 255.0).round();
                let sb = (bl * t[2] as f32 / 255.0).round();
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

fn rasterize(
    ctx: &Context,
    name: &str,
    size: Vec2,
    shapes: Vec<egui::epaint::ClippedShape>,
    textures: &TexMap,
) {
    let prims = ctx.tessellate(shapes, 1.0);
    let (w, h) = (size.x as usize, size.y as usize);
    let mut buf = vec![0u8; w * h * 4];
    let bg = theme::DARK.bg;
    for p in buf.chunks_exact_mut(4) {
        p[0] = bg.r();
        p[1] = bg.g();
        p[2] = bg.b();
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

fn capture_toasts(name: &str, size: Vec2, toasts: &mut Vec<Toast>, pointer: Option<Pos2>) {
    // Each capture gets its own context so the font atlas is sent fresh.
    let ctx = &context();
    let mut textures = TexMap::new();
    let mut shapes = Vec::new();
    for i in 0..4 {
        let mut events = Vec::new();
        if i >= 2 {
            if let Some(p) = pointer {
                events.push(Event::PointerMoved(p));
            }
        }
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            focused: true,
            events,
            ..Default::default()
        };
        let mut out = ctx.run_pass(input, |ctx| {
            show_toast_layer(ctx, toasts, false);
        });
        apply_deltas(&mut textures, &out.textures_delta);
        assert_inside(&out, size);
        out.textures_delta.clear();
        shapes = out.shapes;
    }
    rasterize(ctx, name, size, shapes, &textures);
}

fn render_composer(label: &str, size: Vec2) {
    let ctx = context();
    let mut textures = TexMap::new();
    let data = ready_data();
    let mut state = AgentUi::new();
    let mut shapes = Vec::new();
    for _ in 0..3 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            focused: true,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            egui::Panel::right("composer-render")
                .exact_size(440.0)
                .show(ui, |ui| {
                    let _ = agent_panel::show(ui, &data, &mut state, &DARK, prefs());
                });
        });
        apply_deltas(&mut textures, &out.textures_delta);
        assert_inside(&out, size);
        out.textures_delta.clear();
        shapes = out.shapes;
    }
    rasterize(
        &ctx,
        &format!("composer-empty-{label}.png"),
        size,
        shapes,
        &textures,
    );

    state.composer = "Refactor the composer card so the first line has proper \nbreathing room and the footer stays balanced.".into();
    let mut shapes = Vec::new();
    for _ in 0..3 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            focused: true,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            egui::Panel::right("composer-render")
                .exact_size(440.0)
                .show(ui, |ui| {
                    let _ = agent_panel::show(ui, &data, &mut state, &DARK, prefs());
                });
        });
        apply_deltas(&mut textures, &out.textures_delta);
        assert_inside(&out, size);
        out.textures_delta.clear();
        shapes = out.shapes;
    }
    rasterize(
        &ctx,
        &format!("composer-draft-{label}.png"),
        size,
        shapes,
        &textures,
    );
}

#[test]
fn render_composer_and_toasts() {
    for (label, size) in [
        ("1280x720", vec2(1280.0, 720.0)),
        ("1000x620", vec2(1000.0, 620.0)),
    ] {
        render_composer(label, size);

        // Single info, error and link cards.
        let base = Instant::now() - Duration::from_millis(2000);
        let mut info = vec![Toast::new(
            "Saved settings.json and formatted the buffer",
            false,
            None,
            base,
        )];
        capture_toasts(&format!("toast-info-{label}.png"), size, &mut info, None);

        let mut err = vec![Toast::new(
            "Build failed: 3 errors, 1 warning\nFirst error in src/app.rs:412",
            true,
            None,
            base,
        )];
        capture_toasts(&format!("toast-error-{label}.png"), size, &mut err, None);

        let mut link = vec![Toast::new(
            "Release v0.1.36 published — click to open",
            false,
            Some("https://example.com/release".into()),
            base,
        )];
        capture_toasts(&format!("toast-link-{label}.png"), size, &mut link, None);

        // Hovered card keeps the pointer over it for the whole capture.
        let ctx_h = context();
        let mut probe = vec![Toast::new(
            "Hover keeps this toast visible",
            false,
            None,
            base,
        )];
        let center = settle_toast(&ctx_h, size, &mut probe);
        let mut hovered = vec![Toast::new(
            "Hover keeps this toast visible",
            false,
            None,
            Instant::now() - Duration::from_millis(1000),
        )];
        capture_toasts(
            &format!("toast-hovered-{label}.png"),
            size,
            &mut hovered,
            Some(center.center()),
        );

        // Stacked mix of kinds with a long three-line message.
        let base = Instant::now() - Duration::from_millis(1000);
        let mut stack = vec![
            Toast::new("Copied path to clipboard", false, None, base),
            Toast::new(
                "Release v0.1.36 published — click to open",
                false,
                Some("https://example.com/release".into()),
                base,
            ),
            Toast::new("Build failed: 3 errors, 1 warning", true, None, base),
            Toast::new(
                "Integration finished: merged the release branch and refreshed the \
                 changelog, rebuilt the installer, and published the new version. Long \
                 messages wrap up to three lines and then elide with an ellipsis.",
                false,
                None,
                base,
            ),
        ];
        capture_toasts(
            &format!("toast-stacked-{label}.png"),
            size,
            &mut stack,
            None,
        );
    }
}
