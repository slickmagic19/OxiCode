//! The transcript: Qoder-style turns — the user prompt as a brand-tinted card,
//! the answer as plain prose, and tool activity folded into one
//! "Worked on N actions" line plus file cards (Barang `ui/chat.ts`).

use super::style::{action_row, bubble_fill, bubble_stroke, ext_badge, hover_fill, MSG_GAP};
use super::{AgentAction, AgentData, AgentUi, Attachment};
use crate::agent::types::{Message, Part, RunStatus};
use crate::icons::{self, Icon};
use crate::theme::Theme;
use egui::{Color32, CornerRadius, Margin, Sense, Stroke, Ui};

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
/// From this many steps on, a run folds into "Worked on N actions".
const WORKED_ON_MIN: usize = 8;
/// From this many edited files on, the run folds into "N Files Changed".
const FILE_BATCH_MIN: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Bucket {
    File,
    Terminal,
    Search,
    Edit,
    Other,
}

fn tool_name(part: &Part) -> String {
    part.tool
        .as_deref()
        .unwrap_or("")
        .trim()
        .split('.')
        .next_back()
        .unwrap_or("")
        .to_lowercase()
}

fn bucket(part: &Part) -> Bucket {
    match tool_name(part).as_str() {
        "read" | "readfile" | "list" | "ls" | "glob" | "find" | "view" => Bucket::File,
        "bash" | "shell" | "exec" | "terminal" | "command" => Bucket::Terminal,
        "grep" | "search" | "websearch" | "webfetch" | "fetch" => Bucket::Search,
        "edit" | "write" | "patch" | "multiedit" | "apply_patch" => Bucket::Edit,
        _ => Bucket::Other,
    }
}

fn is_reasoning(part: &Part) -> bool {
    let k = part.kind.to_lowercase();
    k.contains("reason") || k.contains("think")
}

fn is_step(part: &Part) -> bool {
    if is_fileop(part) {
        return false;
    }
    let k = part.kind.to_lowercase();
    if k.is_empty() || k == "text" || k == "file" || k.contains("permission") {
        return false;
    }
    // Pure run markers (step-start / step-finish) carry no content — Qoder
    // hides them and shows only the meaningful steps between.
    if k.starts_with("step-") || k.starts_with("step_") || k == "step" {
        return false;
    }
    !k.contains("reason") && !k.contains("think")
}

fn is_fileop(part: &Part) -> bool {
    FILE_TOOLS.contains(&tool_name(part).as_str())
}

fn tool_label(tool: &str) -> String {
    match tool {
        "bash" | "shell" | "terminal" | "exec" => "Run command",
        "read" | "cat" => "Read file",
        "write" => "Write file",
        "edit" | "multiedit" => "Edit file",
        "patch" | "apply_patch" => "Apply patch",
        "grep" => "Search code",
        "glob" => "Find files",
        "list" | "ls" => "List files",
        "webfetch" => "Fetch page",
        "websearch" => "Search web",
        "todowrite" => "Update todos",
        "todoread" => "Read todos",
        "task" => "Delegate task",
        _ => "",
    }
    .to_string()
}

fn tail_path(path: &str) -> String {
    let parts: Vec<&str> = path.split(['/', '\\']).filter(|s| !s.is_empty()).collect();
    if parts.len() > 2 {
        format!("…/{}", parts[parts.len() - 2..].join("/"))
    } else {
        parts.join("/")
    }
}

fn step_detail(part: &Part) -> String {
    let Some(state) = part.state.as_ref() else {
        return String::new();
    };
    let input = &state.input;
    let pick = |keys: &[&str]| -> Option<&str> {
        keys.iter()
            .find_map(|k| input.get(*k).and_then(|v| v.as_str()))
            .filter(|s| !s.trim().is_empty())
    };
    if let Some(p) = pick(&["filePath", "path", "file", "filename"]) {
        return tail_path(p);
    }
    if let Some(cmd) = pick(&["command", "cmd", "script"]) {
        return cmd.lines().next().unwrap_or("").chars().take(80).collect();
    }
    if let Some(pat) = pick(&["pattern", "query"]) {
        return pat.chars().take(60).collect();
    }
    if let Some(url) = pick(&["url"]) {
        return url.chars().take(60).collect();
    }
    state.title.clone().unwrap_or_default()
}

fn status_failed(part: &Part) -> bool {
    part.state
        .as_ref()
        .map(|s| {
            let st = s.status.to_lowercase();
            st.contains("error") || st.contains("fail")
        })
        .unwrap_or(false)
}

fn status_running(part: &Part) -> bool {
    part.state
        .as_ref()
        .map(|s| {
            let st = s.status.to_lowercase();
            st.contains("run") || st.contains("progress") || st.contains("pending")
        })
        .unwrap_or(false)
}

enum Group<'a> {
    Prose(Vec<&'a Part>),
    Steps(Vec<&'a Part>),
    Files(Vec<&'a Part>),
    Media(&'a Part),
}

fn group_parts(parts: &[Part]) -> Vec<Group<'_>> {
    let mut out: Vec<Group> = Vec::new();
    for part in parts {
        if is_step(part) || is_reasoning(part) {
            match out.last_mut() {
                Some(Group::Steps(list)) => list.push(part),
                _ => out.push(Group::Steps(vec![part])),
            }
        } else if is_fileop(part) {
            match out.last_mut() {
                Some(Group::Files(list)) => list.push(part),
                _ => out.push(Group::Files(vec![part])),
            }
        } else if part.kind.eq_ignore_ascii_case("file") {
            out.push(Group::Media(part));
        } else {
            match out.last_mut() {
                Some(Group::Prose(list)) => list.push(part),
                _ => out.push(Group::Prose(vec![part])),
            }
        }
    }
    out
}

struct RunPlan<'a> {
    steps: Vec<&'a Part>, // every step of the assistant run, in order
    files: Vec<&'a Part>, // every edited-file part of the run
    first_step_msg: Option<usize>,
    last_fileop_msg: Option<usize>,
}

/// One plan per message index, describing the assistant run it belongs to.
fn plan_runs(messages: &[Message]) -> Vec<Option<RunPlan<'_>>> {
    let mut plans: Vec<Option<RunPlan<'_>>> = (0..messages.len()).map(|_| None).collect();
    let mut i = 0;
    while i < messages.len() {
        let role = messages[i].is_assistant();
        let mut end = i;
        while end < messages.len() && messages[end].is_assistant() == role {
            end += 1;
        }
        if role {
            let mut steps: Vec<&Part> = Vec::new();
            let mut files: Vec<&Part> = Vec::new();
            let mut first_step_msg = None;
            let mut last_fileop_msg = None;
            for (idx, msg) in messages.iter().enumerate().take(end).skip(i) {
                for part in &msg.parts {
                    if is_step(part) || is_reasoning(part) {
                        if first_step_msg.is_none() {
                            first_step_msg = Some(idx);
                        }
                        steps.push(part);
                    } else if is_fileop(part) {
                        last_fileop_msg = Some(idx);
                        files.push(part);
                    }
                }
            }
            for (idx, _) in (i..end).map(|idx| (idx, ())) {
                plans[idx] = Some(RunPlan {
                    steps: steps.clone(),
                    files: files.clone(),
                    first_step_msg,
                    last_fileop_msg,
                });
            }
        }
        i = end;
    }
    plans
}

fn bucket_icon(bucket: Bucket) -> Icon {
    match bucket {
        Bucket::File => Icon::File,
        Bucket::Terminal => Icon::Prompt,
        Bucket::Search => Icon::Search,
        Bucket::Edit => Icon::Pencil,
        Bucket::Other => Icon::Compass,
    }
}

