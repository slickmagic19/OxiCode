//! Agent session sidebar, per-conversation cost and two-pane chat routing:
//! store search/filter, persistence, usage accumulation, pane state isolation
//! and pane-data routing through `AgentData::for_session`.

use std::collections::HashMap;

use oxicode::agent::sessions::{
    estimate_cost, session_items, SessionRecord, SessionStore, StoredMessage,
};
use oxicode::agent::types::{AgentStatus, Message, SessionInfo};
use oxicode::ui::agent_panel::AgentData;

fn message(role: &str, text: &str, input: u64, output: u64, cost: f64) -> Message {
    serde_json::from_value(serde_json::json!({
        "info": {
            "role": role,
            "tokens": {"input": input, "output": output},
            "cost": cost,
        },
        "parts": [{"type": "text", "text": text}],
    }))
    .expect("message json")
}

fn ready() -> AgentStatus {
    AgentStatus::Ready {
        version: "7.10.0".into(),
        cli: "kilo".into(),
    }
}

fn server_sessions() -> Vec<SessionInfo> {
    serde_json::from_value(serde_json::json!([
        {"id": "ses_a", "title": "Fix parser bug · 2026-12-28T07:00:00", "time": {"created": 1000, "updated": 2000}},
        {"id": "ses_b", "title": "Draft release notes", "time": {"created": 900, "updated": 1900}},
    ]))
    .unwrap()
}

fn data_with_two_sessions() -> AgentData {
    let mut store = SessionStore::new();
    let server = server_sessions();
    store.upsert_server(&server, "C:/work/app", 5000);
    store.sync_messages(
        "ses_a",
        &[
            message("user", "Why does the parser choke on tabs?", 100, 0, 0.0),
            message(
                "assistant",
                "The tokenizer treats tabs as spaces.",
                200,
                50,
                0.001,
            ),
        ],
        Some("claude-sonnet-4"),
        6000,
    );
    store.sync_messages(
        "ses_b",
        &[
            message("user", "Draft the release notes", 80, 0, 0.0),
            message("assistant", "Draft ready for review.", 120, 40, 0.0005),
        ],
        Some("gpt-4o-mini"),
        7000,
    );
    AgentData {
        status: ready(),
        connected: true,
        sessions: server,
        active: Some("ses_a".to_string()),
        messages: vec![
            message("user", "Why does the parser choke on tabs?", 100, 0, 0.0),
            message(
                "assistant",
                "The tokenizer treats tabs as spaces.",
                200,
                50,
                0.001,
            ),
        ],
        store,
        ..AgentData::default()
    }
}

#[test]
fn session_list_search_filters_title_and_content() {
    let data = data_with_two_sessions();
    let titles = HashMap::new();
    let all = session_items(&data.store, &data.sessions, &titles, "");
    assert_eq!(all.len(), 2);

    let by_title = session_items(&data.store, &data.sessions, &titles, "release");
    assert_eq!(by_title.len(), 1);
    assert_eq!(by_title[0].id, "ses_b");

    let by_body = session_items(&data.store, &data.sessions, &titles, "tokenizer tabs");
    assert_eq!(by_body.len(), 1);
    assert_eq!(by_body[0].id, "ses_a");

    let none = session_items(&data.store, &data.sessions, &titles, "zzz missing");
    assert!(none.is_empty());
}

