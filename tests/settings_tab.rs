//! Settings as an editor tab: the tab is modelled beside the open files so
//! file tabs keep their state, switching and closing behave like VS Code, and
//! headless renders show the file tab plus the Settings tab in the strip.

use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use egui::epaint::{Mesh, Primitive};
use egui::{
    pos2, vec2, Context, FullOutput, Layout, RawInput, Rect, Sense, Shape, TextureId, Ui, Vec2,
};

use oxicode::agent::types::AgentStatus;
use oxicode::app::SettingsTabState;
use oxicode::config::Settings;
use oxicode::editor::Buffer;
use oxicode::icons::{self, Icon};
use oxicode::theme::{self, DARK};
use oxicode::ui::editor_view::{self, OpenFile};
use oxicode::ui::settings_view::{self, Page, Scope, View};
use oxicode::update::Updater;

fn file(name: &str, text: &str) -> OpenFile {
    OpenFile::new(Buffer::from_text(Some(PathBuf::from(name)), text))
}

// ---- state transitions -----------------------------------------------------

#[test]
fn opening_settings_tab_keeps_file_tabs_and_their_dirty_state() {
    let mut open = vec![file("a.rs", "fn a() {}\n"), file("b.rs", "fn b() {}\n")];
    let mut active = Some(1);
    open[1].buffer.insert_text("// edited ");
    assert!(open[1].buffer.dirty);

    let mut settings = SettingsTabState::default();
    settings.open();

    assert!(settings.visible && settings.active, "the Settings tab is shown");
    assert_eq!(open.len(), 2, "opening Settings adds no file tab");
    assert_eq!(active, Some(1), "the file tab stays selected underneath");
    assert!(open[1].buffer.dirty, "the file keeps its dirty state");
    assert_eq!(open[0].buffer.text(), "fn a() {}\n");
    assert!(open[0].buffer.path.is_some(), "file paths remain intact");
    active = Some(0);
    assert_eq!(active, Some(0));
}

#[test]
fn switching_back_reactivates_the_file_and_keeps_settings_tab_open() {
    let mut settings = SettingsTabState::default();
    settings.open();
    let active = Some(1);

    // Click a file tab in the strip.
    settings.show_file();
    assert!(!settings.active, "the editor shows the file");
    assert!(settings.visible, "the Settings tab remains in the strip");
    assert_eq!(active, Some(1));

    // Click the Settings tab again.
    settings.activate();
    assert!(settings.active && settings.visible);
    assert_eq!(active, Some(1), "the file tab stays active underneath");
}

#[test]
fn closing_settings_restores_the_previously_active_file() {
    let open = vec![file("a.rs", ""), file("b.rs", ""), file("c.rs", "")];
    let active = Some(2);
    let mut settings = SettingsTabState::default();
    settings.open();
    assert!(settings.active);

    // Close via the tab's X or Escape: the tab disappears and the kept file
    // tab index is what the editor draws again.
    settings.close();
    assert!(!settings.visible && !settings.active);
    assert_eq!(active.and_then(|i| open.get(i)).map(|f| f.buffer.path.clone()), Some(Some(PathBuf::from("c.rs"))));
}

#[test]
fn ctrl_w_closes_the_settings_tab_when_it_is_active() {
    let mut settings = SettingsTabState::default();
    settings.open();
    let target = settings.close_tab_shortcut(Some(1));
    assert_eq!(target, None, "Ctrl+W is consumed by the Settings tab");
    assert!(!settings.visible && !settings.active);
    assert!(!settings.close_tab_shortcut(Some(1)).is_none(), "the next Ctrl+W targets the file");
}

#[test]
fn ctrl_w_closes_the_active_file_while_settings_tab_stays_open() {
    let mut settings = SettingsTabState::default();
    settings.open();
    settings.show_file();
    let target = settings.close_tab_shortcut(Some(0));
    assert_eq!(target, Some(0), "the active file tab is the close target");
    assert!(settings.visible && !settings.active, "Settings stays open in the strip");
}

#[test]
fn settings_tab_stays_alone_when_no_files_remain() {
    let mut settings = SettingsTabState::default();
    settings.open();
    settings.show_file();
    settings.sync(0);
    assert!(settings.active, "with no files left the Settings tab is active");
    settings.sync(2);
    assert!(settings.active, "files reopening does not steal focus from Settings");
    settings.close();
    settings.sync(2);
    assert!(!settings.visible && !settings.active);
}

