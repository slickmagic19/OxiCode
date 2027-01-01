use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelChoice {
    #[serde(default)]
    pub provider_id: String,
    #[serde(default)]
    pub model_id: String,
}

impl ModelChoice {
    pub fn label(&self) -> String {
        let id = self.model_id.rsplit('/').next().unwrap_or(&self.model_id);
        let id = id.strip_suffix(":free").unwrap_or(id);
        id.to_string()
    }

    /// True when this selection targets the local Ollama provider.
    pub fn is_ollama(&self) -> bool {
        self.provider_id.eq_ignore_ascii_case(crate::agent::ollama::PROVIDER_ID)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub ui_scale: f32,
    pub mono_size: f32,
    /// Editor monospace font key from `theme::MONO_FONTS`; `None` is system default.
    pub font_family: Option<String>,
    pub word_wrap: bool,
    /// Legacy daylight switch, migrated into `theme_mode`.
    pub light_theme: bool,
    /// `system`, `light` or `dark`.
    pub theme_mode: Option<String>,
    /// Colour theme key (`blue`, `violet`, …).
    pub theme_accent: Option<String>,
    /// Imported VS Code theme key (file stem under the `themes/` folder);
    /// `None` uses the built-in dark/light palette.
    pub theme_custom: Option<String>,
    pub show_line_numbers: bool,
    /// Open files in a reusable preview tab until edited or double-clicked.
    pub preview_tabs: bool,
    /// Show the OPEN EDITORS block above the tree.
    pub open_editors: bool,
    /// Stack a second editor pane below the first instead of beside it.
    pub split_below: bool,
    /// Write dirty buffers automatically once typing pauses.
    pub autosave: bool,
    pub agent_open: bool,
    pub sidebar_open: bool,
    pub sidebar_width: f32,
    pub agent_width: f32,
    pub last_folder: Option<String>,
    pub recent_folders: Vec<String>,
    pub model: Option<ModelChoice>,
    /// Reasoning variant for the selected model (`low`, `high`, `max`, …).
    pub reasoning: Option<String>,
    pub agent: Option<String>,
    pub full_auto: bool,
    pub free_agents_only: bool,
    pub notifications: bool,
    pub notification_sound: bool,
    pub notify_only_unfocused: bool,
    /// Sound id played when a run finishes (`none`, a bundled id, or `file:<path>`).
    pub sound_complete: Option<String>,
    /// Sound id played when the agent waits for an approval.
    pub sound_approval: Option<String>,
    /// Sound id played when a run fails.
    pub sound_error: Option<String>,
    /// Sound id played when something needs attention (the kernel dropped).
    pub sound_alert: Option<String>,
    /// Notification volume, 0..1.
    pub sound_volume: Option<f32>,
    pub kilo_bin: Option<String>,
    pub show_usage: bool,
    pub auto_check_updates: bool,
    pub window: Option<(f32, f32)>,
    pub maximized: bool,
    pub session_titles: std::collections::HashMap<String, String>,
    pub recent_files: Vec<String>,
    pub pinned_sessions: Vec<String>,
    /// The chat session last open in each folder, so switching back to a
    /// folder reopens the conversation it was left on.
    pub session_by_folder: std::collections::BTreeMap<String, String>,
    pub terminal_height: f32,
    pub terminal_visible: bool,
    /// Shell profile id for new terminal sessions (`pwsh`, `powershell`,
    /// `cmd`, `bash`, `zsh`, `fish`, `wsl`); `None` picks the platform default.
    pub terminal_shell: Option<String>,
    /// Running a task again reuses its terminal tab instead of opening another.
    pub reuse_task_terminals: bool,
    /// Where the integrated terminal docks: `bottom` or `right`.
    pub terminal_position: String,
    /// Track commands, exit codes and cwd from a lightweight prompt hook and
    /// prompt parsing in terminal output.
    pub terminal_integration: bool,
    pub open_files: Vec<String>,
    pub active_file: Option<String>,
    /// Collapsed regions per workspace-relative path, so folds come back with
    /// the file.
    pub folded: std::collections::BTreeMap<String, Vec<usize>>,
    /// Whether the editor is split, and what the second pane held.
    pub split_open: bool,
    pub split_file: Option<String>,
    /// Draw a vertical rule at each indentation level.
    pub indent_guides: bool,
    /// Show the path and symbol trail above the editor.
    pub breadcrumbs: bool,
    /// Run the language formatter before every save.
    pub format_on_save: bool,
    /// Drop trailing spaces and tabs from every line as the file is saved.
    pub trim_trailing_whitespace_on_save: bool,
    /// Colour brackets by nesting depth.
    pub rainbow_brackets: bool,
    /// Insert matching brackets and quotes as you type.
    pub auto_close_brackets: bool,
    /// Pin the enclosing block headers while scrolling.
    pub sticky_scroll: bool,
    /// How many pinned headers sticky scroll may show at once.
    pub sticky_lines: usize,
    /// Draw middle dots for spaces and arrows for tabs.
    pub render_whitespace: WhitespaceMode,
    /// Column where the vertical ruler is drawn; zero turns it off.
    pub editor_ruler_column: usize,
    /// Show the right-side minimap for files under its size limit.
    pub minimap: bool,
    /// Spaces per indent level. `None` detects it from the file.
    pub indent_width: Option<usize>,
    /// Caret, column and scroll offset per workspace-relative path.
    pub caret: std::collections::BTreeMap<String, Vec<usize>>,
    /// Reopen the workspace, tabs, active file and caret when OxiCode starts.
    pub restore_session: bool,
    /// Keyboard shortcut overrides keyed by action id; values are chord
    /// strings such as `Ctrl+Shift+K`.
    pub keybindings: std::collections::BTreeMap<String, String>,
    /// Custom extension to language label mappings, e.g. `.foo` -> `Rust`.
    pub file_associations: std::collections::BTreeMap<String, String>,
    /// Glob-ish patterns hidden from search, quick open and the symbol index.
    pub exclude_patterns: Vec<String>,
    /// Most-recently opened workspaces (one or more root folders each).
    pub recent_workspaces: Vec<RecentWorkspace>,
    /// Ollama server base URL for the local model provider.
    pub ollama_base_url: String,
    /// The Ollama model used when the Ollama provider is selected.
    pub ollama_model: String,
}

/// When the editor marks spaces and tabs: never, inside the selection, or on
/// every visible line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum WhitespaceMode {
    #[default]
    Off,
    Selection,
    All,
}

