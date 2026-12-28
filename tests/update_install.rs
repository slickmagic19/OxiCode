//! The update helper is a detached PowerShell script: this test drives the real
//! generated script against copies of a system binary and checks that the swap
//! lands and the replaced build starts again.

#![cfg(windows)]

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("oxicode-swaptest-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scratch dir");
    dir.join(name)
}

fn host_exe() -> PathBuf {
    PathBuf::from(r"C:\Windows\System32\cmd.exe")
}

#[test]
fn helper_waits_swaps_and_relaunches() {
    let exe = scratch("app.exe");
    let staged = scratch("app-new.exe");
    std::fs::copy(host_exe(), &exe).expect("copy host exe");
    std::fs::write(&staged, b"staged build").expect("write staged");
    let before = std::fs::read(&exe).expect("read exe");

    // A process that outlives the swap loop long enough to prove the wait.
    let mut blocker = Command::new("cmd")
        .args(["/c", "ping -n 4 127.0.0.1 >nul"])
        .stdout(Stdio::null())
        .spawn()
        .expect("spawn blocker");
    let pid = blocker.id();

    oxicode::update::spawn_install_for(&exe, &staged, pid).expect("helper acknowledges");

    let started = Instant::now();
    while blocker.try_wait().expect("wait blocker").is_none()
        && started.elapsed() < Duration::from_secs(20)
    {
        std::thread::sleep(Duration::from_millis(50));
    }

    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        let swapped = std::fs::read(&exe)
            .map(|now| now != before)
            .unwrap_or(false);
        if swapped {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    let after = std::fs::read(&exe).expect("read swapped exe");
    assert_ne!(after, before, "the running build was replaced");
    assert_eq!(after, b"staged build");
    assert!(!staged.exists(), "the staged build was moved into place");

    let backup = exe.with_extension("exe.old");
    let cleanup = Instant::now() + Duration::from_secs(20);
    while backup.exists() && Instant::now() < cleanup {
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(!backup.exists(), "the backup is cleaned up");
}

#[test]
fn helper_renames_a_versioned_portable_build_to_the_new_version() {
    let old = scratch("OxiCode-0.1.19-windows-x64.exe");
    let new = scratch("OxiCode-0.1.22-windows-x64.exe");
    let staged = scratch("pending/OxiCode-0.1.22-windows-x64.exe");
    std::fs::create_dir_all(staged.parent().expect("pending dir")).expect("pending dir");
    let _ = std::fs::remove_file(&new);
    std::fs::copy(host_exe(), &old).expect("copy host exe");
    std::fs::write(&staged, b"staged build").expect("write staged");
    let before = std::fs::read(&old).expect("read exe");

    let mut blocker = Command::new("cmd")
        .args(["/c", "ping -n 3 127.0.0.1 >nul"])
        .stdout(Stdio::null())
        .spawn()
        .expect("spawn blocker");
    let pid = blocker.id();

    oxicode::update::spawn_install_for(&old, &staged, pid).expect("helper acknowledges");

    let started = Instant::now();
    while blocker.try_wait().expect("wait blocker").is_none()
        && started.elapsed() < Duration::from_secs(20)
    {
        std::thread::sleep(Duration::from_millis(50));
    }

    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        if new.exists() && !old.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    let after = std::fs::read(&new).expect("the new build landed under the new version name");
    assert_ne!(after, before);
    assert_eq!(after, b"staged build");
    assert!(!old.exists(), "the old versioned file name is gone");
    assert!(!staged.exists(), "the staged build was moved into place");

    let backup = PathBuf::from(format!("{}.old", old.display()));
    let cleanup = Instant::now() + Duration::from_secs(40);
    while backup.exists() && Instant::now() < cleanup {
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(!backup.exists(), "the backup is cleaned up");
    let _ = std::fs::remove_file(&new);
}
