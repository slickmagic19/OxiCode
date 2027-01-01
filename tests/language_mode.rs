//! Content-based language detection for unsaved buffers, the virtual file
//! names formatters are handed for them, and the Change Language Mode palette.

use std::path::{Path, PathBuf};

use egui::{pos2, vec2, Context, Event, FullOutput, Key, Modifiers, RawInput, Rect};
use oxicode::app;
use oxicode::editor::Buffer;
use oxicode::lang::{self, Lang};
use oxicode::theme::{self, DARK};
use oxicode::ui::editor_view::{self, OpenFile, Sniff};
use oxicode::ui::palette::{self, Command, PaletteAction, PaletteMode, PaletteState};

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

#[test]
fn untitled_buffer_switches_to_html_after_typing() {
    let mut tab = OpenFile::new(Buffer::empty());
    assert_eq!(tab.buffer.lang, Lang::Plain);
    tab.buffer
        .replace_all_text("<!DOCTYPE html>\n<html>\n<body>\n  <div>hi</div>\n</body>\n</html>");
    assert_eq!(
        editor_view::sniff_language(&mut tab, 1.0),
        Sniff::Waiting,
        "the first frame after an edit only starts the typing pause"
    );
    assert_eq!(tab.buffer.lang, Lang::Plain);
    assert_eq!(editor_view::sniff_language(&mut tab, 1.1), Sniff::Waiting);
    assert_eq!(
        editor_view::sniff_language(&mut tab, 2.0),
        Sniff::Changed,
        "once typing pauses the buffer follows its content"
    );
    assert_eq!(tab.buffer.lang, Lang::Html);
    assert_eq!(
        editor_view::sniff_language(&mut tab, 2.5),
        Sniff::Idle,
        "a settled buffer is not sniffed again"
    );
}

#[test]
fn typing_more_code_keeps_the_language_in_step() {
    let mut tab = OpenFile::new(Buffer::empty());
    tab.buffer
        .replace_all_text("SELECT id, name FROM users WHERE active = 1;");
    editor_view::sniff_language(&mut tab, 1.0);
    assert_eq!(editor_view::sniff_language(&mut tab, 2.0), Sniff::Changed);
    assert_eq!(tab.buffer.lang, Lang::Sql);

    tab.buffer
        .replace_all_text("plain notes with nothing to go on");
    assert_eq!(editor_view::sniff_language(&mut tab, 3.0), Sniff::Waiting);
    assert_eq!(editor_view::sniff_language(&mut tab, 4.0), Sniff::Changed);
    assert_eq!(
        tab.buffer.lang,
        Lang::Plain,
        "content that says nothing goes back to Plain"
    );
}

#[test]
fn a_language_picked_by_hand_is_never_overridden() {
    let mut tab = OpenFile::new(Buffer::empty());
    tab.buffer
        .replace_all_text("<!DOCTYPE html>\n<html></html>");
    assert_eq!(editor_view::sniff_language(&mut tab, 1.0), Sniff::Waiting);
    editor_view::set_language(&mut tab, Lang::Markdown);
    assert_eq!(tab.buffer.lang, Lang::Markdown);
    assert_eq!(editor_view::sniff_language(&mut tab, 9.0), Sniff::Idle);
    assert_eq!(tab.buffer.lang, Lang::Markdown);
    tab.buffer.insert_text_at("x", 1.0);
    assert_eq!(editor_view::sniff_language(&mut tab, 10.0), Sniff::Idle);
    assert_eq!(tab.buffer.lang, Lang::Markdown);
}

#[test]
fn an_extension_derived_language_is_not_overridden() {
    let mut tab = OpenFile::new(Buffer::from_text(
        Some(PathBuf::from("notes.rs")),
        "<!DOCTYPE html>\n<html></html>",
    ));
    assert_eq!(tab.buffer.lang, Lang::Rust);
    for now in [1.0, 2.0, 5.0] {
        assert_eq!(editor_view::sniff_language(&mut tab, now), Sniff::Idle);
    }
    assert_eq!(tab.buffer.lang, Lang::Rust);
}

