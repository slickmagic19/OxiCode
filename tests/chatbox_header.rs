//! Chatbox header rework: no persistent chat list column at rest, Chats and
//! Templates header popups (open/close, search filter, insert, manager entry).

use egui::{pos2, vec2, Context, Event, Key, Modifiers, PointerButton, RawInput, Rect};
use oxicode::agent::sessions::SessionStore;
use oxicode::agent::types::{AgentStatus, Message, SessionInfo};
use oxicode::config::PromptTemplate;
use oxicode::theme::{self, DARK};
use oxicode::ui::agent_panel::{self, AgentAction, AgentData, AgentPrefs, AgentUi};

fn prefs() -> AgentPrefs<'static> {
    AgentPrefs {
        model: None,
        agent_name: Some("build"),
        full_auto: false,
        free_only: true,
        reasoning: None,
        pinned: &[],
    }
}

fn message(role: &str, text: &str) -> Message {
    serde_json::from_value(serde_json::json!({
        "info": {"role": role},
        "parts": [{"type": "text", "text": text}],
    }))
    .expect("message json")
}

fn message_with_usage(role: &str, text: &str, input: u64, output: u64) -> Message {
    serde_json::from_value(serde_json::json!({
        "info": {"role": role, "tokens": {"input": input, "output": output}, "cost": 0.0},
        "parts": [{"type": "text", "text": text}],
    }))
    .expect("message json")
}

fn sample_data() -> AgentData {
    let server: Vec<SessionInfo> = serde_json::from_value(serde_json::json!([
        {"id": "ses_a", "title": "Fix parser bug", "time": {"created": 1798441000000u64, "updated": 1798444200000u64}},
        {"id": "ses_b", "title": "Draft release notes", "time": {"created": 1798440000000u64, "updated": 1798443600000u64}},
    ]))
    .unwrap();
    let mut store = SessionStore::new();
    store.upsert_server(&server, "C:/work/app", 1798444300000);
    store.sync_messages(
        "ses_a",
        &[
            message("user", "Why does the parser choke on tabs?"),
            message_with_usage(
                "assistant",
                "The tokenizer treats tabs as spaces.",
                30500,
                11,
            ),
        ],
        None,
        1798444400000,
    );
    store.sync_messages(
        "ses_b",
        &[
            message("user", "Write the v0.1.28 changelog"),
            message("assistant", "Drafted the release notes for review."),
        ],
        None,
        1798444500000,
    );
    AgentData {
        status: AgentStatus::Ready {
            version: "7.10.0".into(),
            cli: "kilo".into(),
        },
        connected: true,
        sessions: server,
        active: Some("ses_a".into()),
        messages: store.messages_for("ses_a"),
        store,
        ..AgentData::default()
    }
}

struct Frame {
    output: egui::FullOutput,
    actions: Vec<AgentAction>,
}

const SIZE: egui::Vec2 = egui::Vec2::new(1280.0, 720.0);
const PANEL_W: f32 = 560.0;

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn run(ctx: &Context, events: Vec<Event>, data: &AgentData, state: &mut AgentUi) -> Frame {
    run_sized(ctx, SIZE.x, SIZE.y, events, data, state)
}

fn run_sized(
    ctx: &Context,
    width: f32,
    height: f32,
    events: Vec<Event>,
    data: &AgentData,
    state: &mut AgentUi,
) -> Frame {
    let panel = Rect::from_min_size(pos2(width - PANEL_W, 0.0), vec2(PANEL_W, height));
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, height))),
        events,
        focused: true,
        ..Default::default()
    };
    let mut actions: Vec<AgentAction> = Vec::new();
    let mut output = ctx.run_ui(input, |ui| {
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(panel)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        actions = agent_panel::show(&mut child, data, state, &DARK, prefs());
    });
    output.textures_delta.clear();
    Frame { output, actions }
}

fn texts(output: &egui::FullOutput) -> Vec<(String, Rect)> {
    output
        .shapes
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

fn click_events(pos: egui::Pos2) -> (Vec<Event>, Vec<Event>) {
    let press = vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        },
    ];
    let release = vec![Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    }];
    (press, release)
}

