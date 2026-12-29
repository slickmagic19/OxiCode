//! Ghost-text completion: worker state machine, Tab/Esc handling and
//! headless layout at both window sizes.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use egui::{pos2, vec2, Context, Key, Modifiers, RawInput, Rect};
use oxicode::completion::{
    self, Cancel, Caret, Completer, CompletionContext, GhostController, GhostText,
};
use oxicode::config::ModelChoice;
use oxicode::editor::{Buffer, Pos};
use oxicode::lang::Lang;
use oxicode::theme::{self, DARK};
use oxicode::ui::editor_view::{self, EditorStyle, OpenFile};

struct FakeCompleter {
    reply: String,
    calls: Arc<AtomicUsize>,
    last_prompt: Arc<std::sync::Mutex<String>>,
}

impl Completer for FakeCompleter {
    fn complete(
        &self,
        ctx: &CompletionContext,
        _model: Option<&ModelChoice>,
        _cancel: &Cancel,
        _id: u64,
    ) -> Result<String, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        *self.last_prompt.lock().unwrap() = completion::build_prompt(ctx);
        Ok(completion::clean_completion(&self.reply))
    }
}

fn controller(
    reply: &str,
) -> (
    GhostController,
    Arc<AtomicUsize>,
    Arc<std::sync::Mutex<String>>,
) {
    let calls = Arc::new(AtomicUsize::new(0));
    let last_prompt = Arc::new(std::sync::Mutex::new(String::new()));
    let fake = FakeCompleter {
        reply: reply.to_string(),
        calls: calls.clone(),
        last_prompt: last_prompt.clone(),
    };
    (
        GhostController::with_completer(Box::new(fake)),
        calls,
        last_prompt,
    )
}

