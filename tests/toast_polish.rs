//! Toast polish: hover pauses the countdown and stays opaque, X closes it,
//! Esc dismisses the newest, and a bottom-edge progress bar tracks lifetime.

use std::time::{Duration, Instant};

use egui::{
    pos2, vec2, Color32, Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2,
};
use oxicode::app::{show_toast_layer, Toast, ToastLayer};
use oxicode::theme;

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn frame(
    ctx: &Context,
    size: Vec2,
    toasts: &mut Vec<Toast>,
    events: Vec<Event>,
    esc: bool,
) -> (egui::FullOutput, ToastLayer) {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        events,
        ..Default::default()
    };
    let mut layer = ToastLayer::default();
    let mut out = ctx.run_pass(input, |ctx| {
        layer = show_toast_layer(ctx, toasts, esc);
    });
    out.textures_delta.clear();
    (out, layer)
}

fn settle(ctx: &Context, size: Vec2, toasts: &mut Vec<Toast>) -> Vec<Rect> {
    frame(ctx, size, toasts, vec![], false);
    let (_, layer) = frame(ctx, size, toasts, vec![], false);
    layer.rects
}

fn at(base: Instant, ms: u64) -> Instant {
    base + Duration::from_millis(ms)
}

#[test]
fn lifetime_shrinks_progress_and_expires() {
    let base = Instant::now();
    let mut t = Toast::new("Saved", false, None, base);
    assert_eq!(t.ttl(), Duration::from_secs(4));
    assert!((t.progress() - 1.0).abs() < 1e-6);
    assert!(!t.expired());

    t.tick(at(base, 1000), false);
    assert_eq!(t.remaining(), Duration::from_secs(3));
    assert!((t.progress() - 0.75).abs() < 1e-6);

    t.tick(at(base, 4000), false);
    assert!(t.expired());
    assert_eq!(t.progress(), 0.0);
}

#[test]
fn error_and_link_ttls_stay_longer() {
    let base = Instant::now();
    let err = Toast::new("Boom", true, None, base);
    assert_eq!(err.ttl(), Duration::from_secs(8));
    let link = Toast::new("Release", false, Some("https://example.com".into()), base);
    assert_eq!(link.ttl(), Duration::from_secs(12));
}

#[test]
fn hover_pauses_countdown_and_never_fades() {
    let base = Instant::now();
    let mut t = Toast::new("Saved", false, None, base);
    t.tick(at(base, 1000), false);
    assert_eq!(t.remaining(), Duration::from_secs(3));

    // Hovering for longer than the remaining lifetime must not expire it.
    t.tick(at(base, 3000), true);
    assert_eq!(t.remaining(), Duration::from_secs(3));
    assert!(t.is_hovered());
    assert!(!t.expired());
    assert_eq!(t.opacity(at(base, 3000)), 1.0);

    t.tick(at(base, 20_000), true);
    assert_eq!(t.remaining(), Duration::from_secs(3));
    assert_eq!(t.opacity(at(base, 20_000)), 1.0);

    // Leaving resumes with exactly the time that was left.
    t.tick(at(base, 21_000), false);
    assert!(!t.is_hovered());
    assert_eq!(t.remaining(), Duration::from_secs(2));
    t.tick(at(base, 23_000), false);
    assert!(t.expired());
}

#[test]
fn hovered_toast_ignores_fade_out_window() {
    let base = Instant::now();
    let mut fading = Toast::new("Error", true, None, base);
    fading.tick(at(base, 7950), false);
    assert!(fading.remaining() <= Duration::from_millis(50));
    assert!(
        fading.opacity(at(base, 7950)) < 1.0,
        "un-hovered toast fades out near expiry"
    );

    let mut hovered = Toast::new("Error", true, None, base);
    hovered.tick(at(base, 7900), false);
    let remaining = hovered.remaining();
    hovered.tick(at(base, 7950), true);
    assert_eq!(
        hovered.opacity(at(base, 7950)),
        1.0,
        "hovered toast must not fade even at the end of its lifetime"
    );
    assert_eq!(hovered.remaining(), remaining);
}

#[test]
fn refresh_restores_full_lifetime() {
    let base = Instant::now();
    let mut t = Toast::new("Saved", false, None, base);
    t.tick(at(base, 3500), false);
    assert_eq!(t.remaining(), Duration::from_millis(500));
    t.refresh(at(base, 3500));
    assert_eq!(t.remaining(), Duration::from_secs(4));
    assert_eq!(t.progress(), 1.0);
}

