//! AI commit messages and the Push & Open PR flow: pure prompt/parse helpers,
//! `gh` argument builders and output parsing with an injected runner, a stub
//! AI assistant driving the panel state, temp-repo diff gathering, and
//! headless renders of the commit box and PR dialog at both window sizes.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use egui::{pos2, Context, RawInput, Rect};

use oxicode::git::{
    build_commit_prompt, build_pr_prompt, clean_commit_message, fallback_pr_draft,
    friendly_gh_error, gh_pr_create_args, gh_pr_create_with, gh_pr_for_branch_with,
    gh_pr_view_args, gh_pr_web_args, humanize_branch, parse_gh_pr_json, parse_pr_draft,
    parse_pr_url, pr_base_default, truncate_for_prompt, GhPrInfo, PrDraft,
};
use oxicode::theme::{self, DARK};
use oxicode::ui::git_view::{self, AiState, Assistant, GitUi, KiloAssistant, PrDialog};
use oxicode::ui::palette;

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

fn sample_diff() -> String {
    "diff --git a/src/hello.rs b/src/hello.rs\n\
index 1111111..2222222 100644\n\
--- a/src/hello.rs\n\
+++ b/src/hello.rs\n\
@@ -1,3 +1,5 @@\n\
 fn main() {\n\
-    println!(\"hi\");\n\
+    let name = \"world\";\n\
+    println!(\"hi {name}\");\n\
 }\n"
    .to_string()
}

#[test]
fn truncate_for_prompt_keeps_budget_and_marks_cut() {
    let small = "a\nb\n";
    assert_eq!(truncate_for_prompt(small, 100), small);
    let big: String = (0..500)
        .map(|i| format!("line {i} of the diff\n"))
        .collect();
    let cut = truncate_for_prompt(&big, 200);
    assert!(cut.chars().count() < 400, "{}", cut.chars().count());
    assert!(cut.contains("of 500 diff lines shown"), "{cut}");
    assert!(cut.lines().count() < 20);
    assert!(cut.starts_with("line 0 of the diff"));
}

#[test]
fn commit_prompt_has_branch_files_rules_and_budget() {
    let files = vec!["M src/hello.rs".to_string()];
    let prompt = build_commit_prompt("feature/ai-commit", &files, &sample_diff());
    assert!(prompt.contains("feature/ai-commit"));
    assert!(prompt.contains("M src/hello.rs"));
    assert!(prompt.contains("conventional commit"));
    assert!(prompt.contains("+    let name = \"world\";"));
    assert!(prompt.contains("no markdown fences"));

    let huge: String = (0..4000)
        .map(|i| format!("+ changed line {i} with some padding text\n"))
        .collect();
    let prompt = build_commit_prompt("main", &[], &huge);
    assert!(prompt.len() < 14_000, "prompt was {} bytes", prompt.len());
    assert!(prompt.contains("truncated to fit the prompt"));
}

#[test]
fn clean_commit_message_strips_fences_labels_and_quotes() {
    let raw = "```\nCommit message:\n\"feat(git): add AI commit message generator\"\n\n\nAdds a Generate Commit Message button.\n\n\nIt fills the message box for review.\n```\n";
    let cleaned = clean_commit_message(raw);
    assert_eq!(
        cleaned,
        "feat(git): add AI commit message generator\n\nAdds a Generate Commit Message button.\n\nIt fills the message box for review."
    );
    assert_eq!(
        clean_commit_message("  fix: handle empty diffs  \n"),
        "fix: handle empty diffs"
    );
    assert_eq!(
        clean_commit_message("**Here is the commit message:**\n\nchore: tidy\n\nBody line."),
        "chore: tidy\n\nBody line."
    );
    assert_eq!(clean_commit_message("```\n```"), "");
}

#[test]
fn parse_pr_draft_handles_labeled_and_plain_replies() {
    let labeled = "TITLE: Add AI pull request flow\nBODY:\n## Summary\n\nAdds a dialog and toast.\n\n## Changes\n- Push &\n- Open PR\n";
    let draft = parse_pr_draft(labeled);
    assert_eq!(draft.title, "Add AI pull request flow");
    assert_eq!(
        draft.body,
        "## Summary\n\nAdds a dialog and toast.\n\n## Changes\n- Push &\n- Open PR"
    );

    let fenced = "```markdown\n**Title:** Fix crash on empty diff\n\n**Body:**\nFalls back to the branch name.\n```";
    let draft = parse_pr_draft(fenced);
    assert_eq!(draft.title, "Fix crash on empty diff");
    assert_eq!(draft.body, "Falls back to the branch name.");

    let plain = "Plain title\n\nFirst paragraph.\n\nSecond paragraph.";
    let draft = parse_pr_draft(plain);
    assert_eq!(draft.title, "Plain title");
    assert_eq!(draft.body, "First paragraph.\n\nSecond paragraph.");

    let heading = "## Improve git panel\nBODY: details";
    let draft = parse_pr_draft(heading);
    assert_eq!(draft.title, "Improve git panel");
    assert_eq!(draft.body, "details");
}

