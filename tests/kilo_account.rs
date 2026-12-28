//! The Kilo Code account row must always leave a way back into sign-in,
//! including an API-key profile that has a display name but no email.

use egui::{pos2, vec2, Context, Event, FullOutput, PointerButton, RawInput, Rect};
use oxicode::agent::types::{AgentStatus, Profile};
use oxicode::config::Settings;
use oxicode::theme::{self, DARK};
use oxicode::ui::settings_view::{self, Page, Scope, SettingsAction, View};

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn run(
    ctx: &Context,
    settings: &mut Settings,
    profile: Option<&Profile>,
    events: Vec<Event>,
    warm: bool,
) -> (SettingsAction, FullOutput) {
    let size = vec2(1280.0, 720.0);
    let update = oxicode::update::Updater::new();
    let mut draw = |page: &mut Page, scope: &mut Scope, events: Vec<Event>| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            events,
            ..Default::default()
        };
        let mut action = SettingsAction::default();
        let mut out = ctx.run_ui(input, |ui| {
            action = settings_view::show(
                ui,
                settings,
                View {
                    status: &AgentStatus::Offline("Kilo Code CLI not found".into()),
                    has_workspace: false,
                    baseline: &Settings::default(),
                    model_label: "kilo-auto/free",
                    usage: Default::default(),
                    profile,
                    update: &update,
                },
                page,
                scope,
                &DARK,
            );
        });
        out.textures_delta.clear();
        (action, out)
    };
    let mut page = Page::TextEditor;
    let mut scope = Scope::User;
    if warm {
        let _ = draw(&mut page, &mut scope, vec![]);
    }
    page = Page::Application;
    draw(&mut page, &mut scope, events)
}

fn text_rect(output: &FullOutput, text: &str) -> Option<Rect> {
    output.shapes.iter().find_map(|shape| {
        if let egui::epaint::Shape::Text(t) = &shape.shape {
            if t.galley.text() == text {
                return Some(Rect::from_min_size(t.pos, t.galley.size()));
            }
        }
        None
    })
}

fn click(
    ctx: &Context,
    settings: &mut Settings,
    profile: Option<&Profile>,
    target: &str,
) -> SettingsAction {
    let (_, first) = run(ctx, settings, profile, vec![], true);
    let hit = text_rect(&first, target)
        .unwrap_or_else(|| panic!("`{target}` control was not drawn"))
        .center();
    let press = Event::PointerButton {
        pos: hit,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    };
    let _ = run(
        ctx,
        settings,
        profile,
        vec![Event::PointerMoved(hit), press],
        false,
    );
    let release = Event::PointerButton {
        pos: hit,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    };
    let (action, _) = run(ctx, settings, profile, vec![release], false);
    action
}

#[test]
fn named_profile_without_email_can_sign_out_and_sign_in_again() {
    let ctx = context();
    let mut settings = Settings::default();
    let profile = Profile {
        name: "Achi".into(),
        email: String::new(),
    };
    let (_, first) = run(&ctx, &mut settings, Some(&profile), vec![], true);
    assert!(
        text_rect(&first, "Achi").is_some(),
        "the signed-in name is shown"
    );
    assert!(
        text_rect(&first, "Sign out").is_some(),
        "Sign out is always offered"
    );
    assert!(
        text_rect(&first, "Sign in again").is_some(),
        "Sign in again is offered"
    );

    let action = click(&ctx, &mut settings, Some(&profile), "Sign out");
    assert!(
        action.sign_out,
        "clicking Sign out must set action.sign_out"
    );
}

#[test]
fn sign_in_again_requests_device_sign_in() {
    let ctx = context();
    let mut settings = Settings::default();
    let profile = Profile {
        name: "Achi".into(),
        email: "achi@example.com".into(),
    };
    let action = click(&ctx, &mut settings, Some(&profile), "Sign in again");
    assert!(
        action.sign_in_again,
        "clicking Sign in again must set action.sign_in_again"
    );
}

#[test]
fn signed_out_profile_offers_sign_in() {
    let ctx = context();
    let mut settings = Settings::default();
    let (_, first) = run(&ctx, &mut settings, None, vec![], true);
    assert!(
        text_rect(&first, "Sign in").is_some(),
        "Sign in is shown when signed out"
    );
    assert!(
        text_rect(&first, "Sign out").is_none(),
        "nothing to sign out of"
    );

    let action = click(&ctx, &mut settings, None, "Sign in");
    assert!(action.sign_in, "clicking Sign in must set action.sign_in");
}
