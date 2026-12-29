//! A small persistent shell panel. The process runs with piped stdio; a reader
//! thread appends cleaned output to a bounded buffer for the UI to poll.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};

const MAX_OUTPUT: usize = 200_000;

/// One shell OxiCode can start, with the arguments that read commands from
/// piped stdin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellProfile {
    /// Stable key stored in `Settings.terminal_shell` (`pwsh`, `powershell`,
    /// `cmd`, `bash`, `zsh`, `fish`, `wsl`, or the basename of `$SHELL`).
    pub id: String,
    /// Display name shown on the terminal tab.
    pub name: String,
    pub program: String,
    pub args: Vec<String>,
}

impl ShellProfile {
    fn new(id: &str, name: &str, program: &str, args: &[&str]) -> Self {
        Self {
            id: id.to_string(),
            name: name.to_string(),
            program: program.to_string(),
            args: args.iter().map(|a| a.to_string()).collect(),
        }
    }

    fn arg_refs(&self) -> Vec<&str> {
        self.args.iter().map(|a| a.as_str()).collect()
    }
}

fn push_unique(out: &mut Vec<ShellProfile>, profile: ShellProfile) {
    if !out.iter().any(|p| p.id == profile.id) {
        out.push(profile);
    }
}

/// Shells present on this machine, in the order the settings dropdown lists
/// them.
pub fn detect_shells() -> Vec<ShellProfile> {
    detect_shells_in(cfg!(windows), &env_lookup, &find_program)
}

/// The detection rule with its environment and PATH probes injected, so tests
/// can describe any machine.
pub fn detect_shells_in(
    windows: bool,
    env: &dyn Fn(&str) -> Option<String>,
    find: &dyn Fn(&str) -> Option<PathBuf>,
) -> Vec<ShellProfile> {
    let mut out: Vec<ShellProfile> = Vec::new();
    if windows {
        if let Some(p) = find("pwsh") {
            push_unique(
                &mut out,
                ShellProfile::new(
                    "pwsh",
                    "pwsh",
                    &p.to_string_lossy(),
                    &["-NoLogo", "-NoProfile", "-Command", "-"],
                ),
            );
        }
        if let Some(p) = find("powershell") {
            push_unique(
                &mut out,
                ShellProfile::new(
                    "powershell",
                    "powershell",
                    &p.to_string_lossy(),
                    &["-NoLogo", "-NoProfile", "-Command", "-"],
                ),
            );
        }
        let cmd = find("cmd")
            .or_else(|| env("COMSPEC").filter(|p| !p.is_empty()).map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("cmd.exe"));
        push_unique(
            &mut out,
            ShellProfile::new("cmd", "cmd", &cmd.to_string_lossy(), &["/Q"]),
        );
        let bash = find("bash").or_else(|| {
            env("ProgramFiles")
                .filter(|p| !p.is_empty())
                .map(|p| Path::new(&p).join("Git").join("bin").join("bash.exe"))
        });
        if let Some(p) = bash {
            push_unique(
                &mut out,
                ShellProfile::new("bash", "git-bash", &p.to_string_lossy(), &["--login", "-i"]),
            );
        }
        if let Some(p) = find("wsl") {
            push_unique(
                &mut out,
                ShellProfile::new("wsl", "wsl", &p.to_string_lossy(), &["-e", "bash", "-i"]),
            );
        }
    } else {
        let mut saw_login = false;
        if let Some(shell) = env("SHELL").filter(|s| !s.is_empty()) {
            let name = Path::new(&shell)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "shell".to_string());
            push_unique(&mut out, ShellProfile::new(&name, &name, &shell, &["-i"]));
            saw_login = true;
        }
        for name in ["bash", "zsh", "fish"] {
            if let Some(p) = find(name) {
                push_unique(
                    &mut out,
                    ShellProfile::new(name, name, &p.to_string_lossy(), &["-i"]),
                );
            }
        }
        if out.is_empty() && !saw_login {
            push_unique(&mut out, ShellProfile::new("sh", "sh", "/bin/sh", &["-i"]));
        }
    }
    out
}

