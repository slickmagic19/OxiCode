//! Settings layout audit: every settings page renders inside the window at
//! 1280x720 and 1000x620 (and the keybindings list at a 720px window), the
//! content respects its max measure, keybinding chord fields line up in one
//! column, and headless PNG renders land in the captain's artifacts.

use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use egui::epaint::{Mesh, Primitive};
use egui::{pos2, vec2, Context, RawInput, Rect, TextureId};

use oxicode::agent::types::AgentStatus;
use oxicode::config::Settings;
use oxicode::theme::{self, DARK};
use oxicode::ui::settings_view::{self, Page, Scope, View};

const PAGES: [Page; 10] = [
    Page::EditorFonts,
    Page::TextEditor,
    Page::Workbench,
    Page::Window,
    Page::Features,
    Page::Application,
    Page::SystemIntegration,
    Page::Workspace,
    Page::Keybindings,
    Page::Diagnostics,
];

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn draw(
    ctx: &Context,
    size: egui::Vec2,
    settings: &mut Settings,
    page: &mut Page,
) -> egui::FullOutput {
    let update = oxicode::update::Updater::new();
    let defaults = Settings::default();
    let mut scope = Scope::User;
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
        focused: true,
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| {
        let _ = settings_view::show(
            ui,
            settings,
            View {
                status: &AgentStatus::Offline("Kilo Code CLI not found".into()),
                has_workspace: false,
                baseline: &defaults,
                model_label: "kilo-auto/free",
                usage: Default::default(),
                profile: None,
                update: &update,
            },
            page,
            &mut scope,
            &DARK,
        );
    });
    out.textures_delta.clear();
    out
}

fn render_stable(
    size: egui::Vec2,
    settings: &mut Settings,
    page: Page,
) -> (Context, egui::FullOutput) {
    let ctx = context();
    // Warm a frame so the category offsets exist, then jump to the page.
    let mut warm = Page::EditorFonts;
    let _ = draw(&ctx, size, settings, &mut warm);
    let mut current = page;
    let mut last = None;
    for _ in 0..3 {
        last = Some(draw(&ctx, size, settings, &mut current));
    }
    (ctx, last.expect("at least one frame"))
}