fn wait_reply(ctrl: &mut GhostController, now: f64) -> Option<(Caret, String)> {
    for _ in 0..200 {
        if let Some(hit) = ctrl.poll(now) {
            return Some(hit);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    None
}

fn sample_buffer() -> Buffer {
    Buffer::from_text(
        Some(PathBuf::from("src/main.rs")),
        "fn main() {\n    let x = 1;\n    x",
    )
}

#[test]
fn stub_completer_round_trip_feeds_the_gate() {
    let (mut ctrl, calls, prompt) = controller(" + 2;");
    let mut buf = sample_buffer();
    buf.set_cursor(Pos::new(2, 5), false);
    let caret = Caret::of(&buf);
    let ctx = completion::context_at(&buf);
    ctrl.sync(true, Vec::new());
    ctrl.gate.observe(0.0, caret);
    assert!(!ctrl.maybe_request(0.1, caret, Lang::Rust, ctx.clone(), None, false));
    assert!(ctrl.maybe_request(1.0, caret, Lang::Rust, ctx, None, false));
    assert!(calls.load(Ordering::SeqCst) <= 1);
    let (at, text) = wait_reply(&mut ctrl, 1.0).expect("stub reply arrives");
    assert_eq!(at, caret);
    assert_eq!(text, " + 2;");
    assert_eq!(ctrl.gate.shown, Some(caret));
    assert!(prompt.lock().unwrap().contains("Rust"));
    assert!(prompt.lock().unwrap().contains("let x = 1;"));
    // Nothing more is asked while the suggestion is showing.
    assert!(!ctrl.maybe_request(
        2.0,
        caret,
        Lang::Rust,
        completion::context_at(&buf),
        None,
        false
    ));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn per_language_toggle_and_plain_text_gate_requests() {
    let (mut ctrl, calls, _) = controller("x");
    let buf = Buffer::from_text(Some(PathBuf::from("notes.txt")), "hello");
    let caret = Caret::of(&buf);
    ctrl.sync(true, vec!["Rust".into()]);
    ctrl.gate.observe(0.0, caret);

    // Plain text never asks, even when enabled.
    assert!(!ctrl.maybe_request(
        1.0,
        caret,
        Lang::Plain,
        completion::context_at(&buf),
        None,
        true
    ));
    // Rust is disabled in settings.
    assert!(!ctrl.maybe_request(
        1.0,
        caret,
        Lang::Rust,
        completion::context_at(&buf),
        None,
        true
    ));
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(calls.load(Ordering::SeqCst), 0);

    // Global off blocks everything.
    let mut py = Buffer::from_text(Some(PathBuf::from("a.py")), "def f():");
    py.set_cursor(Pos::new(0, 8), false);
    let caret = Caret::of(&py);
    ctrl.sync(false, Vec::new());
    ctrl.gate.observe(0.0, caret);
    assert!(!ctrl.maybe_request(
        1.0,
        caret,
        Lang::Python,
        completion::context_at(&py),
        None,
        false
    ));

    // Python on again, enabled globally: the manual trigger asks.
    ctrl.sync(true, Vec::new());
    assert!(ctrl.maybe_request(
        1.0,
        caret,
        Lang::Python,
        completion::context_at(&py),
        None,
        true
    ));
    assert!(wait_reply(&mut ctrl, 1.0).is_some());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn stale_request_is_cancelled_when_the_caret_moves() {
    let (mut ctrl, _calls, _) = controller("stale");
    let mut buf = sample_buffer();
    let a = Caret::of(&buf);
    ctrl.gate.observe(0.0, a);
    assert!(ctrl.maybe_request(1.0, a, Lang::Rust, completion::context_at(&buf), None, true));
    buf.insert_text(";");
    let b = Caret::of(&buf);
    assert_ne!(a, b);
    ctrl.gate.observe(1.1, b);
    // The reply for caret a is ignored because the gate already moved on.
    let missed = wait_reply(&mut ctrl, 1.1);
    assert!(missed.is_none() || missed.unwrap().0 == b);
    assert!(ctrl.gate.shown.is_none());
}

#[test]
fn ghost_text_accept_inserts_and_matches_buffer_rev() {
    let mut buf = Buffer::from_text(Some(PathBuf::from("a.rs")), "let total = ");
    buf.set_cursor(Pos::new(0, "let total = ".chars().count()), false);
    let mut ghost = GhostText::default();
    let caret = Caret::of(&buf);
    ghost.show("1 + 2;", caret);
    assert!(ghost.accept(&mut buf));
    assert_eq!(buf.text(), "let total = 1 + 2;");
    assert!(!ghost.visible());
}

fn style(wrap: bool) -> EditorStyle {
    EditorStyle {
        font_size: 12.5,
        line_numbers: true,
        show_indents: false,
        wrap,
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

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn draw(
    ctx: &Context,
    size: egui::Vec2,
    file: &mut OpenFile,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
        focused: true,
        events,
        ..Default::default()
    };
    let st = style(false);
    let mut out = ctx.run_ui(input, |ui| {
        let _ = editor_view::show(ui, file, &DARK, &st);
    });
    out.textures_delta.clear();
    out
}

fn ghost_file(text: &str, ghost: &str) -> OpenFile {
    let mut buf = Buffer::from_text(Some(PathBuf::from("src/main.rs")), text);
    buf.set_cursor(
        Pos::new(
            buf.line_count() - 1,
            buf.lines.last().unwrap().chars().count(),
        ),
        false,
    );
    let caret = Caret::of(&buf);
    let mut file = OpenFile::new(buf);
    file.view.ghost.show(ghost, caret);
    file.view.want_focus = true;
    file
}

#[test]
fn tab_accepts_ghost_text_and_keep_plain_tab_indenting_otherwise() {
    let ctx = context();
    let size = vec2(900.0, 400.0);
    let mut file = ghost_file("let total = ", "1 + 2;");
    // First frame takes focus, second receives Tab.
    draw(&ctx, size, &mut file, Vec::new());
    let tab = egui::Event::Key {
        key: Key::Tab,
        physical_key: Some(Key::Tab),
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    draw(&ctx, size, &mut file, vec![tab]);
    assert_eq!(file.buffer.text(), "let total = 1 + 2;");
    assert!(!file.view.ghost.visible());

    // Without ghost text, Tab still indents as before.
    let mut plain = OpenFile::new(Buffer::from_text(Some(PathBuf::from("a.rs")), "let y = 1;"));
    plain.view.want_focus = true;
    draw(&ctx, size, &mut plain, Vec::new());
    let tab = egui::Event::Key {
        key: Key::Tab,
        physical_key: Some(Key::Tab),
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    draw(&ctx, size, &mut plain, vec![tab]);
    assert!(
        plain.buffer.line(0).starts_with(' '),
        "plain Tab indents: {:?}",
        plain.buffer.line(0)
    );
}

#[test]
fn escape_dismisses_ghost_text_without_editing() {
    let ctx = context();
    let size = vec2(900.0, 400.0);
    let mut file = ghost_file("let total = ", "1 + 2;");
    draw(&ctx, size, &mut file, Vec::new());
    let esc = egui::Event::Key {
        key: Key::Escape,
        physical_key: Some(Key::Escape),
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    draw(&ctx, size, &mut file, vec![esc]);
    assert_eq!(file.buffer.text(), "let total = ");
    assert!(!file.view.ghost.visible());
}

#[test]
fn typing_dismisses_ghost_text_and_keeps_the_typed_character() {
    let ctx = context();
    let size = vec2(900.0, 400.0);
    let mut file = ghost_file("let total = ", "1 + 2;");
    draw(&ctx, size, &mut file, Vec::new());
    draw(&ctx, size, &mut file, vec![egui::Event::Text("5".into())]);
    assert_eq!(file.buffer.text(), "let total = 5");
    assert!(!file.view.ghost.visible());
}

fn texts_in(output: &egui::FullOutput) -> Vec<(String, egui::Rect)> {
    let mut found = Vec::new();
    fn visit(shape: &egui::Shape, found: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::Shape::Text(t) => {
                found.push((t.galley.text().to_string(), t.visual_bounding_rect()));
            }
            egui::Shape::Vec(v) => {
                for s in v {
                    visit(s, found);
                }
            }
            _ => {}
        }
    }
    for cs in &output.shapes {
        visit(&cs.shape, &mut found);
    }
    found
}

#[test]
fn ghost_text_lays_out_inside_the_editor_at_both_window_sizes() {
    let text = "fn main() {\n    let answer = \n}";
    for size in [vec2(1280.0, 720.0), vec2(1000.0, 620.0)] {
        let ctx = context();
        let mut buf = Buffer::from_text(Some(PathBuf::from("src/main.rs")), text);
        buf.set_cursor(Pos::new(1, 17), false);
        let caret = Caret::of(&buf);
        let mut file = OpenFile::new(buf);
        file.view.ghost.show("compute_answer(40, 2);", caret);
        let _first = draw(&ctx, size, &mut file, Vec::new());
        // Frame 2 paints the settled layout.
        let last = draw(&ctx, size, &mut file, Vec::new());
        let found = texts_in(&last);
        let ghost = found
            .iter()
            .find(|(t, _)| t.contains("compute_answer"))
            .unwrap_or_else(|| panic!("ghost text painted at {size:?}"));
        let bounds = Rect::from_min_size(pos2(0.0, 0.0), size);
        assert!(
            bounds.expand(2.0).contains_rect(ghost.1),
            "ghost text stays inside the window at {size:?}: {:?}",
            ghost.1
        );
        // Ghost stays out of the document buffer until accepted.
        assert_eq!(file.buffer.line(1), "    let answer = ");
    }
}

#[test]
fn wrapped_ghost_text_lays_out_inside_the_editor() {
    let ctx = context();
    let size = vec2(1000.0, 620.0);
    let long = "    let result = some_function(alpha_value, beta_value, gamma_value, delta_value, epsilon_value);";
    let mut buf = Buffer::from_text(Some(PathBuf::from("src/main.rs")), long);
    buf.set_cursor(Pos::new(0, long.chars().count()), false);
    let caret = Caret::of(&buf);
    let mut file = OpenFile::new(buf);
    file.view.ghost.show(" // done", caret);
    let st = EditorStyle {
        wrap: true,
        ..style(false)
    };
    let mut last = None;
    for _ in 0..2 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let _ = editor_view::show(ui, &mut file, &DARK, &st);
        });
        out.textures_delta.clear();
        last = Some(out);
    }
    let last = last.unwrap();
    let found = texts_in(&last);
    assert!(
        found.iter().any(|(t, _)| t.contains("// done")),
        "wrapped ghost text is painted"
    );
    assert_eq!(file.buffer.text(), long);
}