fn shapes_text(out: &egui::FullOutput) -> Vec<(String, Pos2, Color32)> {
    fn walk(shape: &egui::Shape, out: &mut Vec<(String, Pos2, Color32)>) {
        match shape {
            egui::Shape::Text(t) => {
                let color = t
                    .galley
                    .job
                    .sections
                    .first()
                    .map(|s| s.format.color)
                    .unwrap_or(t.fallback_color);
                out.push((t.galley.text().to_string(), t.pos, color));
            }
            egui::Shape::Vec(v) => {
                for s in v {
                    walk(s, out);
                }
            }
            _ => {}
        }
    }
    let mut text = Vec::new();
    for clipped in &out.shapes {
        walk(&clipped.shape, &mut text);
    }
    text
}

fn progress_bars(out: &egui::FullOutput, color: Color32) -> Vec<Rect> {
    let mut bars = Vec::new();
    fn walk(shape: &egui::Shape, color: Color32, bars: &mut Vec<Rect>) {
        match shape {
            egui::Shape::Rect(r) if r.fill == color && r.rect.height() <= 2.5 => {
                bars.push(r.rect);
            }
            egui::Shape::Vec(v) => {
                for s in v {
                    walk(s, color, bars);
                }
            }
            _ => {}
        }
    }
    for clipped in &out.shapes {
        walk(&clipped.shape, color, &mut bars);
    }
    bars
}

fn assert_inside(out: &egui::FullOutput, size: Vec2) {
    let bounds = Rect::from_min_size(Pos2::ZERO, size);
    for shape in &out.shapes {
        let paint = shape.shape.visual_bounding_rect();
        let visible = paint.intersect(shape.clip_rect);
        if !visible.is_positive() {
            continue;
        }
        assert!(
            bounds.expand(2.0).contains_rect(visible),
            "shape painted outside the window: {visible:?} not in {bounds:?}"
        );
    }
}

#[test]
fn renders_progress_bar_and_close_button_at_half_life() {
    let ctx = context();
    let size = vec2(1280.0, 720.0);
    let base = Instant::now() - Duration::from_millis(2000);
    let mut toasts = vec![Toast::new(
        "Saved settings.json and formatted the buffer",
        false,
        None,
        base,
    )];
    let rects = settle(&ctx, size, &mut toasts);
    let (out, layer) = frame(&ctx, size, &mut toasts, vec![], false);
    assert_eq!(layer.rects.len(), 1);
    let rect = layer.rects[0];
    assert_eq!(rect, rects[0]);
    assert!(rect.width() <= 420.0 + 0.01, "width {}", rect.width());
    assert!(
        rect.right() <= size.x - 24.0 + 1.0,
        "rect {rect:?} size {size:?}"
    );
    assert!(rect.bottom() <= size.y - 40.0 + 0.01);
    assert_inside(&out, size);

    let accent = theme::active().accent;
    let bars = progress_bars(&out, accent);
    assert_eq!(bars.len(), 1, "expected one accent progress bar");
    let bar = bars[0];
    let track_width = rect.width() - 12.0;
    let ratio = bar.width() / track_width;
    assert!((ratio - 0.5).abs() < 0.06, "progress ratio {ratio}");
    assert!(
        (bar.bottom() - rect.bottom()).abs() <= 2.0,
        "bar should sit on the bottom edge: {bar:?} vs {rect:?}"
    );

    let glyph = oxicode::icons::Icon::Close.glyph().to_string();
    let texts = shapes_text(&out);
    let close = texts
        .iter()
        .find(|(t, _, _)| t.contains(glyph.trim()))
        .expect("close glyph painted");
    assert!(
        close.1.x > rect.right() - 40.0,
        "close glyph should be on the right: {:?}",
        close.1
    );
    assert!(texts
        .iter()
        .any(|(t, _, _)| t.contains("Saved settings.json")));
}

#[test]
fn error_toast_bar_is_red() {
    let ctx = context();
    let size = vec2(1280.0, 720.0);
    let base = Instant::now() - Duration::from_millis(4000);
    let mut toasts = vec![Toast::new("Build failed: 3 errors", true, None, base)];
    let rects = settle(&ctx, size, &mut toasts);
    let (out, layer) = frame(&ctx, size, &mut toasts, vec![], false);
    assert_eq!(rects.len(), 1);
    assert_eq!(layer.rects.len(), 1);
    let red = theme::active().red;
    let bars = progress_bars(&out, red);
    assert_eq!(bars.len(), 1, "expected red progress bar");
    let ratio = bars[0].width() / (layer.rects[0].width() - 12.0);
    assert!((ratio - 0.5).abs() < 0.06, "error ratio {ratio}");
}