#[test]
fn fallback_draft_and_base_default_are_sensible() {
    assert_eq!(humanize_branch("feature/ai-commit"), "Ai commit");
    assert_eq!(humanize_branch("main"), "Main");
    assert_eq!(humanize_branch("fix_typo"), "Fix typo");
    let commits = vec![
        "feat: add button".to_string(),
        "test: cover parsing".to_string(),
    ];
    let draft = fallback_pr_draft("feature/ai-commit", &commits);
    assert_eq!(draft.title, "Ai commit");
    assert!(draft.body.starts_with("## Summary"));
    assert!(draft.body.contains("- feat: add button"));
    assert!(draft.body.contains("- test: cover parsing"));
    let empty = fallback_pr_draft("feature/x", &[]);
    assert!(empty.body.contains("feature/x"));

    assert_eq!(
        pr_base_default(&["feature/x".into(), "main".into()]),
        "main"
    );
    assert_eq!(pr_base_default(&["master".into()]), "master");
    assert_eq!(pr_base_default(&[]), "main");
}

#[test]
fn pr_prompt_lists_commits_and_truncates() {
    let commits = vec!["feat: add PR dialog".to_string()];
    let prompt = build_pr_prompt("feature/pr", "main", &commits, &sample_diff());
    assert!(prompt.contains("feature/pr"));
    assert!(prompt.contains("targeting `main`"));
    assert!(prompt.contains("- feat: add PR dialog"));
    assert!(prompt.contains("TITLE:"));
    assert!(prompt.contains("BODY:"));
}

#[test]
fn gh_create_args_are_well_formed() {
    let args = gh_pr_create_args("main", "Add thing\nwith newline", "## Summary\n- a", None);
    assert_eq!(
        args,
        vec![
            "pr",
            "create",
            "--base",
            "main",
            "--title",
            "Add thing with newline",
            "--body",
            "## Summary\n- a"
        ]
    );
    let with_head = gh_pr_create_args("develop", "Title", "Body", Some("feature/x"));
    assert_eq!(
        with_head[3..8],
        [
            "develop".to_string(),
            "--head".to_string(),
            "feature/x".to_string(),
            "--title".to_string(),
            "Title".to_string()
        ]
    );
    // Empty head is left out instead of producing a dangling flag.
    assert!(!gh_pr_create_args("main", "T", "B", Some("  ")).contains(&"--head".to_string()));
}

#[test]
fn gh_view_and_web_args_build_expected_lines() {
    assert_eq!(
        gh_pr_view_args(None),
        vec![
            "pr",
            "view",
            "--json",
            "number,url,state,baseRefName,headRefName,title"
        ]
    );
    assert_eq!(
        gh_pr_view_args(Some("feature/x"))[..3],
        ["pr", "view", "feature/x"]
    );
    assert_eq!(
        gh_pr_web_args(Some("feature/x")),
        vec!["pr", "view", "feature/x", "--web"]
    );
    assert_eq!(gh_pr_web_args(None), vec!["pr", "view", "--web"]);
}

