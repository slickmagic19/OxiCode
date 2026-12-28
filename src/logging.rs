//! File logging with size-based rotation, a panic hook and a diagnostics
//! bundle for bug reports.
//!
//! Log lines look like `2026-12-28T10:47:08Z [INFO] message` and live under
//! `%LOCALAPPDATA%/OxiCode/logs/oxicode-YYYYMMDD.log` (override the folder
//! with `OXICODE_LOG_DIR`). Each day's log is capped at about 1 MB: once full,
//! it rotates to a `.1` suffix and a fresh file starts, keeping at most five
//! files in the folder. Writes never panic; an unwritable folder simply drops
//! the line.

use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// Cap for one log file before it rotates to a new one.
pub const MAX_LOG_BYTES: u64 = 1_000_000;
/// Total log files kept in the logs folder, oldest dropped first.
pub const MAX_LOG_FILES: usize = 5;
const TAIL_READ_BYTES: u64 = 128 * 1024;

static LOCK: Mutex<()> = Mutex::new(());
static HOOKED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Warn,
    Error,
}

impl Level {
    pub fn tag(self) -> &'static str {
        match self {
            Level::Info => "INFO",
            Level::Warn => "WARN",
            Level::Error => "ERROR",
        }
    }
}

/// UTC wall-clock parts for one log line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

pub fn stamp_from_unix(secs: i64) -> Stamp {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    Stamp {
        year,
        month,
        day,
        hour: (rem / 3600) as u32,
        minute: ((rem % 3600) / 60) as u32,
        second: (rem % 60) as u32,
    }
}

/// Days since the Unix epoch to a proleptic Gregorian date (Howard Hinnant).
fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + if m <= 2 { 1 } else { 0 };
    (y as i32, m as u32, d as u32)
}

pub fn now_stamp() -> Stamp {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    stamp_from_unix(secs)
}

pub fn date_key(stamp: &Stamp) -> String {
    format!("{:04}{:02}{:02}", stamp.year, stamp.month, stamp.day)
}

pub fn format_stamp(stamp: &Stamp) -> String {
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        stamp.year, stamp.month, stamp.day, stamp.hour, stamp.minute, stamp.second
    )
}

/// `YYYY-MM-DDTHH:MM:SSZ [LEVEL] message`, with newlines flattened so one
/// event always stays one line.
pub fn format_line(stamp: &Stamp, level: Level, message: &str) -> String {
    let flat = message.replace(['\r', '\n'], " ");
    format!("{} [{}] {}", format_stamp(stamp), level.tag(), flat)
}

/// `%LOCALAPPDATA%/OxiCode` (or the platform's equivalent).
pub fn data_dir() -> PathBuf {
    if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
        return PathBuf::from(local).join("OxiCode");
    }
    if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("oxicode");
    }
    std::env::temp_dir().join("oxicode")
}

/// The folder log files are written to. `OXICODE_LOG_DIR` overrides it.
pub fn log_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("OXICODE_LOG_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(dir);
    }
    data_dir().join("logs")
}

pub fn base_log_name(stamp: &Stamp) -> String {
    format!("oxicode-{}.log", date_key(stamp))
}

/// The log file new lines currently go to.
pub fn current_log_path() -> PathBuf {
    log_dir().join(base_log_name(&now_stamp()))
}

fn rotated_name(dir: &Path, base_name: &str, generation: usize) -> PathBuf {
    dir.join(format!("{base_name}.{generation}"))
}

/// Parse `oxicode-YYYYMMDD.log` or `oxicode-YYYYMMDD.log.N` into
/// `(date, generation)`, where generation 0 is the newest file for that day.
fn parse_log_name(name: &str) -> Option<(String, usize)> {
    let rest = name.strip_prefix("oxicode-")?;
    let dot = rest.find(".log")?;
    let date = &rest[..dot];
    if date.len() != 8 || !date.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let tail = &rest[dot + 4..];
    let generation = if tail.is_empty() {
        0
    } else {
        tail.strip_prefix('.')?.parse().ok()?
    };
    Some((date.to_string(), generation))
}

fn prune_logs(dir: &Path, max_files: usize) {
    let Ok(read) = fs::read_dir(dir) else {
        return;
    };
    let mut found: Vec<(String, usize, PathBuf)> = read
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            let (date, generation) = parse_log_name(&name)?;
            Some((date, generation, entry.path()))
        })
        .collect();
    if found.len() <= max_files {
        return;
    }
    // Oldest first: earlier dates, then higher generations within a date.
    found.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    let drop = found.len() - max_files;
    for (_, _, path) in found.into_iter().take(drop) {
        let _ = fs::remove_file(path);
    }
}

