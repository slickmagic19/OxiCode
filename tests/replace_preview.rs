//! Headless checks for the project-wide replace UI: revealing the replacement
//! input, showing a confirmation preview with counts and samples, and only
//! replacing after the person confirms it.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use egui::{pos2, vec2, Context, Event, FullOutput, PointerButton, RawInput, Rect};
use oxicode::fs_ops::{self, ReplaceOptions, SearchHit};
use oxicode::theme::{self, DARK};
use oxicode::ui::explorer::{self, SearchState};

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn workspace(tag: &str) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("oxicode-replace-ui-{tag}-{stamp}"));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    dir
}

struct Run {
    outcome: explorer::SearchOutcome,
    output: FullOutput,
}

fn run(
    ctx: &Context,
    state: &mut SearchState,
    root: &Path,
    size: egui::Vec2,
    events: Vec<Event>,
) -> Run {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
        events,
        ..Default::default()
    };
    let mut outcome = None;
    let mut output = ctx.run_ui(input, |ui| {
        outcome = Some(explorer::show_search(ui, state, Some(root), &DARK));
    });
    output.textures_delta.clear();
    Run {
        outcome: outcome.expect("show_search ran"),
        output,
    }
}

fn text_rects(output: &FullOutput) -> Vec<(String, Rect)> {
    output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::epaint::Shape::Text(t) => Some((
                t.galley.text().to_string(),
                Rect::from_min_size(t.pos, t.galley.size()),
            )),
            _ => None,
        })
        .collect()
}

fn find_exact(output: &FullOutput, text: &str) -> Option<Rect> {
    text_rects(output)
        .into_iter()
        .find(|(label, _)| label == text)
        .map(|(_, rect)| rect)
}

fn find_containing(output: &FullOutput, needle: &str) -> Option<Rect> {
    text_rects(output)
        .into_iter()
        .find(|(label, _)| label.contains(needle))
        .map(|(_, rect)| rect)
}

fn click(
    ctx: &Context,
    state: &mut SearchState,
    root: &Path,
    target: &str,
) -> explorer::SearchOutcome {
    let size = vec2(280.0, 620.0);
    let _ = run(ctx, state, root, size, vec![]);
    let first = run(ctx, state, root, size, vec![]).output;
    let hit = find_exact(&first, target)
        .unwrap_or_else(|| panic!("`{target}` control was not drawn"))
        .center();
    let press = Event::PointerButton {
        pos: hit,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    };
    let _ = run(
        ctx,
        state,
        root,
        size,
        vec![Event::PointerMoved(hit), press],
    );
    let release = Event::PointerButton {
        pos: hit,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    };
    run(ctx, state, root, size, vec![release]).outcome
}

fn hits(root: &Path) -> Vec<SearchHit> {
    vec![
        SearchHit {
            path: root.join("src/main.rs"),
            rel: "src/main.rs".into(),
            line: 1,
            col: 4,
            len: 5,
            text: "let alpha = 1;".into(),
        },
        SearchHit {
            path: root.join("notes.txt"),
            rel: "notes.txt".into(),
            line: 1,
            col: 0,
            len: 5,
            text: "alpha one".into(),
        },
    ]
}

fn state_for(root: &Path) -> SearchState {
    SearchState {
        query: "alpha".into(),
        replacement: "beta".into(),
        searched: true,
        results: hits(root),
        ..Default::default()
    }
}