#[test]
fn parses_pr_json_and_urls() {
    let json = r#"{"number":42,"url":"https://github.com/acme/app/pull/42","state":"OPEN","baseRefName":"main","headRefName":"feature/ai-pr","title":"Add AI PR flow"}"#;
    let info = parse_gh_pr_json(json).expect("parses");
    assert_eq!(
        info,
        GhPrInfo {
            number: 42,
            url: "https://github.com/acme/app/pull/42".into(),
            state: "OPEN".into(),
            base: "main".into(),
            head: "feature/ai-pr".into(),
            title: "Add AI PR flow".into(),
        }
    );
    assert!(parse_gh_pr_json("not json").is_none());
    assert!(parse_gh_pr_json(r#"{"number":1}"#).is_none());

    let out = "Creating pull request for feature/ai-pr into main in acme/app\n\nhttps://github.com/acme/app/pull/42\n";
    assert_eq!(
        parse_pr_url(out).as_deref(),
        Some("https://github.com/acme/app/pull/42")
    );
    assert_eq!(
        parse_pr_url("See (https://github.com/acme/app/pull/7).").as_deref(),
        Some("https://github.com/acme/app/pull/7")
    );
    assert!(parse_pr_url("https://github.com/acme/app/issues/3").is_none());
    assert!(parse_pr_url("no url here").is_none());
}

#[test]
fn pr_create_with_injected_runner_passes_args_and_parses_url() {
    let seen: Mutex<Vec<Vec<String>>> = Mutex::new(Vec::new());
    let runner = |program: &str, args: &[String], _cwd: &Path| -> Result<String, String> {
        assert_eq!(program, "gh");
        seen.lock().unwrap().push(args.to_vec());
        Ok("https://github.com/acme/app/pull/9\n".to_string())
    };
    let url = gh_pr_create_with(
        &runner,
        Path::new("."),
        "main",
        "Add AI flow",
        "Body",
        Some("feature/ai"),
    )
    .unwrap();
    assert_eq!(url, "https://github.com/acme/app/pull/9");
    let recorded = seen.lock().unwrap().clone();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0][0], "pr");
    assert_eq!(recorded[0][1], "create");
    assert!(recorded[0].contains(&"feature/ai".to_string()));

    let empty_title = gh_pr_create_with(&runner, Path::new("."), "main", "  ", "B", None);
    assert!(empty_title.unwrap_err().contains("title"));

    let failing = |_: &str, _: &[String], _: &Path| -> Result<String, String> {
        Err("To get started with GitHub CLI, please run: gh auth login".into())
    };
    let err = gh_pr_create_with(&failing, Path::new("."), "main", "T", "B", None).unwrap_err();
    assert!(err.contains("gh auth login"), "{err}");

    let no_url = |_: &str, _: &[String], _: &Path| -> Result<String, String> { Ok("ok".into()) };
    assert!(
        gh_pr_create_with(&no_url, Path::new("."), "main", "T", "B", None)
            .unwrap_err()
            .contains("did not print")
    );
}