fn env_lookup(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

/// Look up a program by name on `PATH`, honouring Windows' `PATHEXT` suffixes.
fn find_program(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    find_in_dirs(name, &dirs, cfg!(windows))
}

fn find_in_dirs(name: &str, dirs: &[PathBuf], windows: bool) -> Option<PathBuf> {
    let mut names = vec![name.to_string()];
    if windows && !name.contains('.') {
        names = vec![
            format!("{name}.exe"),
            format!("{name}.cmd"),
            format!("{name}.bat"),
        ];
        names.push(name.to_string());
    }
    for dir in dirs {
        for candidate in &names {
            let path = dir.join(candidate);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

/// The shell a session uses when the user picked none, or a profile matching
/// `id`. Falls back to the platform default when `id` is stale.
pub fn resolve_shell(id: Option<&str>) -> ShellProfile {
    let shells = detect_shells();
    if let Some(id) = id {
        if let Some(found) = shells.iter().find(|p| p.id.eq_ignore_ascii_case(id)) {
            return found.clone();
        }
    }
    let preferred: &[&str] = if cfg!(windows) {
        &["powershell", "pwsh", "cmd"]
    } else {
        &[]
    };
    for want in preferred {
        if let Some(found) = shells.iter().find(|p| p.id == *want) {
            return found.clone();
        }
    }
    if let Some(first) = shells.first() {
        return first.clone();
    }
    if cfg!(windows) {
        ShellProfile::new(
            "powershell",
            "powershell",
            "powershell",
            &["-NoLogo", "-NoProfile", "-Command", "-"],
        )
    } else {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
        let name = Path::new(&shell)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "shell".to_string());
        ShellProfile::new(&name, &name, &shell, &["-i"])
    }
}

/// Name of the default shell on this platform, used to title fresh tabs.
pub fn default_title() -> String {
    resolve_shell(None).name
}

/// Byte ranges of every non-overlapping occurrence of `query` in `text`,
/// compared ASCII-case-insensitively.
pub fn search_matches(text: &str, query: &str) -> Vec<(usize, usize)> {
    let q: Vec<char> = query.chars().collect();
    if q.is_empty() {
        return Vec::new();
    }
    let lower: Vec<char> = q.iter().map(|c| c.to_ascii_lowercase()).collect();
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + q.len() <= chars.len() {
        let hit = (0..q.len()).all(|k| chars[i + k].1.to_ascii_lowercase() == lower[k]);
        if hit {
            let last = chars[i + q.len() - 1];
            out.push((chars[i].0, last.0 + last.1.len_utf8()));
            i += q.len();
        } else {
            i += 1;
        }
    }
    out
}

pub struct Terminal {
    child: Child,
    stdin: ChildStdin,
    buffer: Arc<Mutex<(String, u64)>>,
    /// Tab caption: the shell name or the task that owns this session.
    pub title: String,
    /// Shell key (`powershell`, `bash`, …) the session was started with.
    pub shell: String,
    /// Shell display name shown in the prompt.
    pub shell_name: String,
    pub cwd: PathBuf,
    pub input: String,
    pub history: Vec<String>,
    pub history_index: Option<usize>,
    pub focus: bool,
}

impl Terminal {
    pub fn spawn(cwd: &Path) -> Result<Self, String> {
        Self::spawn_with_shell(cwd, None, None)
    }

    /// Spawn a shell session with a custom tab title.
    pub fn spawn_titled(cwd: &Path, title: &str) -> Result<Self, String> {
        Self::spawn_with_shell(cwd, Some(title), None)
    }

    /// Spawn the configured shell (`None` picks the platform default), with an
    /// optional tab caption that defaults to the shell's display name.
    pub fn spawn_with_shell(
        cwd: &Path,
        title: Option<&str>,
        shell: Option<&str>,
    ) -> Result<Self, String> {
        let profile = resolve_shell(shell);
        let title = title
            .map(|t| t.to_string())
            .unwrap_or_else(|| profile.name.clone());
        let args = profile.arg_refs();
        let mut term = Self::spawn_program(cwd, &title, &profile.program, &args)?;
        term.shell = profile.id;
        term.shell_name = profile.name;
        Ok(term)
    }

    /// Spawn an arbitrary program with piped stdio; the tab logic runs on top.
    pub fn spawn_program(
        cwd: &Path,
        title: &str,
        program: &str,
        args: &[&str],
    ) -> Result<Self, String> {
        let mut cmd = Command::new(program);
        cmd.args(args);
        cmd.current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Could not start a shell: {e}"))?;
        let stdin = child.stdin.take().ok_or("Shell stdin unavailable")?;
        let stdout = child.stdout.take().ok_or("Shell stdout unavailable")?;
        let stderr = child.stderr.take().ok_or("Shell stderr unavailable")?;
        let buffer = Arc::new(Mutex::new((String::new(), 0u64)));

        let mut readers: Vec<Box<dyn Read + Send>> = vec![Box::new(stdout), Box::new(stderr)];
        for mut reader in readers.drain(..) {
            let buffer = buffer.clone();
            std::thread::spawn(move || {
                let mut chunk = [0u8; 4096];
                loop {
                    match reader.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            let text = String::from_utf8_lossy(&chunk[..n]);
                            let cleaned = clean_output(&text);
                            if let Ok(mut guard) = buffer.lock() {
                                guard.0.push_str(&cleaned);
                                guard.1 += 1;
                                if guard.0.len() > MAX_OUTPUT {
                                    let cut = guard.0.len() - MAX_OUTPUT;
                                    let cut = clamp_boundary(&guard.0, cut);
                                    guard.0.drain(..cut);
                                }
                            }
                        }
                    }
                }
            });
        }

        Ok(Self {
            child,
            stdin,
            buffer,
            title: title.to_string(),
            shell: String::new(),
            shell_name: String::new(),
            cwd: cwd.to_path_buf(),
            input: String::new(),
            history: Vec::new(),
            history_index: None,
            focus: true,
        })
    }

    pub fn snapshot(&self) -> (u64, String) {
        match self.buffer.lock() {
            Ok(guard) => (guard.1, guard.0.clone()),
            Err(_) => (0, String::new()),
        }
    }

    pub fn run(&mut self, line: &str) {
        let line = line.to_string();
        if line.trim().is_empty() {
            return;
        }
        if let Ok(mut guard) = self.buffer.lock() {
            guard.0.push_str(&format!("❯ {line}\n"));
            guard.1 += 1;
        }
        if let Some(last) = self.history.last() {
            if last != &line {
                self.history.push(line.clone());
            }
        } else {
            self.history.push(line.clone());
        }
        if self.history.len() > 100 {
            self.history.remove(0);
        }
        self.history_index = None;
        let _ = self.stdin.write_all(format!("{line}\n").as_bytes());
        let _ = self.stdin.flush();
    }

    pub fn clear(&self) {
        if let Ok(mut guard) = self.buffer.lock() {
            guard.0.clear();
            guard.1 += 1;
        }
    }

    /// Append cleaned output straight into the scrollback, as if the shell
    /// had printed it.
    pub fn inject_output(&self, text: &str) {
        if let Ok(mut guard) = self.buffer.lock() {
            guard.0.push_str(text);
            guard.1 += 1;
        }
    }

    pub fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    pub fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// The process exit code once the child has finished, else `None`.
    pub fn exit_code(&mut self) -> Option<i32> {
        match self.child.try_wait() {
            Ok(Some(status)) => status.code(),
            _ => None,
        }
    }

    pub fn history_up(&mut self) {
        history_up(&self.history, &mut self.history_index, &mut self.input);
    }

    pub fn history_down(&mut self) {
        history_down(&self.history, &mut self.history_index, &mut self.input);
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.stop();
    }
}

fn history_up(history: &[String], index: &mut Option<usize>, input: &mut String) {
    if history.is_empty() {
        return;
    }
    let idx = match *index {
        Some(i) if i > 0 => i - 1,
        Some(_) => 0,
        None => history.len() - 1,
    };
    *index = Some(idx);
    *input = history[idx].clone();
}

fn history_down(history: &[String], index: &mut Option<usize>, input: &mut String) {
    if history.is_empty() {
        return;
    }
    match *index {
        Some(i) if i + 1 < history.len() => {
            *index = Some(i + 1);
            *input = history[i + 1].clone();
        }
        Some(_) => {
            *index = None;
            input.clear();
        }
        None => {}
    }
}

fn clamp_boundary(text: &str, mut cut: usize) -> usize {
    while cut < text.len() && !text.is_char_boundary(cut) {
        cut += 1;
    }
    cut
}

/// Strip ANSI escape sequences and normalize carriage returns.
pub fn clean_output(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.peek() {
                Some('[') => {
                    chars.next();
                    while let Some(&n) = chars.peek() {
                        chars.next();
                        if ('@'..='~').contains(&n) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    chars.next();
                    while let Some(&n) = chars.peek() {
                        chars.next();
                        if n == '\u{7}' {
                            break;
                        }
                    }
                }
                Some(_) => {
                    chars.next();
                }
                None => {}
            },
            '\r' => {
                if chars.peek() != Some(&'\n') {
                    out.push('\n');
                }
            }
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_ansi_and_normalizes_crlf() {
        let raw = "\u{1b}[32mok\u{1b}[0m\r\nnext\rline";
        assert_eq!(clean_output(raw), "ok\nnext\nline");
    }

    fn env_from(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |key: &str| {
            pairs
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| v.to_string())
                .filter(|v| !v.is_empty())
        }
    }

    #[test]
    fn windows_detects_pwsh_powershell_cmd_bash_wsl() {
        let env = env_from(&[
            ("COMSPEC", "C:\\Windows\\System32\\cmd.exe"),
            ("ProgramFiles", "C:\\Program Files"),
        ]);
        let find = |name: &str| {
            matches!(name, "pwsh" | "powershell" | "bash" | "wsl")
                .then(|| PathBuf::from(format!("C:\\bin\\{name}.exe")))
        };
        let shells = detect_shells_in(true, &env, &find);
        let ids: Vec<&str> = shells.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec!["pwsh", "powershell", "cmd", "bash", "wsl"]);
        let bash = shells.iter().find(|s| s.id == "bash").unwrap();
        assert_eq!(bash.name, "git-bash");
        assert_eq!(bash.program, "C:\\bin\\bash.exe");
        let cmd = shells.iter().find(|s| s.id == "cmd").unwrap();
        assert_eq!(cmd.program, "C:\\Windows\\System32\\cmd.exe");
        let pwsh = shells.iter().find(|s| s.id == "pwsh").unwrap();
        assert_eq!(pwsh.args.last().map(String::as_str), Some("-"));
    }

    #[test]
    fn windows_falls_back_to_program_files_bash_and_cmd() {
        let env = env_from(&[("ProgramFiles", "C:\\Program Files")]);
        let find = |name: &str| (name == "powershell").then(|| PathBuf::from("powershell.exe"));
        let shells = detect_shells_in(true, &env, &find);
        let ids: Vec<&str> = shells.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec!["powershell", "cmd", "bash"]);
        let bash = shells.iter().find(|s| s.id == "bash").unwrap();
        assert!(bash.program.ends_with("Git\\bin\\bash.exe"));
    }

    #[test]
    fn unix_detects_login_shell_then_common_shells() {
        let env = env_from(&[("SHELL", "/usr/bin/zsh")]);
        let find = |name: &str| {
            matches!(name, "bash" | "zsh" | "fish")
                .then(|| PathBuf::from(format!("/usr/bin/{name}")))
        };
        let shells = detect_shells_in(false, &env, &find);
        let ids: Vec<&str> = shells.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec!["zsh", "bash", "fish"]);
        let zsh = &shells[0];
        assert_eq!(zsh.program, "/usr/bin/zsh");
        assert_eq!(zsh.args, vec!["-i".to_string()]);
    }

    #[test]
    fn unix_without_shell_env_uses_first_found() {
        let env = env_from(&[]);
        let find = |name: &str| (name == "fish").then(|| PathBuf::from("/bin/fish"));
        let shells = detect_shells_in(false, &env, &find);
        let ids: Vec<&str> = shells.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec!["fish"]);
    }

    #[test]
    fn search_matches_are_case_insensitive_and_non_overlapping() {
        let text = "error: Error in ERROR handler\nerror again";
        let hits = search_matches(text, "error");
        assert_eq!(hits.len(), 4);
        for (s, e) in &hits {
            assert_eq!(text[*s..*e].to_ascii_lowercase(), "error");
        }
        assert_eq!(hits[0], (0, 5));
        assert!(search_matches(text, "").is_empty());
        assert!(search_matches(text, "missing").is_empty());
        let overlap = search_matches("aaaa", "aa");
        assert_eq!(overlap, vec![(0, 2), (2, 4)]);
    }

    #[test]
    fn search_matches_handles_multibyte_text() {
        let text = "héllo wörld héllo";
        let hits = search_matches(text, "héllo");
        assert_eq!(hits.len(), 2);
        assert_eq!(&text[hits[0].0..hits[0].1], "héllo");
        assert_eq!(&text[hits[1].0..hits[1].1], "héllo");
    }

    #[test]
    fn history_navigation_wraps() {
        let history = vec!["one".to_string(), "two".to_string()];
        let mut index = None;
        let mut input = String::new();
        history_up(&history, &mut index, &mut input);
        assert_eq!(input, "two");
        history_up(&history, &mut index, &mut input);
        assert_eq!(input, "one");
        history_down(&history, &mut index, &mut input);
        assert_eq!(input, "two");
        history_down(&history, &mut index, &mut input);
        assert_eq!(input, "");
    }
}
