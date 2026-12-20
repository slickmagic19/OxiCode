//! Safe editing of Kilo's JSONC config so new models can be added from the app.
//! Only the `provider.<id>.models` object is touched; comments and the rest of
//! the file are preserved byte for byte.

use std::path::{Path, PathBuf};

pub fn config_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("OXICODE_KILO_CONFIG") {
        return Some(PathBuf::from(path));
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    let base = PathBuf::from(home).join(".config").join("kilo");
    for name in ["kilo.jsonc", "kilo.json", "config.jsonc", "config.json"] {
        let path = base.join(name);
        if path.is_file() {
            return Some(path);
        }
    }
    Some(base.join("kilo.jsonc"))
}

pub fn providers(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let Some(root) = root_object(bytes) else {
        return Vec::new();
    };
    let Some((_, value)) = children(bytes, root)
        .into_iter()
        .find(|(key, _)| key == "provider")
    else {
        return Vec::new();
    };
    if bytes.get(value) != Some(&b'{') {
        return Vec::new();
    }
    children(bytes, value)
        .into_iter()
        .map(|(key, _)| key)
        .collect()
}

pub fn add_model(path: &Path, provider: &str, model_id: &str, name: &str) -> Result<(), String> {
    let provider = provider.trim();
    let model_id = model_id.trim();
    if provider.is_empty() {
        return Err("Pick a provider first.".into());
    }
    if model_id.is_empty() {
        return Err("Enter a model id, for example deepseek/deepseek-v4.1.".into());
    }
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    let updated = insert_model(&text, provider, model_id, name.trim()).map_err(|e| {
        format!(
            "{e}

Edit the config manually from Settings."
        )
    })?;
    commit(path, &updated, provider, model_id)
}

pub fn add_provider_model(
    path: &Path,
    provider: &str,
    base_url: &str,
    api_key: &str,
    model_id: &str,
    name: &str,
) -> Result<(), String> {
    let provider = provider.trim();
    let model_id = model_id.trim();
    if provider.is_empty() {
        return Err("Enter a provider name, for example openrouter.".into());
    }
    if model_id.is_empty() {
        return Err("Enter a model id, for example anthropic/claude-sonnet-4.".into());
    }
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    let mut updated = text;
    if !providers(&updated).iter().any(|p| p == provider) {
        if base_url.trim().is_empty() {
            return Err(
                "A new provider needs a base URL, for example https://openrouter.ai/api/v1.".into(),
            );
        }
        updated =
            insert_provider(&updated, provider, base_url.trim(), api_key.trim()).map_err(|e| {
                format!(
                    "{e}

Edit the config manually from Settings."
                )
            })?;
    }
    updated = insert_model(&updated, provider, model_id, name.trim()).map_err(|e| {
        format!(
            "{e}

Edit the config manually from Settings."
        )
    })?;
    commit(path, &updated, provider, model_id)
}

fn commit(path: &Path, updated: &str, provider: &str, model_id: &str) -> Result<(), String> {
    let check = strip_jsonc(updated)
        .and_then(|plain| serde_json::from_str::<serde_json::Value>(&plain).ok())
        .ok_or_else(|| {
            "The edited config would not be valid JSONC, so nothing was written.".to_string()
        })?;
    if check
        .get("provider")
        .and_then(|p| p.get(provider))
        .and_then(|p| p.get("models"))
        .and_then(|m| m.get(model_id))
        .is_none()
    {
        return Err("The edit did not land under provider.models; nothing was written.".into());
    }
    let backup = path.with_extension("jsonc.oxicode.bak");
    std::fs::copy(path, &backup).map_err(|e| format!("Could not back up the config: {e}"))?;
    let tmp = path.with_extension("jsonc.tmp");
    std::fs::write(&tmp, updated).map_err(|e| format!("Could not write the new config: {e}"))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Could not replace the config: {e}")
    })?;
    Ok(())
}

pub fn insert_provider(
    text: &str,
    provider: &str,
    base_url: &str,
    api_key: &str,
) -> Result<String, String> {
    let bytes = text.as_bytes();
    let root = root_object(bytes).ok_or("No top-level object found in the Kilo config.")?;
    let provider_open =
        child_object(bytes, root, "provider").ok_or("The config has no \"provider\" object.")?;
    let close = matching(bytes, provider_open).ok_or("Unbalanced braces in the Kilo config.")?;
    let default_indent = format!(
        "{}  ",
        line_indent(
            bytes,
            key_line_start(bytes, provider_open, "provider").unwrap_or(0)
        )
    );
    let entry_indent = first_child_indent(bytes, provider_open).unwrap_or(default_indent);
    let inner = format!("{entry_indent}  ");
    let mut options = format!(
        "
{inner}\"options\": {{
{inner}  \"baseURL\": \"{}\"",
        escape(base_url)
    );
    if !api_key.is_empty() {
        options.push_str(&format!(
            ",
{inner}  \"apiKey\": \"{}\"",
            escape(api_key)
        ));
    }
    options.push_str(&format!(
        "
{inner}}}"
    ));
    let mut entry = format!(
        "
{entry_indent}\"{}\": {{",
        escape(provider)
    );
    entry.push_str(&options);
    entry.push_str(&format!(
        ",
{inner}\"models\": {{}}
{entry_indent}}},"
    ));

    let mut out = String::with_capacity(text.len() + entry.len());
    out.push_str(&text[..provider_open + 1]);
    let inside_empty = {
        let mut i = provider_open + 1;
        while i < close && (bytes[i] as char).is_whitespace() {
            i += 1;
        }
        i >= close
    };
    out.push_str(&entry);
    if inside_empty {
        out.push('\n');
    }
    out.push_str(&text[provider_open + 1..]);
    Ok(out)
}