#[test]
fn pr_lookup_with_injected_runner_is_graceful_when_missing() {
    let with_pr = |_: &str, _: &[String], _: &Path| -> Result<String, String> {
        Ok(r#"{"number":5,"url":"https://github.com/acme/app/pull/5","state":"OPEN","baseRefName":"main","headRefName":"feat","title":"T"}"#.into())
    };
    let info = gh_pr_for_branch_with(&with_pr, Path::new("."), None)
        .unwrap()
        .expect("has PR");
    assert_eq!(info.number, 5);
    assert_eq!(info.base, "main");

    let no_pr = |_: &str, _: &[String], _: &Path| -> Result<String, String> {
        Err("no pull requests found for branch \"feat\"".into())
    };
    assert!(gh_pr_for_branch_with(&no_pr, Path::new("."), Some("feat"))
        .unwrap()
        .is_none());

    let other_err = |_: &str, _: &[String], _: &Path| -> Result<String, String> {
        Err("HTTP 401: Bad credentials".into())
    };
    let err = gh_pr_for_branch_with(&other_err, Path::new("."), None).unwrap_err();
    assert!(err.contains("not signed in"), "{err}");
}

#[test]
fn friendly_gh_error_covers_common_cases() {
    assert!(friendly_gh_error("gh is not available: not found").contains("cli.github.com"));
    assert!(friendly_gh_error("HTTP 401: Bad credentials").contains("gh auth login"));
    assert!(friendly_gh_error(
        "a pull request for branch \"x\" into branch \"main\" already exists"
    )
    .contains("already exists"));
    assert!(
        friendly_gh_error("GraphQL: Could not resolve to a PullRequest")
            .contains("No pull request")
    );
    assert!(friendly_gh_error("no commits between main and feat").contains("base branch"));
    assert!(friendly_gh_error("some other failure") == "some other failure");
}

// --- stub AI assistant -----------------------------------------------------

struct StubAssistant {
    reply: Result<String, String>,
    seen: Arc<Mutex<Vec<String>>>,
}

impl Assistant for StubAssistant {
    fn ask(&self, prompt: &str) -> Result<String, String> {
        self.seen.lock().unwrap().push(prompt.to_string());
        self.reply.clone()
    }
}

fn stub(reply: Result<&str, &str>) -> (Arc<dyn Assistant>, Arc<Mutex<Vec<String>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let assistant = StubAssistant {
        reply: reply.map(|s| s.to_string()).map_err(|s| s.to_string()),
        seen: seen.clone(),
    };
    (Arc::new(assistant), seen)
}

fn wait_for_ai(ui: &mut GitUi) {
    for _ in 0..300 {
        ui.poll_ai();
        if !ui.busy() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("stub assistant did not finish");
}

#[test]
fn stub_assistant_fills_the_commit_message_box() {
    let mut ui = GitUi::default();
    let (assistant, seen) = stub(Ok(
        "```\nfeat(git): add AI commit messages\n\nUses the staged diff.\n```",
    ));
    ui.start_commit_message(assistant, "PROMPT".into());
    assert_eq!(ui.commit_ai, AiState::Running);
    assert!(
        ui.message.is_empty(),
        "must never auto-fill before the reply"
    );
    wait_for_ai(&mut ui);
    assert_eq!(ui.commit_ai, AiState::Idle);
    assert_eq!(
        ui.message,
        "feat(git): add AI commit messages\n\nUses the staged diff."
    );
    assert_eq!(seen.lock().unwrap().as_slice(), ["PROMPT".to_string()]);
}

#[test]
fn stub_assistant_error_is_shown_without_crashing() {
    let mut ui = GitUi::default();
    ui.message = "keep me".into();
    let (assistant, _) = stub(Err(
        "Not signed in to Kilo. Sign in from the agent panel, then try again.",
    ));
    ui.start_commit_message(assistant, "PROMPT".into());
    wait_for_ai(&mut ui);
    match &ui.commit_ai {
        AiState::Error(err) => assert!(err.contains("Not signed in")),
        other => panic!("expected an error state, got {other:?}"),
    }
    assert_eq!(ui.message, "keep me");
}

#[test]
fn stub_assistant_fills_pr_dialog_and_respects_user_edits() {
    let mut ui = GitUi::default();
    let draft = PrDraft {
        title: "Fallback title".into(),
        body: "Fallback body".into(),
    };
    ui.open_pr_dialog(
        "feature/pr-flow",
        vec!["main".into(), "develop".into()],
        draft,
    );
    assert_eq!(ui.pr_dialog.as_ref().unwrap().base, "main");

    let (assistant, _) = stub(Ok("TITLE: AI title\nBODY:\n## Summary\nAI body"));
    ui.start_pr_draft(assistant, "PROMPT".into());
    assert!(ui.pr_dialog.as_ref().unwrap().drafting);
    wait_for_ai(&mut ui);
    let dialog = ui.pr_dialog.as_ref().unwrap();
    assert!(!dialog.drafting);
    assert_eq!(dialog.title, "AI title");
    assert_eq!(dialog.body, "## Summary\nAI body");

    // An edited draft keeps the person's text when the AI replies late.
    ui.open_pr_dialog(
        "feature/pr-flow",
        vec!["main".into()],
        PrDraft {
            title: "Fallback".into(),
            body: "Fallback".into(),
        },
    );
    ui.pr_dialog.as_mut().unwrap().edited = true;
    ui.pr_dialog.as_mut().unwrap().title = "My own title".into();
    let (assistant, _) = stub(Ok("TITLE: AI title\nBODY:\nAI body"));
    ui.start_pr_draft(assistant, "PROMPT".into());
    wait_for_ai(&mut ui);
    assert_eq!(ui.pr_dialog.as_ref().unwrap().title, "My own title");
}

#[test]
fn stub_assistant_failure_keeps_fallback_draft_and_notes_it() {
    let mut ui = GitUi::default();
    ui.open_pr_dialog(
        "feature/pr-flow",
        vec!["main".into()],
        fallback_pr_draft("feature/pr-flow", &["feat: something".into()]),
    );
    let (assistant, _) = stub(Err("Kilo is not connected."));
    ui.start_pr_draft(assistant, "PROMPT".into());
    wait_for_ai(&mut ui);
    let dialog = ui.pr_dialog.as_ref().unwrap();
    assert_eq!(dialog.title, "Pr flow");
    assert!(dialog
        .ai_note
        .as_deref()
        .unwrap()
        .contains("AI draft unavailable"));
    assert!(!dialog.drafting);
}

#[test]
fn kilo_assistant_reports_missing_sign_in_clearly() {
    // With no kernel URL configured, the production assistant fails fast and
    // says how to fix it instead of panicking.
    std::env::remove_var("OXICODE_KILO_URL");
    oxicode::agent::endpoint::set_kilo_base(None);
    let assistant = KiloAssistant { model: None };
    let err = assistant.ask("Write a commit message").unwrap_err();
    assert!(err.contains("Kilo is not connected"), "{err}");
}

// --- temp repo diff gathering ----------------------------------------------

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).to_string()
}