pub fn body(
    ui: &mut Ui,
    data: &AgentData,
    state: &mut AgentUi,
    theme: &Theme,
    width: f32,
    actions: &mut Vec<AgentAction>,
) {
    if data.messages.is_empty() && data.messages_loading {
        loading_state(ui, data, theme, width);
        return;
    }
    if data.messages.is_empty() && data.ready() {
        empty_state(ui, state, theme, width, actions);
        if let Some(message) = &data.run_error {
            run_error_card(ui, message, theme, width, actions);
        }
        return;
    }
    let plans = plan_runs(&data.messages);
    let total = data.messages.len();
    let last_user = data
        .messages
        .iter()
        .rposition(|m| m.is_user())
        .unwrap_or(usize::MAX);
    // The transcript owns its vertical rhythm: no inherited item spacing, so
    // a strip sits right under its card and turns breathe by exactly MSG_GAP.
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut prev_visible = false;
    for (idx, msg) in data.messages.iter().enumerate() {
        let plan = plans.get(idx).and_then(|p| p.as_ref());
        let visible = if msg.is_user() {
            true
        } else if msg.is_assistant() {
            turn_visible(msg, plan, idx)
        } else {
            false
        };
        if visible && prev_visible {
            // Turns already breathe through their own padding; the transcript
            // only tops that up to the reference 24 px rhythm. Messages that
            // paint nothing (the folded tail of a run) must not each add a gap,
            // or a folded "Worked on N actions" row ends up floating far above
            // the answer with a band of dead space under it.
            ui.add_space(MSG_GAP);
        }
        if msg.is_user() {
            let card = user_turn(ui, msg, idx, idx == last_user, state, theme, width, actions);
            state.msg_geo.push(super::MsgGeo {
                idx,
                top: card.top(),
                bottom: card.bottom(),
            });
        } else if msg.is_assistant() {
            let head = data.messages[..idx]
                .iter()
                .rev()
                .find(|m| m.is_user())
                .map(|m| crate::checkpoints::prompt_head(&m.plain_text()))
                .unwrap_or_default();
            assistant_turn(
                ui,
                msg,
                idx,
                &plans,
                &head,
                data.run == RunStatus::Idle,
                state,
                theme,
                width,
                actions,
            );
        }
        if visible {
            prev_visible = true;
        }
        if total == 0 {
            break;
        }
    }
    if data.run != RunStatus::Idle {
        working_row(ui, data, theme, width);
    }
    if let Some(message) = &data.run_error {
        run_error_card(ui, message, theme, width, actions);
    }
}

/// A run that finished without output, even after its automatic retry: a
/// persistent card in the transcript with the reason and a working Retry.
fn run_error_card(
    ui: &mut Ui,
    message: &str,
    theme: &Theme,
    width: f32,
    actions: &mut Vec<AgentAction>,
) {
    ui.add_space(12.0);
    let inner = (width - 24.0).max(60.0);
    egui::Frame::new()
        .fill(Color32::from_rgba_unmultiplied(0xf7, 0x76, 0x8e, 16))
        .stroke(Stroke::new(
            1.0,
            Color32::from_rgba_unmultiplied(0xf7, 0x76, 0x8e, 90),
        ))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(inner);
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                icons::show(ui, Icon::Warning, 14.0, theme.red);
                ui.label(
                    egui::RichText::new("The agent finished without producing any output")
                        .font(crate::theme::ui_medium(12.5))
                        .color(theme.red),
                );
            });
            ui.add(
                egui::Label::new(
                    egui::RichText::new(message)
                        .size(12.0)
                        .color(theme.text_dim),
                )
                .wrap_mode(egui::TextWrapMode::Wrap),
            );
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if super::style::small_button(ui, "Retry", theme, true).clicked() {
                    actions.push(AgentAction::RetryLast);
                }
                if super::style::small_button(ui, "Settings", theme, true).clicked() {
                    actions.push(AgentAction::OpenSettings);
                }
                if super::style::small_button(ui, "Dismiss", theme, true).clicked() {
                    actions.push(AgentAction::ClearError);
                }
            });
        });
}

/// The transcript before a folder's conversation arrives: the shape of a turn
/// pair in bones, with a highlight sweeping through them.
fn loading_state(ui: &mut Ui, data: &AgentData, theme: &Theme, width: f32) {
    let time = ui.input(|i| i.time);
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.add_space(18.0);
    let label = if data.sessions_loading {
        "Loading conversations…"
    } else {
        "Loading conversation…"
    };
    ui.horizontal(|ui| {
        ui.add_space(2.0);
        ui.label(egui::RichText::new(label).size(11.5).color(theme.text_dim));
    });
    ui.add_space(14.0);
    let bones: [(f32, f32, f32); 5] = [
        (0.34, 34.0, 9.0),
        (0.86, 13.0, 7.0),
        (0.66, 13.0, 7.0),
        (0.78, 13.0, 7.0),
        (0.48, 13.0, 7.0),
    ];
    for (i, (frac, h, radius)) in bones.iter().enumerate() {
        let w = width * frac;
        let (rect, _) = ui.allocate_exact_size(egui::vec2(w.min(width), *h), Sense::hover());
        super::style::shimmer(ui, rect, *radius, theme, time + i as f64 * 0.22);
        ui.add_space(if i == 0 { 16.0 } else { 8.0 });
    }
    ui.ctx().request_repaint();
}

/// What the agent is doing right now, in the fewest words that fit.
fn activity(data: &AgentData) -> String {
    if let Some(msg) = data.messages.last() {
        for part in msg.parts.iter().rev() {
            if status_running(part) {
                let tool = tool_name(part);
                let label = tool_label(&tool);
                let detail = step_detail(part);
                let base = if !label.is_empty() {
                    label
                } else {
                    crate::ui::agent_panel::upper_first(&tool)
                };
                return if detail.is_empty() {
                    base
                } else {
                    format!("{base} · {detail}")
                };
            }
        }
    }
    match data.run {
        RunStatus::Retry => "Retrying the last request".to_string(),
        _ => "Thinking".to_string(),
    }
}

/// The live line under the transcript: a turning arc, the current step, and an
/// ellipsis that keeps ticking, so a long tool call never looks stuck.
fn working_row(ui: &mut Ui, data: &AgentData, theme: &Theme, width: f32) {
    let label = activity(data);
    ui.add_space(12.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 22.0), Sense::hover());
    let now = ui.input(|i| i.time) as f32;
    let center = egui::pos2(rect.left() + 7.0, rect.center().y);

    // Arc spinner: a quarter turn of accent sweeping the ring.
    let radius = 5.5;
    ui.painter()
        .circle_stroke(center, radius, Stroke::new(1.0, theme.border_strong));
    let steps = 10;
    let phase = (now * 2.4) % std::f32::consts::TAU;
    let mut last: Option<egui::Pos2> = None;
    for i in 0..=steps {
        let angle = phase + (i as f32 / steps as f32) * std::f32::consts::FRAC_PI_2;
        let point = center + egui::vec2(angle.cos(), angle.sin()) * radius;
        if let Some(prev) = last {
            ui.painter()
                .line_segment([prev, point], Stroke::new(1.6, theme.accent));
        }
        last = Some(point);
    }

    let dots = ((now * 2.2) as usize % 4) + 1;
    let text = format!("{label}{}", ".".repeat(dots.min(3)));
    let pulse = 0.78 + 0.22 * ((now * 2.0).sin() * 0.5 + 0.5);
    let font = crate::theme::ui_font(11.5);
    let shown = ellipsize_measured(ui, &text, font.clone(), width - 26.0);
    ui.painter().text(
        egui::pos2(center.x + 14.0, center.y),
        egui::Align2::LEFT_CENTER,
        shown,
        font,
        theme.text_dim.gamma_multiply(pulse),
    );
    ui.ctx().request_repaint();
}

