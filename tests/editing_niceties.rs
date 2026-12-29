//! Editing niceties: auto-pairs through the real editor widget, auto-close
//! setting, EOL/BOM round-trips on disk, Save All and its shortcut.

use egui::{pos2, vec2, Context, Modifiers, RawInput, Rect};
use oxicode::config::Settings;
use oxicode::editor::{Buffer, Pos};
use oxicode::keymap::{self, Keymap};
use oxicode::theme::{self, DARK};
use oxicode::ui::editor_view::{self, EditorStyle, OpenFile};
use std::path::PathBuf;

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn style() -> EditorStyle {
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

fn draw(ctx: &Context, file: &mut OpenFile, events: Vec<egui::Event>) {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 500.0))),
        focused: true,
        events,
        ..Default::default()
    };
    let st = style();
    let mut out = ctx.run_ui(input, |ui| {
        let _ = editor_view::show(ui, file, &DARK, &st);
    });
    out.textures_delta.clear();
}

fn editor_file(text: &str) -> OpenFile {
    let buf = Buffer::from_text(Some(PathBuf::from("src/main.rs")), text);
    let mut file = OpenFile::new(buf);
    file.view.want_focus = true;
    file
}

#[test]
fn typing_a_bracket_in_the_editor_inserts_its_pair_and_the_setting_turns_it_off() {
    let ctx = context();
    let mut file = editor_file("");
    draw(&ctx, &mut file, Vec::new());
    draw(&ctx, &mut file, vec![egui::Event::Text("(".into())]);
    assert_eq!(file.buffer.text(), "()");
    assert_eq!(file.buffer.cursor, Pos::new(0, 1));

    let mut plain = editor_file("");
    plain.view.auto_close = false;
    draw(&ctx, &mut plain, Vec::new());
    draw(&ctx, &mut plain, vec![egui::Event::Text("(".into())]);
    assert_eq!(plain.buffer.text(), "(");
}

#[test]
fn ctrl_slash_toggles_a_comment_in_the_editor() {
    let ctx = context();
    let mut file = editor_file("let x = 1;");
    draw(&ctx, &mut file, Vec::new());
    let toggle = egui::Event::Key {
        key: egui::Key::Slash,
        physical_key: Some(egui::Key::Slash),
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    };
    draw(&ctx, &mut file, vec![toggle.clone()]);
    assert_eq!(file.buffer.text(), "// let x = 1;");
    draw(&ctx, &mut file, vec![toggle]);
    assert_eq!(file.buffer.text(), "let x = 1;");
}

#[test]
fn crlf_and_bom_files_keep_their_format_after_editing_and_saving() {
    let dir = std::env::temp_dir().join("oxicode-edit-niceties-eol");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("crlf.txt");
    let raw = "\u{feff}one\r\ntwo\r\n";
    std::fs::write(&path, raw.as_bytes()).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    let mut b = Buffer::from_text(Some(path.clone()), &text);
    assert_eq!(b.encoding_label(), "UTF-8 BOM");
    assert_eq!(b.eol_label(), "CRLF");
    b.set_cursor(Pos::new(1, 3), false);
    b.insert_text("!");
    std::fs::write(&path, b.disk_text()).unwrap();
    let saved = std::fs::read(&path).unwrap();
    assert_eq!(saved, "\u{feff}one\r\ntwo!\r\n".as_bytes());
    b.mark_saved();
    assert!(!b.dirty);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn save_all_writes_every_dirty_tab() {
    let dir = std::env::temp_dir().join("oxicode-edit-niceties-saveall");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let a = dir.join("a.rs");
    let bpath = dir.join("b.rs");
    std::fs::write(&a, "let a = 1;\r\n").unwrap();
    std::fs::write(&bpath, "let b = 2;\n").unwrap();

    let mut tabs = Vec::new();
    for path in [&a, &bpath] {
        let text = std::fs::read_to_string(path).unwrap();
        let mut buffer = Buffer::from_text(Some(path.clone()), &text);
        buffer.set_cursor(Pos::new(0, 0), false);
        buffer.insert_text("// ");
        tabs.push(buffer);
    }
    assert!(tabs.iter().all(|b| b.dirty));
    let mut saved = 0usize;
    for buffer in tabs.iter_mut() {
        if buffer.dirty {
            let path = buffer.path.clone().unwrap();
            std::fs::write(&path, buffer.disk_text()).unwrap();
            buffer.mark_saved();
            saved += 1;
        }
    }
    assert_eq!(saved, 2);
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "// let a = 1;\r\n");
    assert_eq!(std::fs::read_to_string(&bpath).unwrap(), "// let b = 2;\n");
    assert!(tabs.iter().all(|b| !b.dirty));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn save_all_and_go_to_line_shortcuts_are_bound() {
    let settings = Settings::default();
    assert!(settings.auto_close_brackets);
    let keys = Keymap::from_settings(&settings);
    assert_eq!(keymap::chord_text(&settings, keymap::action("save_all").unwrap()), "Ctrl+Alt+S");
    assert!(keys.hit("save_all", true, false, true, |key| key == egui::Key::S));
    assert_eq!(keymap::chord_text(&settings, keymap::action("go_to_line").unwrap()), "Ctrl+G");
    assert!(keys.hit("go_to_line", true, false, false, |key| key == egui::Key::G));
    let back: Settings = serde_json::from_str("{}").unwrap();
    assert!(back.auto_close_brackets);
    let off: Settings = serde_json::from_str(r#"{"auto_close_brackets": false}"#).unwrap();
    assert!(!off.auto_close_brackets);
}