fn temp_repo(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "oxicode-w5-2-{}-{}-{}",
        name,
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["config", "user.email", "test@example.com"]);
    git(&dir, &["config", "user.name", "Test"]);
    dir
}

#[test]
fn commit_diff_prefers_staged_then_working_then_untracked() {
    let dir = temp_repo("diff");
    std::fs::write(dir.join("a.txt"), "one\n").unwrap();
    git(&dir, &["add", "a.txt"]);
    git(&dir, &["commit", "-q", "-m", "init"]);

    // Only an untracked file: a synthetic new-file diff describes it.
    std::fs::write(dir.join("new.txt"), "hello\nworld\n").unwrap();
    let diff = oxicode::git::commit_diff_text(&dir).unwrap();
    assert!(diff.contains("new file mode"), "{diff}");
    assert!(diff.contains("+++ b/new.txt"), "{diff}");
    assert!(diff.contains("+hello"), "{diff}");

    // A working-tree change replaces the untracked preview.
    std::fs::write(dir.join("a.txt"), "one\ntwo\n").unwrap();
    let diff = oxicode::git::commit_diff_text(&dir).unwrap();
    assert!(diff.contains("+two"), "{diff}");
    assert!(!diff.contains("new.txt"), "{diff}");

    // Staged changes win over unstaged ones.
    git(&dir, &["add", "a.txt"]);
    std::fs::write(dir.join("a.txt"), "one\ntwo\nthree\n").unwrap();
    let diff = oxicode::git::commit_diff_text(&dir).unwrap();
    assert!(diff.contains("+two"), "{diff}");
    assert!(!diff.contains("+three"), "{diff}");

    // Clean tree reports a clear error.
    let clean = temp_repo("clean");
    std::fs::write(clean.join("a.txt"), "x\n").unwrap();
    git(&clean, &["add", "a.txt"]);
    git(&clean, &["commit", "-q", "-m", "init"]);
    assert!(oxicode::git::commit_diff_text(&clean)
        .unwrap_err()
        .contains("No changes"));
}

#[test]
fn branch_commits_and_diff_compare_against_base() {
    let dir = temp_repo("branch");
    std::fs::write(dir.join("a.txt"), "base\n").unwrap();
    git(&dir, &["add", "a.txt"]);
    git(&dir, &["commit", "-q", "-m", "init"]);
    git(&dir, &["checkout", "-q", "-b", "feature/ai-pr"]);
    std::fs::write(dir.join("b.txt"), "feature\n").unwrap();
    git(&dir, &["add", "b.txt"]);
    git(&dir, &["commit", "-q", "-m", "feat: add feature file"]);
    std::fs::write(dir.join("b.txt"), "feature\nmore\n").unwrap();
    git(&dir, &["add", "b.txt"]);
    git(&dir, &["commit", "-q", "-m", "test: extend feature file"]);

    let commits = oxicode::git::branch_commits(&dir, "main").unwrap();
    assert_eq!(
        commits,
        vec![
            "test: extend feature file".to_string(),
            "feat: add feature file".to_string()
        ]
    );
    let diff = oxicode::git::branch_diff_text(&dir, "main").unwrap();
    assert!(diff.contains("b.txt"), "{diff}");
    assert!(!diff.contains("diff --git a/a.txt"), "{diff}");
    let branches = oxicode::git::branches(&dir).unwrap();
    assert!(branches.contains(&"main".to_string()));
    assert_eq!(pr_base_default(&branches), "main");
}

// --- palette / keymap -------------------------------------------------------

#[test]
fn palette_and_keymap_expose_git_ai_commands() {
    let names: Vec<&'static str> = palette::commands().iter().map(|c| c.0).collect();
    assert!(names.contains(&"Generate Commit Message"));
    assert!(names.contains(&"Push & Open PR"));
    assert!(names.contains(&"Open Pull Requests"));
    for id in [
        "generate_commit_message",
        "push_open_pr",
        "open_pull_requests",
    ] {
        let action = oxicode::keymap::action(id).unwrap_or_else(|| panic!("missing action {id}"));
        assert_eq!(action.category, "Git");
        assert!(
            oxicode::keymap::parse_chord(action.default).is_some(),
            "default chord of {id} must parse"
        );
    }
    let settings = oxicode::config::Settings::default();
    for (_, cmd, _) in palette::commands() {
        let id = oxicode::keymap::action_id_for_command(cmd);
        assert!(
            oxicode::keymap::action(id).is_some(),
            "missing action for {id}"
        );
    }
    assert_eq!(
        oxicode::keymap::chord_text(
            &settings,
            oxicode::keymap::action("generate_commit_message").unwrap()
        ),
        "Ctrl+Alt+M"
    );
}