fn click_text(
    ctx: &Context,
    data: &AgentData,
    state: &mut AgentUi,
    label: &str,
) -> Vec<AgentAction> {
    for _ in 0..2 {
        run(ctx, Vec::new(), data, state);
    }
    let frame = run(ctx, Vec::new(), data, state);
    let (_, rect) = texts(&frame.output)
        .into_iter()
        .find(|(t, _)| t == label)
        .unwrap_or_else(|| {
            let all: Vec<String> = texts(&frame.output).into_iter().map(|(t, _)| t).collect();
            panic!("label {label:?} painted; got {all:?}")
        });
    let (press, release) = click_events(rect.center());
    run(ctx, press, data, state);
    run(ctx, release, data, state).actions
}

#[test]
fn panel_paints_no_persistent_chat_column_at_rest() {
    let ctx = context();
    let data = sample_data();
    let mut state = AgentUi::new();
    for _ in 0..3 {
        run(&ctx, Vec::new(), &data, &mut state);
    }
    let frame = run(&ctx, Vec::new(), &data, &mut state);
    let labels: Vec<String> = texts(&frame.output).into_iter().map(|(t, _)| t).collect();
    assert!(
        labels.iter().any(|t| t == "Fix parser bug"),
        "title in header"
    );
    assert!(
        labels.iter().any(|t| t == "Chats"),
        "Chats header button is present"
    );
    assert!(
        labels.iter().any(|t| t == "Templates"),
        "Templates header button is present"
    );
    assert!(
        !labels.iter().any(|t| t == "Draft release notes"),
        "inactive sessions are not painted at rest: {labels:?}"
    );
    assert!(
        !labels.iter().any(|t| t.contains("Search chats")),
        "no persistent search field: {labels:?}"
    );
    assert!(
        !labels.iter().any(|t| t == "No saved chats yet"),
        "no persistent chat list column: {labels:?}"
    );
}

#[test]
fn chats_popup_opens_on_header_button() {
    let ctx = context();
    let data = sample_data();
    let mut state = AgentUi::new();
    click_text(&ctx, &data, &mut state, "Chats");
    assert!(state.chats_popup_open, "clicking Chats opens the popup");
    let frame = run(&ctx, Vec::new(), &data, &mut state);
    let labels: Vec<String> = texts(&frame.output).into_iter().map(|(t, _)| t).collect();
    assert!(labels.iter().any(|t| t == "Fix parser bug"));
    assert!(
        labels.iter().any(|t| t == "Draft release notes"),
        "popup lists sessions: {labels:?}"
    );
    assert!(labels.iter().any(|t| t.contains("New chat")));
    // Clicking the same button closes it again.
    click_text(&ctx, &data, &mut state, "Chats");
    assert!(!state.chats_popup_open, "second click closes the popup");
}

#[test]
fn chats_popup_search_filters_and_selecting_switches_chat() {
    let ctx = context();
    let data = sample_data();
    let mut state = AgentUi::new();
    click_text(&ctx, &data, &mut state, "Chats");
    assert!(state.chats_popup_open);
    // The search input is auto-focused on open: typing lands in it.
    run(&ctx, Vec::new(), &data, &mut state);
    run(
        &ctx,
        vec![Event::Text("changelog".into())],
        &data,
        &mut state,
    );
    assert_eq!(state.chats_search, "changelog");
    let frame = run(&ctx, Vec::new(), &data, &mut state);
    let labels: Vec<String> = texts(&frame.output).into_iter().map(|(t, _)| t).collect();
    assert!(
        labels.iter().any(|t| t == "Draft release notes"),
        "matching session stays: {labels:?}"
    );
    assert!(
        !labels.iter().any(|t| t.contains("07:53 · 2 msg")),
        "non-matching session row is filtered out: {labels:?}"
    );
    let actions = click_text(&ctx, &data, &mut state, "Draft release notes");
    assert!(
        actions
            .iter()
            .any(|a| matches!(a, AgentAction::SelectSession(id) if id == "ses_b")),
        "picking a session emits SelectSession"
    );
    assert!(!state.chats_popup_open, "picking a chat closes the popup");
}

