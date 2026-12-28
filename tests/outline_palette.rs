//! Headless checks for the go-to-symbol outline palette (Ctrl+Shift+O).

use std::path::Path;

use egui::{pos2, vec2, Context, Event, FullOutput, Key, Modifiers, PointerButton, RawInput, Rect};
use oxicode::theme::{self, DARK};
use oxicode::ui::palette::{self, OutlineSymbol, PaletteAction, PaletteMode, PaletteState};

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn sample_symbols() -> Vec<OutlineSymbol> {
    let lines = [
        "fn alpha() {}",
        "struct Beta {",
        "}",
        "impl Beta {",
        "    fn helper(&self) {}",
        "}",
    ];
    palette::file_outline_for(Path::new("src/lib.rs"), &lines)
}

fn run(
    ctx: &Context,
    state: &mut PaletteState,
    symbols: &[OutlineSymbol],
    events: Vec<Event>,
) -> (Option<PaletteAction>, FullOutput) {
    let size = vec2(1280.0, 720.0);
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
        focused: true,
        events,
        ..Default::default()
    };
    let mut action = None;
    let mut out = ctx.run_ui(input, |ui| {
        action = palette::show(ui.ctx(), state, &[], &[], symbols, &[], &DARK);
    });
    out.textures_delta.clear();
    (action, out)
}

fn key(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

fn text_rect(output: &FullOutput, text: &str) -> Option<Rect> {
    output.shapes.iter().find_map(|shape| {
        if let egui::epaint::Shape::Text(t) = &shape.shape {
            if t.galley.text() == text {
                return Some(Rect::from_min_size(t.pos, t.galley.size()));
            }
        }
        None
    })
}

fn painted_text(output: &FullOutput, text: &str) -> bool {
    output.shapes.iter().any(|shape| match &shape.shape {
        egui::epaint::Shape::Text(t) => t.galley.text() == text,
        _ => false,
    })
}

fn assert_inside(output: &FullOutput, size: egui::Vec2) {
    assert!(!output.shapes.is_empty(), "nothing was painted");
    let bounds = Rect::from_min_size(pos2(0.0, 0.0), size);
    for shape in &output.shapes {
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

#[test]
fn command_palette_lists_go_to_symbol_in_file() {
    let found = palette::commands()
        .into_iter()
        .find(|(label, _, _)| *label == "Go to Symbol in File…")
        .expect("the command palette has the outline entry");
    assert_eq!(found.2, "Ctrl+Shift+O");
    assert_eq!(found.1, palette::Command::GotoSymbol);
}

#[test]
fn outline_opens_filters_and_jumps_to_the_chosen_line() {
    let ctx = context();
    let symbols = sample_symbols();
    assert_eq!(
        symbols
            .iter()
            .map(|s| (s.name.as_str(), s.kind.label(), s.line))
            .collect::<Vec<_>>(),
        vec![
            ("alpha", "fn", 1),
            ("Beta", "struct", 2),
            ("Beta", "impl", 4),
            ("helper", "method", 5),
        ]
    );
    let mut state = PaletteState {
        open: true,
        mode: PaletteMode::Symbols,
        query: String::new(),
        selected: 0,
        focus: true,
    };
    let _ = run(&ctx, &mut state, &symbols, vec![]);
    let (_, out) = run(&ctx, &mut state, &symbols, vec![]);
    assert!(state.open, "the outline opens");
    assert!(painted_text(&out, "alpha"));
    assert!(painted_text(&out, "method"));
    assert!(painted_text(&out, "Ln 5"));

    let (_, _) = run(&ctx, &mut state, &symbols, vec![Event::Text("help".into())]);
    assert_eq!(state.query, "help");
    let (_, filtered) = run(&ctx, &mut state, &symbols, vec![]);
    assert!(painted_text(&filtered, "helper"));
    assert!(
        !painted_text(&filtered, "alpha"),
        "non-matches are filtered out"
    );
    assert!(!painted_text(&filtered, "Beta"));

    let (action, _) = run(&ctx, &mut state, &symbols, vec![key(Key::Enter)]);
    assert_eq!(action, Some(PaletteAction::GotoLine(5)));
    assert!(!state.open, "Enter closes the outline after jumping");
}

#[test]
fn outline_arrow_keys_move_selection_and_escape_closes() {
    let ctx = context();
    let symbols = sample_symbols();
    let mut state = PaletteState {
        open: true,
        mode: PaletteMode::Symbols,
        query: String::new(),
        selected: 0,
        focus: false,
    };
    run(&ctx, &mut state, &symbols, vec![]);
    run(&ctx, &mut state, &symbols, vec![key(Key::ArrowDown)]);
    run(&ctx, &mut state, &symbols, vec![key(Key::ArrowDown)]);
    assert_eq!(state.selected, 2);
    let (action, _) = run(&ctx, &mut state, &symbols, vec![key(Key::Enter)]);
    assert_eq!(action, Some(PaletteAction::GotoLine(4)));
    assert!(!state.open);

    let mut state = PaletteState {
        open: true,
        mode: PaletteMode::Symbols,
        query: String::new(),
        selected: 0,
        focus: false,
    };
    run(&ctx, &mut state, &symbols, vec![]);
    let (action, _) = run(&ctx, &mut state, &symbols, vec![key(Key::Escape)]);
    assert_eq!(action, None);
    assert!(!state.open, "Escape closes the outline without jumping");
}

#[test]
fn outline_mouse_click_jumps_to_the_row() {
    let ctx = context();
    let symbols = sample_symbols();
    let mut state = PaletteState {
        open: true,
        mode: PaletteMode::Symbols,
        query: String::new(),
        selected: 0,
        focus: false,
    };
    let _ = run(&ctx, &mut state, &symbols, vec![]);
    let (_, first) = run(&ctx, &mut state, &symbols, vec![]);
    let hit = text_rect(&first, "helper")
        .expect("helper row was painted")
        .center();
    let press = Event::PointerButton {
        pos: hit,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    };
    run(
        &ctx,
        &mut state,
        &symbols,
        vec![Event::PointerMoved(hit), press],
    );
    let release = Event::PointerButton {
        pos: hit,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    };
    let (action, _) = run(&ctx, &mut state, &symbols, vec![release]);
    assert_eq!(action, Some(PaletteAction::GotoLine(5)));
    assert!(!state.open);
}

#[test]
fn outline_renders_within_both_window_sizes() {
    let ctx = context();
    let symbols = sample_symbols();
    for size in [vec2(1280.0, 720.0), vec2(1000.0, 620.0)] {
        let mut state = PaletteState {
            open: true,
            mode: PaletteMode::Symbols,
            query: String::new(),
            selected: 0,
            focus: false,
        };
        let mut output = None;
        for _ in 0..2 {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
                focused: true,
                ..Default::default()
            };
            let out = ctx.run_ui(input, |ui| {
                let _ = palette::show(ui.ctx(), &mut state, &[], &[], &symbols, &[], &DARK);
            });
            let mut out = out;
            out.textures_delta.clear();
            output = Some(out);
        }
        let out = output.expect("a rendered frame");
        assert_inside(&out, size);
    }
}
