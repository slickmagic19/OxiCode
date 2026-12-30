//! Chatbox chrome: no slim header bar, no Chats/Templates/Split controls;
//! chats switch from the session tab strip and no usage strip is painted.

use egui::{pos2, vec2, Context, RawInput, Rect};
use oxicode::agent::sessions::SessionStore;
use oxicode::agent::types::{AgentStatus, Message, SessionInfo};
use oxicode::theme::{self, DARK};
use oxicode::ui::agent_panel::{self, AgentData, AgentPrefs, AgentUi};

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
}

const SIZE: egui::Vec2 = egui::Vec2::new(1280.0, 720.0);
const PANEL_W: f32 = 560.0;

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn run(ctx: &Context, events: Vec<egui::Event>, data: &AgentData, state: &mut AgentUi) -> Frame {
    run_sized(ctx, SIZE.x, SIZE.y, events, data, state)
}

fn run_sized(
    ctx: &Context,
    width: f32,
    height: f32,
    events: Vec<egui::Event>,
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
    let mut output = ctx.run_ui(input, |ui| {
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(panel)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let _ = agent_panel::show(&mut child, data, state, &DARK, prefs());
    });
    output.textures_delta.clear();
    Frame { output }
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

#[test]
fn chatbox_header_and_its_controls_are_gone() {
    let ctx = context();
    let data = sample_data();
    let mut state = AgentUi::new();
    for _ in 0..3 {
        run(&ctx, Vec::new(), &data, &mut state);
    }
    let frame = run(&ctx, Vec::new(), &data, &mut state);
    let labels: Vec<String> = texts(&frame.output).into_iter().map(|(t, _)| t).collect();
    for gone in ["Chats", "Templates", "Split", "Close", "Prompt templates"] {
        assert!(
            !labels.iter().any(|t| t == gone),
            "{gone:?} must not be painted in the chatbox: {labels:?}"
        );
    }
    assert!(
        !labels.iter().any(|t| t.contains("Search chats")),
        "no chat search field: {labels:?}"
    );
    assert!(
        labels.iter().any(|t| t == "Fix parser bug"),
        "active chat tab stays in the session strip: {labels:?}"
    );
    assert!(
        labels.iter().any(|t| t.starts_with("Draft release")),
        "other chat tabs stay in the session strip: {labels:?}"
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
            msg_rect.top() < 100.0,
            "transcript starts right under the session strip with no header at {w}x{h}: top {}",
            msg_rect.top()
        );
    }
}