impl<'de> Deserialize<'de> for WhitespaceMode {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ModeVisitor;
        impl serde::de::Visitor<'_> for ModeVisitor {
            type Value = WhitespaceMode;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("\"off\", \"selection\", \"all\" or a boolean")
            }
            fn visit_bool<E: serde::de::Error>(self, v: bool) -> Result<WhitespaceMode, E> {
                Ok(if v {
                    WhitespaceMode::All
                } else {
                    WhitespaceMode::Off
                })
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<WhitespaceMode, E> {
                match v.to_ascii_lowercase().as_str() {
                    "off" | "none" | "false" => Ok(WhitespaceMode::Off),
                    "selection" | "selected" => Ok(WhitespaceMode::Selection),
                    "all" | "true" => Ok(WhitespaceMode::All),
                    other => Err(E::unknown_variant(other, &["off", "selection", "all"])),
                }
            }
        }
        deserializer.deserialize_any(ModeVisitor)
    }
}

impl WhitespaceMode {
    pub fn label(self) -> &'static str {
        match self {
            WhitespaceMode::Off => "off",
            WhitespaceMode::Selection => "selection",
            WhitespaceMode::All => "all",
        }
    }
}

/// A named prompt the user saved from the agent composer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptTemplate {
    pub name: String,
    #[serde(default)]
    pub prompt: String,
}

/// Prompt templates live beside the settings file in the app config dir.
pub fn templates_path() -> PathBuf {
    Settings::dir().join("prompt_templates.json")
}

pub fn load_templates() -> Vec<PromptTemplate> {
    load_templates_from(&templates_path())
}

pub fn load_templates_from(path: &Path) -> Vec<PromptTemplate> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Vec<PromptTemplate>>(&text).ok())
        .unwrap_or_default()
}

pub fn save_templates(templates: &[PromptTemplate]) {
    save_templates_to(&templates_path(), templates);
}

pub fn save_templates_to(path: &Path, templates: &[PromptTemplate]) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string_pretty(templates) {
        let _ = fs_ops_write_atomic(path, &text);
    }
}

/// Add a template under `name`, replacing any existing one with that name.
pub fn upsert_template(templates: &mut Vec<PromptTemplate>, name: &str, prompt: &str) -> bool {
    let name = name.trim();
    if name.is_empty() || prompt.trim().is_empty() {
        return false;
    }
    if let Some(existing) = templates.iter_mut().find(|t| t.name == name) {
        existing.prompt = prompt.to_string();
    } else {
        templates.push(PromptTemplate {
            name: name.to_string(),
            prompt: prompt.to_string(),
        });
    }
    true
}

pub fn delete_template(templates: &mut Vec<PromptTemplate>, name: &str) -> bool {
    let before = templates.len();
    templates.retain(|t| t.name != name);
    templates.len() != before
}

/// Edit one template's name and body. Rejects blank fields and a rename that
/// would collide with another saved template.
pub fn update_template(
    templates: &mut Vec<PromptTemplate>,
    index: usize,
    name: &str,
    prompt: &str,
) -> bool {
    let name = name.trim();
    if name.is_empty() || prompt.trim().is_empty() {
        return false;
    }
    if templates
        .iter()
        .enumerate()
        .any(|(i, t)| i != index && t.name == name)
    {
        return false;
    }
    let Some(t) = templates.get_mut(index) else {
        return false;
    };
    t.name = name.to_string();
    t.prompt = prompt.to_string();
    true
}