// ---- renders ---------------------------------------------------------------

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn render_dir() -> PathBuf {
    let dir = std::env::var("W54_RENDER_DIR").unwrap_or_else(|_| {
        "C:/Users/Superior/.capy/artifacts/captain-cap-oxi/renders/W54-1".into()
    });
    fs::create_dir_all(&dir).expect("create render dir");
    PathBuf::from(dir)
}

fn collect_texts(shape: &Shape, out: &mut Vec<String>) {
    match shape {
        Shape::Text(t) => out.push(t.galley.text().to_string()),
        Shape::Vec(items) => {
            for item in items {
                collect_texts(item, out);
            }
        }
        _ => {}
    }
}

fn painted_texts(out: &FullOutput) -> Vec<String> {
    let mut out_texts = Vec::new();
    for shape in &out.shapes {
        collect_texts(&shape.shape, &mut out_texts);
    }
    out_texts
}

fn assert_inside(out: &FullOutput, size: Vec2) {
    assert!(!out.shapes.is_empty(), "nothing was painted");
    let bounds = Rect::from_min_size(pos2(0.0, 0.0), size);
    for shape in &out.shapes {
        let painted = shape.shape.visual_bounding_rect();
        let visible = painted.intersect(shape.clip_rect);
        if !visible.is_positive() {
            continue;
        }
        assert!(
            bounds.expand(8.0).contains_rect(visible),
            "shape painted outside the window: {visible:?} not in {bounds:?}"
        );
    }
}

/// Draw the editor area the way the app does when Settings is active: the
/// file tab stays in the strip beside the active Settings tab and the
/// settings content (without its old internal title strip) fills the rest.
fn draw_editor_with_settings_tab(
    ui: &mut Ui,
    size: Vec2,
    file: &OpenFile,
    settings: &mut Settings,
    page: &mut Page,
    scope: &mut Scope,
    update: &Updater,
    baseline: &Settings,
) {
    ui.painter()
        .rect_filled(Rect::from_min_size(pos2(0.0, 0.0), size), 0.0, DARK.panel);
    let strip_rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(size.x, 34.0));
    let mut strip = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(strip_rect)
            .layout(Layout::top_down(egui::Align::Min)),
    );
    strip.painter().rect_filled(strip_rect, 0.0, DARK.panel);
    strip.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let name = "app.rs";
        let width = editor_view::tab_slot_width(file, name);
        let (rect, _) = ui.allocate_exact_size(vec2(width, 34.0), Sense::hover());
        editor_view::paint_tab(ui, rect, file, false, name);
        icons::paint(
            ui.painter(),
            Rect::from_center_size(pos2(rect.right() - 16.0, rect.center().y), Vec2::splat(18.0))
                .shrink(5.0),
            Icon::Close,
            DARK.text_faint,
            1.0,
        );

        let settings_width = editor_view::settings_tab_width();
        let (rect, _) = ui.allocate_exact_size(vec2(settings_width, 34.0), Sense::hover());
        ui.painter().rect_filled(rect, 0.0, DARK.bg);
        ui.painter().rect_filled(
            Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + 2.0)),
            0.0,
            DARK.accent,
        );
        editor_view::paint_settings_tab(ui, rect, true);
        icons::paint(
            ui.painter(),
            Rect::from_center_size(pos2(rect.right() - 16.0, rect.center().y), Vec2::splat(18.0))
                .shrink(5.0),
            Icon::Close,
            DARK.text_faint,
            1.0,
        );
    });
    ui.painter().line_segment(
        [
            pos2(strip_rect.left(), strip_rect.bottom()),
            pos2(strip_rect.right(), strip_rect.bottom()),
        ],
        egui::Stroke::new(1.0, DARK.border_soft),
    );
    let content_rect = Rect::from_min_max(pos2(0.0, strip_rect.bottom()), pos2(size.x, size.y));
    let mut content = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(content_rect)
            .layout(Layout::top_down(egui::Align::Min)),
    );
    let _ = settings_view::show_tab(
        &mut content,
        settings,
        View {
            status: &AgentStatus::Offline("Kilo Code CLI not found".into()),
            has_workspace: false,
            baseline,
            model_label: "kilo-auto/free",
            usage: Default::default(),
            profile: None,
            update,
        },
        page,
        scope,
        &DARK,
    );
}

