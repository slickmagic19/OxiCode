//! Regression checks for the agent composer: a long prompt must stay inside
//! the card's text area and scroll there, never painting over the footer chips
//! or the send control.

use egui::{pos2, vec2, Context, Event, Modifiers, RawInput, Rect};
use oxicode::agent::types::AgentStatus;
use oxicode::theme::{self, DARK};
use oxicode::ui::agent_panel::{self, AgentData, AgentPrefs, AgentUi};

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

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

fn long_prompt() -> String {
    let mut text = String::from(
        "Study this file. This is an undergraduate thesis. The abstract names a single \
         needle-topic in the title that wraps across several lines of the card.",
    );
    for i in 1..=34 {
        text.push_str(&format!(
            "\n{i:02}. needle row {i}: review the section heading and record the key points"
        ));
    }
    text
}

fn panel_rect(size: egui::Vec2, panel_w: f32) -> Rect {
    Rect::from_min_size(pos2(size.x - panel_w, 0.0), vec2(panel_w, size.y))
}

struct Frame {
    output: egui::FullOutput,
    actions: Vec<agent_panel::AgentAction>,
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

fn shapes_inside(output: &egui::FullOutput, size: egui::Vec2) {
    let bounds = Rect::from_min_size(pos2(0.0, 0.0), size);
    for shape in &output.shapes {
        let painted = shape
            .shape
            .visual_bounding_rect()
            .intersect(shape.clip_rect);
        if !painted.is_positive() {
            continue;
        }
        assert!(
            bounds.expand(8.0).contains_rect(painted),
            "shape painted outside the window: {painted:?}"
        );
    }
}

/// Visible (clipped) rects of every galley painting the prompt text.
fn prompt_rects(output: &egui::FullOutput) -> Vec<Rect> {
    output
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::epaint::Shape::Text(t) if t.galley.text().contains("needle") => {
                Some(s.shape.visual_bounding_rect().intersect(s.clip_rect))
            }
            _ => None,
        })
        .collect()
}

fn prompt_galley(output: &egui::FullOutput) -> Option<(egui::Rect, egui::Rect)> {
    output.shapes.iter().find_map(|s| match &s.shape {
        egui::epaint::Shape::Text(t) if t.galley.text().contains("needle") => {
            Some((Rect::from_min_size(t.pos, t.galley.size()), s.clip_rect))
        }
        _ => None,
    })
}

fn card_and_footer(panel: Rect, state: &AgentUi, ctx: &Context) -> (Rect, Rect) {
    let card_top = panel.top() + 6.0;
    let card_h = agent_panel::composer::card_height(ctx, state, panel.width());
    let card = Rect::from_min_max(
        pos2(panel.left() + 14.0, card_top),
        pos2(panel.right() - 14.0, card_top + card_h),
    );
    let text = agent_panel::composer::text_area(ctx, state, panel, card_top);
    assert!(card.contains_rect(text), "text area sits inside the card");
    assert!(
        (text.bottom() - (card.bottom() - 50.0)).abs() < 0.01,
        "the footer lane starts right below the text area"
    );
    let footer = Rect::from_min_max(
        pos2(text.left(), card.bottom() - 50.0),
        pos2(text.right(), card.bottom()),
    );
    (card, footer)
}

