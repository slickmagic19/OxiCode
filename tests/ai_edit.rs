//! Inline AI edit: state machine (idle → prompting → requesting → preview →
//! apply/reject), prompt building, diff preview math and a stub runner.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use oxicode::ai_edit::{
    build_edit_prompt, build_fix_prompt, clean_replacement, make_target, unified_rows, AiEdit,
    Cancel, Kind, Preview, RowTag, Runner, Stage, Target, NO_SIGN_IN,
};
use oxicode::config::ModelChoice;
use oxicode::editor::{Buffer, Pos};

type Reply = Arc<Mutex<Result<String, String>>>;

struct StubRunner {
    reply: Reply,
    calls: Arc<AtomicUsize>,
    last_prompt: Arc<Mutex<String>>,
}

impl Runner for StubRunner {
    fn run(
        &self,
        target: &Target,
        instruction: &str,
        _model: Option<&ModelChoice>,
        _cancel: &Cancel,
        _id: u64,
    ) -> Result<String, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let prompt = match target.kind {
            Kind::Edit => build_edit_prompt(target, instruction),
            Kind::Fix => build_fix_prompt(target),
        };
        *self.last_prompt.lock().unwrap() = prompt;
        self.reply.lock().unwrap().clone()
    }
}

fn controller(result: Result<&str, &str>) -> (AiEdit, Arc<AtomicUsize>, Arc<Mutex<String>>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let last_prompt = Arc::new(Mutex::new(String::new()));
    let runner = StubRunner {
        reply: Arc::new(Mutex::new(
            result.map(|s| s.to_string()).map_err(|s| s.to_string()),
        )),
        calls: calls.clone(),
        last_prompt: last_prompt.clone(),
    };
    (AiEdit::with_runner(Box::new(runner)), calls, last_prompt)
}

