//! Agent composer `@file` mentions and saved prompt templates: parsing and
//! expansion unit tests plus headless render tests for the pickers.

use egui::{pos2, vec2, Context, Event, Modifiers, RawInput, Rect};
use oxicode::agent::types::AgentStatus;
use oxicode::config::PromptTemplate;
use oxicode::theme::{self, DARK};
use oxicode::ui::agent_panel::composer::{active_mention, apply_mention, mention_matches, Picker};
use oxicode::ui::agent_panel::{self, AgentData, AgentPrefs, AgentUi};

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
        ..AgentData::default()
    }
}

struct Frame {
    output: egui::FullOutput,
    actions: Vec<agent_panel::AgentAction>,
}

fn panel_rect(size: egui::Vec2, panel_w: f32) -> Rect {
    Rect::from_min_size(pos2(size.x - panel_w, 0.0), vec2(panel_w, size.y))
}

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn run(
    ctx: &Context,
    size: egui::Vec2,
    panel: Rect,
    events: Vec<Event>,
    state: &mut AgentUi,
) -> Frame {
    let data = ready_data();
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
        events,
        ..Default::default()
    };
    let mut actions: Vec<agent_panel::AgentAction> = Vec::new();
    let mut output = ctx.run_ui(input, |ui| {
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(panel)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let mut out = Vec::new();
        if agent_panel::composer::composer(&mut child, &data, state, &DARK, prefs(), &mut out) {
            out.push(agent_panel::AgentAction::Send);
        }
        actions = out;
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

#[test]
fn mention_tokens_respect_word_boundaries() {
    let tokens = agent_panel::mention_tokens(
        "check @src/lib.rs and (@README.md), mail foo@bar.com, @missing.txt.",
    );
    assert_eq!(tokens, vec!["src/lib.rs", "README.md", "missing.txt"]);
    assert!(agent_panel::mention_tokens("@src/lib.rs again @src/lib.rs").len() == 1);
}

#[test]
fn mention_expansion_attaches_workspace_files_only() {
    let root = std::env::temp_dir().join(format!("oxicode-mentions-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/main.rs"), "fn main() {}").unwrap();
    let big = root.join("big.txt");
    std::fs::write(
        &big,
        vec![b'x'; agent_panel::MAX_MENTION_BYTES as usize + 1],
    )
    .unwrap();
    std::fs::write(root.join("..").join("outside-secret.txt"), "secret").unwrap();

    let text = "read @src/main.rs and @big.txt, skip @nope.rs and @../outside-secret.txt";
    let (atts, notices) = agent_panel::mention_attachments(text, Some(&root));
    assert_eq!(atts.len(), 1, "only the real small workspace file attaches");
    assert_eq!(atts[0].name, "main.rs");
    assert_eq!(atts[0].content, "fn main() {}");
    assert_eq!(
        agent_panel::attachment_block(&atts[0]),
        "\n\nAttached file: main.rs\n```\nfn main() {}\n```"
    );
    assert_eq!(notices.len(), 1);
    assert!(
        notices[0].contains("big.txt"),
        "oversize notice names the file"
    );

    let (none, no_notices) = agent_panel::mention_attachments(text, None);
    assert!(none.is_empty() && no_notices.is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn active_mention_finds_query_before_caret() {
    let text = "look at @src/li";
    let end = text.chars().count();
    assert_eq!(
        active_mention(text, end),
        Some((8, end, "src/li".to_string()))
    );
    assert_eq!(active_mention("mail foo@bar", 12), None);
    assert_eq!(active_mention("@src/lib.rs now", 16), None);
    assert_eq!(active_mention("@", 1), Some((0, 1, String::new())));
}

#[test]
fn apply_mention_replaces_token_and_keeps_spacing() {
    let text = "look @src/li now";
    let start = 5;
    let end = text.chars().count() - 4; // covers "@src/li"
    assert_eq!(
        apply_mention(text, start, end, "src/lib.rs"),
        "look @src/lib.rs now"
    );
    assert_eq!(apply_mention("@", 0, 1, "src/lib.rs"), "@src/lib.rs ");
}

#[test]
fn mention_matches_rank_by_fuzzy_score() {
    let files: Vec<String> = [
        "src/lib.rs",
        "README.md",
        "src/agent/mod.rs",
        "docs/readme-notes.md",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let m = mention_matches(&files, "lib", 10);
    assert_eq!(m.first().map(String::as_str), Some("src/lib.rs"));
    let m = mention_matches(&files, "rm", 10);
    assert!(m.contains(&"README.md".to_string()));
    assert_eq!(mention_matches(&files, "", 2).len(), 2);
    assert!(mention_matches(&files, "zzzz", 10).is_empty());
}

#[test]
fn typing_at_opens_picker_and_enter_inserts_mention() {
    for (size, panel_w) in [(vec2(1280.0, 720.0), 440.0), (vec2(1000.0, 620.0), 400.0)] {
        let panel = panel_rect(size, panel_w);
        let ctx = context();
        let mut state = AgentUi::new();
        state.mention_files = vec!["src/lib.rs".into(), "README.md".into()];
        state.focus_composer = true;
        for _ in 0..3 {
            run(&ctx, size, panel, Vec::new(), &mut state);
        }
        let typed = run(&ctx, size, panel, vec![Event::Text("@".into())], &mut state);
        assert_eq!(state.composer, "@", "the @ lands in the prompt");
        let after = run(&ctx, size, panel, Vec::new(), &mut state);
        let labels = texts(&after.output);
        assert!(
            labels.iter().any(|(t, _)| t == "src/lib.rs"),
            "mention picker lists workspace files: {:?}",
            labels.iter().map(|(t, _)| t).collect::<Vec<_>>()
        );
        assert!(
            labels.iter().any(|(t, _)| t == "README.md"),
            "mention picker lists every matching file"
        );
        let _ = typed;

        let enter = Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let accepted = run(&ctx, size, panel, vec![enter], &mut state);
        assert!(
            !accepted
                .actions
                .iter()
                .any(|a| matches!(a, agent_panel::AgentAction::Send)),
            "Enter accepts the mention instead of sending"
        );
        assert_eq!(state.composer, "@src/lib.rs ");
        for _ in 0..2 {
            run(&ctx, size, panel, Vec::new(), &mut state);
        }
    }
}

#[test]
fn templates_popover_applies_saved_template() {
    for (size, panel_w) in [(vec2(1280.0, 720.0), 440.0), (vec2(1000.0, 620.0), 400.0)] {
        let panel = panel_rect(size, panel_w);
        let ctx = context();
        let mut state = AgentUi::new();
        state.composer = "draft prompt".into();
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
        state.picker = Some(Picker::Templates);
        for _ in 0..2 {
            run(&ctx, size, panel, Vec::new(), &mut state);
        }
        let frame = run(&ctx, size, panel, Vec::new(), &mut state);
        let labels = texts(&frame.output);
        let row = labels
            .iter()
            .find(|(t, _)| t == "Review diff")
            .cloned()
            .unwrap_or_else(|| {
                panic!(
                    "templates popover lists saved templates: {:?}",
                    labels.iter().map(|(t, _)| t).collect::<Vec<_>>()
                )
            });
        let click = row.1.center();
        let events = vec![
            Event::PointerMoved(click),
            Event::PointerButton {
                pos: click,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ];
        run(&ctx, size, panel, events, &mut state);
        let release = vec![Event::PointerButton {
            pos: click,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }];
        run(&ctx, size, panel, release, &mut state);
        assert_eq!(state.composer, "Review the diff and list risks");
        assert_eq!(state.picker, None, "applying a template closes the popover");
    }
}
