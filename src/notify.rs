//! Notification sounds.
//!
//! A small library of original WAVs ships in `assets/sounds`; each notification
//! kind has its own pick, a file choice can replace any of them, and the volume
//! is applied by writing a scaled copy to the temp directory once per level
//! (the OS playback call has no volume of its own).

use std::sync::Mutex;

pub struct SoundDef {
    pub id: &'static str,
    pub label: &'static str,
    pub bytes: &'static [u8],
}

macro_rules! sounds {
    ($($id:literal => $label:literal => $file:literal),+ $(,)?) => {
        pub const SOUNDS: &[SoundDef] = &[
            $(SoundDef { id: $id, label: $label, bytes: include_bytes!($file) },)+
        ];
    };
}

sounds! {
    "chime" => "Chime" => "../assets/sounds/chime.wav",
    "ding" => "Ding" => "../assets/sounds/ding.wav",
    "pop" => "Pop" => "../assets/sounds/pop.wav",
    "alert" => "Alert" => "../assets/sounds/alert.wav",
    "success" => "Success" => "../assets/sounds/success.wav",
    "complete" => "Complete" => "../assets/sounds/complete.wav",
    "approval" => "Approval" => "../assets/sounds/approval.wav",
    "error" => "Error" => "../assets/sounds/error.wav",
    "question" => "Question" => "../assets/sounds/question.wav",
}

/// Which notification fired; each kind has its own sound pick.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Complete,
    Approval,
    Error,
    Alert,
}

impl Kind {
    pub fn default_sound(self) -> &'static str {
        match self {
            Kind::Complete => "complete",
            Kind::Approval => "approval",
            Kind::Error => "error",
            Kind::Alert => "alert",
        }
    }
}

pub fn sound(id: &str) -> Option<&'static SoundDef> {
    SOUNDS.iter().find(|s| s.id == id)
}

pub fn is_custom(id: &str) -> bool {
    id.starts_with("file:")
}

pub fn custom_path(id: &str) -> Option<std::path::PathBuf> {
    id.strip_prefix("file:").map(std::path::PathBuf::from)
}

/// A human name for whatever is configured, for the settings dropdown.
pub fn label(id: &str) -> String {
    if let Some(path) = custom_path(id) {
        return path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "Custom file".to_string());
    }
    sound(id)
        .map(|s| s.label.to_string())
        .unwrap_or_else(|| "None".to_string())
}