/// A new conversation: the OxiCode mark, one line of orientation, and a few
/// things to ask. Each suggestion sends straight away so the first turn starts
/// on one click.
fn empty_state(
    ui: &mut Ui,
    state: &mut AgentUi,
    theme: &Theme,
    width: f32,
    actions: &mut Vec<AgentAction>,
) {
    let top = 28.0;
    ui.add_space(top);
    ui.vertical_centered(|ui| {
        let (mark, _) = ui.allocate_exact_size(egui::Vec2::splat(46.0), Sense::hover());
        crate::brand::draw(
            ui.painter(),
            egui::Rect::from_center_size(mark.center(), egui::Vec2::splat(44.0)),
            theme.text,
        );

        ui.add_space(12.0);
        ui.label(
            egui::RichText::new("Ask OxiCode about this workspace")
                .font(crate::theme::ui_medium(13.0))
                .color(theme.text),
        );
        ui.add_space(3.0);
        ui.add(
            egui::Label::new(
                egui::RichText::new("OxiCode reads files, runs commands and edits code locally.")
                    .size(11.0)
                    .color(theme.text_faint),
            )
            .wrap_mode(egui::TextWrapMode::Wrap),
        );
    });

    ui.add_space(18.0);
    let inner = (width - 12.0).max(120.0);
    let suggestions = [
        "Explain this codebase",
        "Find and fix a bug",
        "Write tests for the open file",
        "Add a feature",
    ];
    ui.horizontal(|ui| {
        ui.add_space(6.0);
        ui.vertical(|ui| {
            ui.set_width(inner);
            for text in suggestions {
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(inner, 30.0), Sense::click());
                let resp = crate::ui::pointer(resp);
                let hot = resp.hovered();
                ui.painter().rect_filled(
                    rect,
                    CornerRadius::same(crate::theme::space::RADIUS_S),
                    if hot { theme.surface_hi } else { theme.surface },
                );
                ui.painter().rect_stroke(
                    rect,
                    CornerRadius::same(crate::theme::space::RADIUS_S),
                    Stroke::new(
                        1.0,
                        if hot {
                            theme.border_strong
                        } else {
                            theme.border
                        },
                    ),
                    egui::StrokeKind::Inside,
                );
                ui.painter().text(
                    egui::pos2(rect.left() + 11.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    text,
                    crate::theme::ui_font(11.5),
                    if hot { theme.text } else { theme.text_dim },
                );
                ui.painter().text(
                    egui::pos2(rect.right() - 10.0, rect.center().y),
                    egui::Align2::RIGHT_CENTER,
                    "↵",
                    crate::theme::ui_font(11.0),
                    theme.text_disabled,
                );
                if resp.clicked() {
                    state.composer = text.to_string();
                    state.focus_composer = false;
                    actions.push(AgentAction::Send);
                }
                ui.add_space(6.0);
            }
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn user_turn(
    ui: &mut Ui,
    msg: &Message,
    idx: usize,
    is_last_user: bool,
    state: &mut AgentUi,
    theme: &Theme,
    width: f32,
    actions: &mut Vec<AgentAction>,
) -> egui::Rect {
    let (text, attached) = split_attachments(msg, state);
    let key = message_key(msg, idx);
    // A prompt card breathes on all four sides: the text never touches the
    // stroke, and the top and bottom margins match so one line sits optically
    // centred instead of riding high in the box.
    const PAD_X: i8 = 14;
    const PAD_Y: i8 = 12;
    let text_w = width - (PAD_X as f32) * 2.0;
    let card = egui::Frame::new()
        .fill(bubble_fill(theme))
        .stroke(Stroke::new(1.0, bubble_stroke(theme)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin {
            left: PAD_X,
            right: PAD_X,
            top: PAD_Y,
            bottom: PAD_Y,
        })
        .show(ui, |ui| {
            ui.set_width(text_w.max(40.0));
            if !attached.is_empty() {
                for a in &attached {
                    attachment_view(ui, a, state, theme, text_w);
                    ui.add_space(6.0);
                }
            }
            if !text.trim().is_empty() {
                if let Some(target) = crate::ui::markdown::render(ui, &text, theme, 13.0, text_w) {
                    actions.push(AgentAction::OpenLink(target));
                }
            }
        })
        .response
        .rect;
    flash_card(ui, card, idx, state, theme);

    // Under-turn strip: copy, then retry for the newest prompt. It hangs a
    // comfortable distance under the card so the icons read as secondary.
    ui.add_space(6.0);
    let mut icons: Vec<(Icon, &str)> = vec![(Icon::Copy, "Copy prompt")];
    if is_last_user {
        icons.push((Icon::Undo, "Retry this prompt"));
    }
    if let Some(clicked) = action_row(ui, theme, &icons) {
        if clicked == 0 {
            ui.ctx().copy_text(text.clone());
        } else {
            actions.push(AgentAction::EditPrompt(idx));
        }
    }
    let _ = key;
    card
}

/// A card that was just scrolled back to wears a fading brand ring, so the eye
/// finds it after a pin-bar jump.
fn flash_card(ui: &mut Ui, card: egui::Rect, idx: usize, state: &mut AgentUi, theme: &Theme) {
    let Some((flash_idx, until)) = state.flash else {
        return;
    };
    if flash_idx != idx {
        return;
    }
    let now = ui.input(|i| i.time);
    if now >= until {
        state.flash = None;
        return;
    }
    let fade = ((until - now) / 1.1).clamp(0.0, 1.0);
    let a = theme.accent;
    let stroke = Stroke::new(
        1.5,
        Color32::from_rgba_unmultiplied(a.r(), a.g(), a.b(), (170.0 * fade) as u8),
    );
    ui.painter().rect_stroke(
        card.expand(1.0),
        CornerRadius::same(11),
        stroke,
        egui::StrokeKind::Inside,
    );
    ui.ctx().request_repaint();
}

#[allow(clippy::too_many_arguments)]
#[allow(clippy::too_many_arguments)]
fn assistant_turn(
    ui: &mut Ui,
    msg: &Message,
    idx: usize,
    plans: &[Option<RunPlan>],
    turn_head: &str,
    revert_ready: bool,
    state: &mut AgentUi,
    theme: &Theme,
    width: f32,
    actions: &mut Vec<AgentAction>,
) {
    let plan = plans[idx].as_ref();
    let folded = plan
        .map(|p| p.steps.len() >= WORKED_ON_MIN)
        .unwrap_or(false);
    let files_folded = plan
        .map(|p| p.files.len() >= FILE_BATCH_MIN)
        .unwrap_or(false);
    let mut rendered_fold = false;
    let mut rendered_files = false;
    let groups = group_parts(&msg.parts);
    for group in &groups {
        match group {
            Group::Prose(parts) => {
                for part in parts {
                    let text = part.text();
                    if text.trim().is_empty() {
                        continue;
                    }
                    if let Some(target) = crate::ui::markdown::render(ui, text, theme, 13.0, width)
                    {
                        actions.push(AgentAction::OpenLink(target));
                    }
                    ui.add_space(6.0);
                }
            }
            Group::Steps(_) => {
                if folded {
                    let is_first = plan.map(|p| p.first_step_msg == Some(idx)).unwrap_or(false);
                    if is_first && !rendered_fold {
                        rendered_fold = true;
                        if let Some(plan) = plan {
                            worked_row(ui, plan.steps.as_slice(), state, theme, width, actions);
                        }
                    }
                } else if let Group::Steps(parts) = group {
                    for part in parts {
                        if is_reasoning(part) {
                            reasoning_row(ui, part, idx, state, theme, width);
                        } else {
                            step_row(ui, part, idx, state, theme, width, actions);
                        }
                    }
                }
            }
            Group::Files(parts) => {
                if files_folded {
                    let is_last = plan
                        .map(|p| p.last_fileop_msg == Some(idx))
                        .unwrap_or(false);
                    if is_last && !rendered_files {
                        rendered_files = true;
                        if let Some(plan) = plan {
                            files_card(ui, plan.files.as_slice(), state, theme, width);
                        }
                    }
                } else {
                    for part in parts {
                        if let Some(entry) = file_view(part) {
                            file_card(ui, &entry, theme, width, actions);
                        }
                    }
                }
            }
            Group::Media(part) => media_view(ui, part, state, theme, width),
        }
    }

    let last_of_run = plans
        .get(idx + 1)
        .map(|next| next.is_none())
        .unwrap_or(true);
    if !last_of_run {
        return;
    }
    ui.add_space(4.0);
    let mut icons: Vec<(Icon, &str)> = vec![(Icon::Copy, "Copy response")];
    let feedback = state.feedback.get(&idx).copied().unwrap_or(0);
    icons.push((Icon::ThumbUp, "Good response"));
    icons.push((Icon::ThumbDown, "Bad response"));
    let strip = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 1.0;
        let mut clicked = None;
        for (i, (icon, tip)) in icons.iter().enumerate() {
            let color_hint = if (i == 1 && feedback == 1) || (i == 2 && feedback == -1) {
                theme.accent
            } else {
                theme.text_faint
            };
            let (rect, resp) = ui
                .allocate_exact_size(egui::Vec2::splat(super::style::ACTION_ICON), Sense::click());
            let resp = crate::ui::pointer(resp);
            if resp.hovered() {
                ui.painter()
                    .rect_filled(rect, CornerRadius::same(5), hover_fill());
            }
            icons::paint(
                ui.painter(),
                egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(12.0)),
                *icon,
                if resp.hovered() {
                    theme.text_dim
                } else {
                    color_hint
                },
                1.1,
            );
            let resp =
                resp.on_hover_text(egui::RichText::new(*tip).size(11.0).color(theme.text_dim));
            if resp.clicked() {
                clicked = Some(i);
            }
        }
        clicked
    });
    if let Some(clicked) = strip.inner {
        match clicked {
            0 => {
                let text = msg.plain_text();
                ui.ctx().copy_text(text);
            }
            1 => {
                let cur = state.feedback.get(&idx).copied().unwrap_or(0);
                state.feedback.insert(idx, if cur == 1 { 0 } else { 1 });
            }
            _ => {
                let cur = state.feedback.get(&idx).copied().unwrap_or(0);
                state.feedback.insert(idx, if cur == -1 { 0 } else { -1 });
            }
        }
    }
    if revert_ready && !turn_head.is_empty() {
        let ck = state
            .turn_checkpoints
            .iter()
            .rev()
            .find(|c| !c.files.is_empty() && c.prompt_head == turn_head)
            .cloned();
        if let Some(ck) = ck {
            revert_turn_row(ui, &ck, state, theme, width, actions);
        }
    }
}

/// "Revert this turn" under a finished run, with a confirm step that lists
/// the files it would restore.
fn revert_turn_row(
    ui: &mut Ui,
    ck: &crate::checkpoints::TurnCheckpointView,
    state: &mut AgentUi,
    theme: &Theme,
    width: f32,
    actions: &mut Vec<AgentAction>,
) {
    ui.add_space(6.0);
    if state.revert_confirm != Some(ck.id) {
        let label = if ck.files.len() == 1 {
            "Revert this turn · 1 file".to_string()
        } else {
            format!("Revert this turn · {} files", ck.files.len())
        };
        let hint = ck.files.join("\n");
        let resp = ui
            .horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(14.0), Sense::hover());
                icons::paint(
                    ui.painter(),
                    egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(12.0)),
                    Icon::Undo,
                    theme.text_faint,
                    1.1,
                );
                super::style::small_button(ui, &label, theme, true)
            })
            .inner
            .on_hover_text(
                egui::RichText::new(format!("Restores:\n{hint}"))
                    .size(11.0)
                    .color(theme.text_dim),
            );
        if resp.clicked() {
            state.revert_confirm = Some(ck.id);
        }
        return;
    }
    let count = ck.files.len();
    egui::Frame::new()
        .fill(bubble_fill(theme))
        .stroke(Stroke::new(1.0, bubble_stroke(theme)))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width((width - 20.0).max(60.0));
            let text = if count == 1 {
                "Restore 1 file to its content before this turn?".to_string()
            } else {
                format!("Restore {count} files to their content before this turn?")
            };
            ui.label(egui::RichText::new(text).size(12.0).color(theme.text));
            let mut list: Vec<String> = ck.files.iter().take(4).cloned().collect();
            if count > 4 {
                list.push(format!("+{} more", count - 4));
            }
            ui.label(
                egui::RichText::new(list.join("  ·  "))
                    .size(11.0)
                    .color(theme.text_dim),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if super::style::small_button(ui, "Revert", theme, true).clicked() {
                    state.revert_confirm = None;
                    actions.push(AgentAction::RevertTurn(ck.id));
                }
                if super::style::small_button(ui, "Cancel", theme, true).clicked() {
                    state.revert_confirm = None;
                }
            });
        });
}