#[test]
fn hovered_toast_stays_fully_visible_at_both_sizes() {
    for size in [vec2(1280.0, 720.0), vec2(1000.0, 620.0)] {
        let ctx = context();
        let base = Instant::now() - Duration::from_millis(2000);
        let mut toasts = vec![Toast::new("Hover me to pause", false, None, base)];
        let rects = settle(&ctx, size, &mut toasts);
        assert_eq!(rects.len(), 1);
        let rect = rects[0];
        let center = rect.center();
        let before = toasts[0].remaining();
        frame(
            &ctx,
            size,
            &mut toasts,
            vec![Event::PointerMoved(center)],
            false,
        );
        assert!(toasts[0].is_hovered(), "pointer inside card pauses it");
        let frozen = toasts[0].remaining();
        assert!(frozen <= before);
        let (out, layer) = frame(
            &ctx,
            size,
            &mut toasts,
            vec![Event::PointerMoved(center)],
            false,
        );
        assert_eq!(toasts[0].remaining(), frozen, "countdown frozen on hover");
        assert!(toasts[0].opacity(Instant::now()) == 1.0);
        assert!(layer.rects[0].contains(center));
        let texts = shapes_text(&out);
        let body = texts
            .iter()
            .find(|(t, _, _)| t.contains("Hover me to pause"))
            .expect("toast text painted while hovered");
        assert_eq!(body.2.a(), 255, "hovered toast text must stay opaque");
        assert_inside(&out, size);

        // Leaving resumes the remaining time.
        frame(
            &ctx,
            size,
            &mut toasts,
            vec![Event::PointerMoved(pos2(4.0, 4.0))],
            false,
        );
        assert!(!toasts[0].is_hovered(), "pointer away resumes countdown");
    }
}