/// Append one formatted line to the day's log, rotating when it would pass
/// `cap`, then trim the folder down to `max_files` log files.
pub fn write_entry(
    dir: &Path,
    stamp: &Stamp,
    line: &str,
    cap: u64,
    max_files: usize,
) -> std::io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let name = base_log_name(stamp);
    let base = dir.join(&name);
    let needed = line.len() as u64 + 1;
    let full = fs::metadata(&base).is_ok_and(|m| m.len() + needed > cap);
    if full {
        let keep = max_files.saturating_sub(1).max(1);
        let _ = fs::remove_file(rotated_name(dir, &name, keep));
        for generation in (1..keep).rev() {
            let from = rotated_name(dir, &name, generation);
            if from.exists() {
                let _ = fs::rename(&from, rotated_name(dir, &name, generation + 1));
            }
        }
        let _ = fs::rename(&base, rotated_name(dir, &name, 1));
    }
    let mut file = OpenOptions::new().create(true).append(true).open(&base)?;
    file.write_all(line.as_bytes())?;
    file.write_all(b"\n")?;
    prune_logs(dir, max_files);
    Ok(base)
}

fn write_moment(level: Level, message: &str, stamp: &Stamp) {
    let line = format_line(stamp, level, message);
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _ = write_entry(&log_dir(), stamp, &line, MAX_LOG_BYTES, MAX_LOG_FILES);
}

pub fn log(level: Level, message: &str) {
    write_moment(level, message, &now_stamp());
}

pub fn info(message: impl AsRef<str>) {
    log(Level::Info, message.as_ref());
}

pub fn warn(message: impl AsRef<str>) {
    log(Level::Warn, message.as_ref());
}

pub fn error(message: impl AsRef<str>) {
    log(Level::Error, message.as_ref());
}

/// Create the log folder if needed and return it.
pub fn ensure_log_dir() -> Option<PathBuf> {
    let dir = log_dir();
    fs::create_dir_all(&dir).ok().map(|_| dir)
}

/// Install the panic hook (before the default hook prints) and log the app
/// start line with version and OS. Safe to call more than once.
pub fn init() {
    install_panic_hook();
    info(format!(
        "OxiCode {} starting on {}",
        crate::VERSION,
        os_name()
    ));
}

pub fn install_panic_hook() {
    if HOOKED.swap(true, Ordering::SeqCst) {
        return;
    }
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let message = info
                .payload()
                .downcast_ref::<&str>()
                .map(|s| (*s).to_string())
                .or_else(|| info.payload().downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "non-string panic payload".to_string());
            let location = info
                .location()
                .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
                .unwrap_or_else(|| "unknown location".to_string());
            let thread = std::thread::current()
                .name()
                .unwrap_or("unnamed")
                .to_string();
            error(format!(
                "panic in thread '{thread}' at {location}: {message}"
            ));
        }));
        previous(info);
    }));
}

pub fn os_name() -> String {
    format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)
}

/// Last `limit` lines between the start of `path`'s final 128 KB and its end.
pub fn tail_lines_from(path: &Path, limit: usize) -> Vec<String> {
    if limit == 0 {
        return Vec::new();
    }
    let Ok(mut file) = fs::File::open(path) else {
        return Vec::new();
    };
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let start = len.saturating_sub(TAIL_READ_BYTES);
    if start > 0 {
        let _ = file.seek(SeekFrom::Start(start));
    }
    let mut buf = Vec::new();
    let _ = file.read_to_end(&mut buf);
    let text = String::from_utf8_lossy(&buf);
    let mut lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
    if start > 0 && !lines.is_empty() {
        // The first line may be cut in half by the seek.
        lines.remove(0);
    }
    if lines.len() > limit {
        lines = lines.split_off(lines.len() - limit);
    }
    lines
}

/// Tail of the current day's log file.
pub fn tail_lines(limit: usize) -> Vec<String> {
    tail_lines_from(&current_log_path(), limit)
}

const SECRET_MARKERS: &[&str] = &[
    "token",
    "secret",
    "password",
    "passwd",
    "api_key",
    "apikey",
    "api-key",
    "authorization",
    "bearer",
    "credential",
    "cookie",
    "private_key",
];

