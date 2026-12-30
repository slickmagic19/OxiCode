//! Hover cursor checks: every clickable affordance shows the pointing hand
//! while the editor text area keeps the I-beam and disabled controls stay
//! default.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Context, CursorIcon, Event, FullOutput, Pos2, RawInput, Rect};

use oxicode::app::{show_toast_layer, Toast, ToastLayer};
use oxicode::config::WhitespaceMode;
use oxicode::editor::Buffer;
use oxicode::icons::Icon;
use oxicode::theme::{self, DARK};
use oxicode::ui::editor_view::{self, EditorStyle, OpenFile};
use oxicode::ui::explorer::{self, TreeState, TreeStyle};
use oxicode::ui::palette::{self, PaletteMode, PaletteState};
use oxicode::ui::statusbar::{self, Action, Item, Model};
use oxicode::ui::{self as widgets, ghost_button, icon_button, menu_item, primary_button, switch};

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn frame(
    ctx: &Context,
    size: egui::Vec2,
    events: Vec<Event>,
    mut build: impl FnMut(&mut egui::Ui),
) -> FullOutput {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
        focused: true,
        events,
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| build(ui));
    out.textures_delta.clear();
    out
}

fn settle(ctx: &Context, size: egui::Vec2, mut build: impl FnMut(&mut egui::Ui)) -> FullOutput {
    let _ = frame(ctx, size, vec![], &mut build);
    frame(ctx, size, vec![], &mut build)
}

fn hover_cursor(
    ctx: &Context,
    size: egui::Vec2,
    at: Pos2,
    mut build: impl FnMut(&mut egui::Ui),
) -> CursorIcon {
    let _ = settle(ctx, size, &mut build);
    let out = frame(ctx, size, vec![Event::PointerMoved(at)], &mut build);
    out.platform_output.cursor_icon
}

fn text_center(out: &FullOutput, needle: &str) -> Pos2 {
    for shape in &out.shapes {
        if let egui::epaint::Shape::Text(t) = &shape.shape {
            if t.galley.text().contains(needle) {
                let rect = Rect::from_min_size(t.pos, t.galley.size());
                return rect.center();
            }
        }
    }
    panic!("no painted text containing {needle:?}");
}

fn scratch_root() -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let root = std::env::temp_dir().join(format!("oxicode-pointer-{}-{stamp}", std::process::id()));
    fs::create_dir_all(&root).expect("create scratch tree");
    fs::write(root.join("a.rs"), "fn main() {}\n").expect("write scratch file");
    root
}

