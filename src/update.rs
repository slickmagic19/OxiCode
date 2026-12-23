//! Release checks against GitHub and the in-place Windows updater.
//!
//! The UI never blocks on the network: [`Updater`] owns a worker thread and a
//! channel, and the app drains [`Updater::poll`] once per frame.

use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

pub const REPO: &str = "slickmagic19/OxiCode";
const USER_AGENT: &str = concat!("OxiCode/", env!("CARGO_PKG_VERSION"));
const MAX_DOWNLOAD: u64 = 256 * 1024 * 1024;

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

pub fn releases_url(repo: &str) -> String {
    format!("https://api.github.com/repos/{repo}/releases/latest")
}

pub fn releases_page(repo: &str) -> String {
    format!("https://github.com/{repo}/releases")
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Release {
    pub tag: String,
    pub version: String,
    pub notes: String,
    pub page: String,
    pub asset_name: Option<String>,
    pub asset_url: Option<String>,
    pub asset_size: u64,
}

#[derive(Deserialize)]
struct ApiRelease {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assets: Vec<ApiAsset>,
}

#[derive(Deserialize)]
struct ApiAsset {
    #[serde(default)]
    name: String,
    #[serde(default)]
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

/// Strip a leading `v` and any `-pre` suffix from a release tag.
pub fn tag_version(tag: &str) -> String {
    let trimmed = tag.trim().trim_start_matches(['v', 'V']);
    trimmed
        .split(['-', '+'])
        .next()
        .unwrap_or(trimmed)
        .to_string()
}

fn version_parts(version: &str) -> Option<(u64, u64, u64)> {
    let core = tag_version(version);
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

/// `true` when `latest` is strictly newer than `current`.
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (version_parts(latest), version_parts(current)) {
        (Some(latest), Some(current)) => latest > current,
        _ => false,
    }
}

fn pick_asset(assets: &[ApiAsset]) -> Option<(String, String, u64)> {
    let usable = |a: &&ApiAsset| !a.name.is_empty() && !a.browser_download_url.is_empty();
    let candidates: Vec<&ApiAsset> = assets.iter().filter(usable).collect();
    let exe = candidates
        .iter()
        .copied()
        .find(|a| a.name.to_ascii_lowercase().ends_with(".exe"))
        .or_else(|| candidates.iter().copied().find(|a| !a.name.contains('.')));
    exe.map(|a| (a.name.clone(), a.browser_download_url.clone(), a.size))
}

pub fn parse_release(json: &str) -> Result<Release, String> {
    let api: ApiRelease =
        serde_json::from_str(json).map_err(|e| format!("Bad release payload: {e}"))?;
    if api.draft {
        return Err("Latest release is a draft".into());
    }
    let version = tag_version(&api.tag_name);
    if version.is_empty() {
        return Err("Release has no version tag".into());
    }
    let (asset_name, asset_url, asset_size) = match pick_asset(&api.assets) {
        Some((name, url, size)) => (Some(name), Some(url), size),
        None => (None, None, 0),
    };
    Ok(Release {
        tag: api.tag_name.clone(),
        version,
        notes: api.body.unwrap_or_default(),
        page: api.html_url.unwrap_or_else(|| releases_page(REPO)),
        asset_name,
        asset_url,
        asset_size,
    })
}

fn agent() -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .build();
    ureq::Agent::config_builder()
        .user_agent(USER_AGENT)
        .tls_config(tls)
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .into()
}

/// Fetch the latest release from `url`; `Ok(None)` means "already current".
pub fn check_from(url: &str) -> Result<Option<Release>, String> {
    let mut response = agent()
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| match e {
            ureq::Error::StatusCode(404) => "No releases published yet".to_string(),
            other => format!("Could not reach GitHub: {other}"),
        })?;
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("Could not read the release: {e}"))?;
    let release = parse_release(&body)?;
    if is_newer(&release.version, current_version()) {
        Ok(Some(release))
    } else {
        Ok(None)
    }
}

/// `OXICODE_UPDATE_FEED` points the check at another endpoint (maintainers use
/// it to exercise the whole update path against a local feed).
pub fn feed_url() -> String {
    std::env::var("OXICODE_UPDATE_FEED")
        .ok()
        .filter(|url| !url.trim().is_empty())
        .unwrap_or_else(|| releases_url(REPO))
}

