//! VS Code theme import: JSONC parsing, palette mapping with fallbacks,
//! token colour resolution, persistence in the config themes folder, and the
//! normalisation of palette choices.

use egui::Color32;
use oxicode::config::{workspace_key, Settings};
use oxicode::theme::{self, Theme};
use oxicode::theme_import::{
    self, import_from_str, list_in, load_in, parse_hex, parse_theme, remove_in, slugify,
    strip_jsonc,
};
use std::path::PathBuf;

const FIXTURE: &str = r##"// Seam Night — a Monokai-ish fixture
{
  "name": "Seam Night",
  "type": "dark",
  /* Workbench surfaces */
  "colors": {
    "editor.background": "#1b1d23",
    "editor.foreground": "#e6e8ee",
    "editorLineNumber.foreground": "#5a6070",
    "editorCursor.foreground": "#ffcc66",
    "editor.selectionBackground": "#33415c",
    "editor.lineHighlightBackground": "#22252d",
    "sideBar.background": "#15171c",
    "activityBar.background": "#101216",
    "statusBar.background": "#22252d",
    "button.background": "#3d7dd8",
    "focusBorder": "#4f8ef7",
    "tab.activeBackground": "#1b1d23",
    "terminal.ansiGreen": "#4fd67a",
  },
  "tokenColors": [
    { "scope": "comment", "settings": { "foreground": "#6b7280", "fontStyle": "italic" } },
    { "scope": ["string", "string.quoted"], "settings": { "foreground": "#e5c07b" } },
    { "scope": "keyword, keyword.control", "settings": { "foreground": "#c678dd" } },
    { "scope": "constant.numeric", "settings": { "foreground": "#d19a66" } },
    { "scope": "entity.name.type", "settings": { "foreground": "#a9b7d0" } },
    { "scope": "entity.name.function", "settings": { "foreground": "#61afef" } },
    { "scope": "variable.other.property", "settings": { "foreground": "#56b6c2" } },
  ],
  "semanticTokenColors": {
    "function": "#82aaff",
    "comment": { "foreground": "#7f848e", "italic": true },
  },
}
"##;

fn hex(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

fn palette_bytes(c: Color32) -> [u8; 3] {
    [c.r(), c.g(), c.b()]
}

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "oxicode-theme-import-{}-{}-{}",
        label,
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn jsonc_fixture_with_comments_and_trailing_commas_parses_into_the_palette() {
    let (name, theme) = parse_theme(FIXTURE).expect("fixture parses");
    assert_eq!(name, "Seam Night");
    assert_eq!(hex(theme.bg), "#1b1d23");
    assert_eq!(hex(theme.text), "#e6e8ee");
    assert_eq!(hex(theme.panel), "#15171c");
    assert_eq!(hex(theme.panel_soft), "#101216");
    assert_eq!(hex(theme.surface), "#1b1d23");
    assert_eq!(hex(theme.accent), "#3d7dd8");
    assert_eq!(hex(theme.border_strong), "#4f8ef7");
    assert_eq!(hex(theme.selection), "#33415c");
    assert_eq!(hex(theme.line_hl), "#22252d");
    assert_eq!(hex(theme.green), "#4fd67a");
    assert!(theme.is_dark());
    // Chrome hues the fixture did not name fall back to the dark base.
    assert_eq!(hex(theme.surface_hi), hex(theme::DARK.surface_hi));
    assert_eq!(hex(theme.border), hex(theme::DARK.border));
    assert_eq!(hex(theme.border_soft), hex(theme::DARK.border_soft));
}

#[test]
fn token_colors_and_semantic_tokens_fold_into_syntax_buckets() {
    let (_, theme) = parse_theme(FIXTURE).unwrap();
    // tokenColors scope arrays and comma lists.
    assert_eq!(hex(theme.syn_str), "#e5c07b");
    assert_eq!(hex(theme.syn_kw), "#c678dd");
    assert_eq!(hex(theme.syn_num), "#d19a66");
    assert_eq!(hex(theme.syn_type), "#a9b7d0");
    assert_eq!(hex(theme.syn_prop), "#56b6c2");
    // semanticTokenColors refine the categories they name.
    assert_eq!(hex(theme.syn_func), "#82aaff");
    assert_eq!(hex(theme.syn_comment), "#7f848e");
    // Buckets the theme never mentions keep the dark base colours.
    assert_eq!(hex(theme.syn_macro), hex(theme::DARK.syn_macro));
    assert_eq!(hex(theme.syn_attr), hex(theme::DARK.syn_attr));
    assert_eq!(hex(theme.syn_punct), hex(theme::DARK.syn_punct));
    assert_eq!(hex(theme.syn_heading), hex(theme::DARK.syn_heading));
    assert_eq!(hex(theme.syn_link), hex(theme::DARK.syn_link));
}

#[test]
fn more_specific_scope_wins_over_a_broad_one() {
    let json = r##"{
      "name": "Scoped",
      "colors": { "editor.background": "#101010" },
      "tokenColors": [
        { "scope": "comment", "settings": { "foreground": "#111111" } },
        { "scope": "comment.line", "settings": { "foreground": "#222222" } },
        { "scope": "keyword.control.rust", "settings": { "foreground": "#333333" } },
        { "scope": "keyword", "settings": { "foreground": "#444444" } }
      ]
    }"##;
    let (_, theme) = parse_theme(json).unwrap();
    assert_eq!(hex(theme.syn_comment), "#222222");
    // The specific keyword rule wins over the later broad one.
    assert_eq!(hex(theme.syn_kw), "#333333");
    // Missing editor.foreground keeps the base, and unmentioned tokens fall back.
    assert_eq!(hex(theme.text), hex(theme::DARK.text));
    assert_eq!(hex(theme.syn_str), hex(theme::DARK.syn_str));
}

