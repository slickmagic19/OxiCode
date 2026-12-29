//! Headless checks for the workspace symbol index, go-to-definition,
//! find-references, the breadcrumb bar and Ctrl+Click in the editor.

use std::fs;
use std::path::{Path, PathBuf};

use egui::{pos2, vec2, Context, Event, FullOutput, Modifiers, PointerButton, RawInput, Rect};
use oxicode::editor::Buffer;
use oxicode::lang::Lang;
use oxicode::symbols::{self, SymbolIndex};
use oxicode::theme::{self, DARK};
use oxicode::ui::editor_view::{self, EditorCommand, EditorStyle, OpenFile};
use oxicode::ui::palette;

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn temp_root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "oxicode-symbols-nav-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, text).unwrap();
}

#[test]
fn workspace_definition_resolution_prefers_same_file_then_language_then_path() {
    let root = temp_root("index");
    write(&root, "src/ui/app.rs", "fn draw() {}\n");
    write(&root, "src/ui/widgets.rs", "fn draw() {}\n");
    write(&root, "src/script.py", "def draw():\n    pass\n");
    write(&root, "src/main.rs", "fn main() {\n    draw();\n}\n");
    write(&root, "target/gen.rs", "fn draw() {}\n");

    let index = SymbolIndex::build(&root);
    assert!(index.len() >= 4);
    assert!(index.symbols_in("target/gen.rs").is_empty());

    let def = index
        .find_definition("draw", Some("src/main.rs"), Lang::Rust)
        .expect("workspace definition");
    assert_eq!(def.rel, "src/ui/app.rs");
    assert_eq!(def.line, 1);
    assert_eq!(def.kind, palette::SymbolKind::Function);

    let local = index
        .find_definition("main", Some("src/main.rs"), Lang::Rust)
        .unwrap();
    assert_eq!(local.rel, "src/main.rs");

    let py = index
        .find_definition("draw", Some("src/script.py"), Lang::Python)
        .unwrap();
    assert_eq!(py.rel, "src/script.py");

    let live = symbols::definition_in_lines(
        Some(Path::new("src/main.rs")),
        &["fn main() {}", "fn only_in_buffer() {}"],
        "only_in_buffer",
    )
    .unwrap();
    assert_eq!(live.line, 2);

    assert!(index.find_definition("nope", None, Lang::Rust).is_none());
    fs::remove_dir_all(&root).ok();
}

#[test]
fn find_references_collects_word_boundary_usages_and_skips_noise() {
    let root = temp_root("refs");
    write(
        &root,
        "src/a.rs",
        "fn helper() {}\nfn main() {\n    helper();\n    helper_extra();\n}\n",
    );
    write(&root, "src/b.ts", "helper();\nconst x = \"helper\";\n");
    write(&root, "notes.txt", "helper in plain notes\n");
    write(&root, "node_modules/x/index.js", "helper();\n");
    write(&root, "target/debug/out.rs", "helper();\n");

    let refs = symbols::collect_references(&root, "helper", 50);
    let a_lines: Vec<usize> = refs
        .iter()
        .filter(|r| r.rel == "src/a.rs")
        .map(|r| r.line)
        .collect();
    assert_eq!(a_lines, vec![1, 3]);
    assert!(refs.iter().any(|r| r.rel == "src/b.ts"));
    assert!(!refs.iter().any(|r| r.rel == "notes.txt"));
    assert!(!refs.iter().any(|r| r.rel.starts_with("node_modules/")));
    assert!(!refs.iter().any(|r| r.rel.starts_with("target/")));
    for r in &refs {
        assert!(r.snippet.contains("helper"));
    }
    fs::remove_dir_all(&root).ok();
}

