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
const FEED_ACCEPT: &str = "application/atom+xml, application/xml;q=0.9, text/xml;q=0.8, */*;q=0.5";
const API_ACCEPT: &str = "application/vnd.github+json";

/// Shown instead of a raw HTTP 403 when GitHub's API rate-limits the check.
pub const RATE_LIMITED: &str = "GitHub rate-limited the request; try again later.";

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

pub fn releases_url(repo: &str) -> String {
    format!("https://api.github.com/repos/{repo}/releases/latest")
}

/// The public Atom feed of releases: no API rate limit, carries the newest
/// release tag, date, page link and notes.
pub fn releases_feed_url(repo: &str) -> String {
    format!("https://github.com/{repo}/releases.atom")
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

/// Where a release's Windows build is downloaded from. Derived from the tag
/// because the public Atom feed lists no assets; the file name matches
/// [`versioned_exe_name`].
pub fn asset_download_url(repo: &str, tag: &str, version: &str) -> String {
    format!(
        "https://github.com/{repo}/releases/download/{tag}/{}",
        versioned_exe_name(version)
    )
}

/// `true` for tags that name a prerelease (`v0.2.0-rc.1`, `v0.2.0+build`).
fn is_prerelease_tag(tag: &str) -> bool {
    let core = tag.trim().trim_start_matches(['v', 'V']);
    core.contains('-') || core.contains('+')
}

/// Parse the newest stable release out of a GitHub releases Atom feed.
pub fn parse_atom_feed(xml: &str) -> Result<Release, String> {
    let entries = atom_entries(xml);
    if entries.is_empty() {
        return Err("The release feed has no entries".into());
    }
    let mut best: Option<Release> = None;
    for block in entries {
        let Some(release) = parse_atom_entry(block) else {
            continue;
        };
        if best
            .as_ref()
            .map(|current| is_newer(&release.version, &current.version))
            .unwrap_or(true)
        {
            best = Some(release);
        }
    }
    best.ok_or_else(|| "The release feed has no usable releases".into())
}

fn atom_entries(xml: &str) -> Vec<&str> {
    let mut entries = Vec::new();
    let lower = xml.to_ascii_lowercase();
    let mut from = 0;
    while let Some(pos) = lower[from..].find("<entry") {
        let start = from + pos;
        let after_name = start + "<entry".len();
        let next = lower.as_bytes().get(after_name).copied();
        if !matches!(
            next,
            Some(b'>') | Some(b' ') | Some(b'\t') | Some(b'\n') | Some(b'\r')
        ) {
            from = after_name;
            continue;
        }
        let Some(gt) = xml[after_name..].find('>') else {
            break;
        };
        if xml[..after_name + gt].ends_with('/') {
            from = after_name + gt + 1;
            continue;
        }
        let body_start = after_name + gt + 1;
        let Some(close) = lower[body_start..].find("</entry>") else {
            break;
        };
        entries.push(&xml[body_start..body_start + close]);
        from = body_start + close + "</entry>".len();
    }
    entries
}

fn parse_atom_entry(block: &str) -> Option<Release> {
    let link = entry_link(block);
    let tag = link
        .as_deref()
        .and_then(tag_from_link)
        .or_else(|| entry_text(block, "id").as_deref().and_then(tag_from_id))?;
    if tag.is_empty() || is_prerelease_tag(&tag) {
        return None;
    }
    let version = tag_version(&tag);
    if version.is_empty() || version_parts(&version).is_none() {
        return None;
    }
    let notes = entry_text(block, "content")
        .or_else(|| entry_text(block, "summary"))
        .map(|raw| html_to_text(&decode_field(&raw)))
        .unwrap_or_default();
    let page = link.unwrap_or_else(|| format!("{}/tag/{tag}", releases_page(REPO)));
    let asset_name = versioned_exe_name(&version);
    Some(Release {
        tag: tag.clone(),
        asset_url: Some(asset_download_url(REPO, &tag, &version)),
        asset_name: Some(asset_name),
        asset_size: 0,
        version,
        notes,
        page,
    })
}

fn tag_from_link(href: &str) -> Option<String> {
    let rest = href.split("/releases/tag/").nth(1)?;
    let tag = rest
        .split(['?', '#'])
        .next()
        .unwrap_or(rest)
        .trim_matches('/');
    (!tag.is_empty()).then(|| tag.to_string())
}

/// Older feeds carry only `tag:github.com,2008:Repository/<id>/<tag>` in `<id>`.
fn tag_from_id(id: &str) -> Option<String> {
    let tag = id.trim().rsplit('/').next()?.trim();
    (!tag.is_empty() && tag.contains('.')).then(|| tag.to_string())
}

/// The `<link rel="alternate" href="...">` of an entry, preferring the
/// release page over any other link the feed carries.
fn entry_link(block: &str) -> Option<String> {
    let mut fallback = None;
    let lower = block.to_ascii_lowercase();
    let mut from = 0;
    while let Some(pos) = lower[from..].find("<link") {
        let start = from + pos;
        let after_name = start + "<link".len();
        let next = lower.as_bytes().get(after_name).copied();
        if !matches!(
            next,
            Some(b'>') | Some(b'/') | Some(b' ') | Some(b'\t') | Some(b'\n') | Some(b'\r')
        ) {
            from = after_name;
            continue;
        }
        let Some(gt) = block[after_name..].find('>') else {
            break;
        };
        let attrs = &block[after_name..after_name + gt];
        let rel = attr_value(attrs, "rel").map(|v| v.to_ascii_lowercase());
        if let Some(href) = attr_value(attrs, "href") {
            if rel.as_deref() == Some("alternate") {
                return Some(decode_entities(&href));
            }
            if fallback.is_none() {
                fallback = Some(decode_entities(&href));
            }
        }
        from = after_name + gt + 1;
    }
    fallback
}

fn entry_text(block: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let lower = block.to_ascii_lowercase();
    let mut from = 0;
    while let Some(pos) = lower[from..].find(&open) {
        let start = from + pos;
        let after_name = start + open.len();
        let next = lower.as_bytes().get(after_name).copied();
        if !matches!(
            next,
            Some(b'>') | Some(b' ') | Some(b'\t') | Some(b'\n') | Some(b'\r')
        ) {
            from = after_name;
            continue;
        }
        let gt = block[after_name..].find('>')? + after_name;
        if block[after_name..gt].trim_end().ends_with('/') {
            return Some(String::new());
        }
        let body_start = gt + 1;
        let end = lower[body_start..].find(&close)? + body_start;
        return Some(block[body_start..end].trim().to_string());
    }
    None
}

fn attr_value(attrs: &str, name: &str) -> Option<String> {
    let lower = attrs.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut from = 0;
    while let Some(pos) = lower[from..].find(name) {
        let idx = from + pos;
        let before_ok = idx == 0 || bytes[idx - 1].is_ascii_whitespace();
        let mut cursor = idx + name.len();
        while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        if before_ok && cursor < bytes.len() && bytes[cursor] == b'=' {
            cursor += 1;
            while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            if cursor < bytes.len() && (bytes[cursor] == b'"' || bytes[cursor] == b'\'') {
                let quote = bytes[cursor] as char;
                let value_start = cursor + 1;
                if let Some(end) = attrs[value_start..].find(quote) {
                    return Some(attrs[value_start..value_start + end].to_string());
                }
            }
        }
        from = idx + name.len();
    }
    None
}

/// Atom element text is XML-escaped HTML; CDATA carries the HTML as-is.
fn decode_field(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(inner) = trimmed
        .strip_prefix("<![CDATA[")
        .and_then(|rest| rest.strip_suffix("]]>"))
    {
        inner.to_string()
    } else {
        decode_entities(trimmed)
    }
}

fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(idx) = rest.find('&') {
        out.push_str(&rest[..idx]);
        let after = &rest[idx + 1..];
        if let Some(semi) = after.find(';') {
            let entity = &after[..semi];
            if entity.len() <= 12 {
                if let Some(ch) = entity_value(entity) {
                    out.push(ch);
                    rest = &after[semi + 1..];
                    continue;
                }
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

fn entity_value(name: &str) -> Option<char> {
    match name {
        "lt" => Some('<'),
        "gt" => Some('>'),
        "amp" => Some('&'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some(' '),
        "mdash" => Some('—'),
        "ndash" => Some('–'),
        "hellip" => Some('…'),
        "rsquo" => Some('’'),
        "lsquo" => Some('‘'),
        "rdquo" => Some('”'),
        "ldquo" => Some('“'),
        "copy" => Some('©'),
        "rarr" => Some('→'),
        "times" => Some('×'),
        _ => {
            let hex = name
                .strip_prefix("#x")
                .or_else(|| name.strip_prefix("#X"))
                .and_then(|digits| u32::from_str_radix(digits, 16).ok());
            let code = hex.or_else(|| {
                name.strip_prefix('#')
                    .and_then(|digits| digits.parse::<u32>().ok())
            })?;
            char::from_u32(code)
        }
    }
}

/// GitHub's HTML release notes reduced to readable plain text.
fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(lt) = rest.find('<') {
        out.push_str(&decode_entities(&rest[..lt]));
        let after = &rest[lt..];
        let Some(gt) = after.find('>') else {
            out.push_str(&decode_entities(after));
            rest = "";
            break;
        };
        let tag = &after[1..gt];
        let closing = tag.starts_with('/');
        let name = tag
            .trim_start_matches('/')
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        match name.as_str() {
            "br" | "hr" => push_newline(&mut out),
            "li" if !closing => {
                push_newline(&mut out);
                out.push_str("- ");
            }
            "p" | "div" | "li" | "ul" | "ol" | "tr" | "pre" | "blockquote" | "table" | "h1"
            | "h2" | "h3" | "h4" | "h5" | "h6" => push_newline(&mut out),
            _ => {}
        }
        rest = &after[gt + 1..];
    }
    out.push_str(&decode_entities(rest));

    let mut text = String::new();
    let mut blank = false;
    for line in out.lines() {
        let line = line.trim();
        if line.is_empty() {
            if !text.is_empty() && !blank {
                text.push('\n');
            }
            blank = true;
            continue;
        }
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(line);
        blank = false;
    }
    text.trim().to_string()
}

fn push_newline(out: &mut String) {
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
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

enum FetchError {
    Status(u16),
    Other(String),
}

fn fetch_text(url: &str, accept: &str) -> Result<String, FetchError> {
    let mut response = agent()
        .get(url)
        .header("Accept", accept)
        .call()
        .map_err(|e| match e {
            ureq::Error::StatusCode(code) => FetchError::Status(code),
            other => FetchError::Other(format!("Could not reach GitHub: {other}")),
        })?;
    response
        .body_mut()
        .read_to_string()
        .map_err(|e| FetchError::Other(format!("Could not read the release: {e}")))
}

fn feed_error(err: FetchError) -> String {
    match err {
        FetchError::Status(404) => "No releases published yet".to_string(),
        FetchError::Status(code) => format!("GitHub returned HTTP {code} for the release feed"),
        FetchError::Other(msg) => msg,
    }
}

fn api_error(err: FetchError) -> String {
    match err {
        FetchError::Status(404) => "No releases published yet".to_string(),
        FetchError::Status(403 | 429) => RATE_LIMITED.to_string(),
        FetchError::Status(code) => format!("GitHub returned HTTP {code} for the release API"),
        FetchError::Other(msg) => msg,
    }
}

fn newer_only(release: Release) -> Option<Release> {
    is_newer(&release.version, current_version()).then_some(release)
}

/// Fetch a single feed URL and parse whichever shape it serves: the public
/// Atom feed (XML) or the GitHub API release payload (JSON).
/// `Ok(None)` means "already current".
pub fn check_from(url: &str) -> Result<Option<Release>, String> {
    let accept = format!("{FEED_ACCEPT}, {API_ACCEPT};q=0.9");
    let body = fetch_text(url, &accept).map_err(|err| match err {
        FetchError::Status(403 | 429) => RATE_LIMITED.to_string(),
        other => feed_error(other),
    })?;
    let release = if body.trim_start().starts_with('<') {
        parse_atom_feed(&body)?
    } else {
        parse_release(&body)?
    };
    Ok(newer_only(release))
}

/// Check for a newer release: the public releases Atom feed first (not
/// rate-limited like the API), then the GitHub API as a fallback. A rate-limited
/// API request is reported as a plain "try again later" message, never a raw
/// HTTP status.
pub fn check_endpoints(feed_url: &str, api_url: &str) -> Result<Option<Release>, String> {
    match fetch_text(feed_url, FEED_ACCEPT) {
        Ok(body) => match parse_atom_feed(&body) {
            Ok(release) => return Ok(newer_only(release)),
            Err(_) => {}
        },
        Err(FetchError::Status(404)) => return Err("No releases published yet".into()),
        Err(_) => {}
    }
    match fetch_text(api_url, API_ACCEPT) {
        Ok(body) => parse_release(&body).map(newer_only),
        Err(err) => Err(api_error(err)),
    }
}

/// `OXICODE_UPDATE_FEED` points the check at another endpoint (maintainers use
/// it to exercise the whole update path against a local feed).
pub fn feed_url() -> String {
    std::env::var("OXICODE_UPDATE_FEED")
        .ok()
        .filter(|url| !url.trim().is_empty())
        .unwrap_or_else(|| releases_feed_url(REPO))
}

pub fn check() -> Result<Option<Release>, String> {
    match std::env::var("OXICODE_UPDATE_FEED")
        .ok()
        .filter(|url| !url.trim().is_empty())
    {
        Some(url) => check_from(&url),
        None => check_endpoints(&releases_feed_url(REPO), &releases_url(REPO)),
    }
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

/// The file name a build is staged and installed under.
pub fn versioned_exe_name(version: &str) -> String {
    format!("OxiCode-{version}-windows-x64.exe")
}

/// The version encoded in a staged build's file name, accepting both the
/// current `OxiCode-<version>-windows-x64.exe` and builds staged by older
/// releases as `OxiCode-<version>.exe`.
pub fn staged_version(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    let rest = name.strip_prefix("OxiCode-")?.strip_suffix(".exe")?;
    let version = rest.strip_suffix("-windows-x64").unwrap_or(rest);
    (!version.is_empty()).then(|| version.to_string())
}

/// Where the updated build lands for a running executable at `exe`.
///
/// A portable release named `OxiCode-<old>-windows-x64.exe` is replaced by the
/// new version's file name beside it, so the folder always shows which build is
/// installed. Any other name (a dev build, or a copy the person renamed) is
/// their own choice, so it is updated in place under the same name.
pub fn installed_exe_path(exe: &Path, staged: &Path) -> PathBuf {
    let Some(version) = staged_version(staged) else {
        return exe.to_path_buf();
    };
    let versioned = exe
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix("OxiCode-"))
        .and_then(|name| name.strip_suffix(".exe"))
        .map(|rest| rest.ends_with("-windows-x64"))
        .unwrap_or(false);
    if versioned {
        exe.with_file_name(versioned_exe_name(&version))
    } else {
        exe.to_path_buf()
    }
}

/// Write the downloaded build next to nothing the app needs, ready to swap in.
pub fn stage(bytes: &[u8], version: &str) -> Result<PathBuf, String> {
    let dir = update_dir();
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    let path = dir.join(versioned_exe_name(version));
    std::fs::write(&path, bytes).map_err(|e| format!("Could not save the update: {e}"))?;
    Ok(path)
}

/// Windows cannot replace a running executable, so a detached helper waits for
/// this process to exit, swaps the files and starts the new build.
///
/// `$target` is where the new build lands: the new version's file name beside
/// `$exe` for a versioned portable build, otherwise `$exe` itself. A failed
/// swap puts `$backup` back at `$exe` and relaunches it under its old name.
pub fn install_script(exe: &Path, staged: &Path, pid: u32, ack: &Path) -> String {
    let target = installed_exe_path(exe, staged);
    let exe = escape(&exe.display().to_string());
    let staged = escape(&staged.display().to_string());
    let target = escape(&target.display().to_string());
    let ack = escape(&ack.display().to_string());
    format!(
        "$ErrorActionPreference = 'SilentlyContinue'\r\n\
         'ready' | Out-File -Encoding ascii -LiteralPath '{ack}'\r\n\
         $exe = '{exe}'\r\n\
         $staged = '{staged}'\r\n\
         $target = '{target}'\r\n\
         $backup = \"$exe.old\"\r\n\
         $deadline = (Get-Date).AddSeconds(120)\r\n\
         while ((Get-Process -Id {pid} -ErrorAction SilentlyContinue) -and ((Get-Date) -lt $deadline)) {{ Start-Sleep -Milliseconds 250 }}\r\n\
         $swapped = $false\r\n\
         for ($i = 0; $i -lt 80; $i++) {{\r\n\
         \x20 try {{ Move-Item -LiteralPath $exe -Destination $backup -Force -ErrorAction Stop; $swapped = $true; break }} catch {{ Start-Sleep -Milliseconds 250 }}\r\n\
         }}\r\n\
         if ($swapped) {{\r\n\
         \x20 try {{ Move-Item -LiteralPath $staged -Destination $target -Force -ErrorAction Stop }}\r\n\
         \x20 catch {{ Move-Item -LiteralPath $backup -Destination $exe -Force; $swapped = $false }}\r\n\
         }}\r\n\
         # Restart the editor either way: a failed swap must never leave the
         # person with no window and no build to launch.
         $launch = $exe\r\n\
         if ($swapped) {{ $launch = $target }}\r\n\
         for ($i = 0; $i -lt 20; $i++) {{\r\n\
         \x20 try {{ Start-Process -FilePath $launch -ErrorAction Stop; break }} catch {{ Start-Sleep -Milliseconds 500 }}\r\n\
         }}\r\n\
         if ($swapped) {{\r\n\
         \x20 Start-Sleep -Seconds 3\r\n\
         \x20 Remove-Item -LiteralPath $backup -Force\r\n\
         }} else {{\r\n\
         \x20 Remove-Item -LiteralPath $staged -Force\r\n\
         }}\r\n\
         Remove-Item -LiteralPath '{ack}' -Force\r\n\
         Remove-Item -LiteralPath $MyInvocation.MyCommand.Path -Force\r\n"
    )
}

/// A browser launch plan, kept pure so its arguments can be tested.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserLaunch {
    pub program: String,
    pub args: Vec<String>,
}

/// The `cmd /c start` fallback used only when `ShellExecuteW` refuses a URL.
/// The URL is quoted as one token so `&` in a query string never splits into
/// a second shell command (which made the browser open nothing).
pub fn start_fallback(url: &str) -> BrowserLaunch {
    BrowserLaunch {
        program: "cmd".to_string(),
        args: vec![
            "/c".to_string(),
            "start".to_string(),
            String::new(),
            format!("\"{}\"", url.trim().replace('"', "%22")),
        ],
    }
}

/// Open a URL in the default browser. Returns `Err` with a message the UI can
/// show beside a "copy the link instead" fallback.
pub fn open_url(url: &str) -> Result<(), String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("There is no link to open.".into());
    }
    #[cfg(windows)]
    {
        match shell_execute_open(url) {
            Ok(()) => Ok(()),
            Err(shell_err) => {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                let plan = start_fallback(url);
                let mut cmd = std::process::Command::new(&plan.program);
                cmd.args(&plan.args)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .creation_flags(CREATE_NO_WINDOW);
                match cmd.spawn() {
                    Ok(_) => Ok(()),
                    Err(cmd_err) => Err(format!(
                        "Could not open the browser ({shell_err}; cmd start: {cmd_err})"
                    )),
                }
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

/// Open a URL with the Windows shell so query strings arrive verbatim.
#[cfg(windows)]
fn shell_execute_open(url: &str) -> Result<(), String> {
    use std::ffi::c_void;
    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteW(
            hwnd: *mut c_void,
            operation: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show_cmd: i32,
        ) -> isize;
    }
    let operation: Vec<u16> = "open\0".encode_utf16().collect();
    let file: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        )
    };
    // Values up to 32 are documented shell error codes.
    if result > 32 {
        Ok(())
    } else {
        Err(format!("ShellExecuteW failed with code {result}"))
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
    /// Downloaded and staged; the swap helper is taking over.
    Installing,
    Ready,
    Failed,
}

enum Msg {
    Checked(Result<Option<Release>, String>),
    Progress(f32),
    Downloaded(Result<PathBuf, String>),
    Installed(Result<(), String>),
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
    /// Set by [`Updater::start`]: install and restart as soon as the build is
    /// staged, instead of waiting for a second click.
    auto_install: bool,
    /// Set once the swap helper has taken over; the editor must now close.
    handoff: bool,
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
            auto_install: false,
            handoff: false,
        }
    }

    pub fn busy(&self) -> bool {
        matches!(
            self.phase,
            Phase::Checking | Phase::Downloading | Phase::Installing
        )
    }

    /// True while the whole update runs, so the UI shows one bar from the
    /// first byte to the restart.
    pub fn running(&self) -> bool {
        matches!(self.phase, Phase::Downloading | Phase::Installing)
    }

    /// One click: download if the release is only known, swap it in once it is
    /// staged, and let the editor restart into the new build.
    pub fn start(&mut self) {
        self.auto_install = true;
        match self.phase {
            Phase::Checking | Phase::Downloading | Phase::Installing => {}
            Phase::Ready => self.install(),
            _ => {
                if self.release.is_some() {
                    self.download();
                } else {
                    self.check();
                }
            }
        }
    }

    /// Pick up a build a previous session left staged: quitting before the
    /// swap should not mean downloading the same release again.
    pub fn adopt_staged(&mut self) {
        self.adopt_staged_in(&update_dir());
    }

    fn adopt_staged_in(&mut self, dir: &Path) {
        if self.phase != Phase::Idle {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut best: Option<(String, PathBuf)> = None;
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(version) = staged_version(&path) else {
                continue;
            };
            if !is_newer(&version, current_version()) {
                continue;
            }
            let newer = best
                .as_ref()
                .map(|(v, _)| is_newer(&version, v))
                .unwrap_or(true);
            if newer {
                best = Some((version, path));
            }
        }
        if let Some((version, path)) = best {
            self.staged = Some(path);
            if self.release.is_none() {
                self.release = Some(Release {
                    tag: format!("v{version}"),
                    version,
                    ..Default::default()
                });
            }
            self.phase = Phase::Ready;
            self.progress = 1.0;
            self.note = "Restart OxiCode to finish installing".into();
        }
    }

    /// True once the helper owns the swap and the editor should close.
    pub fn take_handoff(&mut self) -> bool {
        std::mem::take(&mut self.handoff)
    }

    /// Is a downloaded build waiting for the restart?
    pub fn ready(&self) -> bool {
        self.phase == Phase::Ready && self.staged.is_some()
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

    /// Hand the staged build to the swap helper on a worker thread, so the
    /// window keeps drawing its bar while the helper starts up.
    pub fn install(&mut self) {
        let Some(staged) = self.staged.clone() else {
            self.phase = Phase::Failed;
            self.note = "Download the update first".into();
            return;
        };
        if self.phase == Phase::Installing {
            return;
        }
        self.phase = Phase::Installing;
        self.progress = 1.0;
        self.note.clear();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Installed(spawn_install(&staged)));
        });
    }

    /// Drain worker messages; returns `true` when something changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(msg) = self.rx.try_recv() {
            changed = true;
            match msg {
                Msg::Checked(Ok(Some(release))) => {
                    crate::logging::info(format!(
                        "Update available: {} (running {})",
                        release.version,
                        current_version()
                    ));
                    self.phase = Phase::Available;
                    self.note = String::new();
                    self.release = Some(release);
                }
                Msg::Checked(Ok(None)) => {
                    self.phase = Phase::UpToDate;
                    self.note = format!("Version {} is the latest", current_version());
                }
                Msg::Checked(Err(err)) => {
                    crate::logging::warn(format!("Update check failed: {err}"));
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
                    crate::logging::info(format!("Update downloaded: {}", path.display()));
                    self.staged = Some(path);
                    self.phase = Phase::Ready;
                    self.progress = 1.0;
                    self.note = "Restart OxiCode to finish installing".into();
                    if self.auto_install {
                        self.install();
                    }
                }
                Msg::Installed(Ok(())) => {
                    crate::logging::info("Update installed; restarting into the new build");
                    self.handoff = true;
                    self.note = "Restarting into the new build".into();
                }
                Msg::Installed(Err(err)) => {
                    crate::logging::warn(format!("Update install failed: {err}"));
                    self.phase = Phase::Failed;
                    self.note = err;
                }
                Msg::Downloaded(Err(err)) => {
                    crate::logging::warn(format!("Update download failed: {err}"));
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
        assert!(script.contains("$target = 'C:/apps/OxiCode.exe'"));
        assert!(script.contains("Move-Item -LiteralPath $staged -Destination $target"));
        assert!(script.contains("Start-Process -FilePath $launch"));
        assert!(script.contains("Remove-Item -LiteralPath $backup -Force"));
        assert!(script.contains("'ready' | Out-File"));
        assert!(script.contains("oxicode-update-4242.ack"));
        // A failed swap still relaunches the build the person already had.
        assert!(script.contains("Restart the editor either way"));
        assert!(script.contains("Remove-Item -LiteralPath $staged -Force"));
    }

    #[test]
    fn staged_builds_use_the_versioned_release_name() {
        assert_eq!(versioned_exe_name("0.2.0"), "OxiCode-0.2.0-windows-x64.exe");
        assert_eq!(
            staged_version(Path::new("C:/tmp/OxiCode-0.2.0-windows-x64.exe")).as_deref(),
            Some("0.2.0")
        );
        // Builds staged by earlier releases keep being recognized.
        assert_eq!(
            staged_version(Path::new("C:/tmp/OxiCode-0.2.0.exe")).as_deref(),
            Some("0.2.0")
        );
        assert_eq!(staged_version(Path::new("C:/tmp/app-new.exe")), None);
    }

    #[test]
    fn versioned_portable_builds_are_renamed_to_the_new_version() {
        assert_eq!(
            installed_exe_path(
                Path::new("C:/apps/OxiCode-0.1.19-windows-x64.exe"),
                Path::new("C:/tmp/OxiCode-0.1.22-windows-x64.exe"),
            ),
            PathBuf::from("C:/apps/OxiCode-0.1.22-windows-x64.exe")
        );
    }

    #[test]
    fn custom_named_builds_are_updated_in_place() {
        assert_eq!(
            installed_exe_path(
                Path::new("C:/apps/MyEditor.exe"),
                Path::new("C:/tmp/OxiCode-0.1.22-windows-x64.exe"),
            ),
            PathBuf::from("C:/apps/MyEditor.exe")
        );
        assert_eq!(
            installed_exe_path(
                Path::new("C:/dev/oxicode/target/release/oxicode.exe"),
                Path::new("C:/tmp/OxiCode-0.1.22-windows-x64.exe"),
            ),
            PathBuf::from("C:/dev/oxicode/target/release/oxicode.exe")
        );
        // No version to derive means the swap stays in place.
        assert_eq!(
            installed_exe_path(
                Path::new("C:/apps/OxiCode-0.1.19-windows-x64.exe"),
                Path::new("C:/tmp/app-new.exe"),
            ),
            PathBuf::from("C:/apps/OxiCode-0.1.19-windows-x64.exe")
        );
    }

    #[test]
    fn install_script_launches_the_new_versioned_path() {
        let script = install_script(
            Path::new("C:/apps/OxiCode-0.1.19-windows-x64.exe"),
            Path::new("C:/tmp/OxiCode-0.1.22-windows-x64.exe"),
            4242,
            Path::new("C:/tmp/oxicode-update-4242.ack"),
        );
        let line = |prefix: &str| {
            script
                .lines()
                .find(|line| line.starts_with(prefix))
                .unwrap_or_default()
                .to_string()
        };
        assert!(line("$exe = ").contains("OxiCode-0.1.19-windows-x64.exe"));
        assert!(line("$target = ").contains("OxiCode-0.1.22-windows-x64.exe"));
        assert!(!line("$target = ").contains("0.1.19"));
        assert!(script.contains("Move-Item -LiteralPath $staged -Destination $target -Force"));
        assert!(script.contains("if ($swapped) { $launch = $target }"));
        assert!(script.contains("Start-Process -FilePath $launch"));
        // A failed swap restores the old name and relaunches it.
        assert!(script.contains(
            "Move-Item -LiteralPath $backup -Destination $exe -Force; $swapped = $false"
        ));
        assert!(!line("$target = ").contains("0.1.19"));
    }

    fn ready_to_install() -> Updater {
        let mut updater = Updater::new();
        updater.release = Some(parse_release(SAMPLE).expect("release"));
        updater.phase = Phase::Available;
        updater
    }

    #[test]
    fn one_click_arms_the_install_before_the_download_lands() {
        let mut updater = ready_to_install();
        updater.start();
        assert!(updater.auto_install, "the click asks for the whole update");
        assert_eq!(updater.phase, Phase::Downloading, "it starts fetching");
    }

    #[test]
    fn armed_updates_report_that_they_take_over() {
        let mut updater = ready_to_install();
        updater.start();
        assert!(updater.running(), "the bar shows while it downloads");
        // Nothing staged yet, so a finished message is what triggers the swap.
        assert!(!updater.ready());
        let staged = stage(b"binary", "9.9.9").expect("stages");
        updater
            .tx
            .send(Msg::Downloaded(Ok(staged.clone())))
            .unwrap();
        // Do not let poll() spawn the real swap helper for the test binary.
        updater.auto_install = false;
        updater.poll();
        assert!(updater.ready(), "the build is staged and waiting");
        assert_eq!(updater.progress, 1.0);
        let _ = std::fs::remove_file(staged);
    }

    #[test]
    fn installing_needs_a_staged_build() {
        let mut updater = ready_to_install();
        updater.install();
        assert_eq!(updater.phase, Phase::Failed);
        assert!(updater.note.contains("Download the update first"));
        assert!(!updater.take_handoff());
    }

    #[test]
    fn a_handoff_asks_the_editor_to_close_once() {
        let mut updater = Updater::new();
        updater.tx.send(Msg::Installed(Ok(()))).unwrap();
        updater.poll();
        assert!(updater.take_handoff(), "the swap helper owns the install");
        assert!(
            !updater.take_handoff(),
            "the editor only closes for the first report"
        );
        updater.tx.send(Msg::Installed(Err("no".into()))).unwrap();
        updater.poll();
        assert_eq!(updater.phase, Phase::Failed);
        assert!(
            !updater.take_handoff(),
            "a failed swap keeps the window open"
        );
    }

    #[test]
    fn progress_reports_move_the_bar() {
        let mut updater = ready_to_install();
        updater.start();
        updater.tx.send(Msg::Progress(0.42)).unwrap();
        updater.poll();
        assert_eq!(updater.phase, Phase::Downloading);
        assert!((updater.progress - 0.42).abs() < 0.001);
        assert!(updater.running());
    }

    #[test]
    fn a_build_from_last_session_is_adopted_not_downloaded() {
        let dir = std::env::temp_dir().join(format!("oxicode-adopt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join("OxiCode-9.9.9-windows-x64.exe"), b"newer").expect("write");
        std::fs::write(dir.join("OxiCode-0.0.1-windows-x64.exe"), b"older").expect("write");
        std::fs::write(dir.join("notes.txt"), b"junk").expect("write");

        let mut updater = Updater::new();
        updater.adopt_staged_in(&dir);
        assert_eq!(updater.phase, Phase::Ready, "ready to swap in");
        assert!(updater.ready());
        assert!(updater
            .staged
            .as_ref()
            .expect("staged")
            .ends_with("OxiCode-9.9.9-windows-x64.exe"));
        assert_eq!(updater.release.as_ref().expect("release").version, "9.9.9");

        // A finished update is not overwritten by the scan.
        updater.phase = Phase::UpToDate;
        updater.adopt_staged_in(&dir);
        assert_eq!(updater.phase, Phase::UpToDate);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn start_fallback_keeps_query_string_in_one_token() {
        let plan = super::start_fallback("https://example.com/login?code=ABCD&state=a%20b");
        assert_eq!(plan.program, "cmd");
        assert_eq!(plan.args[0], "/c");
        assert_eq!(plan.args[1], "start");
        assert_eq!(plan.args[2], "");
        assert_eq!(
            plan.args[3],
            "\"https://example.com/login?code=ABCD&state=a%20b\""
        );
        assert_eq!(plan.args.len(), 4, "the URL stays one argument");
    }

    #[test]
    fn start_fallback_escapes_quotes_in_url() {
        let plan = super::start_fallback("https://example.com/?q=\"x\"&b=1");
        assert_eq!(plan.args[3], "\"https://example.com/?q=%22x%22&b=1\"");
        assert_eq!(plan.args[3].matches('"').count(), 2);
    }

    #[test]
    fn open_url_rejects_an_empty_link() {
        assert!(super::open_url("   ").is_err());
    }

    #[test]
    fn browser_launch_ignores_trailing_whitespace() {
        let plan = super::start_fallback(" https://example.com/?a=1&b=2 \n");
        assert_eq!(plan.args[3], "\"https://example.com/?a=1&b=2\"");
    }

    #[test]
    #[ignore = "opens the default browser on the desktop"]
    fn opens_url_with_query_parameters_in_the_default_browser() {
        super::open_url("https://example.com/login?code=ABCD&state=one%20two")
            .expect("Windows shell should open the URL");
    }

    const ATOM: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:media="http://search.yahoo.com/mrss/" xml:lang="en-US">
  <id>tag:github.com,2008:https://github.com/slickmagic19/OxiCode/releases</id>
  <link type="text/html" rel="alternate" href="https://github.com/slickmagic19/OxiCode/releases"/>
  <link type="application/atom+xml" rel="self" href="https://github.com/slickmagic19/OxiCode/releases.atom"/>
  <title>Release notes from OxiCode</title>
  <updated>2026-12-30T03:02:34Z</updated>
  <entry>
    <id>tag:github.com,2008:Repository/1504359016/v0.99.0</id>
    <updated>2026-12-30T03:07:45Z</updated>
    <link rel="alternate" type="text/html" href="https://github.com/slickmagic19/OxiCode/releases/tag/v0.99.0"/>
    <title>OxiCode 0.99.0</title>
    <content type="html">&lt;h2&gt;Updater fixes &amp;amp; polish&lt;/h2&gt;
&lt;p&gt;Read the &lt;a href="https://example.com/docs"&gt;upgrade guide&lt;/a&gt; and run &lt;code&gt;cargo test&lt;/code&gt;.&lt;/p&gt;
&lt;ul&gt;
&lt;li&gt;Fixed the 403 &amp;quot;GitHub rate-limit&amp;quot; error.&lt;/li&gt;
&lt;li&gt;Works offline &amp;mdash; no crash.&lt;/li&gt;
&lt;/ul&gt;</content>
    <author><name>slickmagic19</name></author>
  </entry>
  <entry>
    <id>tag:github.com,2008:Repository/1504359016/v0.98.0</id>
    <updated>2026-12-29T10:00:00Z</updated>
    <link rel="alternate" type="text/html" href="https://github.com/slickmagic19/OxiCode/releases/tag/v0.98.0"/>
    <title>OxiCode 0.98.0</title>
    <content type="html">&lt;p&gt;Older release.&lt;/p&gt;</content>
  </entry>
</feed>"#;

    #[test]
    fn parses_the_newest_atom_release_with_notes_and_asset_url() {
        let release = parse_atom_feed(ATOM).expect("parses the feed");
        assert_eq!(release.tag, "v0.99.0");
        assert_eq!(release.version, "0.99.0");
        assert_eq!(
            release.page,
            "https://github.com/slickmagic19/OxiCode/releases/tag/v0.99.0"
        );
        assert_eq!(
            release.asset_name.as_deref(),
            Some("OxiCode-0.99.0-windows-x64.exe")
        );
        assert_eq!(
            release.asset_url.as_deref(),
            Some("https://github.com/slickmagic19/OxiCode/releases/download/v0.99.0/OxiCode-0.99.0-windows-x64.exe")
        );
        assert_eq!(release.asset_size, 0);
        assert!(
            release.notes.contains("Updater fixes & polish"),
            "{}",
            release.notes
        );
        assert!(release.notes.contains("upgrade guide"), "{}", release.notes);
        assert!(release.notes.contains("cargo test"), "{}", release.notes);
        assert!(
            release
                .notes
                .contains("Fixed the 403 \"GitHub rate-limit\" error."),
            "{}",
            release.notes
        );
        assert!(
            release.notes.contains("Works offline — no crash."),
            "{}",
            release.notes
        );
        assert!(
            release.notes.contains("- "),
            "list items stay readable: {}",
            release.notes
        );
        assert!(!release.notes.contains("<p>"), "{}", release.notes);
        assert!(!release.notes.contains("&amp;"), "{}", release.notes);
        assert!(!release.notes.contains("&lt;"), "{}", release.notes);
        assert!(
            !release.notes.contains("Older release"),
            "{}",
            release.notes
        );
    }

    #[test]
    fn atom_feed_skips_prereleases_and_falls_back_to_the_entry_id() {
        let xml = r#"<feed>
  <entry>
    <id>tag:github.com,2008:Repository/1504359016/v0.99.0-rc.1</id>
    <link rel="alternate" type="text/html" href="https://github.com/slickmagic19/OxiCode/releases/tag/v0.99.0-rc.1"/>
    <title>OxiCode 0.99.0 RC</title>
    <summary>Release candidate</summary>
  </entry>
  <entry>
    <id>tag:github.com,2008:Repository/1504359016/v0.98.1</id>
    <link rel="alternate" type="text/html" href="https://github.com/slickmagic19/OxiCode/releases/tag/v0.98.1"/>
    <title>OxiCode 0.98.1</title>
    <summary>Patch &amp; fixes <a href="https://example.com/x">here</a></summary>
  </entry>
</feed>"#;
        let release = parse_atom_feed(xml).expect("parses");
        assert_eq!(release.version, "0.98.1");
        assert_eq!(release.tag, "v0.98.1");
        assert_eq!(release.notes, "Patch & fixes here");
        assert_eq!(
            release.asset_url.as_deref(),
            Some("https://github.com/slickmagic19/OxiCode/releases/download/v0.98.1/OxiCode-0.98.1-windows-x64.exe")
        );

        let id_only = r#"<feed><entry>
            <id>tag:github.com,2008:Repository/1504359016/v0.97.0</id>
            <title>OxiCode 0.97.0</title>
        </entry></feed>"#;
        let release = parse_atom_feed(id_only).expect("tag comes from the id");
        assert_eq!(release.tag, "v0.97.0");
        assert_eq!(
            release.page,
            "https://github.com/slickmagic19/OxiCode/releases/tag/v0.97.0"
        );
    }

    #[test]
    fn atom_feed_rejects_empty_or_unusable_payloads() {
        assert!(parse_atom_feed("<feed></feed>").is_err());
        assert!(parse_atom_feed("<html>not a feed</html>").is_err());
        assert!(parse_atom_feed(r#"<feed><entry><title>No tag</title></entry></feed>"#).is_err());
    }

    #[test]
    fn asset_url_follows_the_release_tag_and_naming_convention() {
        assert_eq!(
            asset_download_url("slickmagic19/OxiCode", "v0.1.33", "0.1.33"),
            "https://github.com/slickmagic19/OxiCode/releases/download/v0.1.33/OxiCode-0.1.33-windows-x64.exe"
        );
        assert_eq!(
            releases_feed_url("slickmagic19/OxiCode"),
            "https://github.com/slickmagic19/OxiCode/releases.atom"
        );
        assert!(RATE_LIMITED.contains("rate-limited"));
        assert!(RATE_LIMITED.contains("try again later"));
    }

    #[test]
    fn staged_build_lands_in_the_update_dir() {
        let path = stage(b"binary", "0.2.0").expect("stages");
        assert!(path.exists());
        assert!(path
            .to_string_lossy()
            .ends_with("OxiCode-0.2.0-windows-x64.exe"));
        let _ = std::fs::remove_file(path);
    }
}
