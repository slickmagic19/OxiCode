//! Headless checks for the Markdown side-by-side preview (Ctrl+K V).

use std::path::Path;

use egui::{pos2, vec2, Align, Context, Layout, Pos2, RawInput, Rect};
use oxicode::editor::Buffer;
use oxicode::theme::{self, DARK, LIGHT};
use oxicode::ui::editor_view::{self, EditorStyle, OpenFile};
use oxicode::ui::preview_view::{self, PreviewState};

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn frame(
    ctx: &Context,
    size: egui::Vec2,
    mut build: impl FnMut(&mut egui::Ui),
) -> egui::FullOutput {
    let mut output = None;
    for _ in 0..2 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| build(ui));
        out.textures_delta.clear();
        output = Some(out);
    }
    output.expect("at least one frame")
}

fn assert_inside(output: &egui::FullOutput, size: egui::Vec2) {
    assert!(!output.shapes.is_empty(), "nothing was painted");
    let bounds = Rect::from_min_size(Pos2::ZERO, size);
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

fn collect_text(shape: &egui::Shape, out: &mut String) {
    match shape {
        egui::Shape::Text(text) => {
            out.push_str(text.galley.text());
            out.push('\n');
        }
        egui::Shape::Vec(shapes) => {
            for shape in shapes {
                collect_text(shape, out);
            }
        }
        _ => {}
    }
}

fn painted_text(output: &egui::FullOutput) -> String {
    let mut text = String::new();
    for clipped in &output.shapes {
        collect_text(&clipped.shape, &mut text);
    }
    text
}

/// True when a single painted galley reads exactly `needle` (trimmed), which
/// tells the preview header apart from the raw markdown source in the editor.
fn has_exact(output: &egui::FullOutput, needle: &str) -> bool {
    painted_text(output)
        .lines()
        .any(|line| line.trim() == needle)
}

const SAMPLE: &str = "# Preview Heading\n\nSome **bold** prose.\n\n\
```rust\nfn main() { println!(\"hi\"); }\n```\n\n\
| Name | Value |\n| --- | --- |\n| Alpha | 42 |\n\n- first item\n- second item\n";

fn editor_style() -> EditorStyle {
    EditorStyle {
        font_size: 12.5,
        line_numbers: true,
        show_indents: false,
        wrap: false,
        rainbow: false,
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

/// Draws the split the way the app does while the preview is on.
fn draw_split(
    ctx: &Context,
    size: egui::Vec2,
    state: &PreviewState,
    file: &mut OpenFile,
    path: Option<&Path>,
    preview_theme: &theme::Theme,
) -> egui::FullOutput {
    let style = editor_style();
    let name = path
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Untitled".to_string());
    frame(ctx, size, |ui| {
        if state.visible(true) {
            let whole = ui.available_rect_before_wrap();
            let split = preview_view::split(whole);
            assert!(
                (split.editor.width() - split.preview.width()).abs() < 1.0,
                "editor and preview split evenly: {:?} vs {:?}",
                split.editor,
                split.preview
            );
            let mut ed = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(split.editor)
                    .layout(Layout::top_down(Align::Min)),
            );
            let _ = editor_view::show(&mut ed, file, &DARK, &style);
            let text = file.buffer.text();
            let mut right = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(split.preview)
                    .layout(Layout::top_down(Align::Min)),
            );
            let out = preview_view::show(&mut right, &name, path, &text, preview_theme);
            assert!(!out.close, "nothing clicked the close button");
        } else {
            let _ = editor_view::show(ui, file, &DARK, &style);
        }
    })
}

#[test]
fn toggle_splits_evenly_and_renders_markdown_at_both_sizes() {
    let ctx = context();
    for size in [vec2(1280.0, 720.0), vec2(1000.0, 620.0)] {
        let mut state = PreviewState::default();
        let mut file = OpenFile::new(Buffer::from_text(Some("README.md".into()), SAMPLE));
        let path = Some(Path::new("README.md"));

        // Off: no preview, single editor only.
        assert!(!state.visible(true));
        let closed = draw_split(&ctx, size, &state, &mut file, path, &DARK);
        assert_inside(&closed, size);
        assert!(
            !has_exact(&closed, "Preview"),
            "preview header hidden when off"
        );
        assert!(
            !has_exact(&closed, "Alpha"),
            "table cells only exist in the rendered preview"
        );

        // Ctrl+K V: pane splits in half, preview shows headings, code and table.
        state.toggle();
        assert!(state.visible(true));
        let open = draw_split(&ctx, size, &state, &mut file, path, &DARK);
        assert_inside(&open, size);
        let open_text = painted_text(&open);
        assert!(
            open_text.contains("Preview Heading"),
            "heading rendered at {size:?}: {open_text}"
        );
        assert!(
            has_exact(&open, "Preview"),
            "preview header rendered at {size:?}"
        );
        assert!(
            has_exact(&open, "README.md"),
            "file name rendered in the header at {size:?}"
        );
        assert!(
            open_text.contains("println!") || open_text.contains("fn main"),
            "code block rendered at {size:?}"
        );
        assert!(
            has_exact(&open, "Name") && has_exact(&open, "Alpha"),
            "table rendered at {size:?}"
        );

        // Ctrl+K V again closes it.
        state.toggle();
        assert!(!state.visible(true));
        let closed_again = draw_split(&ctx, size, &state, &mut file, path, &DARK);
        assert_inside(&closed_again, size);
        assert!(
            !has_exact(&closed_again, "Preview") && !has_exact(&closed_again, "Alpha"),
            "preview hidden again after toggling off"
        );
    }
}

#[test]
fn preview_follows_buffer_edits_live() {
    let ctx = context();
    let size = vec2(1280.0, 720.0);
    let mut state = PreviewState::default();
    state.toggle();
    let mut file = OpenFile::new(Buffer::from_text(
        Some("notes.md".into()),
        "# First Title\n\nOriginal paragraph.\n",
    ));
    let path = Some(Path::new("notes.md"));

    let before = draw_split(&ctx, size, &state, &mut file, path, &DARK);
    let text = painted_text(&before);
    assert!(text.contains("First Title"));
    assert!(has_exact(&before, "Original paragraph."));

    file.buffer
        .replace_all_text("# Second Title\n\nEdited paragraph.\n");
    let after = draw_split(&ctx, size, &state, &mut file, path, &DARK);
    let text = painted_text(&after);
    assert!(text.contains("Second Title"), "edit shows up live: {text}");
    assert!(has_exact(&after, "Edited paragraph."));
    assert!(!text.contains("First Title"), "stale text is gone");
}

#[test]
fn non_markdown_file_shows_graceful_message() {
    let ctx = context();
    for size in [vec2(1280.0, 720.0), vec2(1000.0, 620.0)] {
        let mut state = PreviewState::default();
        state.toggle();
        let mut file = OpenFile::new(Buffer::from_text(Some("main.rs".into()), "fn main() {}\n"));
        let output = draw_split(
            &ctx,
            size,
            &state,
            &mut file,
            Some(Path::new("main.rs")),
            &DARK,
        );
        assert_inside(&output, size);
        let text = painted_text(&output);
        assert!(
            has_exact(&output, "No Markdown preview for this file"),
            "graceful message at {size:?}: {text}"
        );
    }
}

#[test]
fn preview_respects_light_and_dark_themes() {
    let ctx = context();
    let size = vec2(1000.0, 620.0);
    for theme in [&DARK, &LIGHT] {
        let mut state = PreviewState::default();
        state.toggle();
        let mut file = OpenFile::new(Buffer::from_text(Some("doc.md".into()), SAMPLE));
        let output = draw_split(
            &ctx,
            size,
            &state,
            &mut file,
            Some(Path::new("doc.md")),
            theme,
        );
        assert_inside(&output, size);
        let text = painted_text(&output);
        assert!(text.contains("Preview Heading"));
        // Preview paints its own panel background for the active theme.
        let expected = theme.panel;
        let rounded = expected.to_array().map(|c| c & 0xF8);
        let painted_bg = output.shapes.iter().any(|s| {
            matches!(s.shape, egui::Shape::Rect(ref r) if r.fill.to_array().map(|c| c & 0xF8) == rounded)
        });
        assert!(painted_bg, "preview panel uses the active theme fill");
    }
}

#[test]
fn split_geometry_is_even_and_inside() {
    for (w, h) in [(1280.0, 720.0), (1000.0, 620.0)] {
        let area = Rect::from_min_size(pos2(44.0, 40.0), vec2(w - 44.0, h - 70.0));
        let s = preview_view::split(area);
        assert!(s.editor.min == area.min);
        assert!(s.preview.max == area.max);
        assert!((s.editor.width() - s.preview.width()).abs() < 1.0);
        assert!(s.divider.width() <= 1.0);
        assert_eq!(s.editor.right(), s.divider.left());
        assert_eq!(s.divider.right(), s.preview.left());
        assert!(area.contains_rect(s.editor));
        assert!(area.contains_rect(s.preview));
    }
}