fn is_sensitive_key(key: &str) -> bool {
    let lower = key.to_lowercase();
    SECRET_MARKERS.iter().any(|m| lower.contains(m))
}

fn looks_like_token(text: &str) -> bool {
    let t = text.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_');
    if t.len() < 16 {
        return false;
    }
    let known = [
        "sk-", "ghp_", "gho_", "ghs_", "xoxb-", "xoxp-", "AKIA", "AIza",
    ];
    if known.iter().any(|p| t.starts_with(p)) {
        return true;
    }
    t.len() >= 32
        && !t.contains(['/', '\\', ':', '.', ' '])
        && t.chars().any(|c| c.is_ascii_digit())
        && t.chars().any(|c| c.is_ascii_alphabetic())
}

/// Replace the value of any key=value or key: value line whose key names a
/// credential, and scrub known token shapes from the rest of the text.
pub fn redact_line(line: &str) -> String {
    for (at, sep) in line.match_indices([':', '=']) {
        let before = &line[..at];
        let start = before
            .rfind(|c: char| c.is_whitespace() || matches!(c, ',' | '{' | '[' | '('))
            .map(|i| i + 1)
            .unwrap_or(0);
        let key = before[start..].trim_matches('"').trim_end_matches('"');
        if is_sensitive_key(key) {
            let head = line[..at].trim_end();
            return format!("{head}{sep} [redacted]");
        }
    }
    let mut out = line.to_string();
    for word in line.split_whitespace() {
        let clean = word.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_');
        if looks_like_token(clean) {
            out = out.replace(clean, "[redacted]");
        }
    }
    out
}

pub fn redact_secrets(text: &str) -> String {
    text.lines().map(redact_line).collect::<Vec<_>>().join("\n")
}

/// Summarize a settings JSON document as `key: value` lines. Entries whose
/// key names a credential never show their value; long lists and objects
/// are reduced to counts.
pub fn summarize_config_json(json: &str) -> String {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
        return "settings: unreadable".to_string();
    };
    let Some(map) = value.as_object() else {
        return "settings: not an object".to_string();
    };
    let mut keys: Vec<&String> = map.keys().collect();
    keys.sort();
    let mut out = String::new();
    for key in keys {
        let value = &map[key];
        if is_sensitive_key(key) {
            out.push_str(&format!("{key}: [redacted]\n"));
            continue;
        }
        let shown = match value {
            serde_json::Value::String(s) => {
                if looks_like_token(s) {
                    "[redacted]".to_string()
                } else if s.chars().count() > 120 {
                    let short: String = s.chars().take(120).collect();
                    format!("{short:?}…")
                } else {
                    format!("{s:?}")
                }
            }
            serde_json::Value::Null => "null".to_string(),
            serde_json::Value::Bool(b) => b.to_string(),
            serde_json::Value::Number(n) => n.to_string(),
            serde_json::Value::Array(a) => format!("<{} entries>", a.len()),
            serde_json::Value::Object(o) => format!("<{} keys>", o.len()),
        };
        out.push_str(&format!("{key}: {shown}\n"));
    }
    out
}

pub fn config_summary() -> String {
    let path = crate::config::Settings::path();
    match fs::read_to_string(&path) {
        Ok(text) => summarize_config_json(&text),
        Err(_) => "settings: not found".to_string(),
    }
}

/// Compose the diagnostics bundle: version, OS, config summary (redacted)
/// and the log tail (redacted).
pub fn build_diagnostics(version: &str, os: &str, config: &str, tail: &[String]) -> String {
    let stamp = format_stamp(&now_stamp());
    let mut out = String::new();
    out.push_str("OxiCode diagnostics\n");
    out.push_str(&format!("Version: {version}\n"));
    out.push_str(&format!("OS: {os}\n"));
    out.push_str(&format!("Generated: {stamp}\n"));
    out.push_str("\n== Config summary ==\n");
    out.push_str(config);
    if !config.ends_with('\n') {
        out.push('\n');
    }
    out.push_str("\n== Log tail ==\n");
    for line in tail {
        out.push_str(line);
        out.push('\n');
    }
    redact_secrets(&out)
}

