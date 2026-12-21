//! Session changes: derived from the file-editing tool parts, rendered as the
//! `CHANGES` section with per-file Keep / Reject (Barang's `changes-sec`).

use super::style::{count_badge, icon_button, section_label, small_button};
use super::{AgentAction, AgentUi};
use crate::agent::types::Message;
use crate::icons::Icon;
use crate::theme::Theme;
use egui::{Color32, CornerRadius, Sense, Ui};
use std::path::{Path, PathBuf};

const FILE_TOOLS: [&str; 8] = [
    "edit",
    "write",
    "patch",
    "multiedit",
    "apply_patch",
    "applypatch",
    "str_replace",
    "create",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ChangeState {
    Applied,
    Running,
    Failed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    Edit,
    Write,
}

#[derive(Clone)]
pub struct ChangeEntry {
    pub path: String,
    pub name: String,
    pub ext: String,
    pub letter: char,
    pub added: usize,
    pub removed: usize,
    pub state: ChangeState,
    pub kind: ChangeKind,
    pub old: Option<String>,
    pub new: Option<String>,
    pub content: Option<String>,
    pub fp: String,
}

impl ChangeEntry {
    pub fn state_text(&self) -> &'static str {
        match self.state {
            ChangeState::Applied => "Applied",
            ChangeState::Running => "Running",
            ChangeState::Failed => "Failed",
        }
    }
}

fn ext_badge_text(name: &str) -> String {
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "" => "TXT".to_string(),
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "json" | "md" | "css" | "scss" | "html"
        | "py" | "rs" | "go" | "java" | "sh" | "yml" | "yaml" | "toml" => ext.to_uppercase(),
        other => other.chars().take(4).collect::<String>().to_uppercase(),
    }
}

fn count_lines(s: &str) -> usize {
    if s.is_empty() {
        0
    } else {
        s.lines().count().max(1)
    }
}

fn diff_stats(diff: &str) -> (usize, usize) {
    let mut added = 0;
    let mut removed = 0;
    for line in diff.lines() {
        if line.starts_with("+++") || line.starts_with("---") {
            continue;
        }
        if line.starts_with('+') {
            added += 1;
        } else if line.starts_with('-') {
            removed += 1;
        }
    }
    (added, removed)
}

fn field<'a>(input: &'a serde_json::Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|k| input.get(*k).and_then(|v| v.as_str()))
        .filter(|s| !s.trim().is_empty())
}

/// Every file the session touched, one row per path, stats merged.
pub fn derive_changes(messages: &[Message]) -> Vec<ChangeEntry> {
    let mut order: Vec<String> = Vec::new();
    let mut by_path: std::collections::HashMap<String, ChangeEntry> =
        std::collections::HashMap::new();
    for msg in messages {
        for part in &msg.parts {
            let Some(tool) = part.tool.as_deref() else {
                continue;
            };
            if !FILE_TOOLS.contains(&tool.to_lowercase().as_str()) {
                continue;
            }
            let Some(state) = part.state.as_ref() else {
                continue;
            };
            let input = &state.input;
            let Some(raw_path) = field(input, &["filePath", "path", "file", "filename"]) else {
                continue;
            };
            let path = raw_path.trim().to_string();
            let name = path
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(path.as_str())
                .to_string();
            let old = field(input, &["oldString", "old_string", "old"]).map(str::to_string);
            let new = field(input, &["newString", "new_string", "new"]).map(str::to_string);
            let content = field(input, &["content"]).map(str::to_string);
            let mut added = 0;
            let mut removed = 0;
            let meta_diff = state
                .metadata
                .get("diff")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if !meta_diff.is_empty() {
                (added, removed) = diff_stats(meta_diff);
            }
            if added == 0 && removed == 0 {
                if let Some(new) = new.as_deref() {
                    added = count_lines(new);
                }
                if let Some(old) = old.as_deref() {
                    removed = count_lines(old);
                }
                if new.is_none() && old.is_none() {
                    if let Some(content) = content.as_deref() {
                        added = count_lines(content);
                    }
                }
            }
            let status = state.status.to_lowercase();
            let entry_state = if status.contains("error") || status.contains("fail") {
                ChangeState::Failed
            } else if status.contains("run")
                || status.contains("pending")
                || status.contains("start")
            {
                ChangeState::Running
            } else {
                ChangeState::Applied
            };
            let kind = if tool.eq_ignore_ascii_case("write")
                || tool.eq_ignore_ascii_case("create")
                || (old.is_none() && content.is_some())
            {
                ChangeKind::Write
            } else {
                ChangeKind::Edit
            };
            let key = path.to_lowercase();
            let fp = format!(
                "{}|{}|{}|{}|{}|{}",
                path,
                added,
                removed,
                entry_state as u8,
                new.as_deref().map(str::len).unwrap_or(0),
                content.as_deref().map(str::len).unwrap_or(0),
            );
            match by_path.get_mut(&key) {
                Some(prev) => {
                    prev.added += added;
                    prev.removed += removed;
                    prev.state = entry_state;
                    prev.kind = kind;
                    prev.old = old.or(prev.old.take());
                    prev.new = new.or(prev.new.take());
                    prev.content = content.or(prev.content.take());
                    prev.fp = fp;
                }
                None => {
                    order.push(key.clone());
                    by_path.insert(
                        key,
                        ChangeEntry {
                            letter: if kind == ChangeKind::Write { 'A' } else { 'M' },
                            ext: ext_badge_text(&name),
                            path: path.clone(),
                            name,
                            added,
                            removed,
                            state: entry_state,
                            kind,
                            old,
                            new,
                            content,
                            fp,
                        },
                    );
                }
            }
        }
    }
    order
        .into_iter()
        .filter_map(|k| by_path.remove(&k))
        .collect()
}