fn run_breadcrumb(
    ctx: &Context,
    size: egui::Vec2,
    crumbs: &[(String, Option<usize>)],
    events: Vec<Event>,
) -> (Option<usize>, FullOutput) {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
        focused: true,
        events,
        ..Default::default()
    };
    let mut jump = None;
    let mut out = ctx.run_ui(input, |ui| {
        jump = palette::breadcrumb_bar(ui, crumbs, &DARK);
    });
    out.textures_delta.clear();
    (jump, out)
}

#[test]
fn breadcrumbs_render_and_click_jumps_to_symbol_line() {
    let crumbs = vec![
        ("src".to_string(), None),
        ("ui".to_string(), None),
        ("app.rs".to_string(), None),
        ("OxiApp".to_string(), Some(10)),
        ("draw".to_string(), Some(42)),
    ];
    for size in [vec2(1280.0, 720.0), vec2(1000.0, 620.0)] {
        let ctx = context();
        let (none, first) = run_breadcrumb(&ctx, size, &crumbs, Vec::new());
        assert!(none.is_none());
        assert!(!first.shapes.is_empty(), "breadcrumb strip painted nothing");
        let bounds = Rect::from_min_size(pos2(0.0, 0.0), size);
        for shape in &first.shapes {
            let visible = shape
                .shape
                .visual_bounding_rect()
                .intersect(shape.clip_rect);
            if !visible.is_positive() {
                continue;
            }
            assert!(
                bounds.expand(2.0).contains_rect(visible),
                "crumb shape escaped the window: {visible:?}"
            );
        }

        // Find the symbol crumbs by sweeping the strip: clicking the last
        // segment (`draw` at line 42) must report its line.
        let mut jumped = None;
        for step in 0..180 {
            let x = 4.0 + step as f32 * 4.0;
            let at = pos2(x, 10.0);
            let move_ev = Event::PointerMoved(at);
            let press = Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            };
            let release = Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            };
            run_breadcrumb(&ctx, size, &crumbs, vec![move_ev]);
            run_breadcrumb(&ctx, size, &crumbs, vec![press]);
            let (jump, _) = run_breadcrumb(&ctx, size, &crumbs, vec![release]);
            if jump == Some(42) {
                jumped = Some(42);
                break;
            }
            if let Some(other) = jump {
                assert_ne!(other, 42, "unexpected target");
            }
        }
        assert_eq!(jumped, Some(42), "clicking the innermost crumb jumped");
    }
}

#[test]
fn references_overlay_renders_and_enter_picks_selected_row() {
    let items = vec![
        palette::ReferenceItem {
            rel: "src/main.rs".into(),
            line: 3,
            col: 4,
            snippet: "    helper();".into(),
        },
        palette::ReferenceItem {
            rel: "src/util.rs".into(),
            line: 12,
            col: 9,
            snippet: "pub fn helper() {}".into(),
        },
    ];
    for size in [vec2(1280.0, 720.0), vec2(1000.0, 620.0)] {
        let ctx = context();
        let mut state = palette::ReferencesUi {
            open: true,
            title: "helper".into(),
            selected: 1,
            focus: false,
        };
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            events: vec![Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            ..Default::default()
        };
        let mut chosen = None;
        let mut out = ctx.run_ui(input, |ui| {
            chosen = palette::show_references(ui.ctx(), &mut state, &items, &DARK);
        });
        out.textures_delta.clear();
        assert_eq!(chosen, Some(1), "Enter returns the selected reference");
        assert!(!state.open, "choosing closes the overlay");
        let bounds = Rect::from_min_size(pos2(0.0, 0.0), size);
        for shape in &out.shapes {
            let visible = shape
                .shape
                .visual_bounding_rect()
                .intersect(shape.clip_rect);
            if !visible.is_positive() {
                continue;
            }
            assert!(
                bounds.expand(2.0).contains_rect(visible),
                "reference overlay painted outside the window: {visible:?}"
            );
        }
    }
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

fn run_editor(
    ctx: &Context,
    size: egui::Vec2,
    file: &mut OpenFile,
    events: Vec<Event>,
) -> (Option<EditorCommand>, FullOutput) {
    run_editor_mods(ctx, size, file, events)
}

fn run_editor_mods(
    ctx: &Context,
    size: egui::Vec2,
    file: &mut OpenFile,
    events: Vec<Event>,
) -> (Option<EditorCommand>, FullOutput) {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
        focused: true,
        events,
        ..Default::default()
    };
    let mut command = None;
    let mut out = ctx.run_ui(input, |ui| {
        let res = editor_view::show(ui, file, &DARK, &editor_style());
        command = res.command;
    });
    out.textures_delta.clear();
    (command, out)
}

