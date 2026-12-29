//! The edit-in-place JSON settings files: locating the user's `settings.json`
//! and a folder's `.oxicode/settings.json`, parsing edits to them, and
//! describing which workspace overrides are active.

use crate::config::{workspace_key, Settings, WorkspaceSettings};
use std::path::{Path, PathBuf};

/// The user's own settings file, `<config dir>/settings.json`.
pub fn user_settings_path() -> PathBuf {
    Settings::path()
}

/// A folder's override file, `<folder>/.oxicode/settings.json`.
pub fn workspace_settings_path(folder: &Path) -> PathBuf {
    WorkspaceSettings::file_for(folder)
}

pub fn is_user_settings_path(path: &Path) -> bool {
    same_file(path, &user_settings_path())
}

/// True when `path` is the `.oxicode/settings.json` of any workspace root.
pub fn is_workspace_settings_path(path: &Path, roots: &[PathBuf]) -> bool {
    roots
        .iter()
        .any(|root| same_file(path, &workspace_settings_path(root)))
}

fn same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// A JSON syntax error with the location serde reports, phrased for a toast.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub line: usize,
    pub column: usize,
    pub message: String,
}

impl ParseError {
    pub fn from_serde(err: &serde_json::Error) -> Self {
        Self {
            line: err.line(),
            column: err.column(),
            message: err.to_string(),
        }
    }

    pub fn describe(&self, file: &str) -> String {
        format!(
            "{file}: {} (line {}, column {})",
            self.message, self.line, self.column
        )
    }
}

/// Parse the text of the user's settings file. Missing fields take defaults,
/// the same way the startup loader reads it.
pub fn parse_settings(text: &str) -> Result<Settings, ParseError> {
    serde_json::from_str::<Settings>(text).map_err(|e| ParseError::from_serde(&e))
}

/// Apply the text of a just-saved user `settings.json` over the last good
/// settings: valid JSON becomes the new settings, invalid text leaves the
/// last good copy untouched and returns the parse error.
pub fn reload_user_settings(
    text: &str,
    last_good: &Settings,
) -> (Settings, Result<(), ParseError>) {
    match parse_settings(text) {
        Ok(parsed) => (parsed, Ok(())),
        Err(err) => (last_good.clone(), Err(err)),
    }
}

/// Parse workspace overrides; the file has to hold a JSON object of keys.
pub fn validate_workspace_json(
    text: &str,
) -> Result<serde_json::Map<String, serde_json::Value>, ParseError> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| ParseError::from_serde(&e))?;
    match value {
        serde_json::Value::Object(map) => Ok(map),
        _ => Err(ParseError {
            line: 1,
            column: 1,
            message: "expected a JSON object of setting keys".into(),
        }),
    }
}

/// How the settings tab writes a settings file: pretty JSON with a newline.
pub fn render_settings(settings: &Settings) -> String {
    let mut text = serde_json::to_string_pretty(settings).unwrap_or_else(|_| "{}".into());
    text.push('\n');
    text
}

/// Write `settings` to `path` as pretty JSON, creating parent folders.
pub fn write_settings_file(path: &Path, settings: &Settings) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, render_settings(settings))
}

/// Create a workspace settings file holding `{}` when absent.
pub fn ensure_workspace_settings_file(path: &Path) -> std::io::Result<()> {
    if path.is_file() {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, "{}\n")
}

/// The workspace-overridable keys the folder actually sets, sorted, so the
/// Settings view can say how many setting rows the workspace file overrides.
pub fn override_keys(ws: &WorkspaceSettings) -> Vec<String> {
    let mut keys: Vec<String> = ws
        .keys()
        .filter(|key| workspace_key(key) || key.as_str() == "theme")
        .cloned()
        .collect();
    keys.sort();
    keys
}

pub fn override_count(ws: &WorkspaceSettings) -> usize {
    override_keys(ws).len()
}
