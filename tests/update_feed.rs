//! The updater talks to a real HTTP endpoint: these tests serve canned GitHub
//! payloads (Atom feed and API JSON) from a local socket and check the whole
//! check path end to end.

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

/// Serve several routes from one stub socket: `(path, status, content_type, body)`.
fn serve_routes(routes: &'static [(&'static str, u16, &'static str, &'static str)]) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("binds");
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for _ in 0..6 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..n]);
            let path = request
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("/");
            let (status, content_type, body) = routes
                .iter()
                .find(|(route, ..)| *route == path)
                .map(|(_, status, content_type, body)| (*status, *content_type, *body))
                .unwrap_or((404, "text/plain", "not found"));
            let reason = match status {
                200 => "OK",
                403 => "Forbidden",
                404 => "Not Found",
                _ => "Error",
            };
            let response = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });
    format!("http://127.0.0.1:{port}")
}

const ATOM: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xml:lang="en-US">
  <id>tag:github.com,2008:https://github.com/slickmagic19/OxiCode/releases</id>
  <link type="text/html" rel="alternate" href="https://github.com/slickmagic19/OxiCode/releases"/>
  <title>Release notes from OxiCode</title>
  <updated>2026-12-30T03:02:34Z</updated>
  <entry>
    <id>tag:github.com,2008:Repository/1504359016/v99.0.0</id>
    <updated>2026-12-30T03:07:45Z</updated>
    <link rel="alternate" type="text/html" href="https://github.com/slickmagic19/OxiCode/releases/tag/v99.0.0"/>
    <title>OxiCode 99.0.0</title>
    <content type="html">&lt;h2&gt;Updater fixes &amp;amp; polish&lt;/h2&gt;
&lt;p&gt;Read the &lt;a href="https://example.com/docs"&gt;upgrade guide&lt;/a&gt;.&lt;/p&gt;</content>
    <author><name>slickmagic19</name></author>
  </entry>
  <entry>
    <id>tag:github.com,2008:Repository/1504359016/v98.0.0</id>
    <updated>2026-12-29T10:00:00Z</updated>
    <link rel="alternate" type="text/html" href="https://github.com/slickmagic19/OxiCode/releases/tag/v98.0.0"/>
    <title>OxiCode 98.0.0</title>
    <content type="html">&lt;p&gt;Older release.&lt;/p&gt;</content>
  </entry>
</feed>"#;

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

#[test]
fn the_public_releases_feed_reports_a_newer_release_without_the_api() {
    let base = serve_routes(&[
        (
            "/releases.atom",
            200,
            "application/atom+xml; charset=utf-8",
            ATOM,
        ),
        (
            "/releases/latest",
            500,
            "application/json",
            r#"{"message":"boom"}"#,
        ),
    ]);
    let feed = format!("{base}/releases.atom");
    let api = format!("{base}/releases/latest");

    // The feed alone works.
    let release = oxicode::update::check_from(&feed)
        .expect("checks the feed")
        .expect("is newer");
    assert_eq!(release.tag, "v99.0.0");
    assert_eq!(release.version, "99.0.0");
    assert_eq!(
        release.page,
        "https://github.com/slickmagic19/OxiCode/releases/tag/v99.0.0"
    );
    assert_eq!(
        release.asset_url.as_deref(),
        Some("https://github.com/slickmagic19/OxiCode/releases/download/v99.0.0/OxiCode-99.0.0-windows-x64.exe")
    );
    assert_eq!(
        release.notes,
        "Updater fixes & polish\nRead the upgrade guide."
    );

    // And the full chain never needs the API when the feed answers.
    let release = oxicode::update::check_endpoints(&feed, &api)
        .expect("checks the chain")
        .expect("is newer");
    assert_eq!(release.version, "99.0.0");
}

#[test]
fn a_rate_limited_api_falls_back_to_a_clear_message() {
    let base = serve_routes(&[
        ("/releases.atom", 503, "text/plain", "feed unavailable"),
        (
            "/releases/latest",
            403,
            "application/json",
            r#"{"message":"API rate limit exceeded for 1.2.3.4."}"#,
        ),
    ]);
    let err = oxicode::update::check_endpoints(
        &format!("{base}/releases.atom"),
        &format!("{base}/releases/latest"),
    )
    .expect_err("both paths failed");
    assert_eq!(err, oxicode::update::RATE_LIMITED);
    assert!(err.contains("rate-limited"), "{err}");
    assert!(err.contains("try again later"), "{err}");
    assert!(!err.contains("403"), "no raw status leaks: {err}");
    assert!(!err.to_lowercase().contains("statuscode"), "{err}");
}

#[test]
fn the_api_still_works_when_the_feed_is_unavailable() {
    let base = serve_routes(&[
        ("/releases.atom", 500, "text/plain", "server error"),
        (
            "/releases/latest",
            200,
            "application/json",
            r#"{"tag_name":"v99.1.0","body":"api notes","html_url":"https://github.com/slickmagic19/OxiCode/releases/tag/v99.1.0","assets":[{"name":"OxiCode-99.1.0-windows-x64.exe","browser_download_url":"https://example.com/OxiCode-99.1.0-windows-x64.exe","size":42}]}"#,
        ),
    ]);
    let release = oxicode::update::check_endpoints(
        &format!("{base}/releases.atom"),
        &format!("{base}/releases/latest"),
    )
    .expect("api fallback checks")
    .expect("is newer");
    assert_eq!(release.version, "99.1.0");
    assert_eq!(release.notes, "api notes");
    assert_eq!(
        release.asset_url.as_deref(),
        Some("https://example.com/OxiCode-99.1.0-windows-x64.exe")
    );
}

#[test]
fn an_up_to_date_feed_reports_no_update() {
    let base = serve_routes(&[(
        "/releases.atom",
        200,
        "application/atom+xml",
        r#"<feed><entry>
            <id>tag:github.com,2008:Repository/1504359016/v0.0.1</id>
            <link rel="alternate" type="text/html" href="https://github.com/slickmagic19/OxiCode/releases/tag/v0.0.1"/>
            <title>OxiCode 0.0.1</title>
        </entry></feed>"#,
    )]);
    let feed = format!("{base}/releases.atom");
    assert!(oxicode::update::check_from(&feed)
        .expect("checks")
        .is_none());
}