#[test]
fn explorer_rows_and_root_header_show_pointer() {
    let root = scratch_root();
    let root_name = root.file_name().unwrap().to_string_lossy().to_string();
    let size = vec2(1280.0, 720.0);
    let ctx = context();
    let mut tree = TreeState::default();
    let style = TreeStyle {
        theme: &DARK,
        active: None,
        show_editors: false,
    };
    let build = |ui: &mut egui::Ui, tree: &mut TreeState| {
        let mut new = None;
        let outcome = explorer::show_tree(ui, &root, tree, style, &[], &mut new);
        assert!(outcome.action.is_none());
    };
    let out = settle(&ctx, size, |ui| build(ui, &mut tree));
    let row = text_center(&out, "a.rs");
    let cursor = hover_cursor(&ctx, size, row, |ui| build(ui, &mut tree));
    assert_eq!(
        cursor,
        CursorIcon::PointingHand,
        "explorer file row must show the pointing hand"
    );

    let out = settle(&ctx, size, |ui| build(ui, &mut tree));
    let header = text_center(&out, &root_name.to_uppercase());
    let cursor = hover_cursor(&ctx, size, header, |ui| build(ui, &mut tree));
    assert_eq!(
        cursor,
        CursorIcon::PointingHand,
        "explorer root header must show the pointing hand"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn palette_row_shows_pointer() {
    let size = vec2(1280.0, 720.0);
    let ctx = context();
    let files = vec!["src/main.rs".to_string()];
    let build = |ui: &mut egui::Ui, state: &mut PaletteState| {
        let _ = palette::show(ui.ctx(), state, &files, &[], &[], &[], &DARK);
    };
    let mut state = PaletteState {
        open: true,
        mode: PaletteMode::Files,
        query: String::new(),
        selected: 0,
        focus: false,
    };
    let out = settle(&ctx, size, |ui| build(ui, &mut state));
    let row = text_center(&out, "main.rs");
    let cursor = hover_cursor(&ctx, size, row, |ui| build(ui, &mut state));
    assert_eq!(
        cursor,
        CursorIcon::PointingHand,
        "palette row must show the pointing hand"
    );
}

#[test]
fn status_bar_item_shows_pointer() {
    let size = vec2(1280.0, 30.0);
    let ctx = context();
    let model = Model {
        left: vec![Item::new("2 warnings", DARK.yellow)
            .icon(Icon::Warning, DARK.yellow)
            .action(Action::ToggleProblems)
            .priority(8)],
        right: vec![Item::new("Rust", DARK.text_faint).priority(7)],
    };
    let build = |ui: &mut egui::Ui| {
        let _ = statusbar::show(ui, &model, &DARK);
    };
    let out = settle(&ctx, size, build);
    let at = text_center(&out, "2 warnings");
    let cursor = hover_cursor(&ctx, size, at, build);
    assert_eq!(
        cursor,
        CursorIcon::PointingHand,
        "clickable status bar item must show the pointing hand"
    );
}

#[test]
fn toast_close_and_link_show_pointer() {
    let size = vec2(1280.0, 720.0);
    let ctx = context();
    let base = Instant::now() - Duration::from_millis(500);
    let mut toasts = vec![Toast::new(
        "Release v0.1.34 published",
        false,
        Some("https://example.com/release".into()),
        base,
    )];
    let run =
        |ctx: &Context, toasts: &mut Vec<Toast>, events: Vec<Event>| -> (FullOutput, ToastLayer) {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
                events,
                ..Default::default()
            };
            let mut layer = ToastLayer::default();
            let mut out = ctx.run_pass(input, |ctx| {
                layer = show_toast_layer(ctx, toasts, false);
            });
            out.textures_delta.clear();
            (out, layer)
        };
    let _ = run(&ctx, &mut toasts, vec![]);
    let (_, layer) = run(&ctx, &mut toasts, vec![]);
    let rect = layer.rects[0];
    let close_pos = pos2(rect.right() - 18.0, rect.center().y);
    let (out, _) = run(&ctx, &mut toasts, vec![Event::PointerMoved(close_pos)]);
    assert_eq!(
        out.platform_output.cursor_icon,
        CursorIcon::PointingHand,
        "toast close X must show the pointing hand"
    );
    let link_pos = pos2(rect.center().x, rect.center().y);
    let (out, _) = run(&ctx, &mut toasts, vec![Event::PointerMoved(link_pos)]);
    assert_eq!(
        out.platform_output.cursor_icon,
        CursorIcon::PointingHand,
        "clickable toast link must show the pointing hand"
    );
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

#[test]
fn editor_text_area_keeps_ibeam_cursor() {
    let size = vec2(1000.0, 620.0);
    let ctx = context();
    let mut file = OpenFile::new(Buffer::from_text(
        Some(PathBuf::from("src/main.rs")),
        "fn main() {\n    let greeting = \"hello\";\n}\n",
    ));
    let style = editor_style();
    let build = |ui: &mut egui::Ui, file: &mut OpenFile| {
        let _ = editor_view::show(ui, file, &DARK, &style);
    };
    let out = settle(&ctx, size, |ui| build(ui, &mut file));
    let at = text_center(&out, "greeting");
    let cursor = hover_cursor(&ctx, size, at, |ui| build(ui, &mut file));
    assert_eq!(
        cursor,
        CursorIcon::Text,
        "the editor text area must keep the I-beam cursor"
    );
}

#[test]
fn disabled_button_keeps_default_and_enabled_button_points() {
    let size = vec2(400.0, 120.0);
    let ctx = context();
    let mut rects: Vec<(Rect, bool)> = vec![(Rect::NOTHING, false), (Rect::NOTHING, true)];
    let build = |ui: &mut egui::Ui, rects: &mut Vec<(Rect, bool)>| {
        ui.horizontal(|ui| {
            let r = ui.add_enabled(false, egui::Button::new("Disabled"));
            rects[0] = (r.rect, false);
            let r = ui.add(egui::Button::new("Enabled"));
            rects[1] = (r.rect, true);
        });
    };
    let _ = settle(&ctx, size, |ui| build(ui, &mut rects));
    let disabled = rects[0].0.center();
    let cursor = hover_cursor(&ctx, size, disabled, |ui| build(ui, &mut rects));
    assert_eq!(
        cursor,
        CursorIcon::Default,
        "disabled button must keep the default cursor"
    );
    let enabled = rects[1].0.center();
    let cursor = hover_cursor(&ctx, size, enabled, |ui| build(ui, &mut rects));
    assert_eq!(
        cursor,
        CursorIcon::PointingHand,
        "enabled button must show the pointing hand"
    );
}

#[test]
fn shared_widget_helpers_show_pointer() {
    let size = vec2(600.0, 300.0);
    let ctx = context();
    let mut spots: Vec<(Pos2, &'static str)> = Vec::new();
    let build = |ui: &mut egui::Ui, spots: &mut Vec<(Pos2, &'static str)>| {
        spots.clear();
        let r = icon_button(ui, Icon::Plus, 24.0, "New", &DARK);
        spots.push((r.rect.center(), "icon_button"));
        let r = primary_button(ui, "Save", None, &DARK);
        spots.push((r.rect.center(), "primary_button"));
        let r = ghost_button(ui, "Cancel", &DARK);
        spots.push((r.rect.center(), "ghost_button"));
        let mut on = false;
        let r = switch(ui, &mut on, &DARK);
        spots.push((r.rect.center(), "switch"));
        let mut open = false;
        let _ = ui.menu_button("Menu", |ui| {
            if menu_item(ui, &DARK, "Find", "Ctrl+F", true) {
                open = true;
            }
        });
        let _ = open;
        let r = widgets::chip(ui, "Active", true, &DARK);
        spots.push((r.rect.center(), "chip"));
    };
    let _ = settle(&ctx, size, |ui| build(ui, &mut spots));
    let positions = spots.clone();
    for (at, name) in positions {
        let cursor = hover_cursor(&ctx, size, at, |ui| build(ui, &mut spots));
        assert_eq!(
            cursor,
            CursorIcon::PointingHand,
            "{name} must show the pointing hand"
        );
    }
}
