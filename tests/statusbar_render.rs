//! Status bar typography and vertical alignment checks.
//!
//! Renders the status bar through its real layout code at 1280x720 and
//! 1000x620, asserting one shared text baseline, bar-centred uniform glyphs,
//! equal gaps, flush edges and no overflow, then writes PNG strips for visual
//! inspection.

use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use egui::epaint::{Mesh, Primitive};
use egui::{pos2, vec2, Context, Event, Modifiers, PointerButton, RawInput, Rect, TextureId};

use oxicode::icons::Icon;
use oxicode::theme::{self, space, DARK};
use oxicode::ui::statusbar::{
    self, Action, Chip, Item, Model, Output, PaintedItem, Side, UsageHover,
};

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn sizes() -> [(&'static str, egui::Vec2); 2] {
    [
        ("1280x720", vec2(1280.0, 720.0)),
        ("1000x620", vec2(1000.0, 620.0)),
    ]
}

fn usage_hover() -> UsageHover {
    UsageHover {
        pct: "9%".into(),
        window: "12.3k / 131.1k".into(),
        fraction: 0.09,
        input: "8.1k".into(),
        output: "4.2k".into(),
        total: "12.3k".into(),
        cost: "$0.0123".into(),
        model: "Auto".into(),
    }
}

fn sign_in_chip() -> Item {
    Item::new("Sign in", DARK.accent_text)
        .icon(Icon::SignIn, DARK.accent_text)
        .chip(Chip::Outline {
            border: DARK.border,
            hover_fill: DARK.accent_soft,
        })
        .tooltip("Sign in to Kilo Code")
        .action(Action::SignIn)
        .priority(7)
}

fn full_model(branch: &str, blame: &str) -> Model {
    Model {
        left: vec![
            Item::new("", DARK.accent).dot(DARK.accent).priority(9),
            Item::new(blame, DARK.text_faint)
                .tooltip("Ada Lovelace · 2 days ago")
                .shrink()
                .priority(3),
            Item::new("2 warnings", DARK.yellow)
                .icon(Icon::Warning, DARK.yellow)
                .action(Action::ToggleProblems)
                .priority(8),
        ],
        right: vec![
            Item::new("Rust", DARK.text_faint).priority(7),
            Item::new("LF", DARK.text_faint)
                .tooltip("Click to switch between LF and CRLF (applied on save)")
                .action(Action::ToggleEol)
                .priority(6),
            Item::new("UTF-8", DARK.text_faint).priority(6),
            Item::new(branch, DARK.text_faint)
                .tooltip("Current Git branch")
                .shrink()
                .max_width(180.0)
                .priority(6),
            Item::new("12 selected", DARK.text_faint).priority(6),
            Item::new("Ln 42, Col 13", DARK.text_faint).priority(8),
            Item::new("12.3k tok  $0.0123", DARK.text_faint)
                .usage_hover(usage_hover())
                .priority(5),
            Item::new("Update 0.1.32", egui::Color32::WHITE)
                .chip(Chip::Solid(DARK.accent))
                .tooltip("Download OxiCode 0.1.32 and restart into it")
                .action(Action::StartUpdate)
                .priority(8),
            sign_in_chip(),
            Item::new("Agent Ready", DARK.text_faint)
                .dot(DARK.accent)
                .priority(9),
        ],
    }
}

fn empty_model() -> Model {
    Model {
        left: vec![
            Item::new("Ready", DARK.text_faint).priority(9),
            Item::new("main", DARK.text_faint)
                .tooltip("Current Git branch")
                .shrink()
                .max_width(180.0)
                .priority(6),
            Item::new("0 problems", DARK.text_dim)
                .icon(Icon::Warning, DARK.text_dim)
                .action(Action::ToggleProblems)
                .priority(8),
        ],
        right: vec![
            sign_in_chip(),
            Item::new("Agent Offline", DARK.text_faint)
                .dot(DARK.red)
                .priority(9),
        ],
    }
}

fn progress_model() -> Model {
    let mut model = empty_model();
    model.right.insert(
        0,
        Item::new("Updating 40%", DARK.text)
            .chip(Chip::Progress {
                fraction: 0.4,
                color: DARK.accent,
            })
            .tooltip("Downloading OxiCode 0.1.32 — 40%")
            .priority(8),
    );
    model
}

fn render_dir() -> PathBuf {
    let dir = std::env::var("STATUSBAR_RENDER_DIR").unwrap_or_else(|_| {
        r"C:\Users\Superior\.capy\artifacts\captain-cap-oxi\renders\W57-1".into()
    });
    fs::create_dir_all(&dir).expect("create render dir");
    PathBuf::from(dir)
}

/// Runs three frames of the real bottom panel + status bar. Returns the last
/// frame's painted layout and shapes, and optionally writes a PNG strip.
fn capture(
    size: egui::Vec2,
    model: &Model,
    name: Option<&str>,
) -> (Output, Vec<egui::epaint::ClippedShape>) {
    let ctx = context();
    let mut textures = TexMap::new();
    let mut shapes = Vec::new();
    let mut output: Option<Output> = None;
    for _ in 0..3 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            egui::Panel::bottom("statusbar-test")
                .exact_size(space::STATUSBAR)
                .frame(
                    egui::Frame::new()
                        .fill(DARK.panel)
                        .inner_margin(egui::Margin::ZERO),
                )
                .show(ui, |ui| {
                    ui.painter().line_segment(
                        [ui.max_rect().left_top(), ui.max_rect().right_top()],
                        egui::Stroke::new(1.0, DARK.border_soft),
                    );
                    output = Some(statusbar::show(ui, model, &DARK));
                });
        });
        apply_deltas(&mut textures, &out.textures_delta);
        out.textures_delta.clear();
        shapes = out.shapes;
    }
    let output = output.expect("status bar painted");
    if let Some(name) = name {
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
        // Crop the bottom 48 rows so the bar is easy to inspect.
        let strip_h = 48usize.min(h);
        let start = (h - strip_h) * w * 4;
        let path = render_dir().join(name);
        save_png(&path, w, strip_h, &buf[start..]);
        println!("wrote {}", path.display());
    }
    (output, shapes)
}