fn scaled_path(id: &str, volume: f32) -> Option<std::path::PathBuf> {
    let def = sound(id)?;
    let step = (volume.clamp(0.0, 1.0) * 100.0).round() as u8;
    static WRITTEN: Mutex<Vec<(&'static str, u8)>> = Mutex::new(Vec::new());
    {
        let written = WRITTEN.lock().ok()?;
        if written
            .iter()
            .any(|(name, level)| *name == def.id && *level == step)
        {
            return Some(std::env::temp_dir().join(format!("oxicode-{}.wav", def.id)));
        }
    }
    let scaled = scale_wav(def.bytes, step as f32 / 100.0);
    let path = std::env::temp_dir().join(format!("oxicode-{}.wav", def.id));
    std::fs::write(&path, scaled).ok()?;
    if let Ok(mut written) = WRITTEN.lock() {
        written.retain(|(name, _)| *name != def.id);
        written.push((def.id, step));
    }
    Some(path)
}

/// Play a sound by its configured id (`none`, a bundled id, or `file:<path>`).
pub fn play(id: &str, volume: f32) {
    if id.is_empty() || id == "none" {
        return;
    }
    let path = if let Some(custom) = custom_path(id) {
        if !custom.is_file() {
            return;
        }
        // Custom files get the same treatment when they are PCM WAVs; anything
        // else is handed straight to the OS.
        match std::fs::read(&custom) {
            Ok(bytes) if is_pcm_wav(&bytes) => {
                let scaled = scale_wav(&bytes, volume.clamp(0.0, 1.0));
                let path = std::env::temp_dir().join("oxicode-custom.wav");
                if std::fs::write(&path, scaled).is_err() {
                    custom
                } else {
                    path
                }
            }
            _ => custom,
        }
    } else {
        match scaled_path(id, volume) {
            Some(path) => path,
            None => return,
        }
    };
    play_file(&path);
}

/// Play the sound configured for a kind, falling back to that kind's default.
pub fn play_kind(kind: Kind, configured: Option<&str>, volume: f32) {
    let id = configured
        .filter(|id| !id.is_empty())
        .unwrap_or(kind.default_sound());
    play(id, volume);
}

fn is_pcm_wav(bytes: &[u8]) -> bool {
    bytes.len() > 44
        && &bytes[0..4] == b"RIFF"
        && &bytes[8..12] == b"WAVE"
        && bytes.windows(4).any(|w| w == b"data")
}

/// Scale a 16-bit PCM WAV in place (16-bit is what the bundled library and
/// every exported notification WAV uses). Other formats come back untouched.
fn scale_wav(bytes: &[u8], gain: f32) -> Vec<u8> {
    let mut out = bytes.to_vec();
    if !is_pcm_wav(bytes) || (gain - 1.0).abs() < 0.01 {
        return out;
    }
    let Some(pos) = bytes.windows(4).position(|w| w == b"data") else {
        return out;
    };
    let start = pos + 8;
    if start >= out.len() {
        return out;
    }
    for chunk in out[start..].chunks_exact_mut(2) {
        let sample = i16::from_le_bytes([chunk[0], chunk[1]]);
        let scaled = (sample as f32 * gain).clamp(-32768.0, 32767.0) as i16;
        chunk.copy_from_slice(&scaled.to_le_bytes());
    }
    out
}

fn play_file(path: &std::path::Path) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "winmm")]
        extern "system" {
            fn PlaySoundW(sound: *const u16, module: *mut core::ffi::c_void, flags: u32) -> i32;
        }
        const SND_ASYNC: u32 = 0x0001;
        const SND_NODEFAULT: u32 = 0x0002;
        const SND_FILENAME: u32 = 0x0002_0000;
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            PlaySoundW(
                wide.as_ptr(),
                std::ptr::null_mut(),
                SND_FILENAME | SND_ASYNC | SND_NODEFAULT,
            );
        }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("afplay").arg(path).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("paplay").arg(path).spawn();
    }
}

/// Events the agent worker reports, without waiting for the UI to draw a
/// frame: notifications have to fire while the window is in the background.
#[derive(Clone, Debug)]
pub enum Notice {
    Approval(String),
    Finished,
    Failure(String),
    Attention(String),
}

/// What the notifier needs to know about the user's choices. Pushed from the
/// UI whenever settings or focus change.
#[derive(Clone)]
pub struct Prefs {
    pub enabled: bool,
    pub sounds: bool,
    pub only_unfocused: bool,
    pub focused: bool,
    pub volume: f32,
    pub complete: Option<String>,
    pub approval: Option<String>,
    pub error: Option<String>,
    pub alert: Option<String>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            enabled: true,
            sounds: true,
            only_unfocused: true,
            focused: true,
            volume: 0.8,
            complete: None,
            approval: None,
            error: None,
            alert: None,
        }
    }
}

/// The background notifier: one thread that turns agent notices into a system
/// toast and a sound, whatever the editor window is doing.
pub struct Notifier {
    tx: std::sync::mpsc::Sender<Notice>,
    prefs: std::sync::Arc<Mutex<Prefs>>,
}