/// Move a template to a new position, keeping the list order persisted.
pub fn move_template(templates: &mut Vec<PromptTemplate>, from: usize, to: usize) -> bool {
    if from >= templates.len() || to >= templates.len() || from == to {
        return false;
    }
    let t = templates.remove(from);
    templates.insert(to, t);
    true
}

/// Settings that belong to the window and the session rather than to a
/// project, so a workspace file cannot move them.
pub fn workspace_key(key: &str) -> bool {
    workspace_owned(key)
}

fn workspace_owned(key: &str) -> bool {
    !matches!(
        key,
        "light_theme"
            | "theme_custom"
            | "sidebar_open"
            | "agent_open"
            | "sidebar_width"
            | "agent_width"
            | "last_folder"
            | "recent_folders"
            | "recent_workspaces"
            | "recent_files"
            | "window"
            | "maximized"
            | "session_titles"
            | "pinned_sessions"
            | "session_by_folder"
            | "open_files"
            | "active_file"
            | "folded"
            | "split_open"
            | "split_file"
            | "caret"
            | "terminal_height"
            | "terminal_visible"
            | "reuse_task_terminals"
            | "terminal_position"
            | "terminal_integration"
            | "auto_check_updates"
            | "restore_session"
            | "keybindings"
    )
}

/// The overrides a folder carries in `<folder>/.oxicode/settings.json`.
///
/// Only the keys the folder actually changes are stored, and they win over the
/// user's own settings — the same rule VS Code applies to `settings.json` in a
/// workspace.
#[derive(Clone, Default)]
pub struct WorkspaceSettings {
    path: Option<PathBuf>,
    values: serde_json::Map<String, serde_json::Value>,
}

impl WorkspaceSettings {
    pub fn file_for(folder: &Path) -> PathBuf {
        folder.join(".oxicode").join("settings.json")
    }

    pub fn load(folder: Option<&Path>) -> Self {
        let Some(folder) = folder else {
            return Self::default();
        };
        let path = Self::file_for(folder);
        let values = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .and_then(|value| value.as_object().cloned())
            .unwrap_or_default();
        Self {
            path: Some(path),
            values,
        }
    }

    pub fn save(&self) {
        let Some(path) = &self.path else {
            return;
        };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(text) = serde_json::to_string_pretty(&self.values) {
            let _ = fs_ops_write_atomic(path, &text);
        }
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.values.keys()
    }

    pub fn contains(&self, key: &str) -> bool {
        self.values.contains_key(key)
    }

    pub fn set(&mut self, key: &str, value: serde_json::Value) {
        self.values.insert(key.to_string(), value);
    }

    pub fn remove(&mut self, key: &str) {
        self.values.remove(key);
    }

    /// Drop every override that now matches the user's own value, so the file
    /// only ever lists real differences.
    pub fn prune(&mut self, user: &Settings) {
        let Ok(user) = serde_json::to_value(user) else {
            return;
        };
        let Some(user) = user.as_object() else {
            return;
        };
        self.values.retain(|key, value| {
            !workspace_owned(key) || user.get(key).map(|u| u != value).unwrap_or(true)
        });
    }

    /// The settings the app runs with: the user's values, overridden by this
    /// folder's.
    pub fn apply(&self, user: &Settings) -> Settings {
        if self.values.is_empty() {
            return user.clone();
        }
        let Ok(mut base) = serde_json::to_value(user) else {
            return user.clone();
        };
        if let Some(map) = base.as_object_mut() {
            for (key, value) in &self.values {
                if workspace_owned(key) {
                    map.insert(key.clone(), value.clone());
                }
            }
            if let Some(theme) = self.values.get("theme").and_then(|v| v.as_str()) {
                if crate::theme::Mode::from_key(theme).is_some() {
                    map.insert(
                        "theme_mode".to_string(),
                        serde_json::Value::String(theme.to_string()),
                    );
                }
            }
        }
        serde_json::from_value(base).unwrap_or_else(|_| user.clone())
    }
}

/// Which keys differ between two states of the settings, as JSON, so a change
/// made in the settings view can be written to the scope that owns it.
pub fn settings_diff(
    before: &Settings,
    after: &Settings,
) -> serde_json::Map<String, serde_json::Value> {
    let mut diff = serde_json::Map::new();
    let (Ok(a), Ok(b)) = (serde_json::to_value(before), serde_json::to_value(after)) else {
        return diff;
    };
    let (Some(a), Some(b)) = (a.as_object(), b.as_object()) else {
        return diff;
    };
    for (key, value) in b {
        if a.get(key) != Some(value) {
            diff.insert(key.clone(), value.clone());
        }
    }
    diff
}

/// `settings` with `patch` written over it.
pub fn settings_patch(
    settings: &Settings,
    patch: &serde_json::Map<String, serde_json::Value>,
) -> Settings {
    let Ok(mut base) = serde_json::to_value(settings) else {
        return settings.clone();
    };
    if let Some(map) = base.as_object_mut() {
        for (key, value) in patch {
            map.insert(key.clone(), value.clone());
        }
    }
    serde_json::from_value(base).unwrap_or_else(|_| settings.clone())
}

