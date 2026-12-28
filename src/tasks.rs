//! Workspace task discovery for the Run Task picker: Cargo, npm scripts and
//! Makefile targets found at the folder root.

use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskKind {
    Cargo,
    Npm,
    Make,
}

impl TaskKind {
    pub fn label(self) -> &'static str {
        match self {
            TaskKind::Cargo => "cargo",
            TaskKind::Npm => "npm",
            TaskKind::Make => "make",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    /// What the tab and the picker show, e.g. `cargo test` or `npm run dev`.
    pub label: String,
    /// The shell line sent to a fresh terminal in the workspace root.
    pub command: String,
    pub kind: TaskKind,
    /// The file the task came from, e.g. `Cargo.toml`.
    pub source: String,
}

impl Task {
    fn new(kind: TaskKind, source: &str, label: String, command: String) -> Self {
        Self {
            label,
            command,
            kind,
            source: source.to_string(),
        }
    }
}

/// Every task discoverable at `root`, in Cargo, npm, Make order.
pub fn detect(root: &Path) -> Vec<Task> {
    let mut out = Vec::new();
    out.extend(detect_cargo(root));
    out.extend(detect_npm(root));
    out.extend(detect_make(root));
    out
}

/// The four standard Cargo tasks when the folder has a `Cargo.toml`.
pub fn detect_cargo(root: &Path) -> Vec<Task> {
    if !root.join("Cargo.toml").is_file() {
        return Vec::new();
    }
    ["build", "test", "run", "clippy"]
        .iter()
        .map(|sub| {
            let command = format!("cargo {sub}");
            Task::new(TaskKind::Cargo, "Cargo.toml", command.clone(), command)
        })
        .collect()
}

/// One `npm run <script>` task per entry in `package.json`'s `scripts`.
pub fn detect_npm(root: &Path) -> Vec<Task> {
    let path = root.join("package.json");
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Vec::new();
    };
    let Some(scripts) = json.get("scripts").and_then(|s| s.as_object()) else {
        return Vec::new();
    };
    scripts
        .keys()
        .map(|name| {
            let command = format!("npm run {name}");
            Task::new(TaskKind::Npm, "package.json", command.clone(), command)
        })
        .collect()
}

/// One task per plain target in the folder's `Makefile`.
pub fn detect_make(root: &Path) -> Vec<Task> {
    let makefile = ["Makefile", "makefile", "GNUmakefile"]
        .iter()
        .map(|name| root.join(name))
        .find(|p| p.is_file());
    let Some(path) = makefile else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let source = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "Makefile".to_string());
    makefile_targets(&text)
        .into_iter()
        .map(|target| {
            let command = format!("make {target}");
            Task::new(TaskKind::Make, &source, command.clone(), command)
        })
        .collect()
}

/// Target names from Makefile text: rule heads only, skipping special targets,
/// pattern rules, variable assignments and recipes.
pub fn makefile_targets(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in text.lines() {
        if raw.starts_with('\t') || raw.starts_with(' ') {
            continue;
        }
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some(colon) = line.find(':') else {
            continue;
        };
        if line[colon..].starts_with(":=") || line[colon..].starts_with("::=") {
            continue;
        }
        let head = &line[..colon];
        if head.contains('=') || head.contains('$') {
            continue;
        }
        for token in head.split_whitespace() {
            let ok = token
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
                && token
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/'))
                && !token.contains('%');
            if ok && !out.iter().any(|t| t == token) {
                out.push(token.to_string());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_workspace(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("oxicode-tasks-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn detects_cargo_tasks_at_the_root() {
        let root = temp_workspace("cargo");
        std::fs::write(root.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
        let tasks = detect(&root);
        let labels: Vec<&str> = tasks.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(
            labels,
            vec!["cargo build", "cargo test", "cargo run", "cargo clippy"]
        );
        assert!(tasks.iter().all(|t| t.kind == TaskKind::Cargo));
        assert!(tasks.iter().all(|t| t.command == t.label));
        assert!(tasks.iter().all(|t| t.source == "Cargo.toml"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn detects_npm_scripts_from_package_json() {
        let root = temp_workspace("npm");
        std::fs::write(
            root.join("package.json"),
            r#"{ "name": "demo", "scripts": { "dev": "vite", "build": "tsc && vite build", "test": "vitest" } }"#,
        )
        .unwrap();
        let tasks = detect(&root);
        let labels: Vec<&str> = tasks.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, vec!["npm run build", "npm run dev", "npm run test"]);
        assert!(tasks.iter().all(|t| t.kind == TaskKind::Npm));
        assert!(tasks.iter().all(|t| t.source == "package.json"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn detects_makefile_targets_and_skips_noise() {
        let root = temp_workspace("make");
        std::fs::write(
            root.join("Makefile"),
            "# comment\n\
             CC := gcc\n\
             .PHONY: all clean\n\
             all: build\n\
             build:\n\
             \t$(CC) -o app main.c\n\
             clean:\n\
             \trm -f app\n\
             %.o: %.c\n\
             \t$(CC) -c $<\n\
             install check: build\n\
             \techo done\n",
        )
        .unwrap();
        let tasks = detect_make(&root);
        let labels: Vec<&str> = tasks.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(
            labels,
            vec![
                "make all",
                "make build",
                "make clean",
                "make install",
                "make check"
            ]
        );
        assert!(tasks.iter().all(|t| t.kind == TaskKind::Make));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn empty_or_missing_workspace_has_no_tasks() {
        let root = temp_workspace("empty");
        assert!(detect(&root).is_empty());
        std::fs::write(root.join("package.json"), "not json").unwrap();
        assert!(detect(&root).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn combined_workspace_lists_every_kind() {
        let root = temp_workspace("combo");
        std::fs::write(root.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
        std::fs::write(
            root.join("package.json"),
            r#"{ "scripts": { "dev": "vite" } }"#,
        )
        .unwrap();
        std::fs::write(root.join("Makefile"), "serve:\n\techo hi\n").unwrap();
        let tasks = detect(&root);
        let kinds: Vec<TaskKind> = tasks.iter().map(|t| t.kind).collect();
        assert_eq!(kinds[0], TaskKind::Cargo);
        assert!(kinds.contains(&TaskKind::Npm));
        assert_eq!(kinds.last(), Some(&TaskKind::Make));
        assert_eq!(
            tasks.iter().filter(|t| t.kind == TaskKind::Cargo).count(),
            4
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