fn assert_inside(out: &egui::FullOutput, size: egui::Vec2) {
    assert!(!out.shapes.is_empty(), "nothing was painted");
    let bounds = Rect::from_min_size(pos2(0.0, 0.0), size);
    for shape in &out.shapes {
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

fn text_shapes(out: &egui::FullOutput) -> impl Iterator<Item = (String, Rect)> + '_ {
    out.shapes.iter().filter_map(|shape| {
        if let egui::epaint::Shape::Text(t) = &shape.shape {
            return Some((
                t.galley.text().to_string(),
                Rect::from_min_size(t.pos, t.galley.size()),
            ));
        }
        None
    })
}

fn text_shapes_clipped(out: &egui::FullOutput) -> Vec<(String, Rect, Rect)> {
    out.shapes
        .iter()
        .filter_map(|shape| {
            if let egui::epaint::Shape::Text(t) = &shape.shape {
                return Some((
                    t.galley.text().to_string(),
                    Rect::from_min_size(t.pos, t.galley.size()),
                    shape.clip_rect,
                ));
            }
            None
        })
        .collect()
}

/// Text shapes that actually land on screen (partially scrolled rows at the
/// viewport edge count as visible, but offscreen rows do not).
fn visible_text_shapes(out: &egui::FullOutput, size: egui::Vec2) -> Vec<(String, Rect, Rect)> {
    let bounds = Rect::from_min_size(pos2(0.0, 0.0), size);
    text_shapes_clipped(out)
        .into_iter()
        .filter(|(_, rect, clip)| rect.intersect(*clip).intersect(bounds).is_positive())
        .collect()
}

/// No painted glyph run may run past the horizontal edges of the rect it is
/// clipped to (what a clipped button or segmented control looks like in a
/// screenshot). Vertical clipping at the scroll viewport edge is expected.
fn assert_no_clipped_text(out: &egui::FullOutput, size: egui::Vec2) {
    let bounds = Rect::from_min_size(pos2(0.0, 0.0), size);
    for (text, rect, clip) in visible_text_shapes(out, size) {
        let shown = rect.intersect(clip);
        let horizontal_clip = rect.left() < shown.left() - 1.0
            || rect.right() > shown.right() + 1.0
            || rect.left() < clip.left() - 1.0
            || rect.right() > clip.right() + 1.0;
        let shown_h = rect.intersect(clip).intersect(bounds);
        let out_of_bounds =
            rect.left() < shown_h.left() - 1.0 || rect.right() > shown_h.right() + 1.0;
        assert!(
            !horizontal_clip && !out_of_bounds,
            "`{text}` is clipped horizontally: text {rect:?} clip {clip:?} bounds {bounds:?}"
        );
    }
}

const SIZE_SET: [(f32, f32); 4] = [
    (1280.0, 720.0),
    (1000.0, 620.0),
    (720.0, 620.0),
    (640.0, 620.0),
];

const CATEGORIES: [&str; 10] = [
    "Editor & Fonts",
    "Text Editor",
    "Workbench",
    "Window",
    "Features",
    "Application",
    "System Integration",
    "Workspace & Files",
    "Keyboard Shortcuts",
    "Diagnostics & Logs",
];

fn rail_width_for(width: f32) -> f32 {
    if width >= 760.0 {
        190.0
    } else if width >= 420.0 {
        156.0
    } else {
        0.0
    }
}

#[test]
fn every_settings_page_renders_inside_the_window() {
    for page in PAGES {
        for (w, h) in SIZE_SET {
            let size = vec2(w, h);
            let mut settings = Settings::default();
            let (_, out) = render_stable(size, &mut settings, page);
            assert_inside(&out, size);
            assert_no_clipped_text(&out, size);
        }
    }
}

/// The category rail stays on the left at every pane width down to the
/// compact threshold, with the active category highlighted and reachable.
#[test]
fn category_rail_is_visible_at_every_width() {
    for (w, h) in SIZE_SET {
        let size = vec2(w, h);
        let rail_w = rail_width_for(w);
        for page in [Page::EditorFonts, Page::TextEditor, Page::Keybindings] {
            let mut settings = Settings::default();
            let (_, out) = render_stable(size, &mut settings, page);
            let visible: Vec<String> = text_shapes(&out)
                .filter(|(_, rect)| rect.center().x > 0.0 && rect.left() < rail_w + 1.0)
                .map(|(t, _)| t)
                .collect();
            let found = CATEGORIES
                .iter()
                .filter(|c| visible.iter().any(|t| t == **c))
                .count();
            assert!(
                found >= 9,
                "category rail missing at {w}x{h}: only {found} category labels painted left of {rail_w}px: {visible:?}"
            );
        }
    }
}

/// The colour-theme segmented switch and Import Theme button stay fully
/// inside the pane (labels not clipped, rects within bounds).
#[test]
fn theme_controls_fit_every_pane_width() {
    for (w, _) in SIZE_SET {
        // Tall enough that the whole Editor & Fonts section (including the
        // Import Theme row) is on screen at every width.
        let size = vec2(w, 1000.0);
        let mut settings = Settings::default();
        let (_, out) = render_stable(size, &mut settings, Page::EditorFonts);
        let shapes = visible_text_shapes(&out, size);
        for label in ["DARK", "LIGHT", "System", "Import Theme…"] {
            let hits: Vec<(Rect, Rect)> = shapes
                .iter()
                .filter(|(t, _, _)| t == label || t.contains(label))
                .map(|(_, r, c)| (*r, *c))
                .collect();
            assert!(!hits.is_empty(), "`{label}` was not painted at {w}x1000");
            for (rect, clip) in hits {
                assert!(
                    rect.left() >= clip.left() - 1.0 && rect.right() <= clip.right() + 1.0,
                    "`{label}` clipped at {w}x1000: {rect:?} outside {clip:?}"
                );
                assert!(
                    rect.left() >= 0.0 && rect.right() <= w,
                    "`{label}` escapes the pane at {w}x1000: {rect:?}"
                );
            }
        }
        // The three theme segments sit side by side on the control row.
        let seg_rects: Vec<Rect> = shapes
            .iter()
            .filter(|(t, _, _)| matches!(t.as_str(), "DARK" | "LIGHT" | "System"))
            .map(|(_, r, _)| *r)
            .collect();
        assert_eq!(
            seg_rects.len(),
            3,
            "segmented control missing at {w}x1000: {seg_rects:?}"
        );
        let spread = seg_rects
            .iter()
            .map(|r| r.center().y)
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), y| {
                (lo.min(y), hi.max(y))
            });
        assert!(
            spread.1 - spread.0 <= 2.0,
            "segments wrapped at {w}x1000: {seg_rects:?}"
        );
    }
}