#[test]
fn click_close_removes_that_toast() {
    let ctx = context();
    let size = vec2(1280.0, 720.0);
    let base = Instant::now() - Duration::from_millis(1000);
    let mut toasts = vec![
        Toast::new("first", false, None, base),
        Toast::new("second", false, None, base),
        Toast::new("third", false, None, base),
    ];
    let rects = settle(&ctx, size, &mut toasts);
    assert_eq!(rects.len(), 3);
    assert_eq!(toasts.len(), 3);
    let rect = rects[1];
    let close_pos = pos2(rect.right() - 18.0, rect.center().y);
    frame(
        &ctx,
        size,
        &mut toasts,
        vec![
            Event::PointerMoved(close_pos),
            Event::PointerButton {
                pos: close_pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ],
        false,
    );
    frame(
        &ctx,
        size,
        &mut toasts,
        vec![Event::PointerButton {
            pos: close_pos,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }],
        false,
    );
    let texts: Vec<&str> = toasts.iter().map(|t| t.text()).collect();
    assert_eq!(texts, vec!["first", "third"]);
}

#[test]
fn esc_dismisses_newest_and_expiry_keeps_order() {
    let ctx = context();
    let size = vec2(1280.0, 720.0);
    let since = |ms: u64| Instant::now() - Duration::from_millis(ms);
    let dying = Toast::new("dying", false, None, since(4200));
    let middle = Toast::new("middle", false, None, since(1000));
    let newest = Toast::new("newest", false, None, since(0));
    let mut toasts = vec![dying, middle, newest];
    let (_, layer) = frame(&ctx, size, &mut toasts, vec![], false);
    assert_eq!(layer.rects.len(), 2, "expired toast is never painted");
    let texts: Vec<&str> = toasts.iter().map(|t| t.text()).collect();
    assert!(
        !texts.contains(&"dying"),
        "expired toast is dropped: {texts:?}"
    );
    assert_eq!(texts, vec!["middle", "newest"]);

    frame(&ctx, size, &mut toasts, vec![], true);
    let texts: Vec<&str> = toasts.iter().map(|t| t.text()).collect();
    assert_eq!(texts, vec!["middle"], "Esc dismisses the newest toast");
}

#[test]
fn link_click_still_opens_url() {
    let ctx = context();
    let size = vec2(1280.0, 720.0);
    let base = Instant::now() - Duration::from_millis(1000);
    let mut toasts = vec![Toast::new(
        "Release v0.1.29 published",
        false,
        Some("https://example.com/release".into()),
        base,
    )];
    let rects = settle(&ctx, size, &mut toasts);
    let rect = rects[0];
    let link_pos = pos2(rect.left() + 40.0, rect.center().y);
    frame(
        &ctx,
        size,
        &mut toasts,
        vec![
            Event::PointerMoved(link_pos),
            Event::PointerButton {
                pos: link_pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ],
        false,
    );
    let (_, layer) = frame(
        &ctx,
        size,
        &mut toasts,
        vec![Event::PointerButton {
            pos: link_pos,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }],
        false,
    );
    assert_eq!(
        layer.open_url.as_deref(),
        Some("https://example.com/release")
    );
    assert_eq!(
        toasts.len(),
        1,
        "clicking the link does not close the toast"
    );
}

#[test]
fn long_text_wraps_up_to_three_lines_with_capped_width() {
    let ctx = context();
    let size = vec2(1280.0, 720.0);
    let base = Instant::now() - Duration::from_millis(1000);
    let text = "This is a deliberately long toast message that keeps going and going \
        so that it must wrap across several lines, and then continue even further so that \
        the three line cap kicks in with an ellipsis at the very end of the card.";
    let mut toasts = vec![Toast::new(text, false, None, base)];
    let rects = settle(&ctx, size, &mut toasts);
    let (out, layer) = frame(&ctx, size, &mut toasts, vec![], false);
    assert_eq!(layer.rects.len(), 1);
    let rect = rects[0];
    assert!(rect.width() <= 420.0 + 0.01);
    let texts = shapes_text(&out);
    let body = texts
        .iter()
        .find(|(t, _, _)| t.contains("deliberately"))
        .expect("toast text");
    assert!(body.0.lines().count() <= 3, "wraps at most three lines");
    assert_inside(&out, size);
}

#[test]
fn stacked_toasts_use_eight_pixel_gap() {
    let ctx = context();
    let size = vec2(1280.0, 720.0);
    let base = Instant::now() - Duration::from_millis(1000);
    let mut toasts = vec![
        Toast::new("one", false, None, base),
        Toast::new("two", false, None, base),
    ];
    let rects = settle(&ctx, size, &mut toasts);
    assert_eq!(rects.len(), 2);
    let gap = rects[1].top() - rects[0].bottom();
    assert!((gap - 8.0).abs() < 0.05, "gap {gap}");
    assert_eq!(rects[0].width(), rects[1].width());
}

// ---- renders ---------------------------------------------------------------

use egui::epaint::{Mesh, Primitive, TextureId};
use std::collections::HashMap;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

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
    let file = std::fs::File::create(path).expect("create png");
    let mut encoder = png::Encoder::new(BufWriter::new(file), width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("png header");
    writer.write_image_data(rgba).expect("png data");
}

fn render_dir() -> PathBuf {
    let dir = std::env::var("TOAST_RENDER_DIR").unwrap_or_else(|_| {
        r"C:\Users\Superior\.capy\artifacts\captain-cap-oxi\renders\OXIC-74".into()
    });
    std::fs::create_dir_all(&dir).expect("create render dir");
    PathBuf::from(dir)
}

fn capture_toasts(name: &str, size: Vec2, toasts: &mut Vec<Toast>, pointer: Option<Pos2>) {
    let ctx = context();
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

fn probe_center(size: Vec2, text: &str) -> Pos2 {
    let ctx = context();
    let base = Instant::now() - Duration::from_millis(1000);
    let mut toasts = vec![Toast::new(text, false, None, base)];
    frame(&ctx, size, &mut toasts, vec![], false);
    let (_, layer) = frame(&ctx, size, &mut toasts, vec![], false);
    layer.rects[0].center()
}

#[test]
fn render_toast_states() {
    for (label, size) in [
        ("1280x720", vec2(1280.0, 720.0)),
        ("1000x620", vec2(1000.0, 620.0)),
    ] {
        let base = Instant::now() - Duration::from_millis(2000);
        let mut toasts = vec![Toast::new(
            "Saved settings.json and formatted the buffer",
            false,
            None,
            base,
        )];
        capture_toasts(
            &format!("toast-info-50pct-{label}.png"),
            size,
            &mut toasts,
            None,
        );

        let text = "Hover keeps this toast fully visible";
        let center = probe_center(size, text);
        let base = Instant::now() - Duration::from_millis(3900);
        let mut toasts = vec![Toast::new(text, false, None, base)];
        capture_toasts(
            &format!("toast-hovered-{label}.png"),
            size,
            &mut toasts,
            Some(center),
        );
    }

    let base = Instant::now() - Duration::from_millis(1000);
    let mut toasts = vec![
        Toast::new("Copied path to clipboard", false, None, base),
        Toast::new(
            "Release v0.1.29 published — click to open",
            false,
            Some("https://example.com/release".into()),
            base,
        ),
        Toast::new("Build failed: 3 errors, 1 warning", true, None, base),
    ];
    let mut long = Toast::new(
        "Integration finished: merged the release branch and refreshed the changelog, \
         rebuilt the installer, and published the new version. Long messages wrap up to \
         three lines and then elide with an ellipsis.",
        false,
        None,
        base,
    );
    long.tick(Instant::now(), false);
    toasts.push(long);
    capture_toasts(
        "toast-stack-1280x720.png",
        vec2(1280.0, 720.0),
        &mut toasts,
        None,
    );
}