/// Whether `assistant_turn` will paint anything for this message. Folded runs
/// render their folded row only once and their file card only once, so the
/// remaining messages in the run are empty and must not contribute gaps.
fn turn_visible(msg: &Message, plan: Option<&RunPlan>, idx: usize) -> bool {
    let folded = plan
        .map(|p| p.steps.len() >= WORKED_ON_MIN)
        .unwrap_or(false);
    let files_folded = plan
        .map(|p| p.files.len() >= FILE_BATCH_MIN)
        .unwrap_or(false);
    for group in group_parts(&msg.parts) {
        match group {
            Group::Prose(parts) => {
                if parts.iter().any(|p| !p.text().trim().is_empty()) {
                    return true;
                }
            }
            Group::Steps(parts) => {
                if folded {
                    if plan.map(|p| p.first_step_msg == Some(idx)).unwrap_or(false) {
                        return true;
                    }
                } else if !parts.is_empty() {
                    return true;
                }
            }
            Group::Files(parts) => {
                if files_folded {
                    if plan
                        .map(|p| p.last_fileop_msg == Some(idx))
                        .unwrap_or(false)
                    {
                        return true;
                    }
                } else if parts.iter().any(|p| file_view(p).is_some()) {
                    return true;
                }
            }
            Group::Media(_) => return true,
        }
    }
    false
}

/// Clip a single line to `max_w` using the real glyph widths, so wide titles
/// and long upper-case commands never run past the panel padding or into the
/// chevron.
fn ellipsize_measured(ui: &Ui, text: &str, font: egui::FontId, max_w: f32) -> String {
    let max_w = max_w.max(12.0);
    let width_of = |s: &str| -> f32 {
        ui.painter()
            .layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE)
            .size()
            .x
    };
    if width_of(text) <= max_w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        let mut cand: String = chars[..mid].iter().collect();
        cand.push('…');
        if width_of(&cand) <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let mut out: String = chars[..lo].iter().collect();
    out.push('…');
    out
}

/// Wrapped monospaced block that breaks long unbroken tokens (paths, URLs,
/// base64 arguments) at the available width instead of bleeding sideways.
fn wrapped_mono(
    ui: &mut Ui,
    text: &str,
    theme: &Theme,
    max_w: f32,
) -> Option<crate::links::LinkTarget> {
    let base = egui::TextFormat {
        font_id: crate::theme::mono_font(10.5),
        color: theme.text_faint,
        ..Default::default()
    };
    let (mut job, links) = crate::links::linkified_job(text, base, theme.accent, max_w);
    job.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(job);
    let resp = ui.add(egui::Label::new(galley.clone()).selectable(true));
    crate::links::overlay_links(ui, resp.rect.min, &galley, &links, theme, "step-link")
}

fn message_key(msg: &Message, idx: usize) -> String {
    if msg.info.id.is_empty() {
        format!("m{idx}")
    } else {
        msg.info.id.clone()
    }
}

/// Split a user prompt into display text + attachments, dropping the synthetic
/// block the composer appends for the model.
fn split_attachments(msg: &Message, state: &AgentUi) -> (String, Vec<Attachment>) {
    let raw = msg.plain_text();
    let mut text = raw.clone();
    let mut attached: Vec<Attachment> = Vec::new();
    if let Some(start) = raw.find("[[oxi:att:") {
        if let Some(end) = raw[start..].find("]]") {
            let tag = raw[start + 10..start + end].to_string();
            attached = state
                .sent
                .iter()
                .find(|(id, _)| id == &tag)
                .map(|(_, list)| list.clone())
                .unwrap_or_default();
            text.replace_range(start..start + end + 2, "");
        }
    }
    if attached.is_empty() {
        for line in raw.lines() {
            if let Some(rest) = line.trim().strip_prefix("Attached file: ") {
                let name = rest.trim();
                if !name.is_empty() {
                    attached.push(Attachment::text(name.to_string(), String::new()));
                }
            }
        }
    }
    if let Some(cut) = text.find("\n\nAttached file: ") {
        text.truncate(cut);
    }
    (text.trim_end().to_string(), attached)
}