// --- renders ----------------------------------------------------------------

fn sample_panel_state(ai: AiState) -> GitUi {
    GitUi {
        status: oxicode::git::GitStatus {
            branch: "feature/ai-pr".into(),
            entries: vec![oxicode::git::GitEntry {
                path: "src/git.rs".into(),
                index: 'M',
                work: ' ',
            }],
            repo: true,
            error: None,
        },
        info: oxicode::git::GitInfo {
            branches: vec!["main".into(), "feature/ai-pr".into()],
            upstream: Some("origin/feature/ai-pr".into()),
            ahead: 1,
            behind: 0,
            ..Default::default()
        },
        message: "feat(git): add AI commit messages".into(),
        commit_ai: ai,
        ..Default::default()
    }
}

#[test]
fn git_panel_renders_generate_and_pr_buttons_in_each_ai_state() {
    let ctx = context();
    for ai in [
        AiState::Idle,
        AiState::Running,
        AiState::Error(
            "Not signed in to Kilo. Sign in from the agent panel, then try again.".into(),
        ),
    ] {
        let mut state = sample_panel_state(ai);
        for size in [egui::vec2(1280.0, 720.0), egui::vec2(1000.0, 620.0)] {
            let output = frame(&ctx, size, |ui| {
                let outcome = git_view::show(ui, &mut state, &DARK);
                assert!(!outcome.push_open_pr && !outcome.open_pull_requests);
                assert!(!outcome.generate_commit_message);
            });
            assert_inside(&output, size);
        }
    }
}

fn sample_dialog() -> PrDialog {
    PrDialog {
        branch: "feature/ai-pr".into(),
        base: "main".into(),
        bases: vec!["main".into(), "develop".into()],
        title: "Add AI commit messages and Push & Open PR".into(),
        body: "## Summary\n\nAdds a Generate Commit Message button and a Push & Open PR dialog that drafts a title and description, lets you pick the base branch and runs `gh pr create`.\n\n## Changes\n- Generate Commit Message fills the commit box for review\n- Push & Open PR checks for an existing PR first\n- Open Pull Requests opens the branch's PR in the browser\n".into(),
        drafting: false,
        creating: false,
        edited: false,
        ai_note: None,
        error: None,
        focus_title: false,
        existing: None,
    }
}

#[test]
fn pr_dialog_renders_at_both_window_sizes() {
    let ctx = context();
    for size in [egui::vec2(1280.0, 720.0), egui::vec2(1000.0, 620.0)] {
        let mut state = GitUi {
            pr_dialog: Some(sample_dialog()),
            ..Default::default()
        };
        let output = frame(&ctx, size, |_ui| {
            let outcome = git_view::pr_dialog(&ctx, &mut state, &DARK);
            assert!(!outcome.create && !outcome.close);
        });
        assert_inside(&output, size);
    }
}

#[test]
fn pr_dialog_renders_drafting_note_error_and_creating_states() {
    let ctx = context();
    for size in [egui::vec2(1280.0, 720.0), egui::vec2(1000.0, 620.0)] {
        let mut dialog = sample_dialog();
        dialog.drafting = true;
        dialog.ai_note = Some(
            "AI draft unavailable: Not signed in to Kilo. Edit the title and description yourself."
                .into(),
        );
        let mut state = GitUi {
            pr_dialog: Some(dialog),
            ..Default::default()
        };
        let output = frame(&ctx, size, |_ui| {
            let outcome = git_view::pr_dialog(&ctx, &mut state, &DARK);
            assert!(!outcome.create && !outcome.close);
        });
        assert_inside(&output, size);

        let mut dialog = sample_dialog();
        dialog.creating = true;
        dialog.error = Some(
            "GitHub CLI is not signed in. Run `gh auth login` in a terminal, then try again."
                .into(),
        );
        let mut state = GitUi {
            pr_dialog: Some(dialog),
            ..Default::default()
        };
        let output = frame(&ctx, size, |_ui| {
            let _ = git_view::pr_dialog(&ctx, &mut state, &DARK);
        });
        assert_inside(&output, size);
    }
}

mod raster {
    #![allow(dead_code)]
    use std::collections::HashMap;
    use std::fs;
    use std::io::BufWriter;
    use std::path::{Path, PathBuf};

    use egui::epaint::{ClippedPrimitive, Mesh, Primitive};
    use egui::{pos2, Context, RawInput, Rect, TextureId, Vec2};

