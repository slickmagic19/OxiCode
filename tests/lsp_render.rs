//! Headless render checks for the LSP popups (hover, signature help, quick
//! fixes, rename preview) and the Problems panel's LSP source tag.

use egui::{pos2, vec2, Context, Event, FullOutput, Key, Modifiers, RawInput, Rect};
use oxicode::diagnostics::{Diagnostic, Severity};
use oxicode::lsp::{
    changed_lines, show_hover, show_quick_fix, show_rename_preview, show_signature, CodeAction,
    FilePreview, HoverUi, QuickFixAction, QuickFixUi, RenamePreviewAction, RenamePreviewUi,
    SignatureHelp, SignatureInfo, SignatureUi,
};
use oxicode::theme::{self, DARK};
use oxicode::ui::problems_view;
use std::path::PathBuf;

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn frame<R>(
    ctx: &Context,
    size: egui::Vec2,
    events: Vec<Event>,
    mut build: impl FnMut() -> R,
) -> (FullOutput, R) {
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
        let mut out = ctx.run_ui(input, |_ui| {
            last = Some(build());
        });
        out.textures_delta.clear();
        output = Some(out);
    }
    (output.expect("frames"), last.expect("result"))
}

fn assert_inside(output: &FullOutput, size: egui::Vec2) {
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

fn texts(output: &FullOutput) -> Vec<String> {
    output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::epaint::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect()
}

fn sizes() -> [egui::Vec2; 2] {
    [vec2(1280.0, 720.0), vec2(1000.0, 620.0)]
}

fn key_event(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

fn hover() -> HoverUi {
    HoverUi {
        title: "Hover · greet".into(),
        text: "```rust\nfn greet() -> &'static str\n```\n\nGreets the person.".into(),
        anchor: pos2(240.0, 180.0),
    }
}

fn signature() -> SignatureUi {
    SignatureUi {
        title: "greet".into(),
        help: SignatureHelp {
            signatures: vec![SignatureInfo {
                label: "fn greet(name: &str) -> String".into(),
                documentation: Some("Greets the person by name.".into()),
                parameters: vec!["name: &str".into()],
            }],
            active_signature: 0,
            active_parameter: 0,
        },
        anchor: pos2(240.0, 180.0),
    }
}

fn quick_fix() -> QuickFixUi {
    QuickFixUi {
        actions: vec![
            CodeAction {
                title: "Import `std::fmt`".into(),
                kind: Some("quickfix".into()),
                preferred: true,
                edit: None,
            },
            CodeAction {
                title: "Add semicolon".into(),
                kind: Some("quickfix".into()),
                preferred: false,
                edit: None,
            },
        ],
        selected: 0,
        anchor: pos2(240.0, 180.0),
    }
}

fn rename_preview() -> RenamePreviewUi {
    let old = "fn greet() {\n    bad();\n    greet();\n}\n".to_string();
    let new = "fn hello() {\n    bad();\n    hello();\n}\n".to_string();
    RenamePreviewUi {
        word: "greet".into(),
        new_name: "hello".into(),
        files: vec![FilePreview {
            path: PathBuf::from("C:/ws/src/main.rs"),
            rel: "src/main.rs".into(),
            edits: 2,
            changes: changed_lines(&old, &new),
            old,
            new,
        }],
        from_lsp: true,
    }
}

#[test]
fn hover_popup_renders_at_both_sizes() {
    for size in sizes() {
        let ctx = context();
        let popup = hover();
        let (output, dismissed) = frame(&ctx, size, Vec::new(), || show_hover(&ctx, &popup, &DARK));
        assert!(!dismissed);
        assert_inside(&output, size);
        let painted = texts(&output);
        assert!(painted.iter().any(|t| t.contains("Greets the person.")));
        assert!(painted.iter().any(|t| t.contains("Hover · greet")));
    }
}

#[test]
fn hover_popup_dismisses_on_escape() {
    let ctx = context();
    let popup = hover();
    let size = vec2(1280.0, 720.0);
    let (_, dismissed) = frame(&ctx, size, vec![key_event(Key::Escape)], || {
        show_hover(&ctx, &popup, &DARK)
    });
    assert!(dismissed);
}

#[test]
fn signature_popup_renders_at_both_sizes() {
    for size in sizes() {
        let ctx = context();
        let popup = signature();
        let (output, dismissed) = frame(&ctx, size, Vec::new(), || {
            show_signature(&ctx, &popup, &DARK)
        });
        assert!(!dismissed);
        assert_inside(&output, size);
        let painted = texts(&output);
        assert!(painted.iter().any(|t| t.contains("fn greet(name: &str)")));
        assert!(painted
            .iter()
            .any(|t| t.contains("Greets the person by name.")));
    }
}

#[test]
fn quick_fix_popup_renders_and_picks_the_selected_action() {
    for size in sizes() {
        let ctx = context();
        let mut state = quick_fix();
        let (output, action) = frame(&ctx, size, Vec::new(), || {
            show_quick_fix(&ctx, &mut state, &DARK)
        });
        assert_eq!(action, QuickFixAction::None);
        assert_inside(&output, size);
        let painted = texts(&output);
        assert!(painted.iter().any(|t| t.contains("Quick Fixes")));
        assert!(painted.iter().any(|t| t.contains("Import `std::fmt`")));
        assert!(painted.iter().any(|t| t.contains("preferred")));
    }
    let ctx = context();
    let mut state = quick_fix();
    let (_, action) = frame(
        &ctx,
        vec2(1280.0, 720.0),
        vec![key_event(Key::ArrowDown), key_event(Key::Enter)],
        || show_quick_fix(&ctx, &mut state, &DARK),
    );
    assert_eq!(action, QuickFixAction::Pick(1));
}

#[test]
fn empty_quick_fix_popup_says_there_are_none() {
    let ctx = context();
    let mut state = QuickFixUi {
        actions: Vec::new(),
        selected: 0,
        anchor: pos2(200.0, 160.0),
    };
    let size = vec2(1280.0, 720.0);
    let (output, action) = frame(&ctx, size, Vec::new(), || {
        show_quick_fix(&ctx, &mut state, &DARK)
    });
    assert_eq!(action, QuickFixAction::None);
    assert_inside(&output, size);
    assert!(texts(&output)
        .iter()
        .any(|t| t.contains("No quick fixes for this line")));
}

#[test]
fn rename_preview_renders_files_and_changed_lines() {
    for size in sizes() {
        let ctx = context();
        let preview = rename_preview();
        let (output, action) = frame(&ctx, size, Vec::new(), || {
            show_rename_preview(&ctx, &preview, &DARK)
        });
        assert_eq!(action, RenamePreviewAction::None);
        assert_inside(&output, size);
        let painted = texts(&output);
        assert!(painted
            .iter()
            .any(|t| t.contains("Rename 'greet' to 'hello'")));
        assert!(painted.iter().any(|t| t.contains("src/main.rs")));
        assert!(painted.iter().any(|t| t.contains("- fn greet() {")));
        assert!(painted.iter().any(|t| t.contains("+ fn hello() {")));
        assert!(painted.iter().any(|t| t.contains("Apply Rename")));
    }
    let ctx = context();
    let preview = rename_preview();
    let (_, applied) = frame(
        &ctx,
        vec2(1280.0, 720.0),
        vec![key_event(Key::Enter)],
        || show_rename_preview(&ctx, &preview, &DARK),
    );
    assert_eq!(applied, RenamePreviewAction::Apply);
    let ctx = context();
    let preview = rename_preview();
    let (_, cancelled) = frame(
        &ctx,
        vec2(1280.0, 720.0),
        vec![key_event(Key::Escape)],
        || show_rename_preview(&ctx, &preview, &DARK),
    );
    assert_eq!(cancelled, RenamePreviewAction::Cancel);
}

#[test]
fn problems_panel_shows_lsp_source_tag() {
    let ctx = context();
    let size = vec2(1280.0, 720.0);
    let workspace = PathBuf::from("/ws");
    let problems = vec![
        Diagnostic {
            path: PathBuf::from("/ws/src/main.rs"),
            line: 2,
            col: 5,
            severity: Severity::Error,
            message: "stub: unknown function `bad`".into(),
            source: Some("LSP".into()),
        },
        Diagnostic {
            path: PathBuf::from("/ws/src/main.rs"),
            line: 9,
            col: 1,
            severity: Severity::Warning,
            message: "unused import".into(),
            source: None,
        },
    ];
    let mut output = None;
    let mut outcome = None;
    for _ in 0..2 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            outcome = Some(problems_view::show(
                ui,
                &problems,
                false,
                Some(&workspace),
                &DARK,
            ));
        });
        out.textures_delta.clear();
        output = Some(out);
    }
    let output = output.expect("frames");
    let outcome = outcome.expect("panel rendered");
    assert!(!outcome.close);
    assert_inside(&output, size);
    let painted = texts(&output);
    assert!(painted.iter().any(|t| t == "LSP"));
    assert!(painted.iter().any(|t| t.contains("stub: unknown function")));
    assert!(painted.iter().any(|t| t.contains("unused import")));
}