#[test]
fn long_prompt_is_capped_and_clipped_to_its_text_area() {
    for size in [vec2(1280.0, 720.0), vec2(1000.0, 620.0)] {
        let ctx = context();
        let panel_w = if size.x > 1100.0 { 440.0 } else { 400.0 };
        let panel = panel_rect(size, panel_w);
        let mut state = AgentUi::new();
        state.composer = long_prompt();

        for _ in 0..3 {
            run(&ctx, size, panel, Vec::new(), &mut state);
        }
        let frame = run(&ctx, size, panel, Vec::new(), &mut state);
        shapes_inside(&frame.output, size);

        let (card, footer) = card_and_footer(panel, &state, &ctx);
        let text_rect = agent_panel::composer::text_area(&ctx, &state, panel, panel.top() + 6.0);

        // The card stops at MAX_ROWS (8) no matter how long the prompt is.
        let mut eight = AgentUi::new();
        eight.composer = (1..=8).map(|i| format!("row {i}\n")).collect();
        assert_eq!(
            card.height(),
            agent_panel::composer::card_height(&ctx, &eight, panel.width()),
            "a 36-line prompt caps at the same card height as an 8-row one"
        );
        assert!(
            card.height() <= 8.0 * 20.0 + 60.0,
            "card capped at eight rows"
        );
        assert!(
            (text_rect.height() - 8.0 * 19.5).abs() < 0.01,
            "text area is eight rows tall, got {}",
            text_rect.height()
        );

        // The full galley is taller than its viewport, so clipping is doing work.
        let (full, clip) = prompt_galley(&frame.output).expect("prompt text was painted");
        assert!(
            full.height() > text_rect.height() + 40.0,
            "a 36-line prompt should overflow the eight-row field ({} vs {})",
            full.height(),
            text_rect.height()
        );
        assert!(text_rect.expand(1.5).contains_rect(clip));

        // No prompt glyph (as painted, after clipping) escapes the text area.
        let rects = prompt_rects(&frame.output);
        assert!(!rects.is_empty());
        for r in &rects {
            assert!(
                text_rect.expand(1.5).contains_rect(*r),
                "prompt painted outside its text area: {r:?} vs {text_rect:?}"
            );
            assert!(
                r.bottom() <= text_rect.bottom() + 1.5,
                "prompt glyphs below the text area: {r:?}"
            );
            assert!(
                r.bottom() <= footer.top() + 0.5,
                "prompt overlaps the footer lane: {r:?} vs {footer:?}"
            );
        }

        // The send control is painted in the footer and nothing covers it.
        let row = Rect::from_min_max(
            pos2(text_rect.left(), card.bottom() - 44.0),
            pos2(text_rect.right(), card.bottom() - 12.0),
        );
        let send =
            Rect::from_center_size(pos2(row.right() - 16.0, row.center().y), vec2(32.0, 32.0));
        let mut send_painted = false;
        for s in &frame.output.shapes {
            if let egui::epaint::Shape::Rect(r) = &s.shape {
                if send.expand(2.0).contains_rect(r.rect) && r.fill == DARK.accent {
                    send_painted = true;
                }
            }
        }
        assert!(send_painted, "the send control is painted in the footer");
        for r in &rects {
            assert!(!r.intersects(send), "prompt covers the send control");
        }

        // Chips still render in the footer, untouched by the prompt.
        let chip_labels: Vec<String> = frame
            .output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::epaint::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect();
        assert!(
            chip_labels.iter().any(|t| t == "Build"),
            "agent chip label painted: {chip_labels:?}"
        );
        assert!(
            chip_labels.iter().any(|t| t == "Auto"),
            "model chip label painted: {chip_labels:?}"
        );
    }
}

#[test]
fn short_prompt_keeps_the_two_row_card() {
    let size = vec2(1280.0, 720.0);
    let panel = panel_rect(size, 440.0);
    let ctx = context();
    let mut state = AgentUi::new();
    state.composer = "a short needle prompt".to_string();
    for _ in 0..2 {
        run(&ctx, size, panel, Vec::new(), &mut state);
    }
    let frame = run(&ctx, size, panel, Vec::new(), &mut state);
    shapes_inside(&frame.output, size);

    let (card, _) = card_and_footer(panel, &state, &ctx);
    assert!((card.height() - (12.0 + 2.0 * 19.5 + 50.0)).abs() < 0.01);
    let text_rect = agent_panel::composer::text_area(&ctx, &state, panel, panel.top() + 6.0);
    let (full, _) = prompt_galley(&frame.output).expect("short prompt painted");
    assert!(
        full.height() <= text_rect.height() + 0.5,
        "short prompt fits without scrolling: {} vs {}",
        full.height(),
        text_rect.height()
    );
    for r in prompt_rects(&frame.output) {
        assert!(text_rect.expand(1.5).contains_rect(r));
    }

    // The hint text renders when the prompt is empty.
    let mut empty = AgentUi::new();
    empty.composer = "needle-free".to_string();
    empty.composer.clear();
    for _ in 0..2 {
        run(&ctx, size, panel, Vec::new(), &mut empty);
    }
    let frame = run(&ctx, size, panel, Vec::new(), &mut empty);
    let hint = frame.output.shapes.iter().any(|s| match &s.shape {
        egui::epaint::Shape::Text(t) => t.galley.text().contains("Ask, build, refactor"),
        _ => false,
    });
    assert!(hint, "hint text painted for an empty prompt");
}

