//! A small persistent shell panel. The process runs with piped stdio; a reader
//! thread appends cleaned output to a bounded buffer for the UI to poll.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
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

// ── Shell integration ───────────────────────────────────────────────────────
//
// Two layers, in priority order:
//  1. A lightweight prompt hook injected into interactive bash sessions (a
//     startup file that appends `<exit>\t<cwd>` to a state file before every
//     prompt), read back into the execution log.
//  2. Prompt parsing over the scrollback: OxiCode echoes every forwarded line
//     as `❯ command`, and the shells that print their own prompts (bash, pwsh,
//     cmd) are recognised so decorations and cwd tracking also work with no
//     hook at all.

static INTEGRATION_ENABLED: AtomicBool = AtomicBool::new(true);

/// Turn prompt-hook injection on or off (Settings → Terminal: Shell
/// Integration). Prompt parsing and typed-command tracking work either way;
/// this only gates the startup-file hook.
pub fn set_integration_enabled(enabled: bool) {
    INTEGRATION_ENABLED.store(enabled, Ordering::Relaxed);
}

pub fn integration_enabled() -> bool {
    INTEGRATION_ENABLED.load(Ordering::Relaxed)
}

/// Which prompt syntax a detected line uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptKind {
    /// OxiCode's own echoed command line (`❯ command`).
    Oxi,
    PowerShell,
    Cmd,
    Bash,
}

/// One prompt line found in terminal output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptLine {
    /// 0-based line index in the analysed text.
    pub line: usize,
    pub kind: PromptKind,
    /// Directory the prompt shows, when the syntax exposes one.
    pub cwd: Option<String>,
    /// Command typed after the prompt on the same line, when there is one.
    pub command: Option<String>,
}

/// Outcome of one executed command, as far as it can be known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandStatus {
    Success,
    Failure,
    Unknown,
}

/// A gutter dot for one executed command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandDecoration {
    /// 0-based line index of the prompt line the command ran on.
    pub line: usize,
    pub command: String,
    pub status: CommandStatus,
    pub exit_code: Option<i32>,
}

/// One command forwarded to the shell, with its exit code once the hook
/// reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExecRecord {
    pub command: String,
    pub exit_code: Option<i32>,
}

/// What the scrollback parser found: prompts, decorations, cwd and the output
/// of the last command.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Analysis {
    pub prompts: Vec<PromptLine>,
    pub decorations: Vec<CommandDecoration>,
    pub cwd: Option<String>,
    pub last_output: String,
}

/// Detect a shell prompt at the start of `line`, with the directory it names
/// and any command typed after it.
pub fn detect_prompt(line: &str) -> Option<PromptLine> {
    let text = line.trim_end_matches(['\r', '\n']);
    let prompt = |kind: PromptKind, cwd: Option<String>, command: Option<String>| {
        Some(PromptLine {
            line: 0,
            kind,
            cwd,
            command: command.filter(|c| !c.is_empty()),
        })
    };
    if let Some(rest) = text.strip_prefix("❯") {
        let rest = rest.strip_prefix(' ').unwrap_or(rest);
        return prompt(PromptKind::Oxi, None, Some(rest.trim().to_string()));
    }
    if let Some((cwd, command)) = split_ps_prompt(text) {
        return prompt(PromptKind::PowerShell, cwd, command);
    }
    if let Some((cwd, command)) = split_cmd_prompt(text) {
        return prompt(PromptKind::Cmd, Some(cwd), command);
    }
    if let Some((cwd, command)) = split_bash_prompt(text) {
        return prompt(PromptKind::Bash, cwd, command);
    }
    None
}

fn split_ps_prompt(line: &str) -> Option<(Option<String>, Option<String>)> {
    let rest = line.strip_prefix("PS")?;
    if let Some(after) = rest.strip_prefix('>') {
        return Some((None, Some(after.trim_start().to_string())));
    }
    let inner = rest.strip_prefix(' ')?;
    let gt = inner.find('>')?;
    let path = inner[..gt].trim();
    if path.is_empty() || path.contains(['"', '\'']) {
        return None;
    }
    let looks_like_path = path.contains(['\\', '/', ':']) || path.starts_with('~');
    if !looks_like_path {
        return None;
    }
    Some((
        Some(path.to_string()),
        Some(inner[gt + 1..].trim_start().to_string()),
    ))
}