fn pointer_event(pos: egui::Pos2, pressed: bool, ctrl: bool) -> Event {
    let modifiers = Modifiers {
        ctrl,
        command: ctrl,
        ..Modifiers::NONE
    };
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers,
    }
}

#[test]
fn ctrl_click_on_identifier_requests_go_to_definition() {
    let text = "fn helper() {}\nfn main() {\n    helper();\n}\n";
    let size = vec2(800.0, 400.0);
    let target_col = 6.5f32; // inside `helper` on line 3 (0-based 2)

    // Ctrl+Click.
    {
        let ctx = context();
        let mut file = OpenFile::new(Buffer::from_text(Some(PathBuf::from("src/main.rs")), text));
        let (row_h, char_w) = ctx.fonts_mut(|f| {
            (
                f.row_height(&theme::mono_font(12.5)),
                f.glyph_width(&theme::mono_font(12.5), '0'),
            )
        });
        let gutter_w = 2.0 * char_w + 24.0;
        let pos = pos2(gutter_w + target_col * char_w, 8.0 + 2.5 * row_h);
        let ctrl = Modifiers {
            ctrl: true,
            command: true,
            ..Modifiers::NONE
        };
        run_editor(&ctx, size, &mut file, Vec::new());
        run_editor(&ctx, size, &mut file, Vec::new());
        run_editor_mods(
            &ctx,
            size,
            &mut file,
            vec![
                Event::ModifiersChanged(ctrl),
                Event::PointerMoved(pos),
                pointer_event(pos, true, true),
            ],
        );
        let (cmd, _) =
            run_editor_mods(&ctx, size, &mut file, vec![pointer_event(pos, false, true)]);
        assert!(matches!(cmd, Some(EditorCommand::GotoDefinition)));
        let line = file.buffer.line(file.buffer.cursor.line).to_string();
        assert!(
            line.contains("helper"),
            "caret landed on the identifier: {line:?}"
        );
    }

    // Plain click keeps normal caret placement and asks for no jump.
    {
        let ctx = context();
        let mut file = OpenFile::new(Buffer::from_text(Some(PathBuf::from("src/main.rs")), text));
        let (row_h, char_w) = ctx.fonts_mut(|f| {
            (
                f.row_height(&theme::mono_font(12.5)),
                f.glyph_width(&theme::mono_font(12.5), '0'),
            )
        });
        let gutter_w = 2.0 * char_w + 24.0;
        let pos = pos2(gutter_w + target_col * char_w, 8.0 + 2.5 * row_h);
        run_editor(&ctx, size, &mut file, Vec::new());
        run_editor(&ctx, size, &mut file, Vec::new());
        run_editor(
            &ctx,
            size,
            &mut file,
            vec![Event::PointerMoved(pos), pointer_event(pos, true, false)],
        );
        let (cmd, _) = run_editor(
            &ctx,
            size,
            &mut file,
            vec![pointer_event(pos, false, false)],
        );
        assert!(
            cmd.is_none(),
            "plain click must not trigger go-to-definition"
        );
        let line = file.buffer.line(file.buffer.cursor.line).to_string();
        assert!(
            line.contains("helper"),
            "plain click still places the caret: {line:?} at {:?}",
            file.buffer.cursor
        );
    }
}