pub fn check() -> Result<Option<Release>, String> {
    check_from(&feed_url())
}

/// Download a release asset without progress reporting.
pub fn fetch_asset(url: &str) -> Result<Vec<u8>, String> {
    read_asset(url, |_| {})
}

fn read_asset(url: &str, mut progress: impl FnMut(f32)) -> Result<Vec<u8>, String> {
    let mut response = agent()
        .get(url)
        .header("Accept", "application/octet-stream")
        .call()
        .map_err(|e| format!("Download failed: {e}"))?;
    let total = response
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    let mut reader = response.body_mut().as_reader();
    let mut out = Vec::with_capacity(total.min(MAX_DOWNLOAD) as usize);
    let mut chunk = vec![0u8; 128 * 1024];
    loop {
        let read = std::io::Read::read(&mut reader, &mut chunk)
            .map_err(|e| format!("Download failed: {e}"))?;
        if read == 0 {
            break;
        }
        out.extend_from_slice(&chunk[..read]);
        if out.len() as u64 > MAX_DOWNLOAD {
            return Err("Update is larger than expected".into());
        }
        if total > 0 {
            progress((out.len() as f32 / total as f32).clamp(0.0, 1.0));
        }
    }
    if out.is_empty() {
        return Err("Download was empty".into());
    }
    Ok(out)
}

fn update_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("OxiCode").join("updates")
}

/// Write the downloaded build next to nothing the app needs, ready to swap in.
pub fn stage(bytes: &[u8], version: &str) -> Result<PathBuf, String> {
    let dir = update_dir();
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    let path = dir.join(format!("OxiCode-{version}.exe"));
    std::fs::write(&path, bytes).map_err(|e| format!("Could not save the update: {e}"))?;
    Ok(path)
}

/// Windows cannot replace a running executable, so a detached helper waits for
/// this process to exit, swaps the files and starts the new build.
pub fn install_script(exe: &Path, staged: &Path, pid: u32, ack: &Path) -> String {
    let exe = escape(&exe.display().to_string());
    let staged = escape(&staged.display().to_string());
    let ack = escape(&ack.display().to_string());
    format!(
        "$ErrorActionPreference = 'SilentlyContinue'\r\n\
         'ready' | Out-File -Encoding ascii -LiteralPath '{ack}'\r\n\
         $exe = '{exe}'\r\n\
         $staged = '{staged}'\r\n\
         $backup = \"$exe.old\"\r\n\
         $deadline = (Get-Date).AddSeconds(120)\r\n\
         while ((Get-Process -Id {pid} -ErrorAction SilentlyContinue) -and ((Get-Date) -lt $deadline)) {{ Start-Sleep -Milliseconds 250 }}\r\n\
         $swapped = $false\r\n\
         for ($i = 0; $i -lt 80; $i++) {{\r\n\
         \x20 try {{ Move-Item -LiteralPath $exe -Destination $backup -Force -ErrorAction Stop; $swapped = $true; break }} catch {{ Start-Sleep -Milliseconds 250 }}\r\n\
         }}\r\n\
         if ($swapped) {{\r\n\
         \x20 try {{ Move-Item -LiteralPath $staged -Destination $exe -Force -ErrorAction Stop }}\r\n\
         \x20 catch {{ Move-Item -LiteralPath $backup -Destination $exe -Force; $swapped = $false }}\r\n\
         }}\r\n\
         # Restart the editor either way: a failed swap must never leave the
         # person with no window and no build to launch.
         for ($i = 0; $i -lt 20; $i++) {{\r\n\
         \x20 try {{ Start-Process -FilePath $exe -ErrorAction Stop; break }} catch {{ Start-Sleep -Milliseconds 500 }}\r\n\
         }}\r\n\
         if ($swapped) {{\r\n\
         \x20 Start-Sleep -Seconds 3\r\n\
         \x20 Remove-Item -LiteralPath $backup -Force\r\n\
         }} else {{\r\n\
         \x20 Remove-Item -LiteralPath $staged -Force\r\n\
         }}\r\n\
         Remove-Item -LiteralPath $MyInvocation.MyCommand.Path -Force\r\n"
    )
}

/// Open a release page in the user's browser.
pub fn open_url(url: &str) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("cmd")
            .args(["/c", "start", "", url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
}

/// Where the running build lives, for the UI.
pub fn exe_path() -> Option<PathBuf> {
    std::env::current_exe().ok()
}

/// Launch the swap script for `staged` and return once it is running.
pub fn spawn_install(staged: &Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("Could not locate OxiCode: {e}"))?;
    spawn_install_for(&exe, staged, std::process::id())
}