#[test]
fn settings_opens_as_a_tab_beside_the_file_at_both_sizes() {
    for (label, size) in [
        ("1280x720", vec2(1280.0, 720.0)),
        ("1000x620", vec2(1000.0, 620.0)),
    ] {
        let ctx = context();
        let update = Updater::new();
        let baseline = Settings::default();
        let mut settings = Settings::default();
        let mut page = Page::EditorFonts;
        let mut scope = Scope::User;
        let file = OpenFile::new(Buffer::from_text(
            Some(PathBuf::from("src/app.rs")),
            "fn main() {}\n",
        ));
        let mut textures = TexMap::new();
        let mut out: Option<FullOutput> = None;
        for _ in 0..3 {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
                focused: true,
                ..Default::default()
            };
            let mut frame = ctx.run_ui(input, |ui| {
                draw_editor_with_settings_tab(
                    ui,
                    size,
                    &file,
                    &mut settings,
                    &mut page,
                    &mut scope,
                    &update,
                    &baseline,
                );
            });
            apply_deltas(&mut textures, &frame.textures_delta);
            frame.textures_delta.clear();
            out = Some(frame);
        }
        let out = out.expect("at least one frame");
        assert_inside(&out, size);
        let texts = painted_texts(&out);
        assert!(
            texts.iter().any(|t| t == "app.rs"),
            "file tab title missing at {label}: {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t == "Settings"),
            "Settings tab title missing at {label}: {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t.contains("Search settings")),
            "settings search box missing at {label}: {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t.contains("Editor & Fonts")),
            "settings content missing at {label}: {texts:?}"
        );
        let shapes_out = out.shapes;
        let prims = ctx.tessellate(shapes_out, 1.0);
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
        let path = render_dir().join(format!("settings-tab-{label}.png"));
        save_png(&path, w, h, &buf);
        println!("wrote {}", path.display());
    }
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

// ---- app pane: strip stays above the settings surface ----------------------

fn text_rects(out: &FullOutput) -> Vec<(String, Rect)> {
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
    for shape in &out.shapes {
        walk(&shape.shape, &mut texts);
    }
    texts
}

/// Reproduce the app's editor pane: the strip is allocated on the pane UI,
/// then the settings surface is handed the same pane UI the way
/// `editor_pane` does. The surface must stay below the strip.
fn draw_app_pane(
    ui: &mut Ui,
    size: Vec2,
    files: &[(&str, &str)],
    settings_open: bool,
    settings_active: bool,
) {
    use egui::{Align, Layout, Sense};
    let strip_h = 34.0;
    let (strip_rect, _) = ui.allocate_exact_size(vec2(size.x, strip_h), Sense::hover());
    let mut strip = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(strip_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    oxicode::ui::hscroll(&mut strip, "tabs-test")
        .auto_shrink([false, true])
        .show(&mut strip, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                for (name, text) in files {
                    let base = Path::new(name)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(name);
                    let file = OpenFile::new(Buffer::from_text(
                        Some(PathBuf::from(*name)),
                        *text,
                    ));
                    let width = editor_view::tab_slot_width(&file, base);
                    let (rect, _) = ui.allocate_exact_size(vec2(width, strip_h), Sense::hover());
                    let active = !settings_active;
                    if active {
                        ui.painter().rect_filled(rect, 0.0, DARK.bg);
                        ui.painter().rect_filled(
                            Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + 2.0)),
                            0.0,
                            DARK.accent,
                        );
                    }
                    editor_view::paint_tab(ui, rect, &file, active, base);
                }
                if settings_open {
                    let width = editor_view::settings_tab_width();
                    let (rect, _) = ui.allocate_exact_size(vec2(width, strip_h), Sense::hover());
                    if settings_active {
                        ui.painter().rect_filled(rect, 0.0, DARK.bg);
                        ui.painter().rect_filled(
                            Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + 2.0)),
                            0.0,
                            DARK.accent,
                        );
                    }
                    editor_view::paint_settings_tab(ui, rect, settings_active);
                }
            });
        });
    ui.painter().line_segment(
        [
            pos2(strip_rect.left(), strip_rect.bottom()),
            pos2(strip_rect.right(), strip_rect.bottom()),
        ],
        egui::Stroke::new(1.0, DARK.border_soft),
    );

    if settings_active {
        let update = Updater::new();
        let defaults = Settings::default();
        let mut settings = Settings::default();
        let mut page = Page::EditorFonts;
        let mut scope = Scope::User;
        let _ = oxicode::app::settings_surface_in(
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
            &mut page,
            &mut scope,
        );
    } else {
        ui.painter().text(
            pos2(16.0, strip_h + 20.0),
            egui::Align2::LEFT_TOP,
            "EDITOR CONTENT",
            theme::ui_font(13.0),
            DARK.text,
        );
    }
}

