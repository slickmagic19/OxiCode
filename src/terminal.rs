//! A small persistent shell panel. The process runs with piped stdio; a reader
//! thread appends cleaned output to a bounded buffer for the UI to poll.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};

const MAX_OUTPUT: usize = 200_000;

pub struct Terminal {
    child: Child,
    stdin: ChildStdin,
    buffer: Arc<Mutex<(String, u64)>>,
    /// Tab caption: the shell name or the task that owns this session.
    pub title: String,
    pub cwd: PathBuf,
    pub input: String,
    pub history: Vec<String>,
    pub history_index: Option<usize>,
    pub focus: bool,
}

/// Name of the default shell on this platform, used to title fresh tabs.
pub fn default_title() -> String {
    if cfg!(windows) {
        "powershell".to_string()
    } else {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
        Path::new(&shell)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "shell".to_string())
    }
}

impl Terminal {
    pub fn spawn(cwd: &Path) -> Result<Self, String> {
        Self::spawn_titled(cwd, &default_title())
    }

    /// Spawn a shell session with a custom tab title.
    pub fn spawn_titled(cwd: &Path, title: &str) -> Result<Self, String> {
        if cfg!(windows) {
            Self::spawn_program(
                cwd,
                title,
                "powershell",
                &["-NoLogo", "-NoProfile", "-Command", "-"],
            )
        } else {
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
            Self::spawn_program(cwd, title, &shell, &["-i"])
        }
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