    #[derive(Clone)]
    struct Tex {
        w: usize,
        h: usize,
        px: Vec<[u8; 4]>,
    }

    type TexMap = HashMap<TextureId, Tex>;

    fn apply_deltas(textures: &mut TexMap, delta: &egui::TexturesDelta) {
        for (id, deltas) in &delta.set {
            for d in deltas.iter() {
                let egui::ImageData::Color(img) = &d.image;
                let (w, h) = (img.width(), img.height());
                let raw = img.as_raw();
                if d.pos.is_none() {
                    let px = raw
                        .chunks_exact(4)
                        .map(|c| [c[0], c[1], c[2], c[3]])
                        .collect();
                    textures.insert(*id, Tex { w, h, px });
                } else if let Some(t) = textures.get_mut(id) {
                    let [ox, oy] = d.pos.unwrap();
                    for y in 0..h {
                        for x in 0..w {
                            if ox + x < t.w && oy + y < t.h {
                                let i = (y * w + x) * 4;
                                t.px[(oy + y) * t.w + (ox + x)] =
                                    [raw[i], raw[i + 1], raw[i + 2], raw[i + 3]];
                            }
                        }
                    }
                }
            }
        }
    }

    fn paint_mesh(buf: &mut [u8], width: usize, height: usize, mesh: &Mesh, clip: Rect, tex: &Tex) {
        for tri in mesh.indices.chunks_exact(3) {
            let a = mesh.vertices[tri[0] as usize];
            let b = mesh.vertices[tri[1] as usize];
            let c = mesh.vertices[tri[2] as usize];
            let min_x = a.pos.x.min(b.pos.x).min(c.pos.x).max(clip.min.x).max(0.0);
            let max_x = a
                .pos
                .x
                .max(b.pos.x)
                .max(c.pos.x)
                .min(clip.max.x)
                .min(width as f32);
            let min_y = a.pos.y.min(b.pos.y).min(c.pos.y).max(clip.min.y).max(0.0);
            let max_y = a
                .pos
                .y
                .max(b.pos.y)
                .max(c.pos.y)
                .min(clip.max.y)
                .min(height as f32);
            if max_x <= min_x || max_y <= min_y {
                continue;
            }
            let area = (b.pos.x - a.pos.x) * (c.pos.y - a.pos.y)
                - (c.pos.x - a.pos.x) * (b.pos.y - a.pos.y);
            if area.abs() < 1e-6 {
                continue;
            }
            let inv = 1.0 / area;
            let ca = a.color.to_array();
            let cb = b.color.to_array();
            let cc = c.color.to_array();
            let x0 = min_x.floor() as usize;
            let x1 = (max_x.ceil() as usize).min(width);
            let y0 = min_y.floor() as usize;
            let y1 = (max_y.ceil() as usize).min(height);
            for py in y0..y1 {
                let fy = py as f32 + 0.5;
                for px in x0..x1 {
                    let fx = px as f32 + 0.5;
                    let w0 =
                        ((b.pos.x - fx) * (c.pos.y - fy) - (c.pos.x - fx) * (b.pos.y - fy)) * inv;
                    let w1 =
                        ((c.pos.x - fx) * (a.pos.y - fy) - (a.pos.x - fx) * (c.pos.y - fy)) * inv;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                        continue;
                    }
                    let u = w0 * a.uv.x + w1 * b.uv.x + w2 * c.uv.x;
                    let v = w0 * a.uv.y + w1 * b.uv.y + w2 * c.uv.y;
                    let tx =
                        ((u * tex.w as f32).floor() as isize).clamp(0, tex.w as isize - 1) as usize;
                    let ty =
                        ((v * tex.h as f32).floor() as isize).clamp(0, tex.h as isize - 1) as usize;
                    let t = tex.px[ty * tex.w + tx];
                    if t[3] == 0 {
                        continue;
                    }
                    let r = (w0 * ca[0] as f32 + w1 * cb[0] as f32 + w2 * cc[0] as f32) as f32;
                    let g = (w0 * ca[1] as f32 + w1 * cb[1] as f32 + w2 * cc[1] as f32) as f32;
                    let bl = (w0 * ca[2] as f32 + w1 * cb[2] as f32 + w2 * cc[2] as f32) as f32;
                    let al = (w0 * ca[3] as f32 + w1 * cb[3] as f32 + w2 * cc[3] as f32) as f32;
                    let sr = (r * t[0] as f32 / 255.0).round() as f32;
                    let sg = (g * t[1] as f32 / 255.0).round() as f32;
                    let sb = (bl * t[2] as f32 / 255.0).round() as f32;
                    let sa = (al * t[3] as f32 / 255.0) / 255.0;
                    let idx = (py * width + px) * 4;
                    for (k, s) in [(0, sr), (1, sg), (2, sb)] {
                        let dst = buf[idx + k] as f32;
                        buf[idx + k] = (s + dst * (1.0 - sa)).clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
    }

    fn rasterize(
        width: usize,
        height: usize,
        background: egui::Color32,
        prims: &[ClippedPrimitive],
        textures: &TexMap,
    ) -> Vec<u8> {
        let mut buf = vec![0u8; width * height * 4];
        for p in buf.chunks_exact_mut(4) {
            p[0] = background.r();
            p[1] = background.g();
            p[2] = background.b();
            p[3] = 255;
        }
        for prim in prims {
            let Primitive::Mesh(mesh) = &prim.primitive else {
                continue;
            };
            let Some(tex) = textures.get(&mesh.texture_id) else {
                continue;
            };
            paint_mesh(&mut buf, width, height, mesh, prim.clip_rect, tex);
        }
        buf
    }

    fn render_dir() -> PathBuf {
        let dir = std::env::var("GIT_RENDER_DIR").unwrap_or_else(|_| {
            r"C:\Users\Superior\.capy\artifacts\captain-cap-oxi\renders\W5-2".into()
        });
        fs::create_dir_all(&dir).expect("create render dir");
        PathBuf::from(dir)
    }

    fn save_png(path: &Path, width: usize, height: usize, rgba: &[u8]) {
        let file = fs::File::create(path).expect("create png");
        let mut encoder = png::Encoder::new(BufWriter::new(file), width as u32, height as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("png header");
        writer.write_image_data(rgba).expect("png data");
    }

    /// Runs the frame twice, checks bounds, and writes the rasterized frame.
    pub fn capture(
        ctx: &Context,
        size: Vec2,
        background: egui::Color32,
        name: &str,
        mut build: impl FnMut(&mut egui::Ui),
    ) {
        let mut textures = TexMap::new();
        let mut shapes = Vec::new();
        for _ in 0..2 {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| build(ui));
            apply_deltas(&mut textures, &out.textures_delta);
            out.textures_delta.clear();
            shapes = out.shapes;
        }
        let output = egui::FullOutput {
            shapes,
            ..Default::default()
        };
        super::assert_inside(&output, size);
        let prims = ctx.tessellate(output.shapes, 1.0);
        let (w, h) = (size.x as usize, size.y as usize);
        let rgba = rasterize(w, h, background, &prims, &textures);
        let path = render_dir().join(name);
        save_png(&path, w, h, &rgba);
        println!("wrote {}", path.display());
    }
}

#[test]
fn captures_pr_dialog_and_git_panel_frames() {
    for size in [egui::vec2(1280.0, 720.0), egui::vec2(1000.0, 620.0)] {
        let ctx = context();
        let mut panel = sample_panel_state(AiState::Idle);
        let name = format!(
            "git-panel-ai-commit-{}x{}.png",
            size.x as u32, size.y as u32
        );
        raster::capture(&ctx, size, DARK.bg, &name, |ui| {
            egui::Panel::left("git-preview")
                .default_size(276.0)
                .min_size(276.0)
                .max_size(276.0)
                .frame(egui::Frame::NONE.fill(DARK.bg))
                .show(ui, |ui| {
                    let _ = git_view::show(ui, &mut panel, &DARK);
                });
        });

        let ctx = context();
        let mut state = GitUi {
            pr_dialog: Some(sample_dialog()),
            ..Default::default()
        };
        let name = format!("pr-dialog-{}x{}.png", size.x as u32, size.y as u32);
        raster::capture(&ctx, size, DARK.bg, &name, |_ui| {
            let _ = git_view::pr_dialog(&ctx, &mut state, &DARK);
        });

        let ctx = context();
        let mut dialog = sample_dialog();
        dialog.ai_note = Some(
            "AI draft unavailable: Not signed in to Kilo. Sign in from the agent panel, then try again. Edit the title and description yourself."
                .into(),
        );
        dialog.drafting = true;
        let mut state = GitUi {
            pr_dialog: Some(dialog),
            ..Default::default()
        };
        let name = format!("pr-dialog-drafting-{}x{}.png", size.x as u32, size.y as u32);
        raster::capture(&ctx, size, DARK.bg, &name, |_ui| {
            let _ = git_view::pr_dialog(&ctx, &mut state, &DARK);
        });
    }
}