pub fn review_key(session: &str, entry: &ChangeEntry) -> String {
    format!("{session}|{}|{}", entry.path, entry.fp)
}

/// Undo one applied edit by putting the replaced text back. Created files are
/// never deleted for you — that is reported instead of guessed at.
pub fn revert(entry: &ChangeEntry, root: Option<&Path>) -> Result<String, String> {
    let raw = PathBuf::from(&entry.path);
    let path = if raw.is_absolute() {
        raw
    } else if let Some(root) = root {
        root.join(raw)
    } else {
        raw
    };
    match entry.kind {
        ChangeKind::Write => Err(format!(
            "{} was created by the agent — kept on disk, remove it yourself if unwanted.",
            entry.name
        )),
        ChangeKind::Edit => {
            let text = std::fs::read_to_string(&path)
                .map_err(|e| format!("Cannot read {}: {e}", entry.name))?;
            let new = entry.new.as_deref().unwrap_or("");
            let old = entry.old.as_deref().unwrap_or("");
            let Some(pos) = text.rfind(new) else {
                return Err(format!(
                    "{} changed since that edit — revert skipped.",
                    entry.name
                ));
            };
            let mut next = String::with_capacity(text.len());
            next.push_str(&text[..pos]);
            next.push_str(old);
            next.push_str(&text[pos + new.len()..]);
            std::fs::write(&path, next).map_err(|e| format!("Cannot write {}: {e}", entry.name))?;
            Ok(format!("Reverted {}", entry.name))
        }
    }
}

/// The `CHANGES` block under the transcript. Returns rows kept/rejected.
pub fn section(
    ui: &mut Ui,
    changes: &[ChangeEntry],
    state: &mut AgentUi,
    session: &str,
    theme: &Theme,
    actions: &mut Vec<AgentAction>,
) {
    if changes.is_empty() {
        return;
    }
    let pending: Vec<&ChangeEntry> = changes
        .iter()
        .filter(|c| !state.reviewed.contains(&review_key(session, c)))
        .collect();
    ui.add_space(10.0);
    hline(ui, theme);
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 7.0;
        let chev = if state.changes_open {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        };
        if icon_button(ui, chev, 18.0, "Collapse changed files", theme).clicked() {
            state.changes_open = !state.changes_open;
        }
        section_label(ui, "Changes", theme);
        count_badge(ui, pending.len(), theme);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if small_button(ui, "Reject all", theme, !pending.is_empty()).clicked() {
                actions.push(AgentAction::RejectAllChanges);
            }
            if small_button(ui, "Keep all", theme, !pending.is_empty()).clicked() {
                actions.push(AgentAction::KeepAllChanges);
            }
            if icon_button(ui, Icon::Refresh, 22.0, "Refresh changed files", theme).clicked() {
                actions.push(AgentAction::Refresh);
            }
        });
    });
    if !state.changes_open {
        // Keep the block from crowding the composer when it is folded away.
        ui.add_space(10.0);
        return;
    }
    ui.add_space(6.0);
    egui::ScrollArea::vertical()
        .id_salt("changes-list")
        .max_height(190.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 3.0;
            for change in changes {
                row(ui, change, state, session, theme, actions);
            }
        });
    ui.add_space(4.0);
}