pub fn insert_model(
    text: &str,
    provider: &str,
    model_id: &str,
    name: &str,
) -> Result<String, String> {
    let bytes = text.as_bytes();
    let root = root_object(bytes).ok_or("No top-level object found in the Kilo config.")?;
    let provider_open =
        child_object(bytes, root, "provider").ok_or("The config has no \"provider\" object.")?;
    let models_open = child_object(bytes, provider_open, provider)
        .ok_or_else(|| format!("No provider named \"{provider}\" in the Kilo config."))?;
    let target = child_object(bytes, models_open, "models").ok_or_else(|| {
        format!("Provider \"{provider}\" has no \"models\" object. Add one, then retry.")
    })?;
    let close = matching(bytes, target).ok_or("Unbalanced braces in the Kilo config.")?;

    let models_indent = line_indent(
        bytes,
        key_line_start(bytes, models_open, "models").unwrap_or(0),
    );
    let default_indent = format!("{models_indent}  ");
    let entry_indent = first_child_indent(bytes, target).unwrap_or(default_indent);
    let inner = format!("{entry_indent}  ");

    let mut entry = String::new();
    entry.push_str(&format!("\n{entry_indent}\"{}\": {{", escape(model_id)));
    if name.is_empty() {
        entry.push_str(&format!(
            "\n{inner}\"name\": \"{}\"\n{entry_indent}}}",
            escape(model_id)
        ));
    } else {
        entry.push_str(&format!(
            "\n{inner}\"name\": \"{}\"\n{entry_indent}}}",
            escape(name)
        ));
    }

    let mut out = String::with_capacity(text.len() + entry.len() + 1);
    out.push_str(&text[..close]);
    let inside_empty = {
        let mut i = target + 1;
        while i < close && (bytes[i] as char).is_whitespace() {
            i += 1;
        }
        i >= close
    };
    if !inside_empty {
        let trimmed = out.trim_end();
        if !trimmed.ends_with('{') && !trimmed.ends_with(',') {
            out.push(',');
        }
    }
    out.push_str(&entry);
    out.push_str(&text[close..]);
    Ok(out)
}

fn root_object(bytes: &[u8]) -> Option<usize> {
    let i = skip_ws(bytes, 0);
    if bytes.get(i) != Some(&b'{') {
        return None;
    }
    Some(i)
}

fn child_object(bytes: &[u8], parent: usize, key: &str) -> Option<usize> {
    let (_, value) = children(bytes, parent)
        .into_iter()
        .find(|(k, _)| k == key)?;
    (bytes.get(value) == Some(&b'{')).then_some(value)
}

fn key_line_start(bytes: &[u8], _from: usize, _key: &str) -> Option<usize> {
    let mut i = _from;
    while i > 0 && bytes[i - 1] != b'\n' {
        i -= 1;
    }
    Some(i)
}

fn line_indent(bytes: &[u8], start: usize) -> String {
    let mut i = start;
    let mut out = String::new();
    while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

fn first_child_indent(bytes: &[u8], open: usize) -> Option<String> {
    let mut i = skip_ws(bytes, open + 1);
    if bytes.get(i) != Some(&b'"') {
        return None;
    }
    while i > 0 && bytes[i - 1] != b'\n' {
        i -= 1;
    }
    let indent = line_indent(bytes, i);
    if indent.is_empty() {
        None
    } else {
        Some(indent)
    }
}

fn children(bytes: &[u8], open: usize) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    let Some(close) = matching(bytes, open) else {
        return out;
    };
    let mut i = open + 1;
    loop {
        i = skip_ws(bytes, i);
        if i >= close {
            break;
        }
        if bytes[i] == b',' {
            i += 1;
            continue;
        }
        if bytes[i] != b'"' {
            break;
        }
        let Some((key, next)) = read_string(bytes, i) else {
            break;
        };
        let colon = skip_ws(bytes, next);
        if bytes.get(colon) != Some(&b':') {
            break;
        }
        let value = skip_ws(bytes, colon + 1);
        out.push((key, value));
        let Some(next_value) = value_end(bytes, value) else {
            break;
        };
        i = next_value;
    }
    out
}

fn value_end(bytes: &[u8], i: usize) -> Option<usize> {
    match bytes.get(i)? {
        b'{' | b'[' => matching(bytes, i).map(|c| c + 1),
        b'"' => read_string(bytes, i).map(|(_, n)| n),
        _ => {
            let mut j = i;
            while j < bytes.len() {
                match bytes[j] {
                    b',' | b'}' | b']' => break,
                    b'/' if matches!(bytes.get(j + 1), Some(b'/') | Some(b'*')) => break,
                    _ => j += 1,
                }
            }
            Some(j)
        }
    }
}

