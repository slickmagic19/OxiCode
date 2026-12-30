//! Multi-root workspaces, recent workspaces, exclude patterns and file
//! association overrides.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use egui::{pos2, vec2, Context, RawInput, Rect};

use oxicode::config::{self, RecentWorkspace, Session, SessionCursor, Settings};
use oxicode::fs_ops;
use oxicode::lang::{self, Lang};
use oxicode::theme::{self, DARK};
use oxicode::ui::explorer::{self, EditorRef, TreeState, TreeStyle};
use oxicode::ui::palette::{self, Command};

fn scratch(tag: &str) -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "oxicode-multiroot-{tag}-{}-{stamp}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create scratch dir");
    dir
}

fn write(root: &Path, rel: &str, body: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent");
    }
    fs::write(path, body).expect("write file");
}

#[test]
fn multi_root_session_round_trip() {
    let base = scratch("session");
    let a = base.join("alpha");
    let b = base.join("beta");
    fs::create_dir_all(&a).unwrap();
    fs::create_dir_all(&b).unwrap();
    write(&a, "src/main.rs", "fn main() {}\n");
    write(&b, "web/index.ts", "export const x = 1;\n");
    let session = Session {
        folder: Some(a.to_string_lossy().to_string()),
        roots: vec![
            a.to_string_lossy().to_string(),
            b.to_string_lossy().to_string(),
        ],
        open_files: vec![
            "src/main.rs".into(),
            "web/index.ts".into(),
            "gone.rs".into(),
        ],
        active_file: Some("web/index.ts".into()),
        cursor: Some(SessionCursor { line: 4, col: 2 }),
        split_open: true,
        split_file: Some("src/main.rs".into()),
        ..Default::default()
    };
    let path = base.join("session.json");
    session.save_to(&path).expect("save session");
    let loaded = Session::load_from(&path).expect("load session");
    assert_eq!(loaded, session);
    assert_eq!(loaded.root_paths(), vec![a.clone(), b.clone()]);
    let existing = loaded.existing_files_in(&loaded.root_paths());
    assert_eq!(
        existing,
        vec![a.join("src/main.rs"), b.join("web/index.ts")]
    );
    // Legacy sessions with only `folder` still restore a single root.
    let legacy: Session = serde_json::from_str(
        &serde_json::json!({
            "folder": a.to_string_lossy(),
            "open_files": ["src/main.rs"],
        })
        .to_string(),
    )
    .unwrap();
    assert_eq!(legacy.root_paths(), vec![a.clone()]);
    assert_eq!(
        legacy.existing_files_in(&[a.clone()]),
        vec![a.join("src/main.rs")]
    );
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn recent_workspace_ordering_and_persistence() {
    let mut settings = Settings::default();
    for tag in ["one", "two", "three"] {
        let mut entry = RecentWorkspace::from_roots(&[PathBuf::from(format!("C:/ws/{tag}"))]);
        entry.open_files = vec![format!("{tag}.rs")];
        settings.remember_workspace(entry);
    }
    let names: Vec<String> = settings
        .recent_workspaces
        .iter()
        .map(|w| w.roots[0].clone())
        .collect();
    assert_eq!(names, vec!["C:/ws/three", "C:/ws/two", "C:/ws/one"]);
    // Re-opening an existing workspace moves it to the front without a duplicate.
    let mut again = RecentWorkspace::from_roots(&[PathBuf::from("C:/ws/one")]);
    again.open_files = vec!["fresh.rs".into()];
    settings.remember_workspace(again);
    let names: Vec<String> = settings
        .recent_workspaces
        .iter()
        .map(|w| w.roots[0].clone())
        .collect();
    assert_eq!(names, vec!["C:/ws/one", "C:/ws/three", "C:/ws/two"]);
    assert_eq!(settings.recent_workspaces[0].open_files, vec!["fresh.rs"]);
    // Stash tabs updates without reordering.
    settings.stash_workspace_tabs(
        &[PathBuf::from("C:/ws/two")],
        vec!["saved.rs".into()],
        Some("saved.rs".into()),
    );
    assert_eq!(settings.recent_workspaces[2].open_files, vec!["saved.rs"]);
    assert_eq!(settings.recent_workspaces[2].roots[0], "C:/ws/two");
    // Capped at ten entries.
    for i in 0..14 {
        settings.remember_workspace(RecentWorkspace::from_roots(&[PathBuf::from(format!(
            "C:/ws/extra-{i}"
        ))]));
    }
    assert_eq!(settings.recent_workspaces.len(), 10);
    assert_eq!(settings.recent_workspaces[0].roots[0], "C:/ws/extra-13");
    // Multi-root display names mention the extra roots.
    let multi =
        RecentWorkspace::from_roots(&[PathBuf::from("C:/ws/app"), PathBuf::from("C:/ws/lib")]);
    assert_eq!(multi.paths().len(), 2);
    assert_eq!(multi.name(), "app (+1)");
    assert!(multi.path_label().contains("C:/ws/lib"));
    // Persisted round-trip and removal.
    let json = serde_json::to_string(&settings).unwrap();
    let mut restored: Settings = serde_json::from_str(&json).unwrap();
    assert_eq!(restored.recent_workspaces.len(), 10);
    restored.remove_recent_workspace(0);
    assert_eq!(restored.recent_workspaces.len(), 9);
    assert_ne!(restored.recent_workspaces[0].roots[0], "C:/ws/extra-13");
}

#[test]
fn exclude_patterns_filter_search_and_index() {
    let base = scratch("excludes");
    let a = base.join("alpha");
    let b = base.join("beta");
    write(&a, "src/main.rs", "let needle = 1;\n");
    write(&a, "src/keep.txt", "needle here\n");
    write(&a, "deps/pkg/index.js", "needle in deps\n");
    write(&a, "assets/app.min.js", "needle minified\n");
    write(&a, "generated/bundle.js", "needle bundled\n");
    write(&b, "lib/util.ts", "export const needle = 2;\n");
    let patterns = vec![
        "deps".to_string(),
        "*.min.js".to_string(),
        "generated/*".to_string(),
    ];
    // Glob and component semantics.
    assert!(fs_ops::is_excluded("deps/pkg/index.js", false, &patterns));
    assert!(fs_ops::is_excluded("assets/app.min.js", false, &patterns));
    assert!(fs_ops::is_excluded("generated", true, &patterns));
    assert!(fs_ops::is_excluded("generated/bundle.js", false, &patterns));
    assert!(fs_ops::is_excluded(
        "node_modules/pkg/index.js",
        false,
        &["node_modules".to_string()]
    ));
    assert!(fs_ops::is_excluded(
        "dist/out.js",
        false,
        &["dist/*".to_string()]
    ));
    assert!(!fs_ops::is_excluded("src/main.rs", false, &patterns));
    // Index over one root hides matching files.
    let files = fs_ops::index_files_with(&a, 10_000, &patterns);
    assert!(files.iter().any(|f| f == "src/main.rs"));
    assert!(files.iter().any(|f| f == "src/keep.txt"));
    assert!(!files.iter().any(|f| f.contains("deps/")));
    assert!(!files.iter().any(|f| f.ends_with("app.min.js")));
    assert!(!files.iter().any(|f| f.starts_with("generated/")));
    // Search across one root with excludes.
    let hits = fs_ops::search_files_in(
        std::slice::from_ref(&a),
        "needle",
        false,
        false,
        false,
        100,
        &patterns,
    );
    let rels: Vec<&str> = hits.iter().map(|h| h.rel.as_str()).collect();
    assert!(rels.contains(&"src/main.rs"), "{rels:?}");
    assert!(rels.contains(&"src/keep.txt"), "{rels:?}");
    assert!(
        !rels
            .iter()
            .any(|r| r.contains("deps/") || r.contains("generated/") || *r == "assets/app.min.js"),
        "{rels:?}"
    );
    assert_eq!(hits.len(), 2);
    // Without excludes the hidden files are found.
    let all = fs_ops::search_files_in(
        std::slice::from_ref(&a),
        "needle",
        false,
        false,
        false,
        100,
        &[],
    );
    assert_eq!(all.len(), 5);
    // Multi-root search includes the second root, labelled by folder name.
    let both = fs_ops::search_files_in(
        &[a.clone(), b.clone()],
        "needle",
        false,
        false,
        false,
        100,
        &patterns,
    );
    let multi_rels: Vec<&str> = both.iter().map(|h| h.rel.as_str()).collect();
    assert!(multi_rels.contains(&"alpha/src/main.rs"), "{multi_rels:?}");
    assert!(multi_rels.contains(&"beta/lib/util.ts"), "{multi_rels:?}");
    assert_eq!(both.len(), 3);
    // Multi-root index keeps first-root entries relative and others absolute.
    let index = fs_ops::index_roots(&[a.clone(), b.clone()], 10_000, &patterns);
    assert!(index.iter().any(|f| f == "src/main.rs"));
    let absolute = b.join("lib/util.ts").to_string_lossy().replace('\\', "/");
    assert!(index.iter().any(|f| f == &absolute), "{index:?}");
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn file_association_override_changes_language() {
    assert_eq!(lang::detect(Path::new("widget.foo")), Lang::Plain);
    let mut map = BTreeMap::new();
    map.insert(".foo".to_string(), "Rust".to_string());
    map.insert("*.bar".to_string(), "Python".to_string());
    map.insert(".bad".to_string(), "Not A Language".to_string());
    config::set_file_associations(&map);
    assert_eq!(lang::detect(Path::new("widget.foo")), Lang::Rust);
    assert_eq!(lang::detect(Path::new("dir/script.bar")), Lang::Python);
    assert_eq!(lang::detect(Path::new("thing.bad")), Lang::Plain);
    // Mapping a known extension overrides the built-in table too.
    let mut override_map = BTreeMap::new();
    override_map.insert(".txt".to_string(), "Markdown".to_string());
    config::set_file_associations(&override_map);
    assert_eq!(lang::detect(Path::new("notes.txt")), Lang::Markdown);
    // Standard detection still works.
    assert_eq!(lang::detect(Path::new("src/main.rs")), Lang::Rust);
    config::set_file_associations(&BTreeMap::new());
    assert_eq!(lang::detect(Path::new("widget.foo")), Lang::Plain);
    assert_eq!(config::normalize_ext("*.FOO"), "foo");
}

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn frame(
    ctx: &Context,
    size: egui::Vec2,
    mut build: impl FnMut(&mut egui::Ui),
) -> egui::FullOutput {
    let mut output = None;
    for _ in 0..2 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| build(ui));
        out.textures_delta.clear();
        output = Some(out);
    }
    output.expect("at least one frame")
}

