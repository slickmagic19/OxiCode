//! Workspace task discovery for the Run Task picker: Cargo, npm scripts and
//! Makefile targets found at the folder root.

use crate::terminal::ShellProfile;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskKind {
    Cargo,
    Npm,
    Make,
    TasksJson,
}

impl TaskKind {
    pub fn label(self) -> &'static str {
        match self {
            TaskKind::Cargo => "cargo",
            TaskKind::Npm => "npm",
            TaskKind::Make => "make",
            TaskKind::TasksJson => "tasks",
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
    /// Working folder for the task, relative to the workspace root
    /// (`options.cwd` in `.oxicode/tasks.json`).
    pub cwd: Option<String>,
}

impl Task {
    fn new(kind: TaskKind, source: &str, label: String, command: String) -> Self {
        Self {
            label,
            command,
            kind,
            source: source.to_string(),
            cwd: None,
        }
    }
}

/// The program and arguments that run `command` as a one-shot process in the
/// given shell profile (so the task's exit code is observable).
pub fn task_invocation(shell: &ShellProfile, command: &str) -> (String, Vec<String>) {
    let program = shell.program.clone();
    if let Some(pos) = shell.args.iter().position(|a| a == "-Command") {
        let mut args: Vec<String> = shell.args[..=pos].to_vec();
        args.push(command.to_string());
        return (program, args);
    }
    if shell
        .args
        .iter()
        .any(|a| a == "/Q" || a == "/C" || a == "/K")
    {
        return (program, vec!["/C".to_string(), command.to_string()]);
    }
    if shell.id == "wsl" {
        return (
            program,
            vec![
                "-e".to_string(),
                "bash".to_string(),
                "-c".to_string(),
                command.to_string(),
            ],
        );
    }
    (program, vec!["-c".to_string(), command.to_string()])
}

/// Every task discoverable at `root`, in Cargo, npm, Make, tasks.json order.
pub fn detect(root: &Path) -> Vec<Task> {
    let mut out = Vec::new();
    out.extend(detect_cargo(root));
    out.extend(detect_npm(root));
    out.extend(detect_make(root));
    out.extend(detect_tasks_json(root));
    out
}

/// The folder's task file: `.oxicode/tasks.json`, or a plain `tasks.json`.
pub fn tasks_json_file(root: &Path) -> Option<std::path::PathBuf> {
    [
        root.join(".oxicode").join("tasks.json"),
        root.join("tasks.json"),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

/// Where the settings button should write a fresh task file, or the one that
/// already exists.
pub fn tasks_json_target(root: &Path) -> std::path::PathBuf {
    tasks_json_file(root).unwrap_or_else(|| root.join(".oxicode").join("tasks.json"))
}

/// Tasks declared in `.oxicode/tasks.json` (or `tasks.json`), VS Code's simple
/// shell format: `{"version":"2.0.0","tasks":[{"label":…,"type":"shell",
/// "command":…,"args":[…],"options":{"cwd":…}}]}`. Malformed files yield no
/// tasks rather than an error.
pub fn detect_tasks_json(root: &Path) -> Vec<Task> {
    let Some(path) = tasks_json_file(root) else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let source = path
        .strip_prefix(root)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| "tasks.json".to_string());
    parse_tasks_json(&text, &source)
}

/// Parse the simple tasks.json shape into shell tasks.
pub fn parse_tasks_json(text: &str, source: &str) -> Vec<Task> {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(text) else {
        return Vec::new();
    };
    let Some(list) = json.get("tasks").and_then(|t| t.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in list {
        let Some(obj) = item.as_object() else {
            continue;
        };
        if let Some(kind) = obj.get("type").and_then(|t| t.as_str()) {
            if !kind.eq_ignore_ascii_case("shell") {
                continue;
            }
        }
        let Some(command) = obj.get("command").and_then(|c| c.as_str()) else {
            continue;
        };
        if command.trim().is_empty() {
            continue;
        }
        let mut parts = vec![command.to_string()];
        if let Some(args) = obj.get("args").and_then(|a| a.as_array()) {
            for arg in args {
                let piece = match arg {
                    serde_json::Value::String(s) => s.clone(),
                    serde_json::Value::Number(n) => n.to_string(),
                    serde_json::Value::Bool(b) => b.to_string(),
                    _ => continue,
                };
                parts.push(quote_arg(&piece));
            }
        }
        let line = parts.join(" ");
        let label = obj
            .get("label")
            .and_then(|l| l.as_str())
            .filter(|l| !l.trim().is_empty())
            .map(|l| l.to_string())
            .unwrap_or_else(|| line.clone());
        let cwd = obj
            .get("options")
            .and_then(|o| o.get("cwd"))
            .and_then(|c| c.as_str())
            .filter(|c| !c.trim().is_empty())
            .map(|c| c.to_string());
        let mut task = Task::new(TaskKind::TasksJson, source, label, line);
        task.cwd = cwd;
        out.push(task);
    }
    out
}

fn quote_arg(arg: &str) -> String {
    if arg.is_empty() {
        "\"\"".to_string()
    } else if arg.chars().any(|c| c.is_whitespace() || c == '"') {
        format!("\"{}\"", arg.replace('"', "\\\""))
    } else {
        arg.to_string()
    }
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

    #[test]
    fn tasks_json_parses_label_command_args_and_cwd() {
        let text = r#"{
            "version": "2.0.0",
            "tasks": [
                { "label": "Build release", "type": "shell", "command": "cargo", "args": ["build", "--release", "--features", "a b"] },
                { "label": "Serve", "type": "shell", "command": "npm run dev", "options": { "cwd": "web" } },
                { "label": "No type", "command": "echo hi" },
                { "label": "Not shell", "type": "process", "command": "ignored" },
                { "label": "No command" },
                "garbage"
            ]
        }"#;
        let tasks = parse_tasks_json(text, ".oxicode/tasks.json");
        assert_eq!(tasks.len(), 3);
        assert_eq!(tasks[0].label, "Build release");
        assert_eq!(tasks[0].command, "cargo build --release --features \"a b\"");
        assert_eq!(tasks[0].cwd, None);
        assert_eq!(tasks[0].kind, TaskKind::TasksJson);
        assert_eq!(tasks[0].source, ".oxicode/tasks.json");
        assert_eq!(tasks[1].label, "Serve");
        assert_eq!(tasks[1].command, "npm run dev");
        assert_eq!(tasks[1].cwd.as_deref(), Some("web"));
        assert_eq!(tasks[2].label, "No type");
        assert_eq!(tasks[2].command, "echo hi");
    }

    #[test]
    fn tasks_json_tolerates_malformed_and_missing_shapes() {
        assert!(parse_tasks_json("{ not json", "tasks.json").is_empty());
        assert!(parse_tasks_json("[]", "tasks.json").is_empty());
        assert!(parse_tasks_json(r#"{"version":"2.0.0"}"#, "tasks.json").is_empty());
        assert!(parse_tasks_json(r#"{"tasks": "nope"}"#, "tasks.json").is_empty());
    }

    #[test]
    fn tasks_json_is_discovered_from_dot_oxicode_or_root() {
        let root = temp_workspace("tasksjson");
        std::fs::write(root.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
        std::fs::write(
            root.join("tasks.json"),
            r#"{"version":"2.0.0","tasks":[{"label":"Root task","type":"shell","command":"echo root"}]}"#,
        )
        .unwrap();
        let labels: Vec<String> = detect(&root).into_iter().map(|t| t.label).collect();
        assert!(labels.iter().any(|l| l == "Root task"));
        assert_eq!(labels.iter().filter(|l| *l == "Root task").count(), 1);

        std::fs::create_dir_all(root.join(".oxicode")).unwrap();
        std::fs::write(
            root.join(".oxicode").join("tasks.json"),
            r#"{"version":"2.0.0","tasks":[{"label":"Nested task","type":"shell","command":"echo nested","options":{"cwd":"sub"}}]}"#,
        )
        .unwrap();
        let tasks = detect_tasks_json(&root);
        assert_eq!(tasks.len(), 1, ".oxicode/tasks.json wins over tasks.json");
        assert_eq!(tasks[0].label, "Nested task");
        assert_eq!(tasks[0].source, ".oxicode/tasks.json");
        assert_eq!(tasks[0].cwd.as_deref(), Some("sub"));
        assert_eq!(
            tasks_json_target(&root),
            root.join(".oxicode").join("tasks.json")
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn task_invocation_matches_each_shell_flavour() {
        let profile = |id: &str, program: &str, args: &[&str]| ShellProfile {
            id: id.to_string(),
            name: id.to_string(),
            program: program.to_string(),
            args: args.iter().map(|a| a.to_string()).collect(),
        };
        let (program, args) = task_invocation(
            &profile(
                "powershell",
                "powershell.exe",
                &["-NoLogo", "-NoProfile", "-Command", "-"],
            ),
            "cargo test",
        );
        assert_eq!(program, "powershell.exe");
        assert_eq!(
            args,
            vec!["-NoLogo", "-NoProfile", "-Command", "cargo test"]
        );

        let (_, args) = task_invocation(&profile("cmd", "cmd.exe", &["/Q"]), "npm run build");
        assert_eq!(args, vec!["/C", "npm run build"]);

        let (_, args) = task_invocation(&profile("bash", "bash", &["--login", "-i"]), "make");
        assert_eq!(args, vec!["-c", "make"]);

        let (_, args) = task_invocation(&profile("wsl", "wsl", &["-e", "bash", "-i"]), "ls");
        assert_eq!(args, vec!["-e", "bash", "-c", "ls"]);
    }
}