fn split_cmd_prompt(line: &str) -> Option<(String, Option<String>)> {
    let bytes = line.as_bytes();
    if bytes.len() < 3 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' {
        return None;
    }
    let gt = line.find('>')?;
    let path = &line[..gt];
    if path.contains(['|', '&', ';', '"', '\'']) {
        return None;
    }
    let looks_like_path = path.contains('\\') || path.len() <= 3;
    if !looks_like_path {
        return None;
    }
    Some((
        path.to_string(),
        Some(line[gt + 1..].trim_start().to_string()),
    ))
}

fn split_bash_prompt(line: &str) -> Option<(Option<String>, Option<String>)> {
    let mut body = line.trim_start();
    // Optional `(venv)` / `(main)` prefix from a virtualenv or conda prompt.
    if body.starts_with('(') {
        if let Some(close) = body.find(") ") {
            body = &body[close + 2..];
        }
    }
    for (idx, ch) in body.char_indices() {
        if ch != '$' && ch != '#' {
            continue;
        }
        let after = &body[idx + 1..];
        if !(after.is_empty() || after.starts_with(' ')) {
            continue;
        }
        let prefix = body[..idx].trim();
        if prefix.is_empty() {
            continue;
        }
        let allowed = prefix.chars().all(|c| {
            c.is_alphanumeric()
                || matches!(
                    c,
                    '@' | ':' | '~' | '/' | '\\' | '.' | '-' | '_' | '(' | ')' | '[' | ']' | ' '
                )
        });
        if !allowed {
            continue;
        }
        let prompt_like = prefix.contains(':')
            || prefix.contains('@')
            || prefix.starts_with('~')
            || prefix.starts_with('/');
        if !prompt_like {
            continue;
        }
        let cwd = if let Some((_, dir)) = prefix.rsplit_once(':') {
            let dir = dir.trim();
            (!dir.is_empty()).then(|| dir.to_string())
        } else {
            prefix
                .split_whitespace()
                .next()
                .filter(|d| d.starts_with('~') || d.starts_with('/'))
                .map(str::to_string)
        };
        return Some((cwd, Some(after.trim_start().to_string())));
    }
    None
}

/// Every prompt line in `output`, in order.
pub fn detect_prompts(output: &str) -> Vec<PromptLine> {
    let mut out = Vec::new();
    for (idx, line) in output.lines().enumerate() {
        if let Some(mut prompt) = detect_prompt(line) {
            prompt.line = idx;
            out.push(prompt);
        }
    }
    out
}

/// Resolve a typed `cd` against the current directory; any other command
/// leaves the directory alone.
fn apply_cd(current: Option<&str>, command: &str) -> Option<String> {
    let cmd = command.trim();
    let arg = match cmd {
        "cd" => return Some("~".into()),
        _ => match cmd.strip_prefix("cd ") {
            Some(rest) => rest.trim(),
            None => return current.map(str::to_string),
        },
    };
    let arg = arg.trim_matches(|c| c == '"' || c == '\'');
    if arg.is_empty() || arg == "~" {
        return Some("~".into());
    }
    let absolute = arg.starts_with('~')
        || arg.starts_with('/')
        || (arg.len() >= 2 && arg.as_bytes()[1] == b':');
    if absolute {
        return Some(arg.to_string());
    }
    match current {
        Some(base) if !base.is_empty() && base != "~" => {
            let sep = if base.contains('\\') { '\\' } else { '/' };
            Some(format!(
                "{}{}{}",
                base.trim_end_matches(['/', '\\']),
                sep,
                arg
            ))
        }
        _ => Some(arg.to_string()),
    }
}

/// The output printed after the most recent command prompt, up to the next
/// prompt (a shell prompt printed after the output) or the end of the text.
pub fn last_command_output(text: &str, prompts: &[PromptLine]) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let start = prompts
        .iter()
        .rev()
        .find(|p| p.kind == PromptKind::Oxi || p.command.as_deref().is_some_and(|c| !c.is_empty()));
    let Some(start) = start else {
        return String::new();
    };
    let end = prompts
        .iter()
        .find(|p| p.line > start.line)
        .map(|p| p.line)
        .unwrap_or(lines.len())
        .min(lines.len());
    let from = (start.line + 1).min(lines.len());
    let mut out: Vec<&str> = lines[from..end].to_vec();
    while out.last().is_some_and(|l| l.trim().is_empty()) {
        out.pop();
    }
    out.join("\n")
}