fn painted_text(output: &egui::FullOutput) -> Vec<String> {
    output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::epaint::Shape::Text(text) => Some(text.galley.text().to_string()),
            _ => None,
        })
        .collect()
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
fn multi_root_explorer_renders_headless() {
    let base = scratch("render");
    let a = base.join("alpha");
    let b = base.join("beta");
    write(&a, "src/main.rs", "fn main() {}\n");
    write(&b, "pkg/util.ts", "export const x = 1;\n");
    let ctx = context();
    let active = a.join("src/main.rs");
    let editors = [EditorRef {
        path: &active,
        name: "main.rs",
        dirty: false,
    }];
    for size in [vec2(1280.0, 720.0), vec2(1000.0, 620.0)] {
        let mut tree = TreeState::default();
        let roots = vec![a.clone(), b.clone()];
        let mut new = None;
        let output = frame(&ctx, size, |ui| {
            let outcome = explorer::show_roots(
                ui,
                &roots,
                &mut tree,
                TreeStyle {
                    theme: &DARK,
                    active: Some(&active),
                    show_editors: true,
                },
                &editors,
                &mut new,
            );
            assert!(outcome.action.is_none());
        });
        assert_inside(&output, size);
        let texts = painted_text(&output);
        assert!(
            texts.iter().any(|t| t.eq_ignore_ascii_case("alpha")),
            "{texts:?}"
        );
        assert!(
            texts.iter().any(|t| t.eq_ignore_ascii_case("beta")),
            "{texts:?}"
        );
        assert!(
            !texts.iter().any(|t| t == "Add Folder"),
            "explorer paints no Add Folder row: {texts:?}"
        );
        assert!(texts.iter().any(|t| t == "src"), "{texts:?}");
        assert!(texts.iter().any(|t| t == "pkg"), "{texts:?}");
    }
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn palette_keeps_add_folder_and_template_manager_commands() {
    let cmds = palette::commands();
    assert!(
        cmds.iter()
            .any(|(label, cmd, _)| *label == "Add Folder to Workspace…"
                && *cmd == Command::AddFolderToWorkspace),
        "palette offers Add Folder to Workspace…"
    );
    assert!(
        cmds.iter()
            .any(|(label, cmd, _)| *label == "Manage Prompt Templates…"
                && *cmd == Command::ManagePromptTemplates),
        "palette offers Manage Prompt Templates…"
    );
}