#[test]
fn cost_is_recorded_per_conversation_and_survives_persistence() {
    let mut data = data_with_two_sessions();
    let a = data.session_usage(Some("ses_a"));
    let b = data.session_usage(Some("ses_b"));
    assert_eq!((a.input, a.output), (300, 50));
    assert!((a.cost - 0.001).abs() < 1e-9);
    assert_eq!((b.input, b.output), (200, 40));
    assert!((b.cost - 0.0005).abs() < 1e-9);

    // A turn with no provider cost estimates from model pricing constants.
    data.store
        .accumulate_usage("ses_b", 1000, 500, 0.0, Some("gpt-4o-mini"));
    let b2 = data.session_usage(Some("ses_b"));
    assert_eq!(b2.input, 1200);
    assert_eq!(b2.output, 540);
    let expected = 0.0005 + estimate_cost("gpt-4o-mini", 1000, 500);
    assert!((b2.cost - expected).abs() < 1e-9);
    assert!(b2.estimated);
    // Session A is untouched by B's accumulation.
    assert_eq!(data.session_usage(Some("ses_a")).input, 300);

    let path = std::env::temp_dir()
        .join("oxicode-agent-sessions-cost")
        .join("agent_sessions.json");
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
    data.store.save_to(&path).expect("save");
    let back = SessionStore::load_from(&path);
    let rec = back.find("ses_b").unwrap();
    assert_eq!(rec.usage.input, 1200);
    assert_eq!(rec.usage.output, 540);
    assert!((rec.usage.cost - expected).abs() < 1e-9);
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn persistence_round_trip_new_and_old_formats() {
    let data = data_with_two_sessions();
    let json = data.store.to_json();
    let back = SessionStore::parse(&json);
    assert_eq!(back, data.store);
    assert_eq!(back.messages_for("ses_b").len(), 2);

    // Old format: settings-held titles map.
    let old =
        SessionStore::parse(r#"{"session_titles":{"s1":"Old name"},"pinned_sessions":["s1"]}"#);
    assert_eq!(old.find("s1").unwrap().title, "Old name");
    assert!(old.find("s1").unwrap().pinned);

    // Old format: legacy server session array.
    let arr = SessionStore::parse(
        r#"[{"id":"s2","title":"Legacy session","time":{"created":1,"updated":2}}]"#,
    );
    assert_eq!(arr.find("s2").unwrap().title, "Legacy session");

    // A brand-new record still renders and serializes cleanly.
    let rec = SessionRecord::new("s3");
    let stored = StoredMessage {
        role: "user".into(),
        text: "hi".into(),
        ..Default::default()
    };
    assert_eq!(rec.display_title(), "New chat");
    assert_eq!(stored.to_message().plain_text(), "hi");
}

#[test]
fn session_data_routes_transcripts_by_session() {
    let data = data_with_two_sessions();
    let live_a = data.for_session(Some("ses_a"));
    assert_eq!(live_a.active.as_deref(), Some("ses_a"));
    assert_eq!(live_a.messages.len(), 2);
    assert!(live_a.messages[0].plain_text().contains("parser choke"));

    let cached_b = data.for_session(Some("ses_b"));
    assert_eq!(cached_b.active.as_deref(), Some("ses_b"));
    assert_eq!(cached_b.messages.len(), 2);
    assert!(cached_b.messages[0].plain_text().contains("release notes"));
    // Rendering pane B never changes the live pane A data.
    assert_eq!(data.active.as_deref(), Some("ses_a"));
    assert!(data.messages[0].plain_text().contains("parser choke"));

    let empty = data.for_session(None);
    assert!(empty.messages.is_empty());
    assert!(empty.active.is_none());

    // Usage for the live session prefers the live transcript totals.
    let usage = data.session_usage(Some("ses_b"));
    assert_eq!(usage.input, 200);
    assert!(data.session_message_count(Some("ses_b")) == 2);
}

#[test]
fn close_hides_the_tab_without_deleting_the_saved_chat() {
    use oxicode::ui::agent_panel::{close_session_tab, neighbour_after_close, open_sessions};
    let mut data = data_with_two_sessions();
    assert_eq!(open_sessions(&data).len(), 2);

    // Closing the active chat keeps its record and activates the neighbour.
    let next = close_session_tab(&mut data, "ses_a");
    assert_eq!(next.as_deref(), Some("ses_b"));
    assert_eq!(data.active.as_deref(), Some("ses_b"));
    assert!(
        data.store.find("ses_a").is_some(),
        "closing a chat never deletes its saved record"
    );
    assert!(data.store.is_closed("ses_a"));
    assert!(
        data.messages.is_empty(),
        "the closed transcript leaves the pane"
    );
    let open: Vec<String> = open_sessions(&data)
        .into_iter()
        .map(|s| s.id.clone())
        .collect();
    assert_eq!(open, vec!["ses_b".to_string()]);

    // Closing the last tab leaves the empty new-chat state.
    let none = close_session_tab(&mut data, "ses_b");
    assert!(none.is_none());
    assert!(data.active.is_none());
    assert!(data.messages.is_empty());
    assert!(open_sessions(&data).is_empty());
    assert_eq!(data.store.sessions.len(), 2, "no record was deleted");
    assert!(neighbour_after_close(&data, "ses_a").is_none());

    // Closed tabs survive a store round trip.
    let parsed = SessionStore::parse(&data.store.to_json());
    assert!(parsed.is_closed("ses_a"));
    assert!(parsed.is_closed("ses_b"));
    assert_eq!(parsed.sessions.len(), 2);
}

#[test]
fn reopening_from_history_adds_the_tab_back_without_duplicates() {
    use oxicode::ui::agent_panel::{close_session_tab, open_sessions, reopen_session_tab};
    let mut data = data_with_two_sessions();
    let _ = close_session_tab(&mut data, "ses_a");
    assert_eq!(open_sessions(&data).len(), 1);

    // Reopening the closed chat brings its tab back once and activates it.
    assert!(reopen_session_tab(&mut data, "ses_a"));
    assert_eq!(data.active.as_deref(), Some("ses_a"));
    let ids: Vec<&str> = open_sessions(&data)
        .into_iter()
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(ids, vec!["ses_a", "ses_b"]);

    // Reopening an already-open chat never duplicates its tab.
    assert!(!reopen_session_tab(&mut data, "ses_a"));
    let ids: Vec<&str> = open_sessions(&data)
        .into_iter()
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(ids, vec!["ses_a", "ses_b"], "no duplicate tabs");
}

#[test]
fn history_search_filters_by_title_and_message_content() {
    let data = data_with_two_sessions();
    let all = data.store.filtered("");
    assert_eq!(all.len(), 2);

    let by_title = data.store.filtered("release");
    assert_eq!(by_title.len(), 1);
    assert_eq!(by_title[0].id, "ses_b");

    let by_body = data.store.filtered("tokenizer tabs");
    assert_eq!(by_body.len(), 1);
    assert_eq!(by_body[0].id, "ses_a");

    assert!(data.store.filtered("zzz missing").is_empty());
}

#[test]
fn confirmed_delete_removes_the_record_and_hands_over_the_active_tab() {
    use oxicode::ui::agent_panel::delete_session_record;
    let mut data = data_with_two_sessions();
    let removed = delete_session_record(&mut data, "ses_a").expect("record removed");
    assert_eq!(removed.id, "ses_a");
    assert!(
        data.store.find("ses_a").is_none(),
        "confirmed delete removes the saved chat"
    );
    assert!(data.sessions.iter().all(|s| s.id != "ses_a"));
    assert_eq!(data.active.as_deref(), Some("ses_b"));
    assert!(data.messages.is_empty());
    assert_eq!(data.store.sessions.len(), 1);

    // Deleting the last remaining chat clears the active slot.
    let _ = delete_session_record(&mut data, "ses_b");
    assert!(data.active.is_none());
    assert!(data.store.sessions.is_empty());
    assert!(data.store.closed_tabs.is_empty());
}