#[test]
fn missing_keys_fall_back_to_the_base_theme() {
    let dark = r##"{
      "name": "Bare Dark",
      "colors": { "editor.background": "#101010" }
    }"##;
    let (name, theme) = parse_theme(dark).unwrap();
    assert_eq!(name, "Bare Dark");
    assert_eq!(hex(theme.bg), "#101010");
    assert_eq!(hex(theme.text), hex(theme::DARK.text));
    assert_eq!(hex(theme.panel), hex(theme::DARK.panel));
    assert_eq!(hex(theme.accent), hex(theme::DARK.accent));
    assert_eq!(hex(theme.syn_kw), hex(theme::DARK.syn_kw));
    assert_eq!(hex(theme.syn_str), hex(theme::DARK.syn_str));

    let light = r##"{
      "name": "Paper",
      "type": "light",
      "colors": { "editor.background": "#fafafa", "editor.foreground": "#202020" }
    }"##;
    let (_, theme) = parse_theme(light).unwrap();
    assert!(!theme.is_dark());
    assert_eq!(hex(theme.bg), "#fafafa");
    assert_eq!(hex(theme.text), "#202020");
    assert_eq!(hex(theme.panel), hex(theme::LIGHT.panel));
    assert_eq!(hex(theme.syn_kw), hex(theme::LIGHT.syn_kw));
    assert_eq!(hex(theme.syn_comment), hex(theme::LIGHT.syn_comment));

    // No type field: the background luminance picks the light base.
    let inferred = r##"{ "name": "Inferred", "colors": { "editor.background": "#ffffff" } }"##;
    let (_, theme) = parse_theme(inferred).unwrap();
    assert_eq!(hex(theme.syn_str), hex(theme::LIGHT.syn_str));

    // A theme without a name gets a readable default.
    let unnamed = r##"{ "colors": { "editor.background": "#050505" } }"##;
    let (name, _) = parse_theme(unnamed).unwrap();
    assert_eq!(name, "Imported Theme");
}

