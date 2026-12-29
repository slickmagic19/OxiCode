//! Where the running Kilo kernel listens, shared between the agent worker and
//! one-shot helpers (inline AI edit, commit/PR assistant) so they reuse the
//! worker's server and sign-in instead of starting a second one.

use serde_json::Value;
use std::sync::{Mutex, OnceLock};

fn kernel_slot() -> &'static Mutex<Option<String>> {
    static SLOT: OnceLock<Mutex<Option<String>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

pub fn set_kilo_base(base: Option<String>) {
    if let Ok(mut slot) = kernel_slot().lock() {
        *slot = base;
    }
}

pub fn kilo_base() -> Option<String> {
    if let Ok(env) = std::env::var("OXICODE_KILO_URL") {
        if !env.trim().is_empty() {
            return Some(env.trim().trim_end_matches('/').to_string());
        }
    }
    kernel_slot()
        .lock()
        .ok()
        .and_then(|slot| slot.clone())
        .filter(|b| !b.trim().is_empty())
}

/// The assistant text in a `/session/:id/message` reply, skipping synthetic
/// parts the kernel adds on its own.
pub fn extract_reply_text(reply: &Value) -> String {
    let parts = reply
        .get("parts")
        .and_then(|p| p.as_array())
        .cloned()
        .unwrap_or_default();
    let mut out = String::new();
    for part in parts {
        let kind = part.get("type").and_then(|v| v.as_str()).unwrap_or("text");
        if kind != "text" {
            continue;
        }
        if part
            .get("synthetic")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            continue;
        }
        if let Some(text) = part.get("text").and_then(|v| v.as_str()) {
            out.push_str(text);
        }
    }
    if out.is_empty() {
        if let Some(text) = reply.get("text").and_then(|v| v.as_str()) {
            return text.to_string();
        }
    }
    out
}