/// Parse prompts, pair typed commands with their exit codes and work out the
/// current directory.
pub fn analyze(output: &str, execs: &[ExecRecord]) -> Analysis {
    let prompts = detect_prompts(output);
    let mut decorations: Vec<CommandDecoration> = Vec::new();
    let oxi_lines: Vec<usize> = prompts
        .iter()
        .filter(|p| p.kind == PromptKind::Oxi)
        .map(|p| p.line)
        .collect();
    // Pair from the end: scrollback trimming can drop the oldest echoed
    // prompts while the execution log keeps every command.
    let skip = execs.len().saturating_sub(oxi_lines.len());
    for (i, line) in oxi_lines.iter().enumerate() {
        let Some(exec) = execs.get(skip + i) else {
            continue;
        };
        let status = match exec.exit_code {
            Some(0) => CommandStatus::Success,
            Some(_) => CommandStatus::Failure,
            None => CommandStatus::Unknown,
        };
        decorations.push(CommandDecoration {
            line: *line,
            command: exec.command.clone(),
            status,
            exit_code: exec.exit_code,
        });
    }
    for prompt in prompts.iter().filter(|p| p.kind != PromptKind::Oxi) {
        if let Some(command) = prompt.command.as_deref().filter(|c| !c.is_empty()) {
            decorations.push(CommandDecoration {
                line: prompt.line,
                command: command.to_string(),
                status: CommandStatus::Unknown,
                exit_code: None,
            });
        }
    }
    decorations.sort_by_key(|d| d.line);
    let mut cwd: Option<String> = None;
    for prompt in &prompts {
        if let Some(dir) = &prompt.cwd {
            cwd = Some(dir.clone());
        }
        if prompt.kind == PromptKind::Oxi {
            if let Some(cmd) = &prompt.command {
                cwd = apply_cd(cwd.as_deref(), cmd);
            }
        }
    }
    let last_output = last_command_output(output, &prompts);
    Analysis {
        prompts,
        decorations,
        cwd,
        last_output,
    }
}

/// Where the previous/next prompt jump goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptStep {
    Previous,
    Next,
}

/// The prompt to jump to, given the current cursor (an index into `prompts`,
/// `None` meaning "resting at the newest prompt"). Returns the new index and
/// the line to scroll to.
pub fn step_prompt(
    prompts: &[usize],
    cursor: Option<usize>,
    step: PromptStep,
) -> Option<(usize, usize)> {
    let count = prompts.len();
    if count == 0 {
        return None;
    }
    let current = cursor.unwrap_or(count - 1).min(count - 1);
    let target = match step {
        PromptStep::Previous => current.saturating_sub(1),
        PromptStep::Next => (current + 1).min(count - 1),
    };
    Some((target, prompts[target]))
}

/// Path in the forward-slash form git-bash expects (`C:\a` → `/c/a`).
pub fn msys_path(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let bytes = text.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        format!("/{}{}", (bytes[0] as char).to_ascii_lowercase(), &text[2..])
    } else {
        text
    }
}

/// Startup file for an interactive bash session: read the user's login setup
/// like a normal shell, then report exit code and cwd before every prompt.
pub fn bash_hook_script(state_file: &Path) -> String {
    let state = msys_path(state_file);
    format!(
        "for __oxic_rc in /etc/profile \"$HOME/.bash_profile\" \"$HOME/.bashrc\"; do\n  [ -f \"$__oxic_rc\" ] && . \"$__oxic_rc\"\ndone\nunset __oxic_rc\n__oxic_report() {{ printf '%s\\t%s\\n' \"$?\" \"$PWD\" >> '{state}'; }}\nPROMPT_COMMAND='__oxic_report'\n"
    )
}