/// Below the compact threshold the rail collapses to a page picker on the
/// scope row, so categories remain reachable.
#[test]
fn compact_pane_keeps_the_page_picker() {
    let size = vec2(400.0, 620.0);
    let mut settings = Settings::default();
    let (_, out) = render_stable(size, &mut settings, Page::TextEditor);
    assert_inside(&out, size);
    assert_no_clipped_text(&out, size);
    let rail_icons = text_shapes(&out)
        .filter(|(t, r)| {
            CATEGORIES.contains(&t.as_str()) && r.center().y > 150.0 && r.left() < 20.0
        })
        .count();
    assert_eq!(rail_icons, 0, "rail should collapse below 420px");
    let picker = visible_text_shapes(&out, size)
        .iter()
        .filter(|(t, r, _)| t == "Text Editor" && r.center().y > 70.0 && r.center().y < 110.0)
        .count();
    assert!(
        picker >= 1,
        "page picker with the current category is missing"
    );
}

/// Rows never stretch past the 1040px measure, even in a wide editor group.
#[test]
fn settings_content_keeps_a_maximum_measure() {
    let size = vec2(1800.0, 900.0);
    for page in PAGES {
        let mut settings = Settings::default();
        let (_, out) = render_stable(size, &mut settings, page);
        assert_inside(&out, size);
        let rail = 190.0;
        let limit = rail + 1040.0 + 12.0;
        for (text, rect) in text_shapes(&out) {
            if rect.center().y > 140.0 && rect.center().x > rail {
                assert!(
                    rect.right() <= limit,
                    "`{text}` stretches past the content measure: {rect:?} > {limit}"
                );
            }
        }
    }
}