#[test]
fn invalid_documents_are_rejected_with_a_message() {
    assert!(parse_theme("not json at all").is_err());
    assert!(parse_theme("[]").is_err());
    assert!(parse_theme(r##"{ "name": "Empty" }"##).is_err());
}

#[test]
fn hex_parser_accepts_vscode_color_forms() {
    assert_eq!(parse_hex("#abc"), Some(Color32::from_rgb(0xaa, 0xbb, 0xcc)));
    assert_eq!(
        parse_hex("#11223344"),
        Some(Color32::from_rgba_unmultiplied(0x11, 0x22, 0x33, 0x44))
    );
    assert_eq!(parse_hex("#0a0b0c"), Some(Color32::from_rgb(10, 11, 12)));
    assert_eq!(
        parse_hex("#ABCD"),
        Some(Color32::from_rgba_unmultiplied(0xaa, 0xbb, 0xcc, 0xdd))
    );
    assert_eq!(parse_hex("112233"), None);
    assert_eq!(parse_hex("#12345"), None);
    assert_eq!(parse_hex("#gggggg"), None);
}

#[test]
fn jsonc_stripper_keeps_strings_intact() {
    let raw = r##"{
      // line comment
      "name": "http://example.com // not a comment",
      "url": "/* also not */",
      "list": [1, 2,],
      /* block
         comment */
      "ok": true,
    }"##;
    let cleaned = strip_jsonc(raw);
    let value: serde_json::Value = serde_json::from_str(&cleaned).expect("cleaned is JSON");
    assert_eq!(value["name"], "http://example.com // not a comment");
    assert_eq!(value["url"], "/* also not */");
    assert_eq!(value["list"].as_array().unwrap().len(), 2);
}

#[test]
fn persistence_round_trip_in_a_temp_dir() {
    let dir = temp_dir("roundtrip");
    let imported = import_from_str(&dir, FIXTURE).expect("import");
    assert_eq!(imported.key, "seam-night");
    assert_eq!(imported.name, "Seam Night");

    // The original JSON is copied verbatim into the themes folder.
    let stored = dir.join("seam-night.json");
    assert!(stored.is_file());
    assert_eq!(std::fs::read_to_string(&stored).unwrap(), FIXTURE);

    let listed = list_in(&dir);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].key, "seam-night");
    assert_eq!(hex(listed[0].theme.bg), "#1b1d23");

    let loaded = load_in(&dir, "seam-night").expect("load by key");
    assert_eq!(loaded.name, "Seam Night");
    assert_eq!(hex(loaded.theme.syn_kw), "#c678dd");

    // Re-importing the same name replaces the stored copy.
    let updated = FIXTURE.replace("#c678dd", "#ff00aa");
    let again = import_from_str(&dir, &updated).unwrap();
    assert_eq!(again.key, "seam-night");
    assert_eq!(list_in(&dir).len(), 1);
    assert_eq!(
        hex(load_in(&dir, "seam-night").unwrap().theme.syn_kw),
        "#ff00aa"
    );

    // Garbage files in the folder are ignored rather than breaking the list.
    std::fs::write(dir.join("broken.json"), "{ nope").unwrap();
    std::fs::write(dir.join("notes.txt"), "ignored").unwrap();
    assert_eq!(list_in(&dir).len(), 1);

    // Path-like keys never touch files outside the folder.
    assert!(load_in(&dir, "../seam-night").is_none());
    assert!(!remove_in(&dir, "../seam-night"));

    assert!(remove_in(&dir, "seam-night"));
    assert!(!stored.exists());
    assert!(list_in(&dir).is_empty());
    assert!(load_in(&dir, "seam-night").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn settings_persist_the_imported_theme_choice() {
    let mut settings = Settings::default();
    assert_eq!(settings.custom_theme(), None);
    settings.set_custom_theme(Some("seam-night"));
    let json = serde_json::to_string(&settings).unwrap();
    let back: Settings = serde_json::from_str(&json).unwrap();
    assert_eq!(back.custom_theme(), Some("seam-night"));
    assert_eq!(back.theme_custom.as_deref(), Some("seam-night"));

    // The theme pick is a per-user setting, not a workspace override.
    assert!(!workspace_key("theme_custom"));
    assert!(Settings::themes_dir().ends_with("themes"));

    settings.set_custom_theme(None);
    assert_eq!(settings.custom_theme(), None);
    settings.set_custom_theme(Some(""));
    assert_eq!(settings.custom_theme(), None);
}

#[test]
fn slugs_are_filename_safe() {
    assert_eq!(slugify("Seam Night"), "seam-night");
    assert_eq!(slugify("One Dark Pro!"), "one-dark-pro");
    assert_eq!(slugify("  Solarized   Light  "), "solarized-light");
    assert_eq!(slugify("日本語"), "theme");
    assert!(slugify("A/B")
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-'));
}

#[test]
fn custom_theme_becomes_the_active_palette_until_cleared() {
    let (_, theme) = parse_theme(FIXTURE).unwrap();
    theme::set_custom(theme, "Seam Night");
    assert_eq!(hex(theme::active().bg), "#1b1d23");
    assert_eq!(hex(theme::active().syn_kw), "#c678dd");
    assert_eq!(theme::custom_name().as_deref(), Some("Seam Night"));
    // The fixture background is dark, so the interface is not in light mode.
    assert!(!theme::is_light());

    let (_, light) = parse_theme(
        r##"{ "name": "Paper", "type": "light", "colors": { "editor.background": "#fafafa" } }"##,
    )
    .unwrap();
    theme::set_custom(light, "Paper");
    assert!(theme::is_light());
    assert_eq!(hex(theme::active().bg), "#fafafa");

    theme::clear_custom();
    assert!(theme::custom().is_none());
    assert!(theme::custom_name().is_none());
    let builtin: Theme = if theme::is_light() {
        theme::LIGHT
    } else {
        theme::DARK
    };
    assert_eq!(hex(theme::active().bg), hex(builtin.bg));
}

#[test]
fn palette_exposes_the_theme_command_and_choices() {
    use oxicode::ui::palette::{commands, theme_choices, Command, ThemeChoice};
    let labels: Vec<&str> = commands().iter().map(|(label, _, _)| *label).collect();
    assert!(labels.contains(&"Select Color Theme…"));
    assert!(commands()
        .iter()
        .any(|(_, cmd, _)| *cmd == Command::SelectTheme));
    let choices = theme_choices();
    let names: Vec<&str> = choices.iter().map(|(label, _)| label.as_str()).collect();
    assert_eq!(names[0], "Dark");
    assert_eq!(names[1], "Light");
    assert!(matches!(
        choices[0].1,
        ThemeChoice::Builtin(theme::Mode::Dark)
    ));
    assert!(matches!(
        choices[1].1,
        ThemeChoice::Builtin(theme::Mode::Light)
    ));
}

#[test]
fn import_file_round_trips_through_a_themes_folder() {
    let dir = temp_dir("import-file");
    let path = dir.join("seam-theme.jsonc");
    std::fs::write(&path, FIXTURE).unwrap();
    let themes = dir.join("themes");
    let imported = theme_import::import_file(&themes, &path).expect("import file");
    assert_eq!(imported.key, "seam-night");
    assert_eq!(palette_bytes(imported.theme.bg), [0x1b, 0x1d, 0x23]);
    assert!(themes.join("seam-night.json").is_file());
    assert_eq!(list_in(&themes).len(), 1);
    theme_import::remove_in(&themes, &imported.key);
    let _ = std::fs::remove_dir_all(&dir);
}