/// Hand the swap to a helper that waits for `pid`, then replaces `exe`.
pub fn spawn_install_for(exe: &Path, staged: &Path, pid: u32) -> Result<(), String> {
    let path = std::env::temp_dir().join(format!("oxicode-update-{pid}.ps1"));
    let ack = std::env::temp_dir().join(format!("oxicode-update-{pid}.ack"));
    let _ = std::fs::remove_file(&ack);
    let script = install_script(exe, staged, pid, &ack);
    std::fs::write(&path, script).map_err(|e| format!("Could not write the updater: {e}"))?;

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // Launch through WMI so the helper is owned by the service host rather
        // than by the editor: a launcher's job object cannot kill it when the
        // editor exits, which is exactly what has to survive for the swap.
        let command = format!(
            "powershell -NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File \"{}\"",
            path.display()
        );
        let cim = format!(
            "Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{{CommandLine='{}'}} | Out-Null",
            command.replace('\'', "''")
        );
        let launched = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                &cim,
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map(|status| status.success())
            .unwrap_or(false);
        if launched && wait_for_ack(&ack, 80) {
            return Ok(());
        }

        // Fall back to a plain child process when WMI is unavailable.
        let _ = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-WindowStyle",
                "Hidden",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(&path)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
        if wait_for_ack(&ack, 60) {
            return Ok(());
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (path, ack);
        return Err("Automatic updates install on Windows only".into());
    }
    Err("The update could not start; download the release manually".into())
}

fn escape(text: &str) -> String {
    text.replace('\'', "''")
}