#[test]
fn replace_ui_previews_then_confirms_before_writing() {
    let ctx = context();
    let root = workspace("flow");
    std::fs::write(root.join("src/main.rs"), "let alpha = 1;\nlet alpha = 2;\n").unwrap();
    std::fs::write(
        root.join("notes.txt"),
        "alpha one\nalpha two\nalpha three\n",
    )
    .unwrap();
    let mut state = state_for(&root);

    // The replacement input is hidden until the replace toggle is pressed.
    assert!(!state.replace_open);
    let _ = click(&ctx, &mut state, &root, "Replace");
    assert!(state.replace_open, "Replace toggle reveals replace mode");
    let size = vec2(280.0, 620.0);
    let shown = run(&ctx, &mut state, &root, size, vec![]).output;
    assert!(
        find_exact(&shown, "Replace All").is_some(),
        "Replace All appears in replace mode"
    );

    // Replace All asks for a preview; nothing is written yet.
    let outcome = click(&ctx, &mut state, &root, "Replace All");
    assert!(outcome.preview, "Replace All requests a preview");
    assert!(!outcome.apply);
    let preview = fs_ops::preview_replace(
        &root,
        &state.query,
        &state.replacement,
        ReplaceOptions::default(),
    );
    assert_eq!(preview.files.len(), 2);
    assert_eq!(preview.replacements, 5);
    state.preview = Some(preview);

    let _ = run(&ctx, &mut state, &root, size, vec![]);
    let framed = run(&ctx, &mut state, &root, size, vec![]).output;
    assert!(
        find_exact(&framed, "5 replacements in 2 files").is_some(),
        "preview shows the file and replacement count"
    );
    assert!(
        find_containing(&framed, "- let alpha = 1;").is_some(),
        "preview shows an old line sample"
    );
    assert!(
        find_containing(&framed, "+ let beta = 1;").is_some(),
        "preview shows the new line sample"
    );
    assert!(
        find_exact(&framed, "Confirm Replace").is_some(),
        "preview offers an explicit confirm step"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("notes.txt")).unwrap(),
        "alpha one\nalpha two\nalpha three\n",
        "preview must not write anything"
    );

    // Confirming emits apply; the engine is what actually replaces.
    let outcome = click(&ctx, &mut state, &root, "Confirm Replace");
    assert!(outcome.apply, "Confirm Replace requests apply");
    let report = fs_ops::replace_in_files(
        &root,
        &state.query,
        &state.replacement,
        ReplaceOptions::default(),
    );
    assert_eq!(report.files_changed, 2);
    assert_eq!(report.replacements, 5);
    assert_eq!(
        std::fs::read_to_string(root.join("src/main.rs")).unwrap(),
        "let beta = 1;\nlet beta = 2;\n"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("notes.txt")).unwrap(),
        "beta one\nbeta two\nbeta three\n"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn replace_ui_cancel_drops_the_preview_without_writing() {
    let ctx = context();
    let root = workspace("cancel");
    std::fs::write(root.join("notes.txt"), "alpha\n").unwrap();
    let mut state = state_for(&root);
    state.replace_open = true;
    state.preview = Some(fs_ops::preview_replace(
        &root,
        &state.query,
        &state.replacement,
        ReplaceOptions::default(),
    ));
    let size = vec2(280.0, 620.0);
    let _ = run(&ctx, &mut state, &root, size, vec![]);
    let outcome = click(&ctx, &mut state, &root, "Cancel");
    assert!(!outcome.apply);
    assert!(state.preview.is_none(), "Cancel closes the preview panel");
    assert_eq!(
        std::fs::read_to_string(root.join("notes.txt")).unwrap(),
        "alpha\n"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn replace_preview_fits_the_sidebar_at_both_window_sizes() {
    let ctx = context();
    let root = workspace("fit");
    std::fs::write(root.join("notes.txt"), "alpha\n").unwrap();
    for (size, sidebar_w) in [(vec2(1280.0, 720.0), 260.0), (vec2(1000.0, 620.0), 252.0)] {
        let mut state = state_for(&root);
        state.replace_open = true;
        state.preview = Some(fs_ops::preview_replace(
            &root,
            &state.query,
            &state.replacement,
            ReplaceOptions::default(),
        ));
        let area = vec2(sidebar_w, size.y - 80.0);
        let _ = run(&ctx, &mut state, &root, area, vec![]);
        let output = run(&ctx, &mut state, &root, area, vec![]).output;
        let bounds = Rect::from_min_size(pos2(0.0, 0.0), area);
        for shape in &output.shapes {
            let paint = shape.shape.visual_bounding_rect();
            let visible = paint.intersect(shape.clip_rect);
            if !visible.is_positive() {
                continue;
            }
            assert!(
                bounds.expand(6.0).contains_rect(visible),
                "replace preview painted outside the sidebar: {visible:?} not in {bounds:?}"
            );
        }
        assert!(find_exact(&output, "Confirm Replace").is_some());
        assert!(find_exact(&output, "Replace All").is_some());
    }
    std::fs::remove_dir_all(&root).unwrap();
}