/// Parse one line of the hook state file: `<exit code>\t<cwd>`.
pub fn parse_hook_report(line: &str) -> Option<(i32, String)> {
    let (code, cwd) = line.split_once('\t')?;
    let code = code.trim().parse::<i32>().ok()?;
    Some((code, cwd.trim_end_matches(['\r', '\n']).to_string()))
}

fn new_hook_state_file() -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("oxicode-hook-{}-{}.state", std::process::id(), seq))
}

#[derive(Default)]
struct HookState {
    read_pos: u64,
    cwd: Option<String>,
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
    /// Commands forwarded to the shell, oldest first.
    pub execs: Vec<ExecRecord>,
    hook_file: Option<PathBuf>,
    hook: HookState,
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
        let mut args = profile.args.clone();
        let mut hook_file = None;
        if integration_enabled() && profile.id == "bash" {
            let state = new_hook_state_file();
            let _ = std::fs::remove_file(&state);
            let rc = state.with_extension("sh");
            if std::fs::write(&rc, bash_hook_script(&state)).is_ok() {
                args = vec!["--init-file".to_string(), msys_path(&rc), "-i".to_string()];
                hook_file = Some(state);
            }
        }
        let arg_refs: Vec<&str> = args.iter().map(|a| a.as_str()).collect();
        let mut term = Self::spawn_program(cwd, &title, &profile.program, &arg_refs)?;
        term.shell = profile.id;
        term.shell_name = profile.name;
        term.hook_file = hook_file;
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
            execs: Vec::new(),
            hook_file: None,
            hook: HookState::default(),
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
        self.execs.push(ExecRecord {
            command: line.clone(),
            exit_code: None,
        });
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

    pub fn clear(&mut self) {
        if let Ok(mut guard) = self.buffer.lock() {
            guard.0.clear();
            guard.1 += 1;
        }
        self.execs.clear();
    }

    /// Pull any new prompt-hook reports (exit code + cwd) into the execution
    /// log. A report resolves the oldest command still waiting for an exit
    /// code; the first prompt's report (before anything ran) is discarded.
    pub fn sync_hook(&mut self) {
        let Some(path) = self.hook_file.clone() else {
            return;
        };
        let Ok(mut file) = std::fs::File::open(&path) else {
            return;
        };
        if file.seek(SeekFrom::Start(self.hook.read_pos)).is_err() {
            return;
        }
        let mut chunk = String::new();
        if file.read_to_string(&mut chunk).is_err() {
            return;
        }
        let Some(last_newline) = chunk.rfind('\n') else {
            return;
        };
        let complete = &chunk[..=last_newline];
        self.hook.read_pos += complete.len() as u64;
        for line in complete.lines() {
            if let Some((code, cwd)) = parse_hook_report(line) {
                if let Some(exec) = self.execs.iter_mut().find(|e| e.exit_code.is_none()) {
                    exec.exit_code = Some(code);
                }
                if !cwd.is_empty() {
                    self.hook.cwd = Some(cwd);
                }
            }
        }
    }

    /// Working directory reported by the shell hook or a parsed prompt.
    pub fn tracked_cwd(&self) -> Option<String> {
        self.hook.cwd.clone()
    }

    /// Record an exit code for the oldest command still waiting for one.
    pub fn record_exit(&mut self, code: i32) {
        if let Some(exec) = self.execs.iter_mut().find(|e| e.exit_code.is_none()) {
            exec.exit_code = Some(code);
        }
    }

    pub fn set_tracked_cwd(&mut self, cwd: &str) {
        self.hook.cwd = Some(cwd.to_string());
    }

    /// The last command line forwarded to the shell.
    pub fn last_command(&self) -> Option<String> {
        self.execs
            .last()
            .map(|e| e.command.clone())
            .or_else(|| self.history.last().cloned())
    }

