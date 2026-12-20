//! The updater talks to a real HTTP endpoint: this test serves a canned GitHub
//! payload from a local socket and checks the whole check path end to end.

use std::io::{Read, Write};
use std::net::TcpListener;

fn serve(body: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("binds");
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });
    format!("http://127.0.0.1:{port}/releases/latest")
}

#[test]
fn a_newer_release_is_reported_with_its_asset() {
    let url = serve(
        r#"{"tag_name":"v99.0.0","body":"notes","html_url":"https://github.com/x/y/releases/tag/v99.0.0","assets":[{"name":"oxicode-99.0.0-windows-x64.exe","browser_download_url":"https://example.com/a.exe","size":42}]}"#,
    );
    let release = oxicode::update::check_from(&url)
        .expect("checks")
        .expect("is newer");
    assert_eq!(release.version, "99.0.0");
    assert_eq!(
        release.asset_url.as_deref(),
        Some("https://example.com/a.exe")
    );
}

#[test]
fn the_current_release_is_not_an_update() {
    let url = serve(r#"{"tag_name":"v0.0.1","assets":[]}"#);
    assert!(oxicode::update::check_from(&url).expect("checks").is_none());
}