fn assert_inside(shapes: &[egui::epaint::ClippedShape], size: egui::Vec2) {
    assert!(!shapes.is_empty(), "nothing was painted");
    let bounds = Rect::from_min_size(pos2(0.0, 0.0), size);
    for shape in shapes {
        let paint = shape.shape.visual_bounding_rect();
        let visible = paint.intersect(shape.clip_rect);
        if !visible.is_positive() {
            continue;
        }
        assert!(
            bounds.expand(1.0).contains_rect(visible),
            "shape painted outside the window: {visible:?} not in {bounds:?}"
        );
    }
}

fn check_alignment(out: &Output, expect_left: usize, expect_right: usize) {
    let bar = out.bar;
    assert!(
        (bar.height() - space::STATUSBAR).abs() <= 2.0,
        "status bar panel should be about {} px tall, got {:?}",
        space::STATUSBAR,
        bar
    );
    let center = bar.center().y;
    assert!(
        (out.center_y - center).abs() <= 1.0,
        "layout centre {} drifted from bar centre {center}",
        out.center_y
    );

    let left: Vec<&PaintedItem> = out.items.iter().filter(|i| i.side == Side::Left).collect();
    let right: Vec<&PaintedItem> = out.items.iter().filter(|i| i.side == Side::Right).collect();
    assert_eq!(left.len(), expect_left, "left item count");
    assert_eq!(right.len(), expect_right, "right item count");

    // Left group flush left, right group flush right.
    let left_min = left
        .iter()
        .map(|i| i.rect.left())
        .fold(f32::INFINITY, f32::min);
    assert!(
        (left_min - (bar.left() + statusbar::PAD_X)).abs() <= 0.51,
        "left group not flush left: {left_min} vs {}",
        bar.left() + statusbar::PAD_X
    );
    let right_max = right
        .iter()
        .map(|i| i.rect.right())
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(
        (right_max - (bar.right() - statusbar::PAD_X)).abs() <= 0.51,
        "right group not flush right: {right_max} vs {}",
        bar.right() - statusbar::PAD_X
    );

    // Nothing crosses the padded edges.
    for it in &out.items {
        assert!(
            it.rect.left() >= bar.left() + statusbar::PAD_X - 0.51,
            "item {:?} escapes past the left edge: {:?}",
            it.text,
            it.rect
        );
        assert!(
            it.rect.right() <= bar.right() - statusbar::PAD_X + 0.51,
            "item {:?} overflows past the right edge: {:?} in {bar:?}",
            it.text,
            it.rect
        );
        if let Some(t) = it.text_rect {
            assert!(
                t.left() >= it.rect.left() - 0.51 && t.right() <= it.rect.right() + 0.51,
                "text {:?} painted outside its slot: {t:?} vs {:?}",
                it.text,
                it.rect
            );
        }
        if let Some(g) = it.glyph_rect {
            assert!(
                g.left() >= it.rect.left() - 0.51 && g.right() <= it.rect.right() + 0.51,
                "glyph for {:?} painted outside its slot: {g:?} vs {:?}",
                it.text,
                it.rect
            );
        }
    }
    let left_max = left
        .iter()
        .map(|i| i.rect.right())
        .fold(f32::NEG_INFINITY, f32::max);
    let right_min = right
        .iter()
        .map(|i| i.rect.left())
        .fold(f32::INFINITY, f32::min);
    assert!(
        left_max + statusbar::GROUP_GAP <= right_min + 0.51,
        "left group overlaps right group: {left_max} + gap > {right_min}"
    );

    // Equal gaps between neighbours in each group.
    for (label, group) in [("left", &left), ("right", &right)] {
        let mut sorted = group.clone();
        sorted.sort_by(|a, b| a.rect.left().total_cmp(&b.rect.left()));
        for w in sorted.windows(2) {
            let gap = w[1].rect.left() - w[0].rect.right();
            assert!(
                (gap - statusbar::ITEM_GAP).abs() <= 0.51,
                "{label} gap between {:?} and {:?} is {gap}, expected {}",
                w[0].text,
                w[1].text,
                statusbar::ITEM_GAP
            );
        }
    }

    // Every label shares one baseline and y-centre, centred in the bar.
    let texts: Vec<&PaintedItem> = out.items.iter().filter(|i| i.text_rect.is_some()).collect();
    assert!(
        texts.len() >= 4,
        "expected several labels, got {}",
        texts.len()
    );
    let first = texts[0].text_rect.unwrap();
    for it in &texts {
        let r = it.text_rect.unwrap();
        assert!(
            (r.top() - first.top()).abs() <= 0.5,
            "text baseline drift for {:?}: {} vs {}",
            it.text,
            r.top(),
            first.top()
        );
        assert!(
            (r.center().y - first.center().y).abs() <= 0.5,
            "text y-centre drift for {:?}: {} vs {}",
            it.text,
            r.center().y,
            first.center().y
        );
        assert!(
            (r.center().y - center).abs() <= 0.6,
            "text {:?} not vertically centred: {} vs bar centre {center}",
            it.text,
            r.center().y
        );
    }

    // Every glyph sits in the same optical box, optically centred in the bar.
    let glyphs: Vec<&PaintedItem> = out
        .items
        .iter()
        .filter(|i| i.glyph_rect.is_some())
        .collect();
    assert!(
        glyphs.len() >= 2,
        "expected several glyphs, got {}",
        glyphs.len()
    );
    for it in &glyphs {
        let r = it.glyph_rect.unwrap();
        assert!(
            (r.width() - statusbar::ICON_SIZE).abs() <= 0.01
                && (r.height() - statusbar::ICON_SIZE).abs() <= 0.01,
            "glyph box for {:?} is {:?}, expected {}",
            it.text,
            r.size(),
            statusbar::ICON_SIZE
        );
        assert!(
            (r.center().y - center).abs() <= 0.6,
            "glyph for {:?} not vertically centred: {} vs {center}",
            it.text,
            r.center().y
        );
    }
}