#[test]
fn a_file_with_an_unknown_extension_follows_its_content() {
    let mut tab = OpenFile::new(Buffer::from_text(
        Some(PathBuf::from("notes.xyz")),
        "body {\n  color: red;\n}",
    ));
    assert_eq!(tab.buffer.lang, Lang::Plain);
    editor_view::sniff_language(&mut tab, 1.0);
    assert_eq!(editor_view::sniff_language(&mut tab, 2.0), Sniff::Changed);
    assert_eq!(tab.buffer.lang, Lang::Css);
}

#[test]
fn untitled_buffers_format_under_a_name_their_language_picks() {
    assert_eq!(
        app::untitled_path(Lang::Html),
        PathBuf::from("untitled.html")
    );
    assert_eq!(
        app::format_path(None, Lang::Css),
        PathBuf::from("untitled.css")
    );
    assert_eq!(
        app::format_path(Some(Path::new("src/lib.rs")), Lang::Html),
        PathBuf::from("src/lib.rs"),
        "a saved buffer always formats under its own path"
    );
    for lang in [
        Lang::Rust,
        Lang::JavaScript,
        Lang::TypeScript,
        Lang::Json,
        Lang::Css,
        Lang::Html,
        Lang::Markdown,
        Lang::Python,
        Lang::Go,
        Lang::C,
        Lang::Cpp,
    ] {
        let path = app::untitled_path(lang);
        assert_eq!(
            lang::detect(&path),
            lang,
            "{} must map back to itself, got {path:?}",
            lang.label()
        );
    }
}

#[test]
fn an_untitled_html_buffer_is_formatted_by_prettier() {
    let path = app::format_path(None, Lang::Html);
    let spec = app::format_spec(lang::detect(&path), &path.to_string_lossy())
        .expect("html has a formatter");
    assert!(
        spec.program.starts_with("prettier"),
        "an unsaved HTML buffer runs prettier, got {}",
        spec.program
    );
    assert_eq!(
        spec.args,
        vec!["--stdin-filepath".to_string(), "untitled.html".to_string()]
    );
    let plain = app::format_path(None, Lang::Plain);
    assert!(
        app::format_spec(lang::detect(&plain), "untitled.txt").is_none(),
        "an unknown untitled buffer has no formatter"
    );
}

#[test]
fn change_language_mode_is_a_palette_command() {
    let commands = palette::commands();
    let found = commands
        .iter()
        .find(|(label, _, _)| *label == "Change Language Mode")
        .expect("Change Language Mode is listed");
    assert_eq!(found.1, Command::ChangeLanguage);
    let id = oxicode::keymap::action_id_for_command(Command::ChangeLanguage);
    assert!(
        oxicode::keymap::action(id).is_some(),
        "the command has a keymap entry"
    );
}

fn painted_text(output: &FullOutput) -> Vec<String> {
    let mut out = Vec::new();
    fn walk(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
        match shape {
            egui::epaint::Shape::Text(t) => out.push(t.galley.text().to_string()),
            egui::epaint::Shape::Vec(v) => {
                for s in v {
                    walk(s, out);
                }
            }
            _ => {}
        }
    }
    for shape in &output.shapes {
        walk(&shape.shape, &mut out);
    }
    out
}

#[test]
fn the_language_palette_lists_every_language_and_returns_the_pick() {
    let ctx = context();
    let mut state = PaletteState {
        open: true,
        mode: PaletteMode::Languages,
        query: String::new(),
        selected: 0,
        focus: false,
    };
    let size = vec2(1280.0, 720.0);
    let mut action = None;
    let mut texts: Vec<String> = Vec::new();
    let mut frames: Vec<Vec<Event>> = vec![Vec::new(), Vec::new(), Vec::new()];
    frames.push(vec![Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }]);
    for events in frames {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            action = palette::show(ui.ctx(), &mut state, &[], &[], &[], &[], &DARK);
        });
        out.textures_delta.clear();
        texts = painted_text(&out);
    }
    for needle in [
        "Rust",
        "JavaScript",
        "TypeScript",
        "Python",
        "Go",
        "language modes",
    ] {
        assert!(
            texts.iter().any(|t| t == needle),
            "the language palette paints {needle:?}: {texts:?}"
        );
    }
    assert_eq!(
        action,
        Some(PaletteAction::Language(Lang::Rust)),
        "Enter picks the highlighted language"
    );
}