impl Notifier {
    pub fn spawn() -> Self {
        let (tx, rx) = std::sync::mpsc::channel::<Notice>();
        let prefs = std::sync::Arc::new(Mutex::new(Prefs::default()));
        let shared = prefs.clone();
        let _ = std::thread::Builder::new()
            .name("oxicode-notify".into())
            .spawn(move || {
                for notice in rx {
                    let p = shared.lock().map(|p| p.clone()).unwrap_or_default();
                    if !p.enabled {
                        continue;
                    }
                    let focused = app_is_focused().unwrap_or(p.focused);
                    if p.only_unfocused && focused {
                        continue;
                    }
                    let (body, kind, pick) = match &notice {
                        Notice::Approval(text) => (text.clone(), Kind::Approval, &p.approval),
                        Notice::Finished => (
                            "Agent run finished".to_string(),
                            Kind::Complete,
                            &p.complete,
                        ),
                        Notice::Failure(text) => (text.clone(), Kind::Error, &p.error),
                        Notice::Attention(text) => (text.clone(), Kind::Alert, &p.alert),
                    };
                    toast("OxiCode", &body);
                    if p.sounds {
                        play_kind(kind, pick.as_deref(), p.volume);
                    }
                }
            });
        Self { tx, prefs }
    }

    pub fn sender(&self) -> std::sync::mpsc::Sender<Notice> {
        self.tx.clone()
    }

    pub fn set(&self, prefs: Prefs) {
        if let Ok(mut shared) = self.prefs.lock() {
            *shared = prefs;
        }
    }
}

/// Whether this process owns the foreground window, asked of Windows directly
/// so the answer stays right while the editor is not repainting.
#[cfg(windows)]
fn app_is_focused() -> Option<bool> {
    use std::ffi::c_void;
    #[link(name = "user32")]
    extern "system" {
        fn GetForegroundWindow() -> *mut c_void;
        fn GetWindowThreadProcessId(window: *mut c_void, pid: *mut u32) -> u32;
    }
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_null() {
        return None;
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    Some(pid != 0 && pid == std::process::id())
}

#[cfg(not(windows))]
fn app_is_focused() -> Option<bool> {
    None
}

/// Native Windows notification (Action Center balloon) so alerts still show
/// when the window is behind another app or minimised.
pub fn toast(title: &str, body: &str) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let esc = |t: &str| t.replace('\'', "''").replace('\n', " ");
        let script = format!(
            "Add-Type -AssemblyName System.Windows.Forms; \
             Add-Type -AssemblyName System.Drawing; \
             $n = New-Object System.Windows.Forms.NotifyIcon; \
             $n.Icon = [System.Drawing.SystemIcons]::Information; \
             $n.Visible = $true; \
             $n.ShowBalloonTip(5000, '{}', '{}', 'Info'); \
             Start-Sleep -Seconds 6; $n.Dispose()",
            esc(title),
            esc(body)
        );
        let _ = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                &script,
            ])
            .creation_flags(0x0800_0000)
            .spawn();
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (title, body);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_has_a_bundled_default() {
        for kind in [Kind::Complete, Kind::Approval, Kind::Error, Kind::Alert] {
            let def = sound(kind.default_sound()).expect("bundled sound");
            assert!(is_pcm_wav(def.bytes), "{} is not a PCM WAV", def.id);
            assert!(def.bytes.len() > 10_000);
        }
    }

    #[test]
    fn ids_resolve_to_labels() {
        assert_eq!(label("complete"), "Complete");
        assert_eq!(label("none"), "None");
        assert_eq!(label("file:/tmp/my sound.wav"), "my sound.wav");
    }

    #[test]
    fn volume_scaling_touches_only_samples() {
        let bytes = sound("pop").expect("pop").bytes;
        let quiet = scale_wav(bytes, 0.25);
        assert_eq!(quiet.len(), bytes.len(), "only the samples change");
        let head = &quiet[..44.min(quiet.len())];
        assert_eq!(&bytes[..head.len()], head, "header is untouched");
        let loud = scale_wav(bytes, 1.0);
        assert_eq!(loud, bytes.to_vec(), "unity gain is a no-op");
        let peak = |data: &[u8]| {
            let pos = data.windows(4).position(|w| w == b"data").unwrap();
            data[pos + 8..]
                .chunks_exact(2)
                .map(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs())
                .max()
                .unwrap_or(0)
        };
        assert!(peak(&quiet) < peak(bytes), "quieter copy has a lower peak");
    }
}