/// Every keybinding's chord starts at the same x, and every Rebind button
/// occupies the same slot, with or without a Reset/Conflict beside it.
#[test]
fn keybinding_chords_and_buttons_share_one_column() {
    let mut settings = Settings::default();
    // Force a modified row (Reset) and a duplicate chord (Conflict) so the
    // optional slots are exercised too.
    settings.keybindings.insert("save".into(), "Ctrl+P".into());
    let chords: Vec<String> = oxicode::keymap::ACTIONS
        .iter()
        .map(|item| oxicode::keymap::chord_text(&settings, item))
        .collect();
    for size in [vec2(1280.0, 720.0), vec2(1000.0, 620.0), vec2(720.0, 620.0)] {
        let mut settings = settings.clone();
        let (_, out) = render_stable(size, &mut settings, Page::Keybindings);
        let mut chord_xs: Vec<f32> = Vec::new();
        let mut rebind_xs: Vec<f32> = Vec::new();
        for (text, rect) in text_shapes(&out) {
            if chords.iter().any(|chord| *chord == text) {
                chord_xs.push(rect.left());
            } else if text == "Rebind" {
                rebind_xs.push(rect.left());
            }
        }
        assert!(
            chord_xs.len() >= 5,
            "expected the visible keybinding chords to be painted, found {}",
            chord_xs.len()
        );
        let spread = |xs: &[f32]| {
            let min = xs.iter().cloned().fold(f32::INFINITY, f32::min);
            let max = xs.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
            max - min
        };
        assert!(
            spread(&chord_xs) <= 1.0,
            "chord fields at {size:?} are not one column: spread {}",
            spread(&chord_xs)
        );
        assert!(
            rebind_xs.len() >= 5,
            "expected Rebind buttons to be painted"
        );
        assert!(
            spread(&rebind_xs) <= 1.0,
            "Rebind buttons at {size:?} are not one column: spread {}",
            spread(&rebind_xs)
        );
        let chords_right = chord_xs.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        assert!(
            rebind_xs.iter().cloned().fold(f32::INFINITY, f32::min) > chords_right,
            "Rebind buttons should sit to the right of their chord field"
        );
    }
}

fn render_dir() -> PathBuf {
    let dir = std::env::var("SETTINGS_RENDER_DIR").unwrap_or_else(|_| {
        r"C:\Users\Superior\.capy\artifacts\captain-cap-oxi\renders\W54-2".into()
    });
    fs::create_dir_all(&dir).expect("create render dir");
    PathBuf::from(dir)
}

fn page_slug(page: Page) -> &'static str {
    match page {
        Page::EditorFonts => "editor-fonts",
        Page::TextEditor => "text-editor",
        Page::Workbench => "workbench",
        Page::Window => "window",
        Page::Features => "features",
        Page::Application => "application",
        Page::SystemIntegration => "system-integration",
        Page::Workspace => "workspace",
        Page::Keybindings => "keybindings",
        Page::Diagnostics => "diagnostics",
    }
}

fn capture(size: egui::Vec2, name: &str, page: Page) {
    let ctx = context();
    let mut settings = Settings::default();
    if page == Page::Keybindings {
        // Show the optional Reset and Conflict slots in the render.
        settings.keybindings.insert("save".into(), "Ctrl+P".into());
    }
    let mut textures = TexMap::new();
    let mut shapes = Vec::new();
    let mut current = Page::EditorFonts;
    for frame in 0..4 {
        if frame == 1 {
            // The first frame measured the category offsets; jump there now.
            current = page;
        }
        let update = oxicode::update::Updater::new();
        let defaults = Settings::default();
        let mut scope = Scope::User;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let _ = settings_view::show(
                ui,
                &mut settings,
                View {
                    status: &AgentStatus::Offline("Kilo Code CLI not found".into()),
                    has_workspace: false,
                    baseline: &defaults,
                    model_label: "kilo-auto/free",
                    usage: Default::default(),
                    profile: None,
                    update: &update,
                },
                &mut current,
                &mut scope,
                &DARK,
            );
        });
        apply_deltas(&mut textures, &out.textures_delta);
        assert_inside(&out, size);
        out.textures_delta.clear();
        shapes = out.shapes;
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
}

#[test]
fn render_settings_pages() {
    if std::env::var("SETTINGS_SKIP_RENDERS").is_ok() {
        return;
    }
    let sizes = [
        ("1280x720", vec2(1280.0, 720.0)),
        ("1000x620", vec2(1000.0, 620.0)),
        ("720x620", vec2(720.0, 620.0)),
        ("640x620", vec2(640.0, 620.0)),
    ];
    for page in PAGES {
        for (label, size) in sizes {
            let name = format!("settings-{}-{label}.png", page_slug(page));
            capture(size, &name, page);
        }
    }
    capture(
        vec2(400.0, 620.0),
        "settings-text-editor-compact-400x620.png",
        Page::TextEditor,
    );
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