impl Settings {
    /// Resolved interface mode, honouring the legacy `light_theme` flag.
    pub fn mode(&self) -> crate::theme::Mode {
        match self
            .theme_mode
            .as_deref()
            .and_then(crate::theme::Mode::from_key)
        {
            Some(mode) => mode,
            None if self.light_theme => crate::theme::Mode::Light,
            None => crate::theme::Mode::System,
        }
    }

    pub fn accent(&self) -> crate::theme::Accent {
        self.theme_accent
            .as_deref()
            .and_then(crate::theme::Accent::from_key)
            .unwrap_or_default()
    }

    pub fn set_mode(&mut self, mode: crate::theme::Mode) {
        self.theme_mode = Some(mode.key().to_string());
        self.light_theme = matches!(mode, crate::theme::Mode::Light);
    }

    pub fn set_accent(&mut self, accent: crate::theme::Accent) {
        self.theme_accent = Some(accent.key().to_string());
    }

    /// Key of the imported theme in use, if any.
    pub fn custom_theme(&self) -> Option<&str> {
        self.theme_custom.as_deref().filter(|key| !key.is_empty())
    }

    pub fn set_custom_theme(&mut self, key: Option<&str>) {
        self.theme_custom = key.filter(|k| !k.is_empty()).map(str::to_string);
    }

    /// The editor font key, never empty; `system` means the automatic pick.
    pub fn font_family_key(&self) -> &str {
        self.font_family
            .as_deref()
            .filter(|k| !k.is_empty())
            .unwrap_or("system")
    }

    pub fn set_font_family(&mut self, key: &str) {
        self.font_family = if key.is_empty() || key == "system" {
            None
        } else {
            Some(key.to_string())
        };
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            ui_scale: 1.0,
            mono_size: 12.5,
            font_family: None,
            word_wrap: false,
            light_theme: false,
            theme_mode: None,
            theme_accent: None,
            theme_custom: None,
            show_line_numbers: true,
            preview_tabs: true,
            open_editors: true,
            split_below: false,
            autosave: false,
            agent_open: true,
            sidebar_open: true,
            sidebar_width: 248.0,
            agent_width: 440.0,
            last_folder: None,
            recent_folders: Vec::new(),
            model: None,
            reasoning: None,
            agent: None,
            full_auto: false,
            free_agents_only: true,
            notifications: true,
            notification_sound: true,
            sound_complete: None,
            sound_approval: None,
            sound_error: None,
            sound_alert: None,
            sound_volume: None,
            notify_only_unfocused: true,
            kilo_bin: None,
            show_usage: true,
            auto_check_updates: true,
            window: None,
            maximized: true,
            session_titles: std::collections::HashMap::new(),
            recent_files: Vec::new(),
            pinned_sessions: Vec::new(),
            session_by_folder: std::collections::BTreeMap::new(),
            terminal_height: 190.0,
            terminal_visible: true,
            terminal_shell: None,
            reuse_task_terminals: true,
            terminal_position: "bottom".to_string(),
            terminal_integration: true,
            open_files: Vec::new(),
            active_file: None,
            folded: std::collections::BTreeMap::new(),
            split_open: false,
            split_file: None,
            indent_guides: true,
            breadcrumbs: true,
            format_on_save: false,
            trim_trailing_whitespace_on_save: false,
            rainbow_brackets: true,
            auto_close_brackets: true,
            sticky_scroll: true,
            sticky_lines: 2,
            render_whitespace: WhitespaceMode::Off,
            editor_ruler_column: 0,
            minimap: true,
            indent_width: None,
            caret: std::collections::BTreeMap::new(),
            restore_session: true,
            keybindings: std::collections::BTreeMap::new(),
            file_associations: std::collections::BTreeMap::new(),
            exclude_patterns: Vec::new(),
            recent_workspaces: Vec::new(),
            ollama_base_url: crate::agent::ollama::DEFAULT_BASE_URL.to_string(),
            ollama_model: String::new(),
        }
    }
}

impl Settings {
    pub fn dir() -> PathBuf {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            PathBuf::from(appdata).join("OxiCode")
        } else if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
            PathBuf::from(xdg).join("oxicode")
        } else if let Some(home) = std::env::var_os("HOME") {
            PathBuf::from(home).join(".config").join("oxicode")
        } else {
            PathBuf::from(".oxicode")
        }
    }

    pub fn path() -> PathBuf {
        Self::dir().join("settings.json")
    }

    /// Where imported VS Code themes are copied, one JSON file per theme.
    pub fn themes_dir() -> PathBuf {
        Self::dir().join("themes")
    }

    pub fn load() -> Self {
        let path = Self::path();
        match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) {
        let dir = Self::dir();
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = fs_ops_write_atomic(&dir.join("settings.json"), &text);
        }
    }

    /// The folder to reopen at launch. A fresh install returns `None`, which
    /// is what makes the welcome screen ask the user to open a folder.
    pub fn initial_folder(&self) -> Option<PathBuf> {
        self.last_folder
            .as_deref()
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
    }

    /// Most-recently-opened files, newest first, capped so the palette stays quick.
    pub fn remember_file(&mut self, rel: &str) {
        if rel.is_empty() || self.recent_files.first().is_some_and(|f| f == rel) {
            return;
        }
        self.recent_files.retain(|f| f != rel);
        self.recent_files.insert(0, rel.to_string());
        self.recent_files.truncate(20);
    }

    pub fn remember_folder(&mut self, folder: &Path) {
        let s = folder.to_string_lossy().to_string();
        self.recent_folders.retain(|f| f != &s);
        self.recent_folders.insert(0, s.clone());
        self.recent_folders.truncate(8);
        self.last_folder = Some(s);
    }
}