#[test]
fn chats_popup_escape_closes() {
    let ctx = context();
    let data = sample_data();
    let mut state = AgentUi::new();
    click_text(&ctx, &data, &mut state, "Chats");
    assert!(state.chats_popup_open);
    run(
        &ctx,
        vec![Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
        &data,
        &mut state,
    );
    assert!(!state.chats_popup_open, "Escape closes the chats popup");
}

#[test]
fn templates_popup_inserts_and_opens_manager() {
    let ctx = context();
    let data = sample_data();
    let mut state = AgentUi::new();
    state.templates = vec![
        PromptTemplate {
            name: "Review diff".into(),
            prompt: "Review the diff and list risks".into(),
        },
        PromptTemplate {
            name: "Write tests".into(),
            prompt: "Add unit tests for this change".into(),
        },
    ];
    click_text(&ctx, &data, &mut state, "Templates");
    assert!(state.templates_popup_open);
    let _ = click_text(&ctx, &data, &mut state, "Review diff");
    assert_eq!(state.composer, "Review the diff and list risks");
    assert!(!state.templates_popup_open, "inserting closes the popup");
    let _ = click_text(&ctx, &data, &mut state, "Templates");
    assert!(state.templates_popup_open);
    let _ = click_text(&ctx, &data, &mut state, "Manage Prompt Templates…");
    assert!(state.templates_open, "manager entry opens the manager");
    assert!(!state.templates_popup_open);
}

#[test]
fn pane_b_keeps_its_own_popups_in_split_view() {
    let ctx = context();
    let data = sample_data();
    let mut state = AgentUi::new();
    state.split = true;
    state.pane_sessions = [Some("ses_a".into()), Some("ses_b".into())];
    let second = state.pane_ui_mut(1);
    second.templates = vec![PromptTemplate {
        name: "Pane B template".into(),
        prompt: "From pane B".into(),
    }];
    second.templates_popup_open = true;
    for _ in 0..2 {
        run(&ctx, Vec::new(), &data, &mut state);
    }
    let frame = run(&ctx, Vec::new(), &data, &mut state);
    let all: Vec<String> = texts(&frame.output).into_iter().map(|(t, _)| t).collect();
    assert!(
        all.iter().any(|t| t == "Pane B template"),
        "pane B's templates popup renders its own list: {all:?}"
    );
}

#[test]
fn usage_strip_is_not_painted_at_rest() {
    for (w, h) in [(1280.0, 720.0), (1000.0, 620.0)] {
        let ctx = context();
        let data = sample_data();
        let mut state = AgentUi::new();
        for _ in 0..3 {
            run_sized(&ctx, w, h, Vec::new(), &data, &mut state);
        }
        let frame = run_sized(&ctx, w, h, Vec::new(), &data, &mut state);
        let painted = texts(&frame.output);
        let labels: Vec<String> = painted.iter().map(|(t, _)| t.clone()).collect();
        assert!(
            !labels.iter().any(|t| t.contains(" in / ")),
            "usage strip must not be painted at {w}x{h}: {labels:?}"
        );
        assert!(
            !labels.iter().any(|t| t.contains("No token usage recorded")),
            "no usage placeholder at {w}x{h}: {labels:?}"
        );
        let (_, msg_rect) = painted
            .iter()
            .find(|(t, _)| t.contains("Why does the parser choke on tabs?"))
            .unwrap_or_else(|| panic!("first message painted at {w}x{h}: {labels:?}"));
        assert!(
            msg_rect.top() < 124.0,
            "transcript starts right under the header (no 20px strip) at {w}x{h}: top {}",
            msg_rect.top()
        );
    }
}

#[test]
fn split_panes_paint_no_usage_line_at_rest() {
    for (w, h) in [(1280.0, 720.0), (1000.0, 620.0)] {
        let ctx = context();
        let data = sample_data();
        let mut state = AgentUi::new();
        state.split = true;
        state.focused_pane = 0;
        state.pane_sessions = [Some("ses_a".into()), Some("ses_b".into())];
        for _ in 0..3 {
            run_sized(&ctx, w, h, Vec::new(), &data, &mut state);
        }
        let frame = run_sized(&ctx, w, h, Vec::new(), &data, &mut state);
        let labels: Vec<String> = texts(&frame.output).into_iter().map(|(t, _)| t).collect();
        assert!(
            !labels.iter().any(|t| t.contains(" in / ")),
            "split pane headers paint no usage line at {w}x{h}: {labels:?}"
        );
        assert!(
            !labels.iter().any(|t| t.contains("No token usage recorded")),
            "no usage placeholder in split view at {w}x{h}: {labels:?}"
        );
    }
}
