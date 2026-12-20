//! In-app notification sound. The WAV is bundled and written to the temp
//! directory once, then played asynchronously by the OS so the UI never blocks.

use std::path::PathBuf;
use std::sync::OnceLock;

const NOTIFY_WAV: &[u8] = include_bytes!("../assets/sounds/notify.wav");

fn sound_path() -> Option<PathBuf> {
    static PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
    PATH.get_or_init(|| {
        let path = std::env::temp_dir().join("oxicode-notify.wav");
        let needs_write = std::fs::metadata(&path)
            .map(|m| m.len() != NOTIFY_WAV.len() as u64)
            .unwrap_or(true);
        if needs_write && std::fs::write(&path, NOTIFY_WAV).is_err() {
            return None;
        }
        Some(path)
    })
    .clone()
}

pub fn play() {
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
        if let Some(path) = sound_path() {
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
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(path) = sound_path() {
            let _ = std::process::Command::new("afplay").arg(path).spawn();
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(path) = sound_path() {
            let _ = std::process::Command::new("paplay").arg(path).spawn();
        }
    }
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