/// One entry in the recent-workspaces MRU: the root folders the workspace was
/// made of, plus the tabs it had open so switching back can restore them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecentWorkspace {
    pub roots: Vec<String>,
    pub open_files: Vec<String>,
    pub active_file: Option<String>,
}

impl RecentWorkspace {
    pub fn from_roots(roots: &[PathBuf]) -> Self {
        Self {
            roots: roots
                .iter()
                .map(|r| r.to_string_lossy().to_string())
                .collect(),
            open_files: Vec::new(),
            active_file: None,
        }
    }

    /// Key that identifies the workspace by its ordered root list.
    pub fn key(&self) -> String {
        self.roots.join("\n")
    }

    pub fn paths(&self) -> Vec<PathBuf> {
        self.roots.iter().map(PathBuf::from).collect()
    }

    /// Display name: the first root's folder name, with a count for multi-root.
    pub fn name(&self) -> String {
        let first = self
            .roots
            .first()
            .map(PathBuf::from)
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
            .filter(|n| !n.is_empty())
            .or_else(|| self.roots.first().cloned())
            .unwrap_or_else(|| "Workspace".to_string());
        if self.roots.len() > 1 {
            format!("{first} (+{})", self.roots.len() - 1)
        } else {
            first
        }
    }

    /// Every root path on one line, for the palette and welcome list.
    pub fn path_label(&self) -> String {
        self.roots.join("  ·  ")
    }

    /// Drop the roots that no longer exist; empty when the workspace is gone.
    pub fn prune_missing(&self) -> Self {
        let mut next = self.clone();
        next.roots.retain(|r| Path::new(r).is_dir());
        next
    }
}

impl Settings {
    /// Record a workspace at the front of the recent list, replacing any
    /// earlier entry with the same roots. Capped at ten entries.
    pub fn remember_workspace(&mut self, entry: RecentWorkspace) {
        if entry.roots.is_empty() {
            return;
        }
        let key = entry.key();
        self.recent_workspaces.retain(|w| w.key() != key);
        self.recent_workspaces.insert(0, entry);
        self.recent_workspaces.truncate(10);
    }

    /// Update the saved tabs of the recent entry matching these roots, if it
    /// is already listed. Does not reorder the list.
    pub fn stash_workspace_tabs(
        &mut self,
        roots: &[PathBuf],
        open_files: Vec<String>,
        active_file: Option<String>,
    ) {
        let key = roots
            .iter()
            .map(|r| r.to_string_lossy().to_string())
            .collect::<Vec<_>>()
            .join("\n");
        if let Some(entry) = self.recent_workspaces.iter_mut().find(|w| w.key() == key) {
            entry.open_files = open_files;
            entry.active_file = active_file;
        }
    }

    /// Remove one recent workspace by index and return it.
    pub fn remove_recent_workspace(&mut self, index: usize) -> Option<RecentWorkspace> {
        if index < self.recent_workspaces.len() {
            Some(self.recent_workspaces.remove(index))
        } else {
            None
        }
    }

    /// Normalised exclude patterns, trimmed and without blanks.
    pub fn excludes(&self) -> Vec<String> {
        self.exclude_patterns
            .iter()
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
            .collect()
    }
}

/// App-level file association overrides, consulted by `lang::detect` before
/// the built-in extension table.
static ASSOCIATIONS: std::sync::OnceLock<
    std::sync::RwLock<std::collections::BTreeMap<String, crate::lang::Lang>>,
> = std::sync::OnceLock::new();

fn associations(
) -> &'static std::sync::RwLock<std::collections::BTreeMap<String, crate::lang::Lang>> {
    ASSOCIATIONS.get_or_init(|| std::sync::RwLock::new(std::collections::BTreeMap::new()))
}

/// Extension key without leading dots or case, so `.foo`, `FOO` and `foo` match.
pub fn normalize_ext(ext: &str) -> String {
    ext.trim()
        .trim_start_matches('*')
        .trim_start_matches('.')
        .to_lowercase()
}

/// Install the user's extension -> language label map as the live overrides
/// consulted by `lang::detect`.
pub fn set_file_associations(map: &std::collections::BTreeMap<String, String>) {
    let mut next = std::collections::BTreeMap::new();
    for (ext, label) in map {
        let key = normalize_ext(ext);
        if key.is_empty() {
            continue;
        }
        if let Some(lang) = crate::lang::Lang::from_label(label) {
            next.insert(key, lang);
        }
    }
    if let Ok(mut guard) = associations().write() {
        *guard = next;
    }
}