/// Wait for the helper to write its acknowledgement file.
fn wait_for_ack(ack: &Path, tries: usize) -> bool {
    for _ in 0..tries {
        if ack.exists() {
            let _ = std::fs::remove_file(ack);
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Phase {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    Ready,
    Failed,
}

enum Msg {
    Checked(Result<Option<Release>, String>),
    Progress(f32),
    Downloaded(Result<PathBuf, String>),
}

/// UI-facing state plus the worker channel behind it.
pub struct Updater {
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    pub phase: Phase,
    pub release: Option<Release>,
    pub progress: f32,
    pub note: String,
    pub staged: Option<PathBuf>,
}

impl Default for Updater {
    fn default() -> Self {
        Self::new()
    }
}

impl Updater {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        Self {
            tx,
            rx,
            phase: Phase::Idle,
            release: None,
            progress: 0.0,
            note: String::new(),
            staged: None,
        }
    }

    pub fn busy(&self) -> bool {
        matches!(self.phase, Phase::Checking | Phase::Downloading)
    }

    pub fn update_available(&self) -> bool {
        matches!(
            self.phase,
            Phase::Available | Phase::Downloading | Phase::Ready
        ) && self.release.is_some()
    }

    /// Ask GitHub for the newest release on a worker thread.
    pub fn check(&mut self) {
        if self.busy() {
            return;
        }
        self.phase = Phase::Checking;
        self.note.clear();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = check();
            let _ = tx.send(Msg::Checked(result));
        });
    }

    /// Download the staged build for `release`, reporting progress to the UI.
    pub fn download(&mut self) {
        let Some(release) = self.release.clone() else {
            return;
        };
        let Some(url) = release.asset_url.clone() else {
            self.phase = Phase::Failed;
            self.note = "This release has no Windows build attached".into();
            return;
        };
        if self.busy() {
            return;
        }
        self.phase = Phase::Downloading;
        self.progress = 0.0;
        self.note.clear();
        let tx = self.tx.clone();
        let version = release.version.clone();
        std::thread::spawn(move || {
            let result = read_asset(&url, |p| {
                let _ = tx.send(Msg::Progress(p));
            })
            .and_then(|bytes| stage(&bytes, &version));
            let _ = tx.send(Msg::Downloaded(result));
        });
    }

    /// Swap in the staged build; `true` means the editor may now close.
    pub fn install(&mut self) -> bool {
        let Some(staged) = self.staged.clone() else {
            self.phase = Phase::Failed;
            self.note = "Download the update first".into();
            return false;
        };
        match spawn_install(&staged) {
            Ok(()) => {
                self.phase = Phase::Ready;
                true
            }
            Err(err) => {
                self.phase = Phase::Failed;
                self.note = err;
                false
            }
        }
    }

    /// Drain worker messages; returns `true` when something changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(msg) = self.rx.try_recv() {
            changed = true;
            match msg {
                Msg::Checked(Ok(Some(release))) => {
                    self.phase = Phase::Available;
                    self.note = String::new();
                    self.release = Some(release);
                }
                Msg::Checked(Ok(None)) => {
                    self.phase = Phase::UpToDate;
                    self.note = format!("Version {} is the latest", current_version());
                }
                Msg::Checked(Err(err)) => {
                    self.phase = Phase::Failed;
                    self.note = err;
                }
                Msg::Progress(p) => {
                    self.progress = p;
                    if self.phase == Phase::Available {
                        self.phase = Phase::Downloading;
                    }
                }
                Msg::Downloaded(Ok(path)) => {
                    self.staged = Some(path);
                    self.phase = Phase::Ready;
                    self.progress = 1.0;
                    self.note = "Restart OxiCode to finish installing".into();
                }
                Msg::Downloaded(Err(err)) => {
                    self.phase = Phase::Failed;
                    self.note = err;
                }
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
        "tag_name": "v0.2.0",
        "body": "Themes and updates",
        "html_url": "https://github.com/slickmagic19/OxiCode/releases/tag/v0.2.0",
        "draft": false,
        "assets": [
            {"name": "oxicode-0.2.0-windows-x64.exe",
             "browser_download_url": "https://example.com/oxicode.exe",
             "size": 6710000}
        ]
    }"#;

    #[test]
    fn parses_tag_notes_and_asset() {
        let release = parse_release(SAMPLE).expect("parses");
        assert_eq!(release.tag, "v0.2.0");
        assert_eq!(release.version, "0.2.0");
        assert_eq!(release.notes, "Themes and updates");
        assert_eq!(
            release.asset_url.as_deref(),
            Some("https://example.com/oxicode.exe")
        );
        assert_eq!(release.asset_size, 6_710_000);
    }

    #[test]
    fn ignores_releases_without_assets() {
        let json = r#"{"tag_name":"v9.9.9","assets":[]}"#;
        let release = parse_release(json).expect("parses");
        assert!(release.asset_url.is_none());
        assert_eq!(release.version, "9.9.9");
    }

    #[test]
    fn rejects_drafts_and_bad_payloads() {
        assert!(parse_release(r#"{"tag_name":"v1.0.0","draft":true}"#).is_err());
        assert!(parse_release("not json").is_err());
    }

    #[test]
    fn compares_semver() {
        assert!(is_newer("0.2.0", "0.1.0"));
        assert!(is_newer("v0.1.1", "0.1.0"));
        assert!(is_newer("1.0", "0.9.9"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.1.0", "0.2.0"));
        assert!(!is_newer("garbage", "0.2.0"));
        assert_eq!(tag_version("v1.2.3-beta.1"), "1.2.3");
    }

    #[test]
    fn install_script_waits_swaps_and_relaunches() {
        let script = install_script(
            Path::new("C:/apps/OxiCode.exe"),
            Path::new("C:/tmp/OxiCode-0.2.0.exe"),
            4242,
            Path::new("C:/tmp/oxicode-update-4242.ack"),
        );
        assert!(script.contains("Get-Process -Id 4242"));
        assert!(script.contains("$exe = 'C:/apps/OxiCode.exe'"));
        assert!(script.contains("Move-Item -LiteralPath $staged -Destination $exe"));
        assert!(script.contains("Start-Process -FilePath $exe"));
        assert!(script.contains("Remove-Item -LiteralPath $backup -Force"));
        assert!(script.contains("'ready' | Out-File"));
        assert!(script.contains("oxicode-update-4242.ack"));
        // A failed swap still relaunches the build the person already had.
        assert!(script.contains("Restart the editor either way"));
        assert!(script.contains("Remove-Item -LiteralPath $staged -Force"));
    }

    #[test]
    fn staged_build_lands_in_the_update_dir() {
        let path = stage(b"binary", "0.2.0").expect("stages");
        assert!(path.exists());
        assert!(path.to_string_lossy().contains("OxiCode-0.2.0.exe"));
        let _ = std::fs::remove_file(path);
    }
}
