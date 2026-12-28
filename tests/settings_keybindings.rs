//! Headless checks for the Settings keyboard-shortcut editor: the page lists
//! the actions, a Rebind captures the next chord and stores it in
//! `Settings.keybindings`, Reset clears it, and conflicts show a warning.

use egui::{pos2, vec2, Context, Event, FullOutput, Key, Modifiers, PointerButton, RawInput, Rect};
use oxicode::agent::types::AgentStatus;
use oxicode::config::Settings;
use oxicode::theme::{self, DARK};
use oxicode::ui::settings_view::{self, Page, Scope, View};

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn run(ctx: &Context, settings: &mut Settings, page: &mut Page, events: Vec<Event>) -> FullOutput {
    let size = vec2(1280.0, 720.0);
    let update = oxicode::update::Updater::new();
    let mut scope = Scope::User;
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
        focused: true,
        events,
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| {
        let _ = settings_view::show(
            ui,
            settings,
            View {
                status: &AgentStatus::Offline("Kilo Code CLI not found".into()),
                has_workspace: false,
                baseline: &Settings::default(),
                model_label: "kilo-auto/free",
                usage: Default::default(),
                profile: None,
                update: &update,
            },
            page,
            &mut scope,
            &DARK,
        );
    });
    out.textures_delta.clear();
    out
}

fn text_rects(output: &FullOutput, text: &str) -> Vec<Rect> {
    output
        .shapes
        .iter()
        .filter_map(|shape| {
            if let egui::epaint::Shape::Text(t) = &shape.shape {
                if t.galley.text() == text {
                    return Some(Rect::from_min_size(t.pos, t.galley.size()));
                }
            }
            None
        })
        .collect()
}

fn text_rect(output: &FullOutput, text: &str) -> Option<Rect> {
    text_rects(output, text).into_iter().next()
}

fn click_at(ctx: &Context, settings: &mut Settings, page: &mut Page, pos: egui::Pos2) {
    let press = Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    };
    let _ = run(ctx, settings, page, vec![Event::PointerMoved(pos), press]);
    let release = Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    };
    let _ = run(ctx, settings, page, vec![release]);
}

fn open_keybindings(ctx: &Context, settings: &mut Settings, page: &mut Page) -> FullOutput {
    *page = Page::TextEditor;
    let _ = run(ctx, settings, page, vec![]);
    *page = Page::Keybindings;
    let _ = run(ctx, settings, page, vec![]);
    run(ctx, settings, page, vec![])
}

/// The `Rebind` button on the row whose title is `title`.
fn rebind_button(output: &FullOutput, title: &str) -> Rect {
    let row = text_rect(output, title).unwrap_or_else(|| panic!("`{title}` row was not drawn"));
    text_rects(output, "Rebind")
        .into_iter()
        .find(|rect| rect.center().y >= row.top() - 6.0 && rect.center().y <= row.top() + 64.0)
        .unwrap_or_else(|| panic!("Rebind button for `{title}` was not drawn"))
}

fn key_event(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

#[test]
fn keybindings_page_lists_groups_and_actions() {
    let ctx = context();
    let mut settings = Settings::default();
    let mut page = Page::TextEditor;
    let out = open_keybindings(&ctx, &mut settings, &mut page);
    assert!(text_rect(&out, "Keyboard Shortcuts").is_some());
    assert!(text_rect(&out, "Navigation").is_some());
    assert!(text_rect(&out, "Go to File").is_some());
    assert!(text_rect(&out, "Ctrl+P").is_some());
    assert!(!text_rects(&out, "Rebind").is_empty());
}

#[test]
fn rebinding_captures_the_next_chord_and_shows_it() {
    let ctx = context();
    let mut settings = Settings::default();
    let mut page = Page::TextEditor;
    let out = open_keybindings(&ctx, &mut settings, &mut page);
    let button = rebind_button(&out, "Go to File");
    click_at(&ctx, &mut settings, &mut page, button.center());

    // The next key chord is captured for this action.
    let chord = Modifiers::CTRL | Modifiers::SHIFT;
    let out = run(
        &ctx,
        &mut settings,
        &mut page,
        vec![key_event(Key::K, chord)],
    );
    assert_eq!(
        settings.keybindings.get("quick_open").map(String::as_str),
        Some("Ctrl+Shift+K")
    );
    assert!(
        text_rect(&out, "Ctrl+Shift+K").is_some(),
        "the row shows the new chord"
    );
    assert!(
        text_rect(&out, "Reset").is_some(),
        "a modified shortcut offers Reset"
    );

    // The chord survives a serialization round trip with the settings.
    let text = serde_json::to_string(&settings).unwrap();
    let back: Settings = serde_json::from_str(&text).unwrap();
    assert_eq!(
        back.keybindings.get("quick_open").map(String::as_str),
        Some("Ctrl+Shift+K")
    );

    // Reset puts the default chord back.
    let out = run(&ctx, &mut settings, &mut page, vec![]);
    let reset = text_rects(&out, "Reset")
        .into_iter()
        .min_by(|a, b| {
            a.center()
                .y
                .partial_cmp(&b.center().y)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .expect("Reset was drawn");
    click_at(&ctx, &mut settings, &mut page, reset.center());
    assert!(!settings.keybindings.contains_key("quick_open"));
    let out = run(&ctx, &mut settings, &mut page, vec![]);
    assert!(text_rect(&out, "Ctrl+P").is_some());
    assert!(text_rect(&out, "Ctrl+Shift+K").is_none());
}

#[test]
fn conflicting_chords_show_a_warning() {
    let ctx = context();
    let mut settings = Settings::default();
    settings.keybindings.insert("save".into(), "Ctrl+P".into());
    let mut page = Page::TextEditor;
    let out = open_keybindings(&ctx, &mut settings, &mut page);
    assert_eq!(
        oxicode::keymap::conflicts(&settings, "save"),
        vec!["Go to File"]
    );
    assert!(
        text_rect(&out, "Conflict").is_some(),
        "a duplicate chord shows the conflict warning"
    );
}

#[test]
fn restore_session_toggle_is_listed() {
    let ctx = context();
    let mut settings = Settings::default();
    let mut page = Page::Workbench;
    let _ = run(&ctx, &mut settings, &mut page, vec![]);
    let out = run(&ctx, &mut settings, &mut page, vec![]);
    assert!(text_rect(&out, "Workbench: Restore Session on Startup").is_some());
    assert!(settings.restore_session);
}

fn assert_inside(output: &FullOutput, size: egui::Vec2) {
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

#[test]
fn keybindings_page_renders_at_both_sizes() {
    for size in [vec2(1280.0, 720.0), vec2(1000.0, 620.0)] {
        let ctx = context();
        let mut settings = Settings::default();
        let mut page = Page::Keybindings;
        let mut scope = Scope::User;
        let update = oxicode::update::Updater::new();
        let mut last = None;
        for _ in 0..3 {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
                focused: true,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                let _ = settings_view::show(
                    ui,
                    &mut settings,
                    View {
                        status: &AgentStatus::Offline("Kilo Code CLI not found".into()),
                        has_workspace: false,
                        baseline: &Settings::default(),
                        model_label: "kilo-auto/free",
                        usage: Default::default(),
                        profile: None,
                        update: &update,
                    },
                    &mut page,
                    &mut scope,
                    &DARK,
                );
            });
            out.textures_delta.clear();
            last = Some(out);
        }
        assert_inside(&last.expect("at least one frame"), size);
    }
}