/// The language an override maps this path's extension to, if any.
pub fn association_lang(path: &Path) -> Option<crate::lang::Lang> {
    let ext = path.extension()?.to_string_lossy().to_lowercase();
    associations().read().ok()?.get(&ext).copied()
}

/// Where the caret sat in the active file: one-based line and column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionCursor {
    pub line: usize,
    pub col: usize,
}

/// The last session, restored at launch: the workspace folder, its open tabs
/// in order, the active tab with its caret, and the split editor. Paths are
/// workspace-relative (or absolute when outside the folder). Stored next to
/// `settings.json` in the same config folder.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub folder: Option<String>,
    /// Every workspace root in order; `folder` stays the first root for
    /// sessions written by older builds.
    pub roots: Vec<String>,
    pub open_files: Vec<String>,
    pub active_file: Option<String>,
    pub cursor: Option<SessionCursor>,
    pub split_open: bool,
    pub split_file: Option<String>,
    /// Workspace-relative keys of the tabs that were pinned.
    pub pinned_tabs: Vec<String>,
}

impl Session {
    pub fn path() -> PathBuf {
        Settings::dir().join("session.json")
    }

    pub fn load() -> Self {
        Self::load_from(&Self::path()).unwrap_or_default()
    }

    pub fn load_from(path: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(path).ok()?;
        serde_json::from_str(&text).ok()
    }

    pub fn save(&self) {
        let _ = self.save_to(&Self::path());
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = serde_json::to_string_pretty(self)
            .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))?;
        fs_ops_write_atomic(path, &text)
    }

    /// The saved tabs that still exist under `root`, in order. Missing files
    /// are skipped so a moved or deleted file never blocks a restore.
    pub fn existing_files(&self, root: &Path) -> Vec<PathBuf> {
        self.open_files
            .iter()
            .map(|rel| root.join(rel))
            .filter(|path| path.is_file())
            .collect()
    }

    /// Every root this session was saved with: the explicit `roots` list,
    /// falling back to `folder` for sessions from older builds.
    pub fn root_paths(&self) -> Vec<PathBuf> {
        let mut roots: Vec<PathBuf> = self
            .roots
            .iter()
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .collect();
        if roots.is_empty() {
            if let Some(folder) = self.folder.as_deref() {
                let path = PathBuf::from(folder);
                if path.is_dir() {
                    roots.push(path);
                }
            }
        }
        roots
    }

    /// Saved tabs resolved against any root, skipping files that no longer
    /// exist. Relative paths are tried against each root in order.
    pub fn existing_files_in(&self, roots: &[PathBuf]) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for rel in &self.open_files {
            let candidate = Path::new(rel);
            if candidate.is_absolute() {
                if candidate.is_file() {
                    out.push(candidate.to_path_buf());
                }
                continue;
            }
            for root in roots {
                let path = root.join(rel);
                if path.is_file() {
                    out.push(path);
                    break;
                }
            }
        }
        out
    }
}