fn attachment_view(ui: &mut Ui, a: &Attachment, state: &mut AgentUi, theme: &Theme, width: f32) {
    match &a.image {
        Some(image) => {
            let tex = a.texture.clone().unwrap_or_else(|| {
                ui.ctx().load_texture(
                    format!("att-{}", a.name),
                    egui::ColorImage::from_rgba_unmultiplied(
                        [image.width as usize, image.height as usize],
                        &image.rgba,
                    ),
                    egui::TextureOptions::LINEAR,
                )
            });
            let scale = (width.min(240.0) / image.width as f32)
                .min(240.0 / image.height as f32)
                .min(1.5);
            let size = egui::vec2(image.width as f32 * scale, image.height as f32 * scale);
            let resp = ui.add(
                egui::Image::new((tex.id(), size))
                    .corner_radius(CornerRadius::same(10))
                    .sense(Sense::click()),
            );
            ui.painter().rect_stroke(
                resp.rect,
                CornerRadius::same(10),
                Stroke::new(1.0, theme.border),
                egui::StrokeKind::Inside,
            );
            if resp.clicked() {
                state.lightbox = Some(a.clone());
            }
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
        }
        None => {
            egui::Frame::new()
                .fill(theme.surface_hi)
                .stroke(Stroke::new(1.0, theme.border))
                .corner_radius(CornerRadius::same(7))
                .inner_margin(Margin::symmetric(9, 4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 7.0;
                        icons::show(ui, Icon::File, 13.0, theme.text_dim);
                        ui.label(
                            egui::RichText::new(crate::design::ellipsize(
                                &a.name,
                                width - 60.0,
                                6.2,
                            ))
                            .size(11.5)
                            .color(theme.text_dim),
                        );
                    });
                });
        }
    }
}

fn media_view(ui: &mut Ui, part: &Part, state: &mut AgentUi, theme: &Theme, width: f32) {
    let name = part.filename.clone().unwrap_or_else(|| "file".into());
    let mime = part.mime.clone().unwrap_or_default();
    if mime.starts_with("image/") {
        ui.label(egui::RichText::new(name).size(10.5).color(theme.text_faint));
        return;
    }
    egui::Frame::new()
        .fill(theme.surface)
        .stroke(Stroke::new(1.0, theme.border))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(9, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                icons::show(ui, Icon::File, 13.0, theme.text_dim);
                ui.label(
                    egui::RichText::new(crate::design::ellipsize(&name, width - 60.0, 6.2))
                        .size(11.5)
                        .color(theme.text_dim),
                );
            });
        });
    let _ = state;
}

fn fold_header(
    ui: &mut Ui,
    open: bool,
    label: &str,
    label_color: Color32,
    theme: &Theme,
    width: f32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 26.0), Sense::click());
    let resp = crate::ui::pointer(resp);
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), hover_fill());
    }
    let chev = if open {
        Icon::ChevronDown
    } else {
        Icon::ChevronRight
    };
    icons::paint(
        ui.painter(),
        egui::Rect::from_min_size(
            rect.left_top() + egui::vec2(2.0, 7.0),
            egui::Vec2::splat(11.0),
        ),
        chev,
        theme.text_faint,
        1.0,
    );
    // A step row carries no icon of its own: the chevron and the words are
    // enough, and a column of glyphs only made the list read as decoration.
    let text_left = rect.left() + 18.0;
    let font = crate::theme::ui_font(12.5);
    let shown = ellipsize_measured(ui, label, font.clone(), rect.right() - text_left - 12.0);
    ui.painter().text(
        egui::pos2(text_left, rect.center().y),
        egui::Align2::LEFT_CENTER,
        shown,
        font,
        label_color,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn worked_row(
    ui: &mut Ui,
    steps: &[&Part],
    state: &mut AgentUi,
    theme: &Theme,
    width: f32,
    actions: &mut Vec<AgentAction>,
) {
    let key = "worked".to_string();
    let open = state.open_folds.contains(&key);
    let label = format!(
        "Worked on {} action{}",
        steps.len(),
        if steps.len() == 1 { "" } else { "s" }
    );
    let icon = bucket_icon(
        steps
            .iter()
            .map(|p| bucket(p))
            .find(|b| !matches!(b, Bucket::Other))
            .unwrap_or(Bucket::Other),
    );
    if worked_header(ui, open, &label, icon, theme, width).clicked() {
        if open {
            state.open_folds.remove(&key);
        } else {
            state.open_folds.insert(key);
        }
    }
    if open {
        ui.add_space(2.0);
        for (i, part) in steps.iter().enumerate() {
            if is_reasoning(part) {
                reasoning_row(ui, part, i, state, theme, width - 22.0);
            } else {
                step_row(ui, part, i, state, theme, width - 22.0, actions);
            }
        }
    }
}

fn worked_header(
    ui: &mut Ui,
    open: bool,
    label: &str,
    icon: Icon,
    theme: &Theme,
    width: f32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 28.0), Sense::click());
    let resp = crate::ui::pointer(resp);
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), hover_fill());
    }
    icons::paint(
        ui.painter(),
        egui::Rect::from_min_size(
            rect.left_top() + egui::vec2(2.0, 7.5),
            egui::Vec2::splat(13.0),
        ),
        icon,
        theme.text_faint,
        1.1,
    );
    let font = crate::theme::ui_font(13.0);
    let shown = ellipsize_measured(ui, label, font.clone(), width - 44.0);
    ui.painter().text(
        egui::pos2(rect.left() + 22.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        shown,
        font,
        theme.text_dim,
    );
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(
            egui::pos2(rect.right() - 10.0, rect.center().y),
            egui::Vec2::splat(12.0),
        ),
        if open {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        },
        theme.text_faint,
        1.1,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn reasoning_row(
    ui: &mut Ui,
    part: &Part,
    idx: usize,
    state: &mut AgentUi,
    theme: &Theme,
    width: f32,
) {
    let key = format!("reason:{idx}:{}", part.text().len());
    let open = state.open_folds.contains(&key);
    if fold_header(ui, open, "Reasoning", theme.text_dim, theme, width).clicked() {
        if open {
            state.open_folds.remove(&key);
            if state.reason_edit.as_deref() == Some(key.as_str()) {
                state.reason_edit = None;
            }
        } else {
            state.open_folds.insert(key.clone());
        }
    }
    if !open {
        return;
    }
    let text = state
        .reason_edits
        .get(&key)
        .cloned()
        .unwrap_or_else(|| part.text().to_string());
    let editing = state.reason_edit.as_deref() == Some(key.as_str());
    egui::Frame::new()
        .inner_margin(Margin {
            left: 24,
            right: 4,
            top: 2,
            bottom: 6,
        })
        .show(ui, |ui| {
            ui.set_width(width - 28.0);
            if editing {
                let framed = egui::Frame::new()
                    .fill(theme.surface)
                    .stroke(Stroke::new(1.0, theme.border))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(8, 6))
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut state.reason_draft)
                                .id_salt(("reason-edit", idx))
                                .frame(egui::Frame::NONE)
                                .desired_width(f32::INFINITY)
                                .desired_rows(6)
                                .font(crate::theme::ui_font(11.5))
                                .text_color(theme.text_dim)
                                .margin(egui::Vec2::ZERO),
                        );
                    });
                let mut action: Option<u8> = None;
                ui.horizontal(|ui| {
                    ui.add_space(0.0);
                    if super::style::small_button(ui, "Save", theme, true).clicked() {
                        action = Some(0);
                    }
                    if super::style::small_button(ui, "Cancel", theme, true).clicked() {
                        action = Some(1);
                    }
                    if state.reason_edits.contains_key(&key)
                        && super::style::small_button(ui, "Reset", theme, true).clicked()
                    {
                        action = Some(2);
                    }
                });
                let _ = framed;
                if action.is_some() {
                    ui.ctx().request_repaint();
                }
                match action {
                    Some(0) => {
                        if state.reason_draft.trim() == part.text().trim() {
                            state.reason_edits.remove(&key);
                        } else {
                            state
                                .reason_edits
                                .insert(key.clone(), state.reason_draft.clone());
                        }
                        state.reason_edit = None;
                    }
                    Some(1) => state.reason_edit = None,
                    Some(2) => {
                        state.reason_edits.remove(&key);
                        state.reason_edit = None;
                    }
                    _ => {}
                }
            } else {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(&text)
                            .size(11.5)
                            .color(theme.text_faint),
                    )
                    .wrap_mode(egui::TextWrapMode::Wrap),
                );
                let mut edit = false;
                ui.horizontal(|ui| {
                    if super::style::action_row(ui, theme, &[(Icon::Pencil, "Edit reasoning")])
                        .is_some()
                    {
                        edit = true;
                    }
                });
                if edit {
                    state.reason_draft = text;
                    state.reason_edit = Some(key.clone());
                    ui.ctx().request_repaint();
                }
            }
        });
}

