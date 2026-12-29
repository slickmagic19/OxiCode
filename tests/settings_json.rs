//! Settings.json editing, save-time reload handling, and workspace override
//! layering for `<folder>/.oxicode/settings.json`.

use egui::{pos2, vec2, Context, Event, FullOutput, Modifiers, PointerButton, RawInput, Rect};
use oxicode::agent::types::AgentStatus;
use oxicode::config::{Settings, WorkspaceSettings};
use oxicode::theme::{self, Mode, DARK};
use oxicode::ui::settings_view::{self, Page, Scope, SettingsAction, View};
use oxicode::workspace_settings;
use std::path::{Path, PathBuf};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "oxicode-settings-json-{}-{}",
        std::process::id(),
        name
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn render(
    ctx: &Context,
    settings: &mut Settings,
    has_workspace: bool,
    events: Vec<Event>,
) -> (FullOutput, SettingsAction) {
    let size = vec2(1280.0, 720.0);
    let update = oxicode::update::Updater::new();
    let mut page = Page::default();
    let mut scope = Scope::User;
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
        focused: true,
        events,
        ..Default::default()
    };
    let mut action = None;
    let mut out = ctx.run_ui(input, |ui| {
        action = Some(settings_view::show(
            ui,
            settings,
            View {
                status: &AgentStatus::Offline("Kilo Code CLI not found".into()),
                has_workspace,
                baseline: &Settings::default(),
                model_label: "kilo-auto/free",
                usage: Default::default(),
                profile: None,
                update: &update,
            },
            &mut page,
            &mut scope,
            &DARK,
        ));
    });
    out.textures_delta.clear();
    (out, action.unwrap_or_default())
}