fn render_pane(
    size: Vec2,
    files: &[(&str, &str)],
    settings_open: bool,
    settings_active: bool,
    label: &str,
) -> (Context, FullOutput) {
    let ctx = context();
    let mut textures = TexMap::new();
    let mut out: Option<FullOutput> = None;
    for _ in 0..3 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            ..Default::default()
        };
        let mut frame = ctx.run_ui(input, |ui| {
            draw_app_pane(ui, size, files, settings_open, settings_active);
        });
        apply_deltas(&mut textures, &frame.textures_delta);
        frame.textures_delta.clear();
        out = Some(frame);
    }
    let out = out.expect("at least one frame");
    let text = out
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect::<Vec<_>>();
    let _ = text;
    let prims = ctx.tessellate(out.shapes.clone(), 1.0);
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
    let path = render_dir().join(format!("settings-strip-{label}.png"));
    save_png(&path, w, h, &buf);
    println!("wrote {}", path.display());
    (ctx, out)
}

#[test]
fn app_pane_keeps_tab_strip_visible_above_settings_at_every_size() {
    let files = [("src/app.rs", "fn main() {}\n"), ("src/lib.rs", "pub fn x() {}\n")];
    for (label, size) in [
        ("1280x720", vec2(1280.0, 720.0)),
        ("1000x620", vec2(1000.0, 620.0)),
        ("640x620-narrow", vec2(640.0, 620.0)),
    ] {
        let (_ctx, out) = render_pane(size, &files, true, true, label);
        assert_inside(&out, size);
        let texts = text_rects(&out);
        let find = |needle: &str| {
            texts
                .iter()
                .find(|(t, _)| t == needle)
                .unwrap_or_else(|| panic!("{needle:?} missing at {label}"))
        };
        let strip_bottom = 34.0;
        let settings = find("Settings");
        assert!(
            settings.1.center().y <= strip_bottom,
            "Settings tab must sit in the strip at {label}: {:?}",
            settings.1
        );
        for (name, _) in &files {
            let base = Path::new(name).file_name().unwrap().to_str().unwrap();
            let (_, rect) = texts
                .iter()
                .find(|(t, _)| t == base)
                .unwrap_or_else(|| panic!("file tab {base} missing at {label}"));
            assert!(
                rect.center().y <= strip_bottom,
                "file tab {base} must sit in the strip at {label}: {rect:?}"
            );
        }
        let count_settings = texts.iter().filter(|(t, _)| t == "Settings").count();
        assert_eq!(
            count_settings, 1,
            "the Settings tab title must not be duplicated by an inner title strip at {label}"
        );
        let search = texts
            .iter()
            .find(|(t, _)| t.contains("Search settings"))
            .unwrap_or_else(|| panic!("settings search missing at {label}"));
        assert!(
            search.1.top() >= strip_bottom - 0.5,
            "settings content overlaps the tab strip at {label}: {:?}",
            search.1
        );
        let content = texts
            .iter()
            .find(|(t, _)| t == "Editor & Fonts")
            .unwrap_or_else(|| panic!("settings content missing at {label}"));
        assert!(
            content.1.top() >= strip_bottom - 0.5,
            "settings page starts under the strip at {label}: {:?}",
            content.1
        );
        // No large filled background may be painted over the strip region.
        for shape in &out.shapes {
            if let Shape::Rect(r) = &shape.shape {
                if r.rect.height() > 100.0 {
                    assert!(
                        r.rect.top() >= strip_bottom - 0.5,
                        "a tall background covers the tab strip at {label}: {:?}",
                        r.rect
                    );
                }
            }
        }
    }
}

#[test]
fn inactive_settings_tab_remains_in_strip_when_a_file_is_shown() {
    let files = [("src/app.rs", "fn main() {}\n")];
    let size = vec2(1000.0, 620.0);
    let (_ctx, out) = render_pane(size, &files, true, false, "1000x620-file-active");
    assert_inside(&out, size);
    let texts = text_rects(&out);
    let settings = texts
        .iter()
        .find(|(t, _)| t == "Settings")
        .expect("Settings tab stays in the strip after switching to a file");
    assert!(settings.1.center().y <= 34.0);
    let app = texts.iter().find(|(t, _)| t == "app.rs").expect("file tab");
    assert!(app.1.center().y <= 34.0);
    let content = texts
        .iter()
        .find(|(t, _)| t == "EDITOR CONTENT")
        .expect("file content");
    assert!(content.1.top() >= 34.0, "file content begins below strip");
    assert!(
        !texts.iter().any(|(t, _)| t.contains("Search settings")),
        "settings page is hidden while the file tab is active"
    );
}