fn step_row(
    ui: &mut Ui,
    part: &Part,
    idx: usize,
    state: &mut AgentUi,
    theme: &Theme,
    width: f32,
    actions: &mut Vec<AgentAction>,
) {
    let tool = tool_name(part);
    let label = tool_label(&tool);
    let detail = step_detail(part);
    let title = if !label.is_empty() {
        label
    } else if let Some(title) = part.state.as_ref().and_then(|s| s.title.clone()) {
        title
    } else if !tool.is_empty() {
        crate::ui::agent_panel::upper_first(&tool)
    } else {
        crate::ui::agent_panel::upper_first(&part.kind.replace(['-', '_'], " "))
    };
    let text = if detail.is_empty() {
        title
    } else {
        format!("{title} · {detail}")
    };
    let key = format!("step:{idx}:{}", part.call_id.clone().unwrap_or_default());
    let open = state.open_folds.contains(&key);
    // Failure is the one state worth colouring for; everything else stays in
    // the same dim grey so the list reads as one column.
    let color = if status_failed(part) {
        theme.red
    } else if status_running(part) {
        theme.text
    } else {
        theme.text_dim
    };
    if fold_header(ui, open, &text, color, theme, width).clicked() {
        if open {
            state.open_folds.remove(&key);
        } else {
            state.open_folds.insert(key);
        }
    }
    if open {
        if let Some(st) = part.state.as_ref() {
            egui::Frame::new()
                .inner_margin(Margin {
                    left: 24,
                    right: 4,
                    top: 2,
                    bottom: 6,
                })
                .show(ui, |ui| {
                    let inner_w = (width - 28.0).max(60.0);
                    ui.set_width(inner_w);
                    let input = if st.input.is_null() {
                        String::new()
                    } else {
                        serde_json::to_string_pretty(&st.input).unwrap_or_default()
                    };
                    if !input.is_empty() {
                        if let Some(target) = wrapped_mono(ui, &input, theme, inner_w) {
                            actions.push(AgentAction::OpenLink(target));
                        }
                    }
                    if let Some(out) = st.output.as_ref() {
                        ui.add_space(4.0);
                        if let Some(target) = wrapped_mono(ui, out, theme, inner_w) {
                            actions.push(AgentAction::OpenLink(target));
                        }
                    }
                });
        }
    }
}

struct FileView {
    name: String,
    path: String,
    ext: String,
    added: usize,
    removed: usize,
    letter: char,
    state: &'static str,
}

fn file_view(part: &Part) -> Option<FileView> {
    let state = part.state.as_ref()?;
    let input = &state.input;
    let path = ["filePath", "path", "file", "filename"]
        .iter()
        .find_map(|k| input.get(*k).and_then(|v| v.as_str()))
        .filter(|s| !s.trim().is_empty())?
        .trim()
        .to_string();
    let name = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path.as_str())
        .to_string();
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_string())
        .unwrap_or_else(|| "txt".into());
    let old = ["oldString", "old_string", "old"]
        .iter()
        .find_map(|k| input.get(*k).and_then(|v| v.as_str()))
        .unwrap_or("");
    let new = ["newString", "new_string", "new"]
        .iter()
        .find_map(|k| input.get(*k).and_then(|v| v.as_str()))
        .unwrap_or("");
    let content = input.get("content").and_then(|v| v.as_str()).unwrap_or("");
    let count = |s: &str| {
        if s.is_empty() {
            0
        } else {
            s.lines().count().max(1)
        }
    };
    let (added, removed) = if !old.is_empty() || !new.is_empty() {
        (count(new), count(old))
    } else {
        (count(content), 0)
    };
    let created = tool_name(part) == "write" || (old.is_empty() && !content.is_empty());
    let st = if status_failed(part) {
        "Failed"
    } else if status_running(part) {
        "Running"
    } else {
        "Applied"
    };
    Some(FileView {
        name,
        path,
        ext,
        added,
        removed,
        letter: if created { 'A' } else { 'M' },
        state: st,
    })
}

fn file_card(ui: &mut Ui, f: &FileView, theme: &Theme, width: f32, actions: &mut Vec<AgentAction>) {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 30.0), Sense::click());
    let resp = crate::ui::pointer(resp);
    ui.painter().rect(
        rect,
        CornerRadius::same(7),
        theme.surface,
        Stroke::new(1.0, theme.border),
        egui::StrokeKind::Inside,
    );
    if resp.hovered() {
        ui.painter().rect(
            rect,
            CornerRadius::same(7),
            Color32::from_rgba_unmultiplied(255, 255, 255, 10),
            Stroke::new(1.0, theme.border_strong),
            egui::StrokeKind::Inside,
        );
    }
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(egui::vec2(7.0, 0.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.spacing_mut().item_spacing.x = 8.0;
    let _ = ext_badge(&mut child, &f.ext, theme);
    child.label(
        egui::RichText::new(crate::design::ellipsize(&f.name, width - 130.0, 6.2))
            .size(12.0)
            .color(theme.text),
    );
    child.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(
            egui::RichText::new(f.state)
                .size(10.5)
                .color(theme.text_faint),
        );
        ui.label(
            egui::RichText::new(f.letter.to_string())
                .size(10.5)
                .strong()
                .color(if f.letter == 'A' {
                    theme.green
                } else {
                    theme.yellow
                }),
        );
        if f.removed > 0 {
            ui.label(
                egui::RichText::new(format!("-{}", f.removed))
                    .size(10.5)
                    .color(theme.red),
            );
        }
        if f.added > 0 {
            ui.label(
                egui::RichText::new(format!("+{}", f.added))
                    .size(10.5)
                    .color(theme.green),
            );
        }
    });
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.clicked() {
        actions.push(AgentAction::OpenFile(f.path.clone()));
    }
}