fn wait_stage(edit: &mut AiEdit, want: impl Fn(&Stage) -> bool) -> Stage {
    for _ in 0..300 {
        if edit.poll() && want(&edit.stage) {
            return edit.stage.clone();
        }
        if want(&edit.stage) {
            return edit.stage.clone();
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("stage never reached the expected state: {:?}", edit.stage);
}

fn buffer() -> Buffer {
    Buffer::from_text(
        Some(PathBuf::from("src/lib.rs")),
        "fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n",
    )
}

fn select_line_two(buf: &mut Buffer) {
    buf.set_cursor(Pos::new(1, 4), false);
    buf.set_cursor(Pos::new(1, 9), true);
}

#[test]
fn edit_state_machine_walks_prompt_to_preview_to_accept() {
    let (mut edit, calls, prompt) = controller(Ok("`async` "));
    let mut buf = buffer();
    select_line_two(&mut buf);
    let original = buf.text();

    assert!(edit.begin_edit(&buf, None));
    assert_eq!(edit.stage, Stage::Prompting);
    assert!(edit.is_open());

    // An empty instruction does not fire a request.
    edit.instruction = "   ".into();
    assert!(!edit.submit());
    assert_eq!(edit.stage, Stage::Prompting);
    assert_eq!(calls.load(Ordering::SeqCst), 0);

    edit.instruction = "wrap in an async block".into();
    assert!(edit.submit());
    assert_eq!(edit.stage, Stage::Requesting);

    let stage = wait_stage(&mut edit, |s| matches!(s, Stage::Preview(_)));
    let Stage::Preview(preview) = stage else {
        unreachable!()
    };
    assert_eq!(preview.replacement, "`async` ");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let sent = prompt.lock().unwrap().clone();
    assert!(sent.contains("wrap in an async block"));
    assert!(sent.contains("Rust"));
    assert!(sent.contains("a + b"));

    let rev_before = buf.rev;
    assert!(edit.accept(&mut buf));
    assert_eq!(edit.stage, Stage::Idle);
    assert!(!edit.is_open());
    assert_eq!(buf.line(1), "    `async` ");
    assert!(buf.rev > rev_before);

    // Accepting is a single undoable edit.
    assert!(buf.undo());
    assert_eq!(buf.text(), original);
}

#[test]
fn rejecting_a_preview_leaves_the_buffer_alone() {
    let (mut edit, _calls, _) = controller(Ok("changed"));
    let mut buf = buffer();
    let before = buf.text();
    select_line_two(&mut buf);
    assert!(edit.begin_edit(&buf, None));
    edit.instruction = "rename".into();
    assert!(edit.submit());
    wait_stage(&mut edit, |s| matches!(s, Stage::Preview(_)));

    edit.reject();
    assert_eq!(edit.stage, Stage::Idle);
    assert_eq!(buf.text(), before);
    assert!(!edit.accept(&mut buf));
}

#[test]
fn regenerate_asks_the_runner_again() {
    let (mut edit, calls, _) = controller(Ok("first"));
    let mut buf = buffer();
    select_line_two(&mut buf);
    assert!(edit.begin_edit(&buf, None));
    edit.instruction = "try again".into();
    assert!(edit.submit());
    wait_stage(&mut edit, |s| matches!(s, Stage::Preview(_)));
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    assert!(edit.regenerate());
    assert_eq!(edit.stage, Stage::Requesting);
    wait_stage(&mut edit, |s| matches!(s, Stage::Preview(_)));
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[test]
fn runner_errors_show_inline_and_keep_the_buffer() {
    let (mut edit, _calls, _) = controller(Err(NO_SIGN_IN));
    let mut buf = buffer();
    let before = buf.text();
    select_line_two(&mut buf);
    assert!(edit.begin_edit(&buf, None));
    edit.instruction = "make this async".into();
    assert!(edit.submit());
    let stage = wait_stage(&mut edit, |s| matches!(s, Stage::Error(_)));
    let Stage::Error(message) = stage else {
        unreachable!()
    };
    assert!(message.contains("Kilo sign-in"));
    assert_eq!(buf.text(), before);

    // Retrying from the error re-issues the same request.
    assert!(edit.regenerate());
    assert_eq!(edit.stage, Stage::Requesting);
    wait_stage(&mut edit, |s| matches!(s, Stage::Error(_)));
    edit.dismiss();
    assert_eq!(edit.stage, Stage::Idle);
}

#[test]
fn accepting_after_the_buffer_changed_fails_clearly() {
    let (mut edit, _calls, _) = controller(Ok("replacement"));
    let mut buf = buffer();
    select_line_two(&mut buf);
    assert!(edit.begin_edit(&buf, None));
    edit.instruction = "change it".into();
    assert!(edit.submit());
    wait_stage(&mut edit, |s| matches!(s, Stage::Preview(_)));

    buf.set_cursor(Pos::new(0, 0), false);
    buf.insert_text("// tail\n");
    let changed = buf.text();
    assert!(!edit.accept(&mut buf));
    assert!(matches!(edit.stage, Stage::Error(_)));
    assert_eq!(buf.text(), changed);
}

#[test]
fn fix_flow_skips_the_prompt_and_carries_the_diagnostic() {
    let (mut edit, _calls, prompt) = controller(Ok("    a.wrapping_add(b)"));
    let mut buf = buffer();
    assert!(edit.begin_fix(&buf, 1, "error: arithmetic overflow", None));
    assert_eq!(edit.stage, Stage::Requesting);
    let stage = wait_stage(&mut edit, |s| matches!(s, Stage::Preview(_)));
    let Stage::Preview(preview) = stage else {
        unreachable!()
    };
    assert_eq!(preview.replacement, "    a.wrapping_add(b)");
    let sent = prompt.lock().unwrap().clone();
    assert!(sent.contains("arithmetic overflow"));
    assert!(sent.contains("line 2"));
    assert!(sent.contains("a + b"));

    assert!(edit.accept(&mut buf));
    assert_eq!(buf.line(1), "    a.wrapping_add(b)");
    assert_eq!(buf.line(0), "fn add(a: i32, b: i32) -> i32 {");
}

#[test]
fn beginning_an_edit_without_any_code_is_refused() {
    let (mut edit, _calls, _) = controller(Ok("x"));
    let mut buf = Buffer::from_text(Some(PathBuf::from("empty.rs")), "\n");
    assert!(!edit.begin_edit(&buf, None));
    assert_eq!(edit.stage, Stage::Idle);
    buf.set_cursor(Pos::new(0, 0), false);
    assert!(!edit.begin_fix(&buf, 0, "error: empty", None));
    assert_eq!(edit.stage, Stage::Idle);
}

#[test]
fn dismissing_while_requesting_ignores_the_late_reply() {
    let (mut edit, calls, _) = controller(Ok("late"));
    let mut buf = buffer();
    select_line_two(&mut buf);
    assert!(edit.begin_edit(&buf, None));
    edit.instruction = "slow change".into();
    assert!(edit.submit());
    edit.dismiss();
    assert_eq!(edit.stage, Stage::Idle);
    // Give the worker time to finish its (stale) reply, then poll.
    std::thread::sleep(Duration::from_millis(60));
    assert!(!edit.poll());
    assert_eq!(edit.stage, Stage::Idle);
    assert!(calls.load(Ordering::SeqCst) <= 1);
}

#[test]
fn diff_preview_math_counts_additions_and_removals() {
    let rows = unified_rows("a\nb\nc", "a\nB\nc\nd");
    let tags: Vec<RowTag> = rows.iter().map(|r| r.tag).collect();
    assert_eq!(
        tags,
        vec![
            RowTag::Context,
            RowTag::Remove,
            RowTag::Add,
            RowTag::Context,
            RowTag::Add
        ]
    );
    let preview = Preview::build("a\nb\nc", "a\nB\nc\nd");
    assert_eq!(preview.additions, 2);
    assert_eq!(preview.removals, 1);
    assert_eq!(preview.hunk_header(5), "@@ -5,3 +5,4 @@");

    let same = Preview::build("let x = 1;", "let x = 1;");
    assert_eq!(same.additions, 0);
    assert_eq!(same.removals, 0);
    assert!(same.rows.iter().all(|r| r.tag == RowTag::Context));
}

#[test]
fn prompt_and_reply_cleaning_are_stable() {
    let buf = buffer();
    let target = make_target(&buf, (Pos::new(1, 4), Pos::new(1, 9)), Kind::Edit, None);
    assert_eq!(target.original, "a + b");
    let prompt = build_edit_prompt(&target, "add error handling");
    assert!(prompt.contains("add error handling"));
    assert!(prompt.contains("lib.rs"));
    assert!(prompt.contains("Rust"));
    assert!(prompt.contains("<selection>\na + b\n</selection>"));
    assert_eq!(clean_replacement("```rust\n    a + b\n```"), "    a + b");
}