#[test]
fn statusbar_is_aligned_at_both_window_sizes() {
    for (label, size) in sizes() {
        let model = full_model("feature/statusbar-polish", "Ada Lovelace · 2 days ago");
        let (out, shapes) = capture(size, &model, Some(&format!("statusbar-full-{label}.png")));
        check_alignment(&out, 3, 10);
        assert_inside(&shapes, size);
        // The active-file path is gone from the bar; the first left item is the dirty dot.
        assert_eq!(out.items.iter().filter(|i| i.side == Side::Left).count(), 3);
    }
}

#[test]
fn statusbar_paints_no_file_path() {
    for (label, size) in sizes() {
        let model = full_model(
            "feature/statusbar-typography-and-vertical-alignment-fix",
            "Ada Lovelace committed this line two days ago on a long-running branch",
        );
        let (out, shapes) = capture(
            size,
            &model,
            Some(&format!("statusbar-no-path-{label}.png")),
        );
        assert_inside(&shapes, size);
        for it in &out.items {
            assert!(
                !looks_like_path(&it.text) && !looks_like_path(&it.fitted_text),
                "status bar painted a file path at {label}: {:?}",
                it.fitted_text
            );
        }
        for text in painted_texts(&shapes) {
            assert!(
                !looks_like_path(&text),
                "status bar shape painted a file path at {label}: {text:?}"
            );
        }
    }
}

fn looks_like_path(text: &str) -> bool {
    if text.contains(":/") || text.contains(":\\") {
        return true;
    }
    let has_sep = text.contains('/') || text.contains('\\');
    let last = text.rsplit(['/', '\\']).next().unwrap_or(text);
    has_sep && last.contains('.')
}