fn fs_ops_write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path).or_else(|_| {
        std::fs::write(path, text)?;
        let _ = std::fs::remove_file(&tmp);
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_roundtrip() {
        let s = Settings {
            mono_size: 15.0,
            full_auto: true,
            model: Some(ModelChoice {
                provider_id: "kilo".into(),
                model_id: "kilo-auto/free".into(),
            }),
            ..Settings::default()
        };
        let text = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&text).unwrap();
        assert_eq!(back.mono_size, 15.0);
        assert!(back.full_auto);
        assert_eq!(back.model.unwrap().model_id, "kilo-auto/free");
    }

    #[test]
    fn settings_tolerates_partial_json() {
        let back: Settings = serde_json::from_str(r#"{"mono_size": 14}"#).unwrap();
        assert_eq!(back.mono_size, 14.0);
        assert_eq!(back.sidebar_width, 248.0);
        assert!(back.free_agents_only);
        assert!(back.maximized);
        assert!(back.notifications);
        assert!(back.notification_sound);
        assert!(back.notify_only_unfocused);
    }

    #[test]
    fn settings_tolerates_removed_ghost_text_keys() {
        let back: Settings = serde_json::from_str(
            r#"{"mono_size": 14, "ghost_text_enabled": true, "ghost_text_disabled_languages": ["Python"]}"#,
        )
        .unwrap();
        assert_eq!(back.mono_size, 14.0);
    }

    #[test]
    fn first_run_has_no_folder() {
        let s = Settings::default();
        assert!(s.initial_folder().is_none());
        let s = Settings {
            last_folder: Some("Z:/definitely/missing/oxicode".into()),
            ..Settings::default()
        };
        assert!(s.initial_folder().is_none());
    }

    #[test]
    fn recent_folders_move_to_front() {
        let mut s = Settings::default();
        s.remember_folder(Path::new("/a"));
        s.remember_folder(Path::new("/b"));
        s.remember_folder(Path::new("/a"));
        assert_eq!(s.recent_folders, vec!["/a", "/b"]);
    }

    #[test]
    fn model_label_is_short() {
        let m = ModelChoice {
            provider_id: "kilo".into(),
            model_id: "kilo/kilo-auto/free".into(),
        };
        assert_eq!(m.label(), "free");
    }

    #[test]
    fn session_round_trip() {
        let session = Session {
            folder: Some("/work/project".into()),
            roots: vec!["/work/project".into(), "/work/lib".into()],
            open_files: vec!["src/main.rs".into(), "README.md".into()],
            active_file: Some("src/main.rs".into()),
            cursor: Some(SessionCursor { line: 42, col: 7 }),
            split_open: true,
            split_file: Some("README.md".into()),
            pinned_tabs: vec!["README.md".into()],
        };
        let text = serde_json::to_string(&session).unwrap();
        let back: Session = serde_json::from_str(&text).unwrap();
        assert_eq!(back, session);
        assert_eq!(back.cursor.unwrap().line, 42);
        assert_eq!(back.cursor.unwrap().col, 7);
        assert_eq!(back.pinned_tabs, vec!["README.md".to_string()]);
    }

    #[test]
    fn session_tolerates_partial_json() {
        let back: Session = serde_json::from_str(r#"{"active_file": "a.rs"}"#).unwrap();
        assert_eq!(back.active_file.as_deref(), Some("a.rs"));
        assert!(back.open_files.is_empty());
        assert_eq!(back.cursor, None);
        assert!(!back.split_open);
        assert_eq!(back.folder, None);
    }

    #[test]
    fn session_file_round_trip_and_skips_missing() {
        let root = std::env::temp_dir().join("oxicode-session-round");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("ws")).unwrap();
        std::fs::write(root.join("ws").join("a.rs"), "fn main() {}").unwrap();
        std::fs::write(root.join("ws").join("b.rs"), "fn b() {}").unwrap();
        let session = Session {
            folder: Some(root.join("ws").to_string_lossy().to_string()),
            roots: vec![root.join("ws").to_string_lossy().to_string()],
            open_files: vec!["a.rs".into(), "gone.rs".into(), "b.rs".into()],
            active_file: Some("b.rs".into()),
            cursor: Some(SessionCursor { line: 3, col: 2 }),
            split_open: false,
            split_file: None,
            ..Default::default()
        };
        let path = root.join("session.json");
        session.save_to(&path).unwrap();
        let loaded = Session::load_from(&path).unwrap();
        assert_eq!(loaded, session);
        let existing = loaded.existing_files(&root.join("ws"));
        assert_eq!(
            existing,
            vec![root.join("ws").join("a.rs"), root.join("ws").join("b.rs")]
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn restore_session_defaults_on_and_keybindings_empty() {
        let s = Settings::default();
        assert!(s.restore_session);
        assert!(s.keybindings.is_empty());
        assert!(!workspace_key("restore_session"));
        assert!(!workspace_key("keybindings"));
    }

    #[test]
    fn editor_fonts_and_tab_size_round_trip_through_json() {
        let mut s = Settings::default();
        assert_eq!(s.font_family_key(), "system");
        assert_eq!(s.indent_width, None);
        s.set_font_family("jetbrains-mono");
        s.mono_size = 15.0;
        s.indent_width = Some(2);
        s.set_mode(crate::theme::Mode::Light);
        s.set_accent(crate::theme::Accent::Emerald);
        let text = serde_json::to_string_pretty(&s).unwrap();
        let back: Settings = serde_json::from_str(&text).unwrap();
        assert_eq!(back.font_family_key(), "jetbrains-mono");
        assert_eq!(back.mono_size, 15.0);
        assert_eq!(back.indent_width, Some(2));
        assert_eq!(back.mode(), crate::theme::Mode::Light);
        assert_eq!(back.accent(), crate::theme::Accent::Emerald);
    }

    #[test]
    fn setting_the_system_family_clears_the_override() {
        let mut s = Settings::default();
        s.set_font_family("consolas");
        assert_eq!(s.font_family.as_deref(), Some("consolas"));
        s.set_font_family("system");
        assert_eq!(s.font_family, None);
        assert_eq!(s.font_family_key(), "system");
        s.set_font_family("system");
        assert_eq!(s.font_family_key(), "system");
    }

    #[test]
    fn font_family_can_be_overridden_by_a_workspace() {
        let user = Settings::default();
        let mut ws = WorkspaceSettings::default();
        ws.set("font_family", serde_json::json!("cascadia-code"));
        ws.set("indent_width", serde_json::json!(4));
        let merged = ws.apply(&user);
        assert_eq!(merged.font_family_key(), "cascadia-code");
        assert_eq!(merged.indent_width, Some(4));
        assert!(workspace_key("font_family"));
        assert!(workspace_key("indent_width"));
    }
}

#[cfg(test)]
mod template_tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("oxicode-templates-{}-{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("prompt_templates.json")
    }

    #[test]
    fn templates_path_sits_in_the_config_dir() {
        let path = templates_path();
        assert_eq!(path.parent(), Some(Settings::dir().as_path()));
        assert_eq!(
            path.file_name().and_then(|n| n.to_str()),
            Some("prompt_templates.json")
        );
    }

    #[test]
    fn templates_round_trip_through_json() {
        let path = temp_path("round-trip");
        let mut list = Vec::new();
        assert!(upsert_template(&mut list, "Review", "Review @src/lib.rs"));
        assert!(upsert_template(&mut list, "Tests", "Run the tests"));
        assert!(upsert_template(&mut list, "Review", "Review the diff"));
        assert_eq!(list.len(), 2, "same name updates in place");
        assert_eq!(
            list.iter().find(|t| t.name == "Review").unwrap().prompt,
            "Review the diff"
        );
        save_templates_to(&path, &list);
        let loaded = load_templates_from(&path);
        assert_eq!(loaded, list);
        assert!(delete_template(&mut loaded.clone(), "Tests"));
        assert_eq!(loaded.len(), 2);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn template_manager_edits_reorder_and_persist() {
        let path = temp_path("manager");
        let mut list = Vec::new();
        assert!(upsert_template(&mut list, "Review", "Review the diff"));
        assert!(upsert_template(&mut list, "Tests", "Run the tests"));
        assert!(upsert_template(&mut list, "Docs", "Update the docs"));
        assert!(update_template(
            &mut list,
            0,
            "Review PR",
            "Review the diff and risks"
        ));
        assert_eq!(list[0].name, "Review PR");
        assert_eq!(list[0].prompt, "Review the diff and risks");
        assert!(!update_template(&mut list, 0, "Tests", "dup name"));
        assert!(!update_template(&mut list, 0, "  ", "blank name"));
        assert!(!update_template(&mut list, 0, "Ok", "   "));
        assert!(!update_template(&mut list, 99, "Missing", "body"));
        assert_eq!(list[0].name, "Review PR");
        assert!(move_template(&mut list, 2, 0));
        assert_eq!(list[0].name, "Docs");
        assert_eq!(list[1].name, "Review PR");
        assert_eq!(list[2].name, "Tests");
        assert!(!move_template(&mut list, 0, 9));
        assert!(delete_template(&mut list, "Tests"));
        save_templates_to(&path, &list);
        let loaded = load_templates_from(&path);
        assert_eq!(
            loaded.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
            vec!["Docs", "Review PR"]
        );
        assert_eq!(loaded[1].prompt, "Review the diff and risks");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn missing_or_corrupt_template_file_loads_empty() {
        let path = temp_path("missing");
        assert!(load_templates_from(&path).is_empty());
        std::fs::write(&path, "not json").unwrap();
        assert!(load_templates_from(&path).is_empty());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn blank_templates_are_rejected() {
        let mut list = Vec::new();
        assert!(!upsert_template(&mut list, "  ", "prompt"));
        assert!(!upsert_template(&mut list, "name", "   "));
        assert!(list.is_empty());
    }
}

#[cfg(test)]
mod workspace_tests {
    use super::*;

    #[test]
    fn workspace_overrides_win_over_user_values() {
        let user = Settings {
            mono_size: 12.5,
            word_wrap: false,
            ..Settings::default()
        };
        let mut ws = WorkspaceSettings::default();
        ws.set("mono_size", serde_json::json!(16.0));
        ws.set("word_wrap", serde_json::json!(true));
        let merged = ws.apply(&user);
        assert_eq!(merged.mono_size, 16.0);
        assert!(merged.word_wrap);
        assert_eq!(user.mono_size, 12.5, "the user's copy is left alone");
    }

    #[test]
    fn session_state_cannot_be_put_in_a_workspace_file() {
        let mut ws = WorkspaceSettings::default();
        ws.set("last_folder", serde_json::json!("F:/elsewhere"));
        ws.set("sidebar_width", serde_json::json!(900.0));
        let user = Settings::default();
        let merged = ws.apply(&user);
        assert_eq!(merged.last_folder, user.last_folder);
        assert_eq!(merged.sidebar_width, user.sidebar_width);
    }

    #[test]
    fn prune_drops_overrides_that_match_the_user() {
        let user = Settings {
            mono_size: 14.0,
            ..Settings::default()
        };
        let mut ws = WorkspaceSettings::default();
        ws.set("mono_size", serde_json::json!(14.0));
        ws.set("word_wrap", serde_json::json!(true));
        ws.prune(&user);
        assert!(!ws.contains("mono_size"));
        assert!(ws.contains("word_wrap"));
    }

    #[test]
    fn diff_and_patch_round_trip() {
        let before = Settings::default();
        let mut after = before.clone();
        after.mono_size = 15.0;
        after.breadcrumbs = !after.breadcrumbs;
        let patch = settings_diff(&before, &after);
        assert_eq!(patch.len(), 2);
        let patched = settings_patch(&before, &patch);
        assert_eq!(patched.mono_size, 15.0);
        assert_eq!(patched.breadcrumbs, after.breadcrumbs);
        let empty = settings_diff(&after, &after);
        assert!(empty.is_empty());
    }
}