fn files_card(ui: &mut Ui, parts: &[&Part], state: &mut AgentUi, theme: &Theme, width: f32) {
    let views: Vec<FileView> = parts.iter().filter_map(|p| file_view(p)).collect();
    if views.is_empty() {
        return;
    }
    let key = format!("files:{}", views[0].path);
    let open = !state.collapsed_cards.contains(&key);
    let mut added = 0;
    let mut removed = 0;
    for v in &views {
        added += v.added;
        removed += v.removed;
    }
    egui::Frame::new()
        .fill(theme.surface)
        .stroke(Stroke::new(1.0, theme.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(width - 20.0);
            let head = ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                icons::show(ui, Icon::File, 13.0, theme.text_dim);
                ui.label(
                    egui::RichText::new(format!("{} Files Changed", views.len()))
                        .size(12.0)
                        .color(theme.text),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let chev = if open {
                        Icon::ChevronDown
                    } else {
                        Icon::ChevronRight
                    };
                    icons::show(ui, chev, 14.0, theme.text_faint);
                    if removed > 0 {
                        ui.label(
                            egui::RichText::new(format!("-{removed}"))
                                .size(10.5)
                                .color(theme.red),
                        );
                    }
                    if added > 0 {
                        ui.label(
                            egui::RichText::new(format!("+{added}"))
                                .size(10.5)
                                .color(theme.green),
                        );
                    }
                });
            });
            if crate::ui::pointer(head.response.interact(Sense::click())).clicked() {
                if open {
                    state.collapsed_cards.insert(key);
                } else {
                    state.collapsed_cards.remove(&key);
                }
            }
            if open {
                ui.add_space(6.0);
                for v in &views {
                    let (rect, resp) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 24.0),
                        Sense::click(),
                    );
                    let resp = crate::ui::pointer(resp);
                    if resp.hovered() {
                        ui.painter()
                            .rect_filled(rect, CornerRadius::same(5), hover_fill());
                    }
                    let mut row = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(rect)
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    );
                    row.spacing_mut().item_spacing.x = 8.0;
                    let _ = ext_badge(&mut row, &v.ext, theme);
                    row.label(
                        egui::RichText::new(crate::design::ellipsize(&v.name, width - 150.0, 6.0))
                            .size(11.5)
                            .color(theme.text_dim),
                    );
                    row.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 7.0;
                        ui.label(
                            egui::RichText::new(v.letter.to_string())
                                .size(10.5)
                                .strong()
                                .color(theme.text_dim),
                        );
                        if v.removed > 0 {
                            ui.label(
                                egui::RichText::new(format!("-{}", v.removed))
                                    .size(10.5)
                                    .color(theme.red),
                            );
                        }
                        if v.added > 0 {
                            ui.label(
                                egui::RichText::new(format!("+{}", v.added))
                                    .size(10.5)
                                    .color(theme.green),
                            );
                        }
                    });
                    if resp.clicked() {
                        // handled by caller via action; cards are informational
                    }
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::types::{MessageInfo, RunStatus, ToolState};

    #[test]
    fn activity_names_the_run_state() {
        let mut data = AgentData {
            run: RunStatus::Retry,
            ..Default::default()
        };
        assert_eq!(activity(&data), "Retrying the last request");
        data.run = RunStatus::Busy;
        assert_eq!(activity(&data), "Thinking");
    }

    fn text_part(t: &str) -> Part {
        Part {
            kind: "text".into(),
            text: Some(t.into()),
            ..Default::default()
        }
    }

    fn step_part(call: &str, tool: &str, input: serde_json::Value, out: Option<&str>) -> Part {
        Part {
            kind: "tool".into(),
            tool: Some(tool.into()),
            call_id: Some(call.into()),
            state: Some(ToolState {
                status: "completed".into(),
                title: None,
                input,
                output: out.map(|s| s.to_string()),
                metadata: serde_json::Value::Null,
                error: None,
            }),
            ..Default::default()
        }
    }

    fn user(text: &str) -> Message {
        Message {
            info: MessageInfo {
                role: "user".into(),
                ..Default::default()
            },
            parts: vec![text_part(text)],
        }
    }

    fn assistant(parts: Vec<Part>) -> Message {
        Message {
            info: MessageInfo {
                role: "assistant".into(),
                ..Default::default()
            },
            parts,
        }
    }

    fn data_with(messages: Vec<Message>) -> AgentData {
        AgentData {
            messages,
            ..AgentData::default()
        }
    }

    fn render_body(
        width: f32,
        data: &AgentData,
        state: &mut AgentUi,
    ) -> Vec<egui::epaint::ClippedShape> {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        crate::theme::apply_style(&ctx, 12.5, 1.0);
        let mut shapes = Vec::new();
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(width + 40.0, 2400.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(width, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(width);
                        let mut actions = Vec::new();
                        body(ui, data, state, &crate::theme::DARK, width, &mut actions);
                    },
                );
            });
            out.textures_delta.clear();
            shapes = out.shapes;
        }
        shapes
    }

    fn text_rects(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, egui::Rect)> {
        let mut out = Vec::new();
        fn walk(shape: &egui::epaint::Shape, out: &mut Vec<(String, egui::Rect)>) {
            match shape {
                egui::epaint::Shape::Text(t) => {
                    out.push((t.galley.text().to_string(), shape.visual_bounding_rect()))
                }
                egui::epaint::Shape::Vec(v) => {
                    for s in v {
                        walk(s, out);
                    }
                }
                _ => {}
            }
        }
        for shape in shapes {
            walk(&shape.shape, &mut out);
        }
        out
    }

    #[test]
    fn long_step_rows_and_expanded_input_stay_inside_the_width() {
        let wide = format!(
            "TYPE C:\\USERS\\SUPERIOR\\PROJECTS\\OXICODE\\{}\\BUILD_ARTIFACTS",
            "W".repeat(90)
        );
        let data = data_with(vec![
            user("Show me the run command."),
            assistant(vec![
                step_part(
                    "call-1",
                    "bash",
                    serde_json::json!({ "command": wide }),
                    Some(&format!(
                        "{}\n{}",
                        wide.repeat(2),
                        "https://example.com/".to_string() + &"x".repeat(160)
                    )),
                ),
                step_part(
                    "call-2",
                    "read",
                    serde_json::json!({ "filePath": "C:\\Users\\Superior\\Projects\\OxiCode\\src\\ui\\agent_panel\\transcript.rs" }),
                    None,
                ),
            ]),
        ]);
        for width in [412.0, 300.0] {
            let mut state = AgentUi::default();
            // The assistant message is at index 1, so its first step opens.
            state.open_folds.insert("step:1:call-1".into());
            let shapes = render_body(width, &data, &mut state);
            let rects = text_rects(&shapes);
            assert!(!rects.is_empty(), "nothing painted");
            for (text, rect) in &rects {
                assert!(
                    rect.left() >= -0.5 && rect.right() <= width + 0.5,
                    "text {text:?} bleeds out of {width}px: {rect:?}"
                );
            }
            assert!(
                rects.iter().any(|(t, _)| t.contains("BUILD_ARTIFACTS")),
                "the expanded command was painted"
            );
        }
    }

    #[test]
    fn folded_worked_row_sits_close_to_its_answer() {
        let mut parts_msgs: Vec<Message> = Vec::new();
        for pair in 0..4 {
            let a = step_part(
                &format!("c-{}-a", pair),
                "bash",
                serde_json::json!({ "command": "cargo test" }),
                Some("ok"),
            );
            let b = step_part(
                &format!("c-{}-b", pair),
                "read",
                serde_json::json!({ "filePath": "src/main.rs" }),
                None,
            );
            parts_msgs.push(assistant(vec![a, b]));
        }
        let mut messages = vec![user("Fix it.")];
        messages.extend(parts_msgs);
        messages.push(assistant(vec![text_part(
            "The answer starts right here after the fold.",
        )]));
        let data = data_with(messages);
        let mut state = AgentUi::default();
        let width = 412.0;
        let shapes = render_body(width, &data, &mut state);
        let rects = text_rects(&shapes);
        let worked = rects
            .iter()
            .find(|(t, _)| t.starts_with("Worked on 8 actions"))
            .expect("worked row");
        let answer = rects
            .iter()
            .find(|(t, _)| t.contains("The answer starts right here"))
            .expect("answer paragraph");
        let gap = answer.1.top() - worked.1.bottom();
        assert!(
            (4.0..=28.0).contains(&gap),
            "blank band between folded actions and answer is {gap}px"
        );
    }

    fn ready_data() -> AgentData {
        AgentData {
            status: crate::agent::types::AgentStatus::Ready {
                version: "1".into(),
                cli: "kilo".into(),
            },
            ..AgentData::default()
        }
    }

    fn run_frame(
        ctx: &egui::Context,
        data: &AgentData,
        state: &mut AgentUi,
        width: f32,
        events: Vec<egui::Event>,
        actions: &mut Vec<AgentAction>,
    ) -> Vec<egui::epaint::ClippedShape> {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(width + 40.0, 900.0),
            )),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(width, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(width);
                    body(ui, data, state, &crate::theme::DARK, width, actions);
                },
            );
        });
        out.textures_delta.clear();
        out.shapes
    }

    #[test]
    fn suggestion_click_sends_the_prompt_immediately() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        crate::theme::apply_style(&ctx, 12.5, 1.0);
        let data = ready_data();
        let mut state = AgentUi::default();
        let width = 412.0;
        let mut actions: Vec<AgentAction> = Vec::new();
        let shapes = run_frame(&ctx, &data, &mut state, width, Vec::new(), &mut actions);
        let pos = text_rects(&shapes)
            .into_iter()
            .find(|(t, _)| t == "Explain this codebase")
            .map(|(_, r)| r.center())
            .expect("suggestion button text");
        actions.clear();
        run_frame(
            &ctx,
            &data,
            &mut state,
            width,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            &mut actions,
        );
        assert!(actions.is_empty(), "a press alone must not send");
        assert!(state.composer.is_empty());
        run_frame(
            &ctx,
            &data,
            &mut state,
            width,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            &mut actions,
        );
        assert_eq!(state.composer, "Explain this codebase");
        assert!(
            actions.iter().any(|a| matches!(a, AgentAction::Send)),
            "clicking a suggestion must emit Send"
        );
    }

    #[test]
    fn empty_state_uses_oxicode_branding() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        crate::theme::apply_style(&ctx, 12.5, 1.0);
        let data = ready_data();
        let mut state = AgentUi::default();
        let mut actions: Vec<AgentAction> = Vec::new();
        let shapes = run_frame(&ctx, &data, &mut state, 412.0, Vec::new(), &mut actions);
        let texts: Vec<String> = text_rects(&shapes).into_iter().map(|(t, _)| t).collect();
        assert!(
            texts
                .iter()
                .any(|t| t == "Ask OxiCode about this workspace"),
            "missing OxiCode hero copy: {texts:?}"
        );
        assert!(
            !texts.iter().any(|t| t.to_lowercase().contains("kilo")),
            "empty state must not mention Kilo: {texts:?}"
        );
        fn paints_mark(shape: &egui::epaint::Shape) -> bool {
            match shape {
                egui::epaint::Shape::Mesh(m) => {
                    let b = m.calc_bounds();
                    (b.width() - 44.0).abs() <= 1.0
                        && (b.height() - 44.0).abs() <= 1.0
                        && m.texture_id != egui::TextureId::default()
                }
                egui::epaint::Shape::Vec(v) => v.iter().any(paints_mark),
                _ => false,
            }
        }
        assert!(
            shapes.iter().any(|s| paints_mark(&s.shape)),
            "the OxiCode brand mark must be painted in the empty state"
        );
    }

    #[test]
    fn run_error_card_is_visible_and_its_retry_button_resends() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        crate::theme::apply_style(&ctx, 12.5, 1.0);
        let message = "The agent finished without producing any output after a retry. \
Check the selected model and provider sign-in in Settings, then use Retry.\n\n\
Kilo reported: APIError: Invalid API key";
        let mut data = data_with(vec![user("Fix the build")]);
        data.run_error = Some(message.to_string());
        let mut state = AgentUi::default();
        let width = 412.0;
        let mut actions: Vec<AgentAction> = Vec::new();
        let shapes = run_frame(&ctx, &data, &mut state, width, Vec::new(), &mut actions);
        let rects = text_rects(&shapes);
        let texts: Vec<String> = rects.iter().map(|(t, _)| t.clone()).collect();
        assert!(
            texts
                .iter()
                .any(|t| t.contains("finished without producing any output")),
            "error card title missing: {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t.contains("Invalid API key")),
            "Kilo's error detail missing: {texts:?}"
        );
        let retry_btn = rects
            .iter()
            .find(|(t, _)| t.trim() == "Retry")
            .map(|(_, r)| r.center())
            .expect("Retry button");
        actions.clear();
        let pos = retry_btn;
        run_frame(
            &ctx,
            &data,
            &mut state,
            width,
            vec![egui::Event::PointerMoved(pos)],
            &mut actions,
        );
        run_frame(
            &ctx,
            &data,
            &mut state,
            width,
            vec![
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            &mut actions,
        );
        assert!(
            actions.iter().any(|a| matches!(a, AgentAction::RetryLast)),
            "Retry must resend the prompt"
        );

        // A normal transcript carries no error card.
        let clean = data_with(vec![user("Fix the build")]);
        let mut clean_state = AgentUi::default();
        let shapes = run_frame(
            &ctx,
            &clean,
            &mut clean_state,
            width,
            Vec::new(),
            &mut actions,
        );
        assert!(!text_rects(&shapes)
            .iter()
            .any(|(t, _)| t.contains("finished without producing any output")));
    }

    fn link_point_in(
        shapes: &[egui::epaint::ClippedShape],
        wanted: &crate::links::LinkTarget,
    ) -> Option<egui::Pos2> {
        fn walk(
            shape: &egui::epaint::Shape,
            wanted: &crate::links::LinkTarget,
            found: &mut Option<egui::Pos2>,
        ) {
            match shape {
                egui::epaint::Shape::Text(t) => {
                    let links = crate::links::detect_chars(t.galley.text());
                    if links.is_empty() {
                        return;
                    }
                    let rects = crate::links::link_rects(&t.galley, t.pos, &links);
                    for (i, link) in links.iter().enumerate() {
                        if &link.target == wanted {
                            if let Some(r) = rects[i].first() {
                                *found = Some(r.center());
                            }
                        }
                    }
                }
                egui::epaint::Shape::Vec(v) => {
                    for s in v {
                        walk(s, wanted, found);
                    }
                }
                _ => {}
            }
        }
        let mut found = None;
        for clipped in shapes {
            walk(&clipped.shape, wanted, &mut found);
        }
        found
    }

    fn click(at: egui::Pos2) -> Vec<egui::Event> {
        vec![
            egui::Event::PointerMoved(at),
            egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    }

    #[test]
    fn clicking_assistant_prose_link_emits_open_link_action() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        crate::theme::apply_style(&ctx, 12.5, 1.0);
        let data = data_with(vec![
            user("fix it"),
            assistant(vec![text_part(
                "Updated src/app.rs:120 and pushed https://example.com/x",
            )]),
        ]);
        let mut state = AgentUi::default();
        let mut actions = Vec::new();
        let shapes = run_frame(&ctx, &data, &mut state, 640.0, Vec::new(), &mut actions);
        let wanted = crate::links::LinkTarget::File {
            path: "src/app.rs".into(),
            line: Some(120),
            col: None,
        };
        let at = link_point_in(&shapes, &wanted).expect("prose file ref is laid out");
        let shapes = run_frame(&ctx, &data, &mut state, 640.0, click(at), &mut actions);
        assert!(
            actions
                .iter()
                .any(|a| matches!(a, AgentAction::OpenLink(t) if t == &wanted)),
            "clicking a file ref in prose emits OpenLink"
        );

        let url = crate::links::LinkTarget::Url("https://example.com/x".into());
        let at = link_point_in(&shapes, &url).expect("prose url is laid out");
        run_frame(&ctx, &data, &mut state, 640.0, click(at), &mut actions);
        assert!(
            actions
                .iter()
                .any(|a| matches!(a, AgentAction::OpenLink(t) if t == &url)),
            "clicking a URL in prose emits OpenLink"
        );
    }

    #[test]
    fn clicking_expanded_step_output_link_emits_open_link_action() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        crate::theme::apply_style(&ctx, 12.5, 1.0);
        let data = data_with(vec![
            user("run it"),
            assistant(vec![step_part(
                "call-1",
                "read",
                serde_json::json!({"filePath": "src/main.rs"}),
                Some("note src/main.rs:42 here and https://example.com/y"),
            )]),
        ]);
        let mut state = AgentUi::default();
        state.open_folds.insert("step:1:call-1".into());
        let mut actions = Vec::new();
        let shapes = run_frame(&ctx, &data, &mut state, 640.0, Vec::new(), &mut actions);
        let wanted = crate::links::LinkTarget::File {
            path: "src/main.rs".into(),
            line: Some(42),
            col: None,
        };
        let at = link_point_in(&shapes, &wanted).expect("step output link is laid out");
        let shapes = run_frame(&ctx, &data, &mut state, 640.0, click(at), &mut actions);
        assert!(
            actions
                .iter()
                .any(|a| matches!(a, AgentAction::OpenLink(t) if t == &wanted)),
            "clicking a file ref in step details emits OpenLink"
        );
        let url = crate::links::LinkTarget::Url("https://example.com/y".into());
        let at = link_point_in(&shapes, &url).expect("step output url is laid out");
        run_frame(&ctx, &data, &mut state, 640.0, click(at), &mut actions);
        assert!(
            actions
                .iter()
                .any(|a| matches!(a, AgentAction::OpenLink(t) if t == &url)),
            "clicking a URL in step details emits OpenLink"
        );
    }
}