fn painted_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
    fn walk(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
        match shape {
            egui::epaint::Shape::Text(t) => out.push(t.galley.job.text.clone()),
            egui::epaint::Shape::Vec(v) => {
                for s in v {
                    walk(s, out);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for s in shapes {
        walk(&s.shape, &mut out);
    }
    out
}

#[test]
fn statusbar_empty_workspace_state_is_aligned() {
    for (label, size) in sizes() {
        let model = empty_model();
        let (out, shapes) = capture(size, &model, Some(&format!("statusbar-empty-{label}.png")));
        check_alignment(&out, 3, 2);
        assert_inside(&shapes, size);
    }
}

#[test]
fn statusbar_progress_chip_is_aligned() {
    for (label, size) in sizes() {
        let model = progress_model();
        let (out, shapes) = capture(
            size,
            &model,
            Some(&format!("statusbar-progress-{label}.png")),
        );
        check_alignment(&out, 3, 3);
        assert_inside(&shapes, size);
    }
}

#[test]
fn statusbar_long_labels_ellipsize_without_overflow() {
    let long_branch = "feature/statusbar-typography-and-vertical-alignment-fix";
    let long_blame = "Ada Lovelace committed this line two days ago on a long-running branch";
    for (label, size) in sizes() {
        let model = full_model(long_branch, long_blame);
        let (out, shapes) = capture(size, &model, Some(&format!("statusbar-long-{label}.png")));
        check_alignment(&out, 3, 10);
        assert_inside(&shapes, size);
        let branch = out.items.iter().find(|i| i.text == long_branch).unwrap();
        assert!(
            branch.fitted_text.ends_with('…'),
            "long branch should ellipsize, got {:?}",
            branch.fitted_text
        );
        assert!(
            branch.fitted_text.chars().count() < long_branch.chars().count(),
            "long branch was not shortened"
        );
        let blame = out.items.iter().find(|i| i.text == long_blame).unwrap();
        if label == "1000x620" {
            assert!(
                blame.fitted_text.ends_with('…'),
                "long blame should ellipsize at 1000px, got {:?}",
                blame.fitted_text
            );
        }
        assert!(
            blame.text_rect.is_some(),
            "blame should still paint at {label}"
        );
    }
}

#[test]
fn statusbar_reports_narrow_window_without_overflow() {
    // Far narrower than supported: items drop rather than paint past the edge.
    let model = full_model("feature/statusbar-polish", "Ada Lovelace · 2 days ago");
    let size = vec2(560.0, 400.0);
    let (out, shapes) = capture(size, &model, None);
    let bar = out.bar;
    for it in &out.items {
        assert!(
            it.rect.right() <= bar.right() - statusbar::PAD_X + 0.51,
            "item {:?} overflows at 560px: {:?} in {bar:?}",
            it.text,
            it.rect
        );
    }
    assert_inside(&shapes, size);
}

fn click_bar(model: &Model, target: &str) -> Vec<Action> {
    let size = vec2(1280.0, 720.0);
    // First pass: locate the item's hit rect.
    let (out, _) = capture(size, model, None);
    let item = out
        .items
        .iter()
        .find(|i| i.text == target)
        .unwrap_or_else(|| panic!("item {target:?} not painted"));
    let pos = item.rect.center();

    let ctx = context();
    let mut clicked = Vec::new();
    // Register the bar's widgets before the pointer events arrive.
    for _ in 0..2 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            egui::Panel::bottom("statusbar-click-test")
                .exact_size(space::STATUSBAR)
                .frame(
                    egui::Frame::new()
                        .fill(DARK.panel)
                        .inner_margin(egui::Margin::ZERO),
                )
                .show(ui, |ui| {
                    let _ = statusbar::show(ui, model, &DARK);
                });
        });
        out.textures_delta.clear();
    }
    let frames: [Vec<Event>; 2] = [
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ],
        vec![Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }],
    ];
    for events in frames {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            egui::Panel::bottom("statusbar-click-test")
                .exact_size(space::STATUSBAR)
                .frame(
                    egui::Frame::new()
                        .fill(DARK.panel)
                        .inner_margin(egui::Margin::ZERO),
                )
                .show(ui, |ui| {
                    clicked.extend(statusbar::show(ui, model, &DARK).clicked);
                });
        });
        out.textures_delta.clear();
    }
    clicked
}

#[test]
fn statusbar_clickable_items_report_their_actions() {
    let model = full_model("feature/statusbar-polish", "Ada Lovelace · 2 days ago");
    assert_eq!(
        click_bar(&model, "2 warnings"),
        vec![Action::ToggleProblems]
    );
    assert_eq!(click_bar(&model, "LF"), vec![Action::ToggleEol]);
    assert_eq!(click_bar(&model, "Sign in"), vec![Action::SignIn]);
    assert_eq!(
        click_bar(&model, "Update 0.1.32"),
        vec![Action::StartUpdate]
    );
    // Plain labels are not click targets.
    assert!(click_bar(&model, "Rust").is_empty());
}

// ---- rasterizer ------------------------------------------------------------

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

fn save_png(path: &Path, width: usize, height: usize, rgba: &[u8]) {
    let file = fs::File::create(path).expect("create png");
    let mut encoder = png::Encoder::new(BufWriter::new(file), width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("png header");
    writer.write_image_data(rgba).expect("png data");
}