fn hline(ui: &mut Ui, theme: &Theme) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, theme.border);
}

fn row(
    ui: &mut Ui,
    change: &ChangeEntry,
    state: &mut AgentUi,
    session: &str,
    theme: &Theme,
    actions: &mut Vec<AgentAction>,
) {
    let key = review_key(session, change);
    let reviewed = state.reviewed.contains(&key);
    let alpha = if reviewed { 0.55 } else { 1.0 };
    let fade = |c: Color32| -> Color32 {
        Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (c.a() as f32 * alpha) as u8)
    };
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 27.0), Sense::click());
    if resp.hovered() && !reviewed {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(7), super::style::hover_fill());
    }
    let mut x = rect.left() + 6.0;
    let icon = match change.letter {
        'A' => Icon::Plus,
        _ => Icon::Pencil,
    };
    let icon_color = fade(match change.state {
        ChangeState::Failed => theme.red,
        ChangeState::Running => theme.yellow,
        ChangeState::Applied => {
            if change.letter == 'A' {
                theme.green
            } else {
                theme.yellow
            }
        }
    });
    crate::icons::paint(
        ui.painter(),
        egui::Rect::from_min_size(
            egui::pos2(x, rect.center().y - 6.5),
            egui::Vec2::splat(13.0),
        ),
        icon,
        icon_color,
        1.1,
    );
    x += 19.0;
    let action_w = if reviewed { 22.0 } else { 46.0 };
    let right = rect.right() - action_w - 6.0;
    let add_g = ui.painter().layout_no_wrap(
        format!("+{}", change.added),
        crate::theme::mono_font(11.0),
        fade(theme.green),
    );
    let del_g = ui.painter().layout_no_wrap(
        format!("−{}", change.removed),
        crate::theme::mono_font(11.0),
        fade(theme.red),
    );
    let del_x = right - del_g.size().x;
    let add_x = del_x - 6.0 - add_g.size().x;
    ui.painter().galley(
        egui::pos2(add_x, rect.center().y - 8.0),
        add_g,
        fade(theme.green),
    );
    ui.painter().galley(
        egui::pos2(del_x, rect.center().y - 8.0),
        del_g,
        fade(theme.red),
    );
    let path_w = (add_x - x - 8.0).max(40.0);
    ui.painter().text(
        egui::pos2(x, rect.center().y),
        egui::Align2::LEFT_CENTER,
        crate::design::ellipsize(&change.path, path_w, 7.4),
        crate::theme::mono_font(11.5),
        fade(theme.text_dim),
    );

    if reviewed {
        crate::icons::paint(
            ui.painter(),
            egui::Rect::from_center_size(
                egui::pos2(rect.right() - 14.0, rect.center().y),
                egui::Vec2::splat(12.0),
            ),
            Icon::Check,
            fade(theme.green),
            1.1,
        );
    } else {
        // Keep / Reject targets at the right edge.
        let keep = egui::Rect::from_center_size(
            egui::pos2(rect.right() - 15.0, rect.center().y),
            egui::Vec2::splat(20.0),
        );
        let reject = egui::Rect::from_center_size(
            egui::pos2(rect.right() - 38.0, rect.center().y),
            egui::Vec2::splat(20.0),
        );
        for (r, ic, tip, color) in [
            (keep, Icon::Check, "Keep this file's changes", theme.green),
            (reject, Icon::Close, "Reject — restore the file", theme.red),
        ] {
            let id = ui.scope_id().with(("change-btn", tip, &change.path));
            let hit = ui.interact(r, id, Sense::click());
            if hit.hovered() {
                ui.painter()
                    .rect_filled(r, CornerRadius::same(5), super::style::hover_fill());
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            crate::icons::paint(
                ui.painter(),
                egui::Rect::from_center_size(r.center(), egui::Vec2::splat(11.0)),
                ic,
                if hit.hovered() {
                    color
                } else {
                    fade(theme.text_faint)
                },
                1.2,
            );
            if hit.clicked() {
                let action = if matches!(ic, Icon::Check) {
                    AgentAction::KeepChange {
                        path: change.path.clone(),
                        fp: change.fp.clone(),
                    }
                } else {
                    AgentAction::RejectChange {
                        path: change.path.clone(),
                        fp: change.fp.clone(),
                    }
                };
                actions.push(action);
            }
            let _ = (tip, color);
        }
    }
    if resp.clicked() && !reviewed {
        actions.push(AgentAction::OpenFile(change.path.clone()));
    }
}
