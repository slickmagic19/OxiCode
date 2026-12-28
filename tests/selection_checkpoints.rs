//! Agent selection actions and per-turn checkpoints: prompt building,
//! pre-filling / sending from a selection, and reverting a turn from the
//! transcript.

use egui::{vec2, Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect};
use oxicode::agent::types::{AgentStatus, Message};
use oxicode::checkpoints::{self, Checkpoints, PreTurn};
use oxicode::editor::Buffer;
use oxicode::theme::{self, DARK};
use oxicode::ui::agent_panel::{
    self, AgentAction, AgentData, AgentPrefs, AgentUi, SelectionAction, SelectionRequest,
};
use oxicode::ui::editor_view::OpenFile;
use serde_json::json;

fn prefs() -> AgentPrefs<'static> {
    AgentPrefs {
        reasoning: None,
        pinned: &[],
        model: None,
        agent_name: Some("build"),
        full_auto: false,
        free_only: true,
    }
}

fn ready_data() -> AgentData {
    AgentData {
        status: AgentStatus::Ready {
            version: "7.10.0".into(),
            cli: "kilo".into(),
        },
        connected: true,
        active: Some("s1".into()),
        ..AgentData::default()
    }
}

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn texts(out: &egui::FullOutput) -> Vec<(String, Rect)> {
    out.shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::epaint::Shape::Text(t) => Some((
                t.galley.text().to_string(),
                Rect::from_min_size(t.pos, t.galley.size()),
            )),
            _ => None,
        })
        .collect()
}

fn render_panel(
    ctx: &Context,
    size: egui::Vec2,
    data: &AgentData,
    state: &mut AgentUi,
    events: Vec<Event>,
) -> (Vec<AgentAction>, Vec<(String, Rect)>) {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        events,
        ..Default::default()
    };
    let mut actions = Vec::new();
    let mut out = ctx.run_ui(input, |ui| {
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(ui.max_rect())
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        actions = agent_panel::show(&mut child, data, state, &DARK, prefs());
    });
    out.textures_delta.clear();
    (actions, texts(&out))
}

fn click(
    ctx: &Context,
    size: egui::Vec2,
    data: &AgentData,
    state: &mut AgentUi,
    at: Pos2,
) -> (Vec<AgentAction>, Vec<(String, Rect)>) {
    let _ = render_panel(ctx, size, data, state, vec![Event::PointerMoved(at)]);
    let press = vec![
        Event::PointerMoved(at),
        Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        },
    ];
    let _ = render_panel(ctx, size, data, state, press);
    let release = vec![
        Event::PointerMoved(at),
        Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        },
    ];
    render_panel(ctx, size, data, state, release)
}

fn find_text(texts: &[(String, Rect)], exact: Option<&str>, needle: &str) -> Option<Rect> {
    texts
        .iter()
        .find(|(t, _)| match exact {
            Some(e) => t == e,
            None => t.contains(needle),
        })
        .map(|(_, r)| *r)
}

fn request(action: SelectionAction) -> SelectionRequest {
    SelectionRequest {
        action,
        path: Some("src/lib.rs".into()),
        start_line: 12,
        end_line: 14,
        text: "fn answer() -> u32 {\n    42\n}".into(),
    }
}

#[test]
fn selection_prompts_carry_path_range_and_fenced_code() {
    let ask = agent_panel::selection_prompt(&request(SelectionAction::Ask));
    assert!(ask.starts_with("Question about src/lib.rs (lines 12-14):"));
    assert!(ask.contains("```rust\nfn answer() -> u32 {\n    42\n}\n```"));
    assert!(!ask.contains("Explain what this code does"));

    let send = agent_panel::selection_prompt(&request(SelectionAction::SendToChat));
    assert!(send.contains("src/lib.rs (lines 12-14)"));
    assert!(send.contains("```rust\nfn answer() -> u32 {"));
    assert_ne!(ask, send);

    let explain = agent_panel::selection_prompt(&request(SelectionAction::Explain));
    assert!(explain.starts_with("Explain this selection from src/lib.rs (lines 12-14):"));
    assert!(explain.contains("```rust\n"));
    assert!(explain.contains("Explain what this code does"));

    let fix = agent_panel::selection_prompt(&request(SelectionAction::Fix));
    assert!(fix.starts_with("Fix this selection from src/lib.rs (lines 12-14):"));
    assert!(fix.contains("Find and fix any bugs"));

    let single = SelectionRequest {
        action: SelectionAction::Ask,
        path: None,
        start_line: 3,
        end_line: 3,
        text: "let x = 1;".into(),
    };
    let p = agent_panel::selection_prompt(&single);
    assert!(p.contains("the untitled buffer (line 3)"));
    assert!(p.contains("```\nlet x = 1;\n```"));
}

#[test]
fn selection_action_prefills_and_decides_whether_to_send() {
    let mut ui = AgentUi::new();
    let ask = request(SelectionAction::Ask);
    assert!(agent_panel::apply_selection_action(&mut ui, &ask).is_none());
    assert_eq!(ui.composer, agent_panel::selection_prompt(&ask));
    assert!(ui.focus_composer, "Ask leaves the composer focused");

    ui.composer.clear();
    ui.focus_composer = false;
    let explain = request(SelectionAction::Explain);
    let out = agent_panel::apply_selection_action(&mut ui, &explain);
    assert!(matches!(out, Some(AgentAction::Send)));
    assert!(ui.composer.starts_with("Explain this selection"));

    let fix = request(SelectionAction::Fix);
    let out = agent_panel::apply_selection_action(&mut ui, &fix);
    assert!(matches!(out, Some(AgentAction::Send)));

    let send = request(SelectionAction::SendToChat);
    assert!(agent_panel::apply_selection_action(&mut ui, &send).is_none());
    assert!(ui.composer.starts_with("From src/lib.rs"));
    assert!(ui.focus_composer);
}

