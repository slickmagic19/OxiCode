//! Typing regression: click into a text input, send text, and assert the bound
//! String changes. The editor view must never take the keyboard back from a
//! field another widget focused (find bar, dialogs, palette, settings).

use std::path::PathBuf;

use egui::{
    pos2, vec2, Context, Event, FullOutput, Modifiers, PointerButton, Pos2, RawInput, Rect,
};

use oxicode::editor::Buffer;
use oxicode::theme::{self, DARK};
use oxicode::ui::editor_view::{self, EditorStyle, OpenFile};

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

fn click(at: Pos2) -> Vec<Event> {
    vec![
        Event::PointerMoved(at),
        Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        },
        Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        },
    ]
}

fn key(key: egui::Key, modifiers: Modifiers) -> Vec<Event> {
    vec![
        Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers,
        },
        Event::Key {
            key,
            physical_key: Some(key),
            pressed: false,
            repeat: false,
            modifiers,
        },
    ]
}

fn texts(shape: &egui::epaint::Shape, out: &mut Vec<(String, Rect)>) {
    match shape {
        egui::epaint::Shape::Text(t) => {
            out.push((
                t.galley.text().to_string(),
                Rect::from_min_size(t.pos, t.galley.size()),
            ));
        }
        egui::epaint::Shape::Vec(v) => {
            for s in v {
                texts(s, out);
            }
        }
        _ => {}
    }
}

fn text_center(out: &FullOutput, needle: &str) -> Pos2 {
    let mut found: Vec<(String, Rect)> = Vec::new();
    for clipped in &out.shapes {
        texts(&clipped.shape, &mut found);
    }
    for (text, rect) in &found {
        if text.contains(needle) {
            return rect.center();
        }
    }
    let all: Vec<String> = found.into_iter().map(|(t, _)| t).collect();
    panic!("no painted text containing {needle:?}; painted: {all:?}");
}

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

fn open_file() -> OpenFile {
    let mut file = OpenFile::new(Buffer::from_text(
        Some(PathBuf::from("a.rs")),
        "let value = 1;\n",
    ));
    file.view.want_focus = true;
    file
}

fn render_editor(
    ctx: &Context,
    size: egui::Vec2,
    file: &mut OpenFile,
    events: Vec<Event>,
) -> FullOutput {
    frame(ctx, size, events, |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = editor_view::show(ui, file, &DARK, &editor_style());
        });
    })
}

/// One frame that opens the find bar (as Ctrl+F does) and draws it.
fn render_editor_opening_find(
    ctx: &Context,
    size: egui::Vec2,
    file: &mut OpenFile,
    events: Vec<Event>,
) -> FullOutput {
    let mut opened = false;
    frame(ctx, size, events, |ui| {
        if !opened {
            file.view.find_open = true;
            file.view.find_focus = true;
            opened = true;
        }
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = editor_view::show(ui, file, &DARK, &editor_style());
        });
    })
}

fn render_editor_with_dialog(
    ctx: &Context,
    size: egui::Vec2,
    file: &mut OpenFile,
    name: &mut String,
    focus: bool,
    events: Vec<Event>,
) -> FullOutput {
    frame(ctx, size, events, |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = editor_view::show(ui, file, &DARK, &editor_style());
        });
        egui::Area::new(egui::Id::unique("new-file-dialog"))
            .order(oxicode::ui::MODAL_ORDER)
            .fixed_pos(pos2(400.0, 300.0))
            .show(ui.ctx(), |ui| {
                let edit = oxicode::ui::field(
                    ui,
                    260.0,
                    name,
                    oxicode::ui::Field::new("new-file-name", 12.0, &DARK).hint("File name"),
                    &DARK,
                );
                if focus {
                    edit.request_focus();
                }
            });
    })
}

#[test]
fn typing_lands_in_the_find_field() {
    let ctx = context();
    let size = vec2(1280.0, 720.0);
    let mut file = open_file();
    // Frame 1: the editor takes the keyboard. Frame 2: the find bar opens and
    // its field asks for focus.
    let _ = render_editor(&ctx, size, &mut file, vec![]);
    let _ = render_editor_opening_find(&ctx, size, &mut file, vec![]);
    let first = render_editor(&ctx, size, &mut file, vec![]);
    let at = text_center(&first, "Find");
    let _ = render_editor(&ctx, size, &mut file, click(at));
    let _ = render_editor(&ctx, size, &mut file, vec![Event::Text("hello".into())]);
    assert_eq!(file.view.find_query, "hello");

    // Ctrl+A, Backspace and the arrow keys reach the field too.
    let _ = render_editor(&ctx, size, &mut file, key(egui::Key::A, Modifiers::COMMAND));
    let _ = render_editor(
        &ctx,
        size,
        &mut file,
        key(egui::Key::Backspace, Modifiers::NONE),
    );
    assert_eq!(
        file.view.find_query, "",
        "Ctrl+A then Backspace clears the field"
    );

    let _ = render_editor(&ctx, size, &mut file, vec![Event::Text("world".into())]);
    let _ = render_editor(
        &ctx,
        size,
        &mut file,
        key(egui::Key::ArrowLeft, Modifiers::NONE),
    );
    let _ = render_editor(&ctx, size, &mut file, vec![Event::Text("!".into())]);
    assert_eq!(
        file.view.find_query, "worl!d",
        "the arrow moved the caret inside the field"
    );
}

#[test]
fn typing_lands_in_a_dialog_field_over_the_editor() {
    // The New File / New Folder prompt draws a field in a modal area after the
    // editor has drawn; the editor must not grab the keyboard back from it.
    let ctx = context();
    let size = vec2(1280.0, 720.0);
    let mut file = open_file();
    let mut name = String::new();
    let _ = render_editor_with_dialog(&ctx, size, &mut file, &mut name, false, vec![]);
    let _ = render_editor_with_dialog(&ctx, size, &mut file, &mut name, true, vec![]);
    let _ = render_editor_with_dialog(
        &ctx,
        size,
        &mut file,
        &mut name,
        false,
        vec![Event::Text("notes.txt".into())],
    );
    assert_eq!(name, "notes.txt");
    assert_eq!(
        file.buffer.text(),
        "let value = 1;\n",
        "typing must not leak into the editor buffer"
    );
}