fn texts(output: &FullOutput) -> Vec<String> {
    output
        .shapes
        .iter()
        .filter_map(|shape| {
            if let egui::epaint::Shape::Text(t) = &shape.shape {
                Some(t.galley.text().to_string())
            } else {
                None
            }
        })
        .collect()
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

#[test]
fn settings_round_trip_through_file() {
    let dir = temp_dir("round-trip");
    let path = dir.join("settings.json");
    let mut s = Settings::default();
    s.set_font_family("jetbrains-mono");
    s.mono_size = 15.5;
    s.indent_width = Some(2);
    s.format_on_save = true;
    s.terminal_shell = Some("pwsh".into());
    s.exclude_patterns = vec!["target".into(), "node_modules".into()];
    s.file_associations.insert(".foo".into(), "Rust".into());
    s.set_mode(Mode::Light);
    workspace_settings::write_settings_file(&path, &s).unwrap();
    assert!(path.is_file());
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        text.ends_with('\n'),
        "settings tab writes a trailing newline"
    );
    let back = workspace_settings::parse_settings(&text).unwrap();
    assert_eq!(back.font_family_key(), "jetbrains-mono");
    assert_eq!(back.mono_size, 15.5);
    assert_eq!(back.indent_width, Some(2));
    assert!(back.format_on_save);
    assert_eq!(back.terminal_shell.as_deref(), Some("pwsh"));
    assert_eq!(back.exclude_patterns, s.exclude_patterns);
    assert_eq!(back.file_associations, s.file_associations);
    assert_eq!(back.mode(), Mode::Light);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn invalid_json_keeps_last_good_settings_and_reports_location() {
    let mut good = Settings::default();
    good.mono_size = 16.0;
    let bad = "{\n  \"mono_size\": 14.0,\n  \"word_wrap\": tru\n}";
    let (next, outcome) = workspace_settings::reload_user_settings(bad, &good);
    assert!(outcome.is_err());
    assert_eq!(next.mono_size, 16.0, "last good settings stay in place");
    let err = outcome.unwrap_err();
    assert!(
        err.line >= 3,
        "line points at the broken value: {}",
        err.line
    );
    let described = err.describe("settings.json");
    assert!(described.contains("settings.json"));
    assert!(described.contains(&format!("line {}", err.line)));
    assert!(described.contains("column"));

    let valid = "{\"mono_size\": 13.0}";
    let (next, outcome) = workspace_settings::reload_user_settings(valid, &good);
    assert!(outcome.is_ok());
    assert_eq!(next.mono_size, 13.0);
    assert_eq!(
        next.word_wrap,
        Settings::default().word_wrap,
        "missing keys get defaults"
    );
}

#[test]
fn workspace_file_must_be_a_json_object() {
    assert!(workspace_settings::validate_workspace_json("{}").is_ok());
    assert!(workspace_settings::validate_workspace_json("{\"mono_size\": 15}").is_ok());
    let err = workspace_settings::validate_workspace_json("[1, 2]").unwrap_err();
    assert!(err
        .describe(".oxicode/settings.json")
        .contains("JSON object"));
    assert!(workspace_settings::validate_workspace_json("{oops").is_err());
}

#[test]
fn workspace_overrides_layer_over_user_settings() {
    let user = Settings {
        mono_size: 12.5,
        indent_width: Some(4),
        word_wrap: true,
        ..Settings::default()
    };
    let folder = temp_dir("layering");
    let ws_path = workspace_settings::workspace_settings_path(&folder);
    std::fs::create_dir_all(ws_path.parent().unwrap()).unwrap();
    let overrides = serde_json::json!({
        "font_family": "cascadia-code",
        "mono_size": 17.0,
        "indent_width": 2,
        "format_on_save": true,
        "auto_close_brackets": false,
        "render_whitespace": true,
        "theme": "light",
        "theme_accent": "emerald",
        "exclude_patterns": ["dist"],
        "file_associations": { ".foo": "Rust" },
        "terminal_shell": "pwsh",
        "last_folder": "F:/elsewhere",
        "sidebar_width": 900.0
    });
    std::fs::write(&ws_path, serde_json::to_string_pretty(&overrides).unwrap()).unwrap();
    let ws = WorkspaceSettings::load(Some(&folder));
    let merged = ws.apply(&user);
    // Overridden fields come from the workspace file.
    assert_eq!(merged.font_family_key(), "cascadia-code");
    assert_eq!(merged.mono_size, 17.0);
    assert_eq!(merged.indent_width, Some(2));
    assert!(merged.format_on_save);
    assert!(!merged.auto_close_brackets);
    assert_eq!(
        merged.render_whitespace,
        oxicode::config::WhitespaceMode::All,
        "boolean render_whitespace maps to the mode enum"
    );
    assert_eq!(merged.mode(), Mode::Light);
    assert_eq!(
        merged.accent(),
        oxicode::theme::Accent::from_key("emerald").unwrap()
    );
    assert_eq!(merged.exclude_patterns, vec!["dist".to_string()]);
    assert_eq!(
        merged.file_associations.get(".foo").map(String::as_str),
        Some("Rust")
    );
    assert_eq!(merged.terminal_shell.as_deref(), Some("pwsh"));
    // Fields the workspace file does not set keep the user's values.
    assert!(
        merged.word_wrap,
        "the user's own value wins when not overridden"
    );
    assert_eq!(merged.word_wrap, user.word_wrap);
    // Session/window state cannot be overridden from a workspace.
    assert_eq!(merged.last_folder, user.last_folder);
    assert_eq!(merged.sidebar_width, user.sidebar_width);
    // The user's copy is untouched by layering.
    assert_eq!(user.mono_size, 12.5);
    assert_eq!(workspace_settings::override_count(&ws), 11);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn workspace_settings_paths_resolve_per_root() {
    let root = temp_dir("paths");
    let primary = root.join("primary");
    let extra = root.join("extra");
    std::fs::create_dir_all(&primary).unwrap();
    std::fs::create_dir_all(&extra).unwrap();
    let file = workspace_settings::workspace_settings_path(&primary);
    assert_eq!(file, primary.join(".oxicode").join("settings.json"));
    assert!(workspace_settings::is_workspace_settings_path(
        &file,
        &[primary.clone()]
    ));
    assert!(workspace_settings::is_workspace_settings_path(
        &extra.join(".oxicode").join("settings.json"),
        &[primary.clone(), extra.clone()]
    ));
    assert!(!workspace_settings::is_workspace_settings_path(
        &extra.join(".oxicode").join("settings.json"),
        &[primary.clone()]
    ));
    assert!(!workspace_settings::is_workspace_settings_path(
        &root.join("elsewhere").join("settings.json"),
        &[primary.clone()]
    ));
    // The primary root's file is the one that loads for a multi-root workspace.
    let loaded = WorkspaceSettings::load(Some(&primary));
    assert!(loaded.is_empty());
    assert_eq!(loaded.path(), Some(file.as_path()));

    let user_path = workspace_settings::user_settings_path();
    assert_eq!(user_path.parent(), Some(Settings::dir().as_path()));
    assert_eq!(
        user_path.file_name().and_then(|n| n.to_str()),
        Some("settings.json")
    );
    assert!(workspace_settings::is_user_settings_path(&user_path));
    assert!(!workspace_settings::is_user_settings_path(Path::new(
        "somewhere/else/settings.json"
    )));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn workspace_file_is_created_with_empty_object() {
    let folder = temp_dir("create");
    let path = workspace_settings::workspace_settings_path(&folder);
    assert!(!path.exists());
    workspace_settings::ensure_workspace_settings_file(&path).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap().trim(), "{}");
    let ws = WorkspaceSettings::load(Some(&folder));
    assert!(ws.is_empty());
    // An existing file is left alone.
    std::fs::write(&path, "{\"mono_size\": 15}").unwrap();
    workspace_settings::ensure_workspace_settings_file(&path).unwrap();
    assert!(std::fs::read_to_string(&path).unwrap().contains("15"));
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn settings_view_shows_workspace_override_note_and_json_buttons() {
    let ctx = context();
    let mut settings = Settings::default();
    settings_view::set_workspace_override_count(&ctx, 2);
    let (out, _) = render(&ctx, &mut settings, true, vec![]);
    let drawn = texts(&out);
    assert!(
        drawn
            .iter()
            .any(|t| t.contains("2 settings are overridden by .oxicode/settings.json")),
        "override note missing; drew: {drawn:?}"
    );
    assert!(drawn.iter().any(|t| t == "Open Settings (JSON)"));
    assert!(drawn.iter().any(|t| t == "Open Workspace Settings (JSON)"));

    // With no overrides there is no note, but the buttons stay available.
    settings_view::set_workspace_override_count(&ctx, 0);
    let (out, _) = render(&ctx, &mut settings, false, vec![]);
    let drawn = texts(&out);
    assert!(!drawn.iter().any(|t| t.contains("overridden by")));
    assert!(drawn.iter().any(|t| t == "Open Settings (JSON)"));
}

fn click_button(ctx: &Context, settings: &mut Settings, label: &str) -> SettingsAction {
    let (out, _) = render(ctx, settings, true, vec![]);
    let rect = text_rect(&out, label).unwrap_or_else(|| panic!("`{label}` button not drawn"));
    let pos = rect.center();
    let press = Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    };
    let (_out, _) = render(ctx, settings, true, vec![Event::PointerMoved(pos), press]);
    let release = Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    };
    let (_out, action) = render(ctx, settings, true, vec![release]);
    action
}

#[test]
fn settings_view_json_buttons_raise_actions() {
    let ctx = context();
    let mut settings = Settings::default();
    let action = click_button(&ctx, &mut settings, "Open Settings (JSON)");
    assert!(action.open_settings_json);
    assert!(!action.open_workspace_settings_json);
    let action = click_button(&ctx, &mut settings, "Open Workspace Settings (JSON)");
    assert!(action.open_workspace_settings_json);
    assert!(!action.open_settings_json);
}
