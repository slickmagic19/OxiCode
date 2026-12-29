//! Headless render checks for the hunk-aware diff viewer, the merge-conflict
//! strip and the inline blame annotation at both standard window sizes.

use std::path::{Path, PathBuf};
use std::process::Command;

use egui::{pos2, Context, RawInput, Rect};

use oxicode::editor::Buffer;
use oxicode::git::{self, BlameLine};
use oxicode::theme::{self, DARK};
use oxicode::ui::editor_view::{self, EditorStyle, OpenFile};
use oxicode::ui::git_view::{self, DiffUi};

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

fn sizes() -> [egui::Vec2; 2] {
    [egui::vec2(1280.0, 720.0), egui::vec2(1000.0, 620.0)]
}

fn git_cli(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_MERGE_AUTOEDIT", "no")
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn temp_repo(tag: &str) -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "oxicode-depth-render-{tag}-{}-{stamp}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create temp repo");
    git_cli(&dir, &["init", "-b", "main"]);
    git_cli(&dir, &["config", "user.name", "Test User"]);
    git_cli(&dir, &["config", "user.email", "test@example.com"]);
    git_cli(&dir, &["config", "commit.gpgsign", "false"]);
    git_cli(&dir, &["config", "core.autocrlf", "false"]);
    dir
}

fn commit_file(dir: &Path, name: &str, body: &str, message: &str) {
    std::fs::write(dir.join(name), body).expect("write file");
    git_cli(dir, &["add", "-A"]);
    git_cli(dir, &["commit", "-m", message]);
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

#[test]
fn diff_modal_renders_hunk_actions_at_both_sizes() {
    let dir = temp_repo("diffmodal");
    let base: String = (1..=24).map(|n| format!("line {n}\n")).collect();
    commit_file(&dir, "big.txt", &base, "Initial commit");
    commit_file(&dir, "other.txt", &base, "Initial commit");
    let changed: String = (1..=24)
        .map(|n| match n {
            2 => "line 2 changed\n".to_string(),
            22 => "line 22 changed\n".to_string(),
            _ => format!("line {n}\n"),
        })
        .collect();
    std::fs::write(dir.join("big.txt"), &changed).unwrap();
    let staged_text: String = (1..=24)
        .map(|n| match n {
            12 => "line 12 staged\n".to_string(),
            _ => format!("line {n}\n"),
        })
        .collect();
    std::fs::write(dir.join("other.txt"), &staged_text).unwrap();
    git_cli(&dir, &["add", "other.txt"]);

    let ctx = context();
    let mut state = DiffUi::default();
    let mut diff_view = Some((
        "big.txt".to_string(),
        git::combined_diff(&dir, "big.txt").unwrap(),
    ));
    for size in sizes() {
        let output = frame(&ctx, size, |ui| {
            let out = git_view::diff_modal(&ctx, &mut diff_view, &mut state, Some(&dir), &DARK);
            assert!(!out.close);
            let _ = ui;
        });
        assert_inside(&output, size);
    }
    assert_eq!(state.unstaged.hunks.len(), 2);
    assert!(state.staged.hunks.is_empty());

    // Pending revert shows the inline confirmation row.
    state.pending_revert = Some((false, 0));
    for size in sizes() {
        let output = frame(&ctx, size, |_ui| {
            let _ = git_view::diff_modal(&ctx, &mut diff_view, &mut state, Some(&dir), &DARK);
        });
        assert_inside(&output, size);
    }

    // A staged file shows the Unstage Hunk action.
    let mut staged_view = Some((
        "other.txt".to_string(),
        git::combined_diff(&dir, "other.txt").unwrap(),
    ));
    let mut staged_state = DiffUi::default();
    for size in sizes() {
        let output = frame(&ctx, size, |_ui| {
            let out =
                git_view::diff_modal(&ctx, &mut staged_view, &mut staged_state, Some(&dir), &DARK);
            assert!(!out.close);
        });
        assert_inside(&output, size);
    }
    assert_eq!(staged_state.staged.hunks.len(), 1);
    assert!(staged_state.unstaged.hunks.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn diff_modal_renders_binary_and_untracked_messages() {
    let dir = temp_repo("diffedges");
    commit_file(&dir, "base.txt", "one\n", "Initial commit");
    std::fs::write(dir.join("blob.bin"), [0u8, 1, 2, 3, 0, 255]).unwrap();
    std::fs::write(dir.join("fresh.txt"), "alpha\nbeta\n").unwrap();
    let ctx = context();

    let mut state = DiffUi::default();
    let mut view = Some(("blob.bin".to_string(), String::new()));
    for size in sizes() {
        let output = frame(&ctx, size, |_ui| {
            let _ = git_view::diff_modal(&ctx, &mut view, &mut state, Some(&dir), &DARK);
        });
        assert_inside(&output, size);
    }
    assert!(state.unstaged.binary);

    let mut state = DiffUi::default();
    let mut view = Some(("fresh.txt".to_string(), String::new()));
    for size in sizes() {
        let output = frame(&ctx, size, |_ui| {
            let _ = git_view::diff_modal(&ctx, &mut view, &mut state, Some(&dir), &DARK);
        });
        assert_inside(&output, size);
    }
    assert_eq!(state.unstaged.hunks.len(), 1);
    assert!(state.unstaged.hunks[0].targets_new_file());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn conflict_strip_and_editor_render_at_both_sizes() {
    let text = "fn main() {\n\
<<<<<<< HEAD\n\
    println!(\"ours\");\n\
=======\n\
    println!(\"theirs\");\n\
>>>>>>> feature\n\
}\n";
    let ctx = context();
    for size in sizes() {
        let mut file = OpenFile::new(Buffer::from_text(Some(PathBuf::from("conflict.rs")), text));
        let output = frame(&ctx, size, |ui| {
            editor_view::conflict_strip(ui, &mut file, &DARK);
            let out = editor_view::show(ui, &mut file, &DARK, &editor_style());
            assert!(!out.save);
        });
        assert_inside(&output, size);
        assert_eq!(file.view.conflict_count(&file.buffer), 1);
    }

    // No conflict markers means no strip at all.
    let mut clean = OpenFile::new(Buffer::from_text(
        Some(PathBuf::from("clean.rs")),
        "fn main() {}\n",
    ));
    let size = egui::vec2(1280.0, 720.0);
    let output = frame(&ctx, size, |ui| {
        editor_view::conflict_strip(ui, &mut clean, &DARK);
        assert_eq!(clean.view.conflict_count(&clean.buffer), 0);
        let (rect, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 4.0), egui::Sense::hover());
        ui.painter().rect_filled(rect, 0.0, DARK.panel);
    });
    assert_inside(&output, size);
}

#[test]
fn blame_annotation_renders_inside_the_status_strip() {
    let ctx = context();
    let blame = BlameLine {
        hash: "a1b2c3d4e5f6".to_string(),
        author: "Ada Lovelace".to_string(),
        when: "2 days ago".to_string(),
        subject: "Add hunk staging to the Git diff viewer".to_string(),
        line: 12,
        uncommitted: false,
    };
    for size in sizes() {
        let output = frame(&ctx, size, |ui| {
            egui::Panel::bottom("test-status")
                .exact_size(28.0)
                .show(ui, |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.add_space(12.0);
                        ui.label("src/git.rs");
                        editor_view::blame_label(ui, &blame, &DARK);
                    });
                });
        });
        assert_inside(&output, size);
    }
}