#[test]
fn wheel_scrolls_the_prompt_inside_the_text_area() {
    let size = vec2(1280.0, 720.0);
    let panel = panel_rect(size, 440.0);
    let ctx = context();
    let mut state = AgentUi::new();
    state.composer = long_prompt();
    for _ in 0..3 {
        run(&ctx, size, panel, Vec::new(), &mut state);
    }
    let before = run(&ctx, size, panel, Vec::new(), &mut state);
    let (top_pos, _) = prompt_galley(&before.output).expect("prompt painted");
    let text_rect = agent_panel::composer::text_area(&ctx, &state, panel, panel.top() + 6.0);

    let hover = text_rect.center();
    let events = vec![
        Event::PointerMoved(hover),
        Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -120.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: Modifiers::NONE,
        },
    ];
    let mut moved = false;
    let mut after_pos = top_pos;
    for _ in 0..3 {
        let f = run(&ctx, size, panel, events.clone(), &mut state);
        let (pos, _) = prompt_galley(&f.output).expect("prompt painted");
        if pos.top() < top_pos.top() - 1.0 {
            moved = true;
            after_pos = pos;
        }
        for r in prompt_rects(&f.output) {
            assert!(
                text_rect.expand(1.5).contains_rect(r),
                "scrolled prompt escaped its text area: {r:?}"
            );
        }
    }
    assert!(
        moved,
        "wheel over the composer scrolled the prompt: {top_pos:?} -> {after_pos:?}"
    );
}

#[test]
fn typing_keeps_the_caret_inside_the_text_area() {
    let size = vec2(1280.0, 720.0);
    let panel = panel_rect(size, 440.0);
    let ctx = context();
    let mut state = AgentUi::new();
    state.composer = long_prompt();
    state.focus_composer = true;
    for _ in 0..2 {
        run(&ctx, size, panel, Vec::new(), &mut state);
    }
    let text_rect = agent_panel::composer::text_area(&ctx, &state, panel, panel.top() + 6.0);

    let typed = run(&ctx, size, panel, vec![Event::Text("Z".into())], &mut state);
    assert!(
        state.composer.ends_with('Z'),
        "typing lands in the prompt at the caret"
    );
    let (_, full_bottom) = prompt_galley(&typed.output).expect("prompt painted");
    // The caret sits at the end of the prompt; the view scrolls so the last
    // row is visible at the bottom of the text area.
    let visible_rects = prompt_rects(&typed.output);
    let painted_bottom = visible_rects
        .iter()
        .map(|r| r.bottom())
        .fold(f32::MIN, f32::max);
    assert!(
        painted_bottom >= text_rect.bottom() - 24.0,
        "last prompt row visible after typing: painted bottom {painted_bottom}, text area {:?}, galley {full_bottom:?}",
        text_rect
    );
    for r in &visible_rects {
        assert!(
            text_rect.expand(1.5).contains_rect(*r),
            "typed prompt escaped its text area: {r:?}"
        );
    }
    let _ = full_bottom;
}

#[test]
fn enter_sends_shift_enter_breaks_and_paste_attaches() {
    let size = vec2(1280.0, 720.0);
    let panel = panel_rect(size, 440.0);
    let ctx = context();

    let key = |modifiers: Modifiers| Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };

    let mut state = AgentUi::new();
    state.composer = "hello".to_string();
    state.focus_composer = true;
    for _ in 0..2 {
        run(&ctx, size, panel, Vec::new(), &mut state);
    }
    let sent = run(&ctx, size, panel, vec![key(Modifiers::NONE)], &mut state);
    assert!(
        sent.actions
            .iter()
            .any(|a| matches!(a, agent_panel::AgentAction::Send)),
        "Enter sends the prompt"
    );

    let mut state = AgentUi::new();
    state.composer = "hello".to_string();
    state.focus_composer = true;
    for _ in 0..2 {
        run(&ctx, size, panel, Vec::new(), &mut state);
    }
    let broke = run(
        &ctx,
        size,
        panel,
        vec![
            Event::ModifiersChanged(Modifiers::SHIFT),
            key(Modifiers::SHIFT),
        ],
        &mut state,
    );
    run(
        &ctx,
        size,
        panel,
        vec![Event::ModifiersChanged(Modifiers::NONE)],
        &mut state,
    );
    assert!(
        !broke
            .actions
            .iter()
            .any(|a| matches!(a, agent_panel::AgentAction::Send)),
        "Shift+Enter does not send"
    );
    assert!(
        state.composer.contains('\n'),
        "Shift+Enter inserts a newline: {:?}",
        state.composer
    );

    let path = std::env::temp_dir().join("oxicode-composer-paste.txt");
    std::fs::write(&path, "x").unwrap();
    let mut state = AgentUi::new();
    state.focus_composer = true;
    for _ in 0..2 {
        run(&ctx, size, panel, Vec::new(), &mut state);
    }
    let pasted = run(
        &ctx,
        size,
        panel,
        vec![Event::Paste(format!("{}\n", path.display()))],
        &mut state,
    );
    assert!(
        pasted
            .actions
            .iter()
            .any(|a| matches!(a, agent_panel::AgentAction::AttachPaths(_))),
        "pasting a file path still attaches it"
    );
    let _ = std::fs::remove_file(path);
}