#[test]
fn headless_selection_action_shows_the_prefilled_composer() {
    let ctx = context();
    let size = vec2(1000.0, 700.0);
    let data = ready_data();
    let mut state = AgentUi::new();
    let req = SelectionRequest {
        action: SelectionAction::Ask,
        path: Some("src/lib.rs".into()),
        start_line: 12,
        end_line: 14,
        text: "fn answer() -> u32 {\n    42\n}".into(),
    };
    assert!(agent_panel::apply_selection_action(&mut state, &req).is_none());
    let _ = render_panel(&ctx, size, &data, &mut state, Vec::new());
    let (actions, texts) = render_panel(&ctx, size, &data, &mut state, Vec::new());
    assert!(actions.is_empty(), "Ask waits in the composer");
    let joined: String = texts
        .iter()
        .map(|(t, _)| t.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        joined.contains("Question about src/lib.rs"),
        "the prompt head is visible in the composer: {joined}"
    );
    assert!(
        joined.contains("fn answer"),
        "the selected code is visible in the composer: {joined}"
    );
}

fn file_edit_message(path: &std::path::Path) -> Message {
    serde_json::from_value(json!({
        "info": { "role": "assistant" },
        "parts": [{
            "type": "tool",
            "tool": "edit",
            "state": {
                "status": "completed",
                "input": {
                    "filePath": path.to_string_lossy(),
                    "oldString": "before",
                    "newString": "after"
                }
            }
        }]
    }))
    .unwrap()
}

#[test]
fn revert_button_restores_file_and_reloads_open_buffer() {
    let dir = std::env::temp_dir().join(format!("oxicode-seam-q4-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let file = dir.join("src").join("lib.rs");
    std::fs::write(&file, "pub fn version() -> u32 {\n    1\n}\n").unwrap();

    let mut ck = Checkpoints::new();
    let prompt = "bump the version";
    let id = ck.begin_turn(
        Some("s1".into()),
        prompt,
        Some(&dir),
        &["src/lib.rs".into()],
        &[file.clone()],
        0,
    );
    std::fs::write(&file, "pub fn version() -> u32 {\n    2\n}\n").unwrap();

    let user: Message = serde_json::from_value(json!({
        "info": { "role": "user" },
        "parts": [{ "type": "text", "text": prompt }]
    }))
    .unwrap();
    let assistant: Message = serde_json::from_value(json!({
        "info": { "role": "assistant" },
        "parts": [{ "type": "text", "text": "Bumped it." }]
    }))
    .unwrap();
    let messages = vec![user, file_edit_message(&file), assistant];
    assert_eq!(ck.observe(Some("s1"), &messages, Some(&dir)), 1);
    let mut open = vec![OpenFile::new(Buffer::from_text(
        Some(file.clone()),
        "pub fn version() -> u32 {\n    2\n}\n",
    ))];

    let ctx = context();
    let size = vec2(1000.0, 700.0);
    let data = AgentData {
        messages,
        ..ready_data()
    };
    let mut state = AgentUi::new();
    state.turn_checkpoints = ck.view_for(Some("s1"));

    let (_, texts) = render_panel(&ctx, size, &data, &mut state, Vec::new());
    let rect = find_text(&texts, None, "Revert this turn")
        .expect("a finished turn with changes offers Revert this turn");

    let _ = click(&ctx, size, &data, &mut state, rect.center());
    assert_eq!(
        state.revert_confirm,
        Some(id),
        "first click asks to confirm"
    );
    let (_, texts) = render_panel(&ctx, size, &data, &mut state, Vec::new());
    let confirm =
        find_text(&texts, Some("Revert"), "Revert").expect("the confirm row shows a Revert button");
    assert!(
        find_text(
            &texts,
            None,
            "Restore 1 file to its content before this turn?"
        )
        .is_some(),
        "the confirm row names what will happen"
    );

    let (actions, _) = click(&ctx, size, &data, &mut state, confirm.center());
    let revert_id = actions
        .iter()
        .find_map(|a| match a {
            AgentAction::RevertTurn(id) => Some(*id),
            _ => None,
        })
        .expect("confirming emits RevertTurn");
    assert_eq!(revert_id, id);

    let outcome = ck.revert(revert_id).unwrap();
    assert_eq!(outcome.files, vec!["src/lib.rs".to_string()]);
    checkpoints::reload_buffers(&mut open, &outcome.paths);
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "pub fn version() -> u32 {\n    1\n}\n",
        "the file is restored to its pre-turn content"
    );
    assert_eq!(
        open[0].buffer.text(),
        "pub fn version() -> u32 {\n    1\n}\n",
        "the open editor buffer reloads from the restored file"
    );
    assert!(ck.view_for(Some("s1")).is_empty(), "the checkpoint is gone");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn checkpoint_records_created_file_as_absent() {
    let dir = std::env::temp_dir().join(format!("oxicode-seam-q4-new-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let created = dir.join("notes.txt");
    let mut ck = Checkpoints::new();
    let id = ck.begin_turn(Some("s1".into()), "write notes", Some(&dir), &[], &[], 0);
    std::fs::write(&created, "hello").unwrap();
    let messages = vec![file_edit_message(&created)];
    assert_eq!(ck.observe(Some("s1"), &messages, Some(&dir)), 1);
    assert_eq!(ck.turns()[0].files[0].before, PreTurn::Absent);
    ck.revert(id).unwrap();
    assert!(
        !created.exists(),
        "a file the agent created is deleted on revert"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