    /// Prompts, decorations and cwd for the given scrollback text.
    pub fn analyze_output(&self, output: &str) -> Analysis {
        let mut analysis = analyze(output, &self.execs);
        if let Some(cwd) = &self.hook.cwd {
            analysis.cwd = Some(cwd.clone());
        }
        analysis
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

    // ── shell integration ──────────────────────────────────────────────────

    #[test]
    fn detects_bash_prompts_with_cwd_and_command() {
        let p = detect_prompt("user@dev:~/repo$ cargo test").unwrap();
        assert_eq!(p.kind, PromptKind::Bash);
        assert_eq!(p.cwd.as_deref(), Some("~/repo"));
        assert_eq!(p.command.as_deref(), Some("cargo test"));

        let p = detect_prompt("user@dev:/srv/app$ ").unwrap();
        assert_eq!(p.kind, PromptKind::Bash);
        assert_eq!(p.cwd.as_deref(), Some("/srv/app"));
        assert_eq!(p.command, None);

        let p = detect_prompt("~/project $ ls -la").unwrap();
        assert_eq!(p.cwd.as_deref(), Some("~/project"));
        assert_eq!(p.command.as_deref(), Some("ls -la"));

        let p = detect_prompt("(venv) user@dev:~/api# make").unwrap();
        assert_eq!(p.cwd.as_deref(), Some("~/api"));
        assert_eq!(p.command.as_deref(), Some("make"));

        assert!(detect_prompt("error: expected $foo").is_none());
        assert!(detect_prompt("price$ ").is_none());
        assert!(detect_prompt("cargo build finished").is_none());
    }

    #[test]
    fn detects_pwsh_cmd_and_oxi_prompts() {
        let p = detect_prompt("PS C:\\work> cargo test").unwrap();
        assert_eq!(p.kind, PromptKind::PowerShell);
        assert_eq!(p.cwd.as_deref(), Some("C:\\work"));
        assert_eq!(p.command.as_deref(), Some("cargo test"));

        let p = detect_prompt("PS C:\\Users\\dev>").unwrap();
        assert_eq!(p.cwd.as_deref(), Some("C:\\Users\\dev"));
        assert_eq!(p.command, None);

        let p = detect_prompt("PS> Get-Date").unwrap();
        assert_eq!(p.kind, PromptKind::PowerShell);
        assert_eq!(p.cwd, None);
        assert_eq!(p.command.as_deref(), Some("Get-Date"));

        let p = detect_prompt("C:\\Users\\dev>dir /b").unwrap();
        assert_eq!(p.kind, PromptKind::Cmd);
        assert_eq!(p.cwd.as_deref(), Some("C:\\Users\\dev"));
        assert_eq!(p.command.as_deref(), Some("dir /b"));

        let p = detect_prompt("❯ echo hi").unwrap();
        assert_eq!(p.kind, PromptKind::Oxi);
        assert_eq!(p.command.as_deref(), Some("echo hi"));

        assert!(detect_prompt("PS odd line without prompt").is_none());
        assert!(detect_prompt("C: is a drive").is_none());
    }

    #[test]
    fn decorations_follow_typed_commands_and_exit_codes() {
        let output = "❯ cargo test\nrunning 3 tests\nerror: failed\n❯ echo hi\nhi\n❯ cargo build\n";
        let execs = vec![
            ExecRecord {
                command: "cargo test".into(),
                exit_code: Some(101),
            },
            ExecRecord {
                command: "echo hi".into(),
                exit_code: Some(0),
            },
            ExecRecord {
                command: "cargo build".into(),
                exit_code: None,
            },
        ];
        let analysis = analyze(output, &execs);
        let lines: Vec<usize> = analysis.decorations.iter().map(|d| d.line).collect();
        assert_eq!(lines, vec![0, 3, 5]);
        assert_eq!(analysis.decorations[0].status, CommandStatus::Failure);
        assert_eq!(analysis.decorations[0].exit_code, Some(101));
        assert_eq!(analysis.decorations[1].status, CommandStatus::Success);
        assert_eq!(analysis.decorations[2].status, CommandStatus::Unknown);
    }

    #[test]
    fn decorations_pair_with_live_shell_prompts_too() {
        let output = "user@dev:~$ ls\nfile.txt\nPS C:\\work> dir\nPS C:\\work> ";
        let analysis = analyze(output, &[]);
        assert_eq!(analysis.decorations.len(), 2);
        assert_eq!(analysis.decorations[0].line, 0);
        assert_eq!(analysis.decorations[0].command, "ls");
        assert_eq!(analysis.decorations[1].line, 2);
        assert_eq!(analysis.decorations[1].command, "dir");
        assert_eq!(analysis.cwd.as_deref(), Some("C:\\work"));
    }

    #[test]
    fn output_of_last_command_sits_between_prompts() {
        let output = "❯ echo one\none\n❯ echo two\ntwo\nthree\n";
        let analysis = analyze(output, &[]);
        assert_eq!(analysis.last_output, "two\nthree");

        let with_shell_prompt = "❯ ls\nfile.txt\nuser@host:~$ ";
        let analysis = analyze(with_shell_prompt, &[]);
        assert_eq!(analysis.last_output, "file.txt");

        let ps = "PS C:\\work> cargo test\nerror: boom\nPS C:\\work> ";
        let analysis = analyze(ps, &[]);
        assert_eq!(analysis.last_output, "error: boom");

        let analysis = analyze("no prompts here", &[]);
        assert_eq!(analysis.last_output, "");
    }

    #[test]
    fn cd_commands_are_tracked_as_cwd_fallback() {
        let output = "❯ cd projects\n❯ cd ..\n❯ cd D:\\work\\app\n❯ cd src\n";
        let analysis = analyze(output, &[]);
        assert_eq!(analysis.cwd.as_deref(), Some("D:\\work\\app\\src"));

        let output = "~/repo$ cd src\n~/repo/src$ ls\n";
        let analysis = analyze(output, &[]);
        assert_eq!(analysis.cwd.as_deref(), Some("~/repo/src"));
    }

    #[test]
    fn prompt_stepping_walks_previous_and_next() {
        let prompts = vec![2usize, 8, 15];
        assert_eq!(
            step_prompt(&prompts, None, PromptStep::Previous),
            Some((1, 8))
        );
        assert_eq!(
            step_prompt(&prompts, Some(1), PromptStep::Previous),
            Some((0, 2))
        );
        assert_eq!(
            step_prompt(&prompts, Some(0), PromptStep::Previous),
            Some((0, 2))
        );
        assert_eq!(
            step_prompt(&prompts, Some(1), PromptStep::Next),
            Some((2, 15))
        );
        assert_eq!(
            step_prompt(&prompts, Some(2), PromptStep::Next),
            Some((2, 15))
        );
        assert_eq!(step_prompt(&prompts, None, PromptStep::Next), Some((2, 15)));
        assert_eq!(step_prompt(&[], None, PromptStep::Next), None);
    }

    #[test]
    fn bash_hook_script_reports_exit_and_cwd() {
        let state = PathBuf::from("C:\\Users\\dev\\AppData\\Local\\Temp\\hook.state");
        let script = bash_hook_script(&state);
        assert!(script.contains("PROMPT_COMMAND='__oxic_report'"));
        assert!(script.contains("/c/Users/dev/AppData/Local/Temp/hook.state"));
        assert!(script.contains("\"$?\""));
        assert!(script.contains("\"$PWD\""));
        assert_eq!(msys_path(Path::new("/tmp/x")), "/tmp/x");
        assert_eq!(
            parse_hook_report("0\t/home/dev"),
            Some((0, "/home/dev".into()))
        );
        assert_eq!(
            parse_hook_report("127\tC:\\work\r"),
            Some((127, "C:\\work".into()))
        );
        assert_eq!(parse_hook_report("not a report"), None);
    }

    #[test]
    fn terminal_records_execs_and_exit_codes() {
        let cwd = std::env::temp_dir();
        #[cfg(windows)]
        let mut term = Terminal::spawn_program(&cwd, "stub", "cmd", &["/C", "exit"]).unwrap();
        #[cfg(not(windows))]
        let mut term = Terminal::spawn_program(&cwd, "stub", "/bin/sh", &["-c", "exit"]).unwrap();
        term.run("echo hi");
        term.run("false");
        assert_eq!(term.execs.len(), 2);
        term.record_exit(0);
        term.record_exit(1);
        assert_eq!(term.execs[0].exit_code, Some(0));
        assert_eq!(term.execs[1].exit_code, Some(1));
        assert_eq!(term.last_command().as_deref(), Some("false"));
        let (_, text) = term.snapshot();
        let analysis = term.analyze_output(&text);
        assert_eq!(analysis.decorations.len(), 2);
        assert_eq!(analysis.decorations[1].status, CommandStatus::Failure);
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