pub fn write_diagnostics(dir: &Path, body: &str) -> Result<PathBuf, String> {
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let stamp = now_stamp();
    let name = format!(
        "diagnostics-{:04}{:02}{:02}-{:02}{:02}{:02}.txt",
        stamp.year, stamp.month, stamp.day, stamp.hour, stamp.minute, stamp.second
    );
    let path = dir.join(name);
    fs::write(&path, redact_secrets(body)).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

/// Write a diagnostics bundle to `%LOCALAPPDATA%/OxiCode/` and return its path.
pub fn export_diagnostics() -> Result<PathBuf, String> {
    let config = config_summary();
    let tail = tail_lines(200);
    let body = build_diagnostics(crate::VERSION, &os_name(), &config, &tail);
    write_diagnostics(&data_dir(), &body)
}

#[macro_export]
macro_rules! log_info {
    ($($arg:tt)*) => { $crate::logging::info(format!($($arg)*)) };
}

#[macro_export]
macro_rules! log_warn {
    ($($arg:tt)*) => { $crate::logging::warn(format!($($arg)*)) };
}

#[macro_export]
macro_rules! log_error {
    ($($arg:tt)*) => { $crate::logging::error(format!($($arg)*)) };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("oxicode-log-{tag}-{stamp}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn stamp() -> Stamp {
        Stamp {
            year: 2026,
            month: 12,
            day: 28,
            hour: 10,
            minute: 47,
            second: 8,
        }
    }

    #[test]
    fn stamp_from_unix_matches_utc_calendar() {
        let s = stamp_from_unix(1_795_766_228); // 2026-11-27T07:57:08Z
        assert_eq!((s.year, s.month, s.day), (2026, 11, 27));
        assert_eq!((s.hour, s.minute, s.second), (7, 57, 8));
        let epoch = stamp_from_unix(0);
        assert_eq!(
            (
                epoch.year,
                epoch.month,
                epoch.day,
                epoch.hour,
                epoch.minute,
                epoch.second
            ),
            (1970, 1, 1, 0, 0, 0)
        );
        let leap = stamp_from_unix(951_782_400); // 2000-02-29T00:00:00Z
        assert_eq!((leap.year, leap.month, leap.day), (2000, 2, 29));
    }

    #[test]
    fn line_format_is_utc_level_and_single_line() {
        let line = format_line(&stamp(), Level::Warn, "first\nsecond");
        assert_eq!(line, "2026-12-28T10:47:08Z [WARN] first second");
        assert_eq!(
            format_line(&stamp(), Level::Info, "app up"),
            "2026-12-28T10:47:08Z [INFO] app up"
        );
        assert_eq!(
            format_line(&stamp(), Level::Error, "boom"),
            "2026-12-28T10:47:08Z [ERROR] boom"
        );
    }

    #[test]
    fn write_entry_appends_and_rotates_under_cap() {
        let dir = temp_dir("rotate");
        let cap = 120u64;
        let max_files = 5usize;
        for i in 0..40 {
            let line = format_line(&stamp(), Level::Info, &format!("event number {i} padding"));
            write_entry(&dir, &stamp(), &line, cap, max_files).unwrap();
        }
        let mut names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        assert!(names.len() <= max_files, "kept too many files: {names:?}");
        assert_eq!(names.len(), max_files);
        assert!(names.contains(&"oxicode-20261228.log".to_string()));
        assert!(names.contains(&"oxicode-20261228.log.1".to_string()));
        let mut total_lines = 0usize;
        for name in &names {
            let path = dir.join(name);
            let text = fs::read_to_string(&path).unwrap();
            assert!(
                text.len() as u64 <= cap + 80,
                "{name} grew past the cap: {}",
                text.len()
            );
            for line in text.lines() {
                assert!(line.starts_with("2026-12-28T10:47:08Z [INFO] event "));
                total_lines += 1;
            }
        }
        assert!(total_lines >= 5);
        // The newest line landed in the active file.
        let active = fs::read_to_string(dir.join("oxicode-20261228.log")).unwrap();
        assert!(active.contains("event number 39 padding"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn prune_keeps_newest_five_across_days() {
        let dir = temp_dir("prune");
        for day in 1..=7 {
            let s = Stamp {
                year: 2026,
                month: 12,
                day,
                hour: 0,
                minute: 0,
                second: 0,
            };
            let line = format_line(&s, Level::Info, "hello");
            write_entry(&dir, &s, &line, 10_000, 5).unwrap();
        }
        let mut names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        assert_eq!(
            names,
            vec![
                "oxicode-20261203.log",
                "oxicode-20261204.log",
                "oxicode-20261205.log",
                "oxicode-20261206.log",
                "oxicode-20261207.log",
            ]
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn tail_lines_reads_only_the_end() {
        let dir = temp_dir("tail");
        let path = dir.join("oxicode-20261228.log");
        let mut body = String::new();
        for i in 0..500 {
            body.push_str(&format!("line {i}\n"));
        }
        fs::write(&path, body).unwrap();
        let tail = tail_lines_from(&path, 40);
        assert_eq!(tail.len(), 40);
        assert_eq!(tail[0], "line 460");
        assert_eq!(tail[39], "line 499");
        assert!(tail_lines_from(&dir.join("missing.log"), 40).is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn export_content_redacts_tokens() {
        let config = "api_key: sk-live-1234567890abcdef\n\
                      kilo_token: gho_abcdefghijklmnopqrstuvwxyz012345\n\
                      font_size: 13.0\n\
                      theme_mode: \"dark\"\n";
        let tail = vec![
            "2026-12-28T10:47:08Z [INFO] auth header token=sk-secret-abcdef0123456789".to_string(),
            "2026-12-28T10:47:09Z [ERROR] request failed: Bearer gho_abcde1234567890abcdefghij"
                .to_string(),
            "2026-12-28T10:47:10Z [INFO] saved C:\\Users\\me\\token.txt".to_string(),
        ];
        let body = build_diagnostics("0.1.26", "windows x86_64", config, &tail);
        assert!(body.contains("Version: 0.1.26"));
        assert!(body.contains("OS: windows x86_64"));
        assert!(body.contains("font_size: 13.0"));
        assert!(body.contains("theme_mode: \"dark\""));
        for secret in [
            "1234567890abcdef",
            "gho_abcdefghijklmnopqrstuvwxyz012345",
            "sk-secret-abcdef0123456789",
            "gho_abcde1234567890abcdefghij",
        ] {
            assert!(!body.contains(secret), "leaked secret {secret}: {body}");
        }
        assert!(body.contains("[redacted]"));
        assert!(body.contains("== Log tail =="));
    }

    #[test]
    fn config_summary_hides_sensitive_keys() {
        let json = r#"{
            "api_key": "sk-123",
            "mono_size": 12.5,
            "word_wrap": true,
            "recent_files": ["a.rs", "b.rs"],
            "provider_token": "abc",
            "nested": {"x": 1}
        }"#;
        let summary = summarize_config_json(json);
        assert!(!summary.contains("sk-123"));
        assert!(!summary.contains("abc"));
        assert!(summary.contains("api_key: [redacted]"));
        assert!(summary.contains("provider_token: [redacted]"));
        assert!(summary.contains("mono_size: 12.5"));
        assert!(summary.contains("word_wrap: true"));
        assert!(summary.contains("recent_files: <2 entries>"));
        assert!(summary.contains("nested: <1 keys>"));
        assert!(summary.contains("unreadable") == false);
        assert_eq!(summarize_config_json("not json"), "settings: unreadable");
    }

    #[test]
    fn redact_line_handles_key_value_and_bare_tokens() {
        assert_eq!(redact_line("password: hunter2"), "password: [redacted]");
        assert_eq!(redact_line("token=abc123"), "token= [redacted]");
        assert_eq!(
            redact_line("calling api with sk-abcdef0123456789 now"),
            "calling api with [redacted] now"
        );
        assert_eq!(
            redact_line("opened C:\\repo\\src\\main.rs"),
            "opened C:\\repo\\src\\main.rs"
        );
    }

    #[test]
    fn write_diagnostics_creates_a_timestamped_file() {
        let dir = temp_dir("export");
        let path =
            write_diagnostics(&dir, "Version: 0.1.26\napi_key: sk-secret1234567890\n").unwrap();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        assert!(name.starts_with("diagnostics-"));
        assert!(name.ends_with(".txt"));
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("Version: 0.1.26"));
        assert!(!text.contains("sk-secret1234567890"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn write_entry_does_not_panic_on_unwritable_dir() {
        let dir = temp_dir("ro");
        let blocked = dir.join("blocked");
        // A regular file where the folder should be makes create_dir_all fail.
        fs::write(&blocked, b"x").unwrap();
        let line = format_line(&stamp(), Level::Info, "dropped");
        assert!(write_entry(&blocked, &stamp(), &line, MAX_LOG_BYTES, MAX_LOG_FILES).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
