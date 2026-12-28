//! Headless checks for the tab/file workflow seam: MRU tab order, the
//! Ctrl+Tab switcher popup, recent files in quick open, split-edge drop
//! zones and the Explorer comparison window.

use egui::{pos2, vec2, Context, FullOutput, RawInput, Rect};
use oxicode::config::Settings;
use oxicode::theme::{self, DARK};
use oxicode::ui::diff_view::{self, CompareState, RowKind};
use oxicode::ui::palette::{self, SplitSide, SwitcherState};

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn collect_texts(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
    match shape {
        egui::epaint::Shape::Text(t) => out.push(t.galley.text().to_string()),
        egui::epaint::Shape::Vec(items) => {
            for item in items {
                collect_texts(item, out);
            }
        }
        _ => {}
    }
}

fn painted_texts(output: &FullOutput) -> Vec<String> {
    let mut out = Vec::new();
    for shape in &output.shapes {
        collect_texts(&shape.shape, &mut out);
    }
    out
}

fn assert_inside(output: &FullOutput, size: egui::Vec2, label: &str) {
    assert!(!output.shapes.is_empty(), "nothing was painted at {label}");
    let bounds = Rect::from_min_size(pos2(0.0, 0.0), size);
    for shape in &output.shapes {
        let painted = shape.shape.visual_bounding_rect();
        let visible = painted.intersect(shape.clip_rect);
        if !visible.is_positive() {
            continue;
        }
        assert!(
            bounds.expand(8.0).contains_rect(visible),
            "shape painted outside the window at {label}: {visible:?} not in {bounds:?}"
        );
    }
}

#[test]
fn mru_order_puts_recent_tabs_first_then_unvisited_ones() {
    let open: Vec<String> = ["a.rs", "b.rs", "c.rs"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let mru: Vec<String> = ["c.rs", "a.rs", "gone.rs", "a.rs"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let order: Vec<String> = palette::mru_order(&open, &mru);
    let expected: Vec<String> = ["c.rs", "a.rs", "b.rs"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(order, expected);
}

#[test]
fn recent_files_stay_most_recent_first_and_dedup() {
    let mut settings = Settings::default();
    settings.remember_file("src/a.rs");
    settings.remember_file("src/b.rs");
    settings.remember_file("src/a.rs");
    assert_eq!(settings.recent_files, vec!["src/a.rs", "src/b.rs"]);
    for i in 0..30 {
        settings.remember_file(&format!("f{i}.rs"));
    }
    assert_eq!(settings.recent_files.len(), 20);
    assert_eq!(settings.recent_files[0], "f29.rs");
    assert!(!settings.recent_files.contains(&"src/a.rs".to_string()));
}

#[test]
fn empty_quick_open_lists_recent_files_before_folder_contents() {
    let files: Vec<String> = ["src/a.rs", "src/b.rs", "README.md", "src/c.rs"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let recent: Vec<String> = ["src/c.rs", "README.md", "deleted.rs"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let hits = palette::file_hits(&files, &recent, "");
    let order: Vec<&str> = hits.iter().map(|h| h.path.as_str()).collect();
    assert_eq!(order, ["src/c.rs", "README.md", "src/a.rs", "src/b.rs"]);
    assert!(hits[0].recent && hits[1].recent);
    assert!(!hits[2].recent && !hits[3].recent);
    assert!(hits.iter().all(|h| h.path != "deleted.rs"));

    // A query still ranks matches and gives recents a boost.
    let queried = palette::file_hits(&files, &["src/c.rs".to_string()], "c");
    assert_eq!(queried[0].path, "src/c.rs");
    assert!(queried[0].recent);
}

#[test]
fn ctrl_tab_switcher_renders_headless_at_both_sizes() {
    for (label, size) in [
        ("1280x720", vec2(1280.0, 720.0)),
        ("1000x620", vec2(1000.0, 620.0)),
    ] {
        let ctx = context();
        let state = SwitcherState {
            open: true,
            order: vec![
                "src/app.rs".to_string(),
                "src/main.rs".to_string(),
                "README.md".to_string(),
            ],
            selected: 1,
        };
        let mut out = None;
        for _ in 0..3 {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
                focused: true,
                ..Default::default()
            };
            let mut frame = ctx.run_ui(input, |ui| {
                palette::show_switcher(ui.ctx(), &state, &DARK);
            });
            frame.textures_delta.clear();
            out = Some(frame);
        }
        let out = out.unwrap();
        let texts = painted_texts(&out);
        assert!(
            texts.iter().any(|t| t == "app.rs"),
            "missing app.rs at {label}: {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t == "main.rs"),
            "missing main.rs at {label}: {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t == "README.md"),
            "missing README.md at {label}: {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t == "src"),
            "missing relative dir at {label}: {texts:?}"
        );
        assert_inside(&out, size, label);
    }
}

#[test]
fn split_zone_maps_editor_edges_and_ignores_the_middle() {
    let pane = Rect::from_min_max(pos2(100.0, 50.0), pos2(900.0, 650.0));
    assert_eq!(
        palette::split_zone(pane, 34.0, pos2(140.0, 300.0)),
        Some(SplitSide::Left)
    );
    assert_eq!(
        palette::split_zone(pane, 34.0, pos2(860.0, 300.0)),
        Some(SplitSide::Right)
    );
    assert_eq!(palette::split_zone(pane, 34.0, pos2(500.0, 300.0)), None);
    // Over the tab strip is not a drop zone.
    assert_eq!(palette::split_zone(pane, 34.0, pos2(140.0, 60.0)), None);
    // Outside the pane is not a drop zone.
    assert_eq!(palette::split_zone(pane, 34.0, pos2(40.0, 300.0)), None);
}

#[test]
fn comparison_diff_rows_classify_changes() {
    let rows = diff_view::diff_rows("one\ntwo\nthree\n", "one\nTWO\nthree\nfour\n");
    assert_eq!(rows[0].kind, RowKind::Equal);
    assert_eq!(rows[1].kind, RowKind::Replace);
    assert_eq!(rows[1].left, Some((2, "two".to_string())));
    assert_eq!(rows[1].right, Some((2, "TWO".to_string())));
    assert_eq!(rows[2].kind, RowKind::Equal);
    assert_eq!(rows[3].kind, RowKind::Insert);
    let state = CompareState::build("a.txt", "b.txt", "one\ntwo\nthree\n", "one\nTWO\nthree\nfour\n");
    assert_eq!(state.additions, 2);
    assert_eq!(state.removals, 1);
}

#[test]
fn compare_window_renders_headless_at_both_sizes() {
    for (label, size) in [
        ("1280x720", vec2(1280.0, 720.0)),
        ("1000x620", vec2(1000.0, 620.0)),
    ] {
        let ctx = context();
        let mut state = CompareState::build(
            "src/a.rs",
            "src/b.rs",
            "fn a() {}\nlet x = 1;\n",
            "fn a() {}\nlet x = 2;\nlet y = 3;\n",
        );
        let mut out = None;
        for _ in 0..3 {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
                focused: true,
                ..Default::default()
            };
            let mut frame = ctx.run_ui(input, |ui| {
                diff_view::show(ui.ctx(), &mut state, &DARK);
            });
            frame.textures_delta.clear();
            out = Some(frame);
        }
        let out = out.unwrap();
        let texts = painted_texts(&out);
        assert!(
            texts.iter().any(|t| t.contains("src/a.rs")),
            "missing title at {label}: {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t == "Line-level diff · Esc closes"),
            "missing footer at {label}: {texts:?}"
        );
        assert_inside(&out, size, label);
    }
}