fn matching(bytes: &[u8], open: usize) -> Option<usize> {
    let (start, end) = match bytes.get(open)? {
        b'{' => (b'{', b'}'),
        b'[' => (b'[', b']'),
        _ => return None,
    };
    let mut depth = 0usize;
    let mut i = open;
    let mut in_string = false;
    while i < bytes.len() {
        let c = bytes[i];
        if in_string {
            if c == b'\\' {
                i += 2;
                continue;
            }
            if c == b'"' {
                in_string = false;
            }
        } else if c == b'"' {
            in_string = true;
        } else if c == b'/' && matches!(bytes.get(i + 1), Some(b'/')) {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        } else if c == b'/' && matches!(bytes.get(i + 1), Some(b'*')) {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i += 1;
        } else if c == start {
            depth += 1;
        } else if c == end {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn read_string(bytes: &[u8], start: usize) -> Option<(String, usize)> {
    let mut i = start + 1;
    let mut out = String::new();
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => {
                let next = *bytes.get(i + 1)?;
                out.push(match next {
                    b'n' => '\n',
                    b't' => '\t',
                    b'r' => '\r',
                    b'"' => '"',
                    b'\\' => '\\',
                    b'/' => '/',
                    other => other as char,
                });
                i += 2;
            }
            b'"' => return Some((out, i + 1)),
            other => {
                out.push(other as char);
                i += 1;
            }
        }
    }
    None
}

fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
    loop {
        while i < bytes.len() && (bytes[i] as char).is_whitespace() {
            i += 1;
        }
        if bytes.get(i) == Some(&b'/') && bytes.get(i + 1) == Some(&b'/') {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if bytes.get(i) == Some(&b'/') && bytes.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        return i;
    }
}

fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

pub fn strip_jsonc(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let mut in_string = false;
    while i < bytes.len() {
        let c = bytes[i];
        if in_string {
            out.push(c as char);
            if c == b'\\' {
                if let Some(&next) = bytes.get(i + 1) {
                    out.push(next as char);
                    i += 2;
                    continue;
                }
            }
            if c == b'"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        match c {
            b'"' => {
                in_string = true;
                out.push('"');
                i += 1;
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(bytes.len());
            }
            _ => {
                out.push(c as char);
                i += 1;
            }
        }
    }
    let mut cleaned = String::with_capacity(out.len());
    let mut chars = out.chars().peekable();
    while let Some(c) = chars.next() {
        if c == ',' {
            let mut look = chars.clone();
            while let Some(&n) = look.peek() {
                if n.is_whitespace() {
                    look.next();
                } else {
                    break;
                }
            }
            if matches!(look.peek(), Some('}') | Some(']')) {
                continue;
            }
        }
        cleaned.push(c);
    }
    Some(cleaned)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
  // my providers
  "provider": {
    "sandbase": {
      "options": { "apiKey": "x", "baseURL": "https://api.sandbase.ai/v1" },
      "models": {
        "deepseek/flash:free": { "name": "Flash Free" }
      }
    }
  }
}"#;

    #[test]
    fn inserts_into_existing_models() {
        let out = insert_model(SAMPLE, "sandbase", "deepseek/pro", "DeepSeek Pro").unwrap();
        let plain = strip_jsonc(&out).unwrap();
        let value: serde_json::Value = serde_json::from_str(&plain).unwrap();
        assert_eq!(
            value["provider"]["sandbase"]["models"]["deepseek/pro"]["name"],
            "DeepSeek Pro"
        );
        assert!(out.contains("// my providers"));
    }

    #[test]
    fn inserts_into_empty_models() {
        let text = r#"{ "provider": { "acme": { "models": { } } } }"#;
        let out = insert_model(text, "acme", "acme/one", "").unwrap();
        let plain = strip_jsonc(&out).unwrap();
        let value: serde_json::Value = serde_json::from_str(&plain).unwrap();
        assert!(value["provider"]["acme"]["models"]["acme/one"].is_object());
    }

    #[test]
    fn creates_provider_with_connection() {
        let out = insert_provider(SAMPLE, "acme", "https://acme.test/v1", "secret").unwrap();
        let plain = strip_jsonc(&out).unwrap();
        let value: serde_json::Value = serde_json::from_str(&plain).unwrap();
        assert_eq!(
            value["provider"]["acme"]["options"]["baseURL"],
            "https://acme.test/v1"
        );
        assert_eq!(value["provider"]["acme"]["options"]["apiKey"], "secret");
        assert!(value["provider"]["acme"]["models"].is_object());
        assert!(out.contains("// my providers"));
    }

    #[test]
    fn lists_providers() {
        assert_eq!(providers(SAMPLE), vec!["sandbase".to_string()]);
    }

    #[test]
    fn missing_provider_errors() {
        assert!(insert_model(SAMPLE, "nope", "a/b", "").is_err());
    }
}
