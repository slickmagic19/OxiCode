//! Headless render checks for file-type icons in the explorer, open editors,
//! search results and the git changed-file list, at both standard window sizes.

use std::fs;
use std::path::{Path, PathBuf};

use egui::{pos2, vec2, Context, RawInput, Rect};

use oxicode::fs_ops::SearchHit;
use oxicode::git::{GitEntry, GitStatus};
use oxicode::theme::{self, DARK};
use oxicode::ui::explorer::{self, EditorRef, SearchState, TreeState, TreeStyle};
use oxicode::ui::git_view::{self, GitUi};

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

fn scratch_root() -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let root =
        std::env::temp_dir().join(format!("oxicode-file-icons-{}-{stamp}", std::process::id()));
    fs::create_dir_all(root.join("src")).expect("create scratch tree");
    for (name, body) in [
        ("src/main.rs", "fn main() {}\n"),
        ("src/app.ts", "export const x = 1;\n"),
        ("index.html", "<html></html>\n"),
        ("style.css", "body { color: white; }\n"),
        ("Dockerfile", "FROM scratch\n"),
        ("README.md", "# OxiCode\n"),
        (".gitignore", "target/\n"),
        ("data.json", "{}\n"),
        ("unknown.xyz", "?\n"),
    ] {
        fs::write(root.join(name), body).expect("write scratch file");
    }
    root
}

#[test]
fn explorer_tree_and_open_editors_render_at_both_sizes() {
    let root = scratch_root();
    let ctx = context();
    let active = root.join("src/main.rs");
    let editors = [
        EditorRef {
            path: &active,
            name: "main.rs",
            dirty: true,
        },
        EditorRef {
            path: Path::new("web/app.ts"),
            name: "app.ts",
            dirty: false,
        },
    ];
    for size in [vec2(1280.0, 720.0), vec2(1000.0, 620.0)] {
        let mut tree = TreeState::default();
        tree.open.insert(root.join("src"));
        let mut new = None;
        let output = frame(&ctx, size, |ui| {
            let outcome = explorer::show_tree(
                ui,
                &root,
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
    }
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn search_results_render_typed_file_icons() {
    let ctx = context();
    let mut state = SearchState {
        query: "fn".into(),
        searched: true,
        ..Default::default()
    };
    state.results = vec![
        SearchHit {
            path: PathBuf::from("src/main.rs"),
            rel: "src/main.rs".into(),
            line: 1,
            col: 0,
            len: 2,
            text: "fn main() {}".into(),
        },
        SearchHit {
            path: PathBuf::from("web/app.ts"),
            rel: "web/app.ts".into(),
            line: 12,
            col: 4,
            len: 2,
            text: "export const x = 1;".into(),
        },
        SearchHit {
            path: PathBuf::from("Dockerfile"),
            rel: "Dockerfile".into(),
            line: 1,
            col: 0,
            len: 3,
            text: "FROM scratch".into(),
        },
        SearchHit {
            path: PathBuf::from("docs/README.md"),
            rel: "docs/README.md".into(),
            line: 3,
            col: 2,
            len: 2,
            text: "# OxiCode".into(),
        },
        SearchHit {
            path: PathBuf::from("misc/unknown.xyz"),
            rel: "misc/unknown.xyz".into(),
            line: 1,
            col: 0,
            len: 1,
            text: "?".into(),
        },
    ];
    for size in [vec2(1280.0, 720.0), vec2(1000.0, 620.0)] {
        let output = frame(&ctx, size, |ui| {
            let outcome = explorer::show_search(ui, &mut state, Some(Path::new(".")), &DARK);
            assert!(outcome.open.is_none());
            assert!(!outcome.run);
        });
        assert_inside(&output, size);
    }
}

#[test]
fn git_changed_files_render_typed_icons() {
    let ctx = context();
    let mut state = GitUi {
        status: GitStatus {
            branch: "main".into(),
            entries: vec![
                GitEntry {
                    path: "src/main.rs".into(),
                    index: ' ',
                    work: 'M',
                },
                GitEntry {
                    path: "web/app.ts".into(),
                    index: ' ',
                    work: 'M',
                },
                GitEntry {
                    path: "docs/README.md".into(),
                    index: ' ',
                    work: '?',
                },
                GitEntry {
                    path: "assets/logo.png".into(),
                    index: 'A',
                    work: ' ',
                },
                GitEntry {
                    path: "misc/unknown.xyz".into(),
                    index: ' ',
                    work: '?',
                },
            ],
            repo: true,
            error: None,
        },
        ..Default::default()
    };
    for size in [vec2(1280.0, 720.0), vec2(1000.0, 620.0)] {
        let output = frame(&ctx, size, |ui| {
            let outcome = git_view::show(ui, &mut state, &DARK);
            assert!(!outcome.refresh && !outcome.commit);
        });
        assert_inside(&output, size);
    }
}
