//! Headless checks for the Problems panel and its status-bar badge.

use egui::{pos2, vec2, Context, RawInput, Rect};
use oxicode::diagnostics::{Diagnostic, Severity};
use oxicode::theme::{self, DARK};
use oxicode::ui::problems_view;
use std::path::PathBuf;

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn sample() -> Vec<Diagnostic> {
    vec![
        Diagnostic {
            path: PathBuf::from("/ws/src/main.rs"),
            line: 12,
            col: 5,
            severity: Severity::Error,
            message: "cannot find value `x` in this scope".into(),
            source: None,
        },
        Diagnostic {
            path: PathBuf::from("/ws/src/main.rs"),
            line: 20,
            col: 1,
            severity: Severity::Warning,
            message: "unused import".into(),
            source: None,
        },
        Diagnostic {
            path: PathBuf::from("/ws/src/lib.rs"),
            line: 3,
            col: 2,
            severity: Severity::Error,
            message: "mismatched types".into(),
            source: None,
        },
    ]
}

fn frame(
    ctx: &Context,
    size: egui::Vec2,
    events: Vec<egui::Event>,
    mut build: impl FnMut(&mut egui::Ui) -> problems_view::ProblemsOutput,
) -> (egui::FullOutput, problems_view::ProblemsOutput) {
    let mut last = None;
    let mut output = None;
    for pass in 0..2 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            events: if pass == 1 {
                events.clone()
            } else {
                Vec::new()
            },
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            last = Some(build(ui));
        });
        out.textures_delta.clear();
        output = Some(out);
    }
    (output.expect("at least one frame"), last.expect("outcome"))
}

fn assert_inside(output: &egui::FullOutput, size: egui::Vec2) {
    assert!(!output.shapes.is_empty(), "nothing was painted");
    let bounds = Rect::from_min_size(pos2(0.0, 0.0), size);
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

#[test]
fn problems_panel_renders_at_both_sizes() {
    for size in [vec2(1280.0, 720.0), vec2(1000.0, 620.0)] {
        let ctx = context();
        let problems = sample();
        let workspace = PathBuf::from("/ws");
        let (output, outcome) = frame(&ctx, size, Vec::new(), |ui| {
            problems_view::show(ui, &problems, false, Some(&workspace), &DARK)
        });
        assert_inside(&output, size);
        assert!(!outcome.close && !outcome.rerun && outcome.jump.is_none());
    }
}

#[test]
fn empty_and_running_states_render_cleanly() {
    for running in [false, true] {
        let ctx = context();
        let size = vec2(1280.0, 720.0);
        let (output, _) = frame(&ctx, size, Vec::new(), |ui| {
            problems_view::show(ui, &[], running, None, &DARK)
        });
        assert_inside(&output, size);
    }
}

#[test]
fn clicking_a_problem_row_asks_to_jump() {
    let ctx = context();
    let size = vec2(1280.0, 720.0);
    let problems = sample();
    let workspace = PathBuf::from("/ws");
    let row_center = pos2(300.0, 66.0);
    let events = vec![
        egui::Event::PointerMoved(row_center),
        egui::Event::PointerButton {
            pos: row_center,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        egui::Event::PointerButton {
            pos: row_center,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
    ];
    let (_, outcome) = frame(&ctx, size, events, |ui| {
        problems_view::show(ui, &problems, false, Some(&workspace), &DARK)
    });
    assert_eq!(
        outcome.jump,
        Some((PathBuf::from("/ws/src/main.rs"), 12, 5)),
        "clicking the first problem jumps to its file, line and column"
    );
}

#[test]
fn header_controls_request_close_and_rerun() {
    let size = vec2(1280.0, 720.0);
    let problems = sample();
    for (x, expect_close, expect_rerun) in [(1262.0, true, false), (1238.0, false, true)] {
        let ctx = context();
        let at = pos2(x, 15.0);
        let events = vec![
            egui::Event::PointerMoved(at),
            egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let (_, outcome) = frame(&ctx, size, events, |ui| {
            problems_view::show(ui, &problems, false, None, &DARK)
        });
        assert_eq!(outcome.close, expect_close, "close at x={x}");
        assert_eq!(outcome.rerun, expect_rerun, "rerun at x={x}");
    }
}

#[test]
fn badge_renders_and_reports_a_click() {
    let ctx = context();
    let size = vec2(1280.0, 720.0);
    let problems = sample();
    let mut clicked = false;
    let mut output = None;
    for pass in 0..2 {
        let at = pos2(40.0, 10.0);
        let events = if pass == 1 {
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        } else {
            Vec::new()
        };
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            clicked = problems_view::badge(ui, &problems, false, &DARK);
        });
        out.textures_delta.clear();
        output = Some(out);
    }
    assert_inside(&output.expect("frame"), size);
    assert!(clicked, "clicking the badge opens the Problems panel");
}

#[test]
fn badge_renders_checking_state() {
    let ctx = context();
    let size = vec2(400.0, 40.0);
    let mut out = None;
    for _ in 0..2 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            ..Default::default()
        };
        let mut run = ctx.run_ui(input, |ui| {
            let _ = problems_view::badge(ui, &[], true, &DARK);
        });
        run.textures_delta.clear();
        out = Some(run);
    }
    assert_inside(&out.expect("frame"), size);
}
