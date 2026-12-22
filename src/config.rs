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
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub ui_scale: f32,
    pub mono_size: f32,
    pub word_wrap: bool,
    /// Legacy daylight switch, migrated into `theme_mode`.
    pub light_theme: bool,
    /// `system`, `light` or `dark`.
    pub theme_mode: Option<String>,
    /// Colour theme key (`blue`, `violet`, …).
    pub theme_accent: Option<String>,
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
    pub kilo_bin: Option<String>,
    pub show_usage: bool,
    pub auto_check_updates: bool,
    pub window: Option<(f32, f32)>,
    pub maximized: bool,
    pub session_titles: std::collections::HashMap<String, String>,
    pub recent_files: Vec<String>,
    pub pinned_sessions: Vec<String>,
    pub terminal_height: f32,
    pub terminal_visible: bool,
    pub open_files: Vec<String>,
    pub active_file: Option<String>,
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
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            ui_scale: 1.0,
            mono_size: 12.5,
            word_wrap: false,
            light_theme: false,
            theme_mode: None,
            theme_accent: None,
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
            notify_only_unfocused: true,
            kilo_bin: None,
            show_usage: true,
            auto_check_updates: true,
            window: None,
            maximized: true,
            session_titles: std::collections::HashMap::new(),
            recent_files: Vec::new(),
            pinned_sessions: Vec::new(),
            terminal_height: 190.0,
            terminal_visible: true,
            open_files: Vec::new(),
            active_file: None,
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
}
