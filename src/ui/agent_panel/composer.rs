//! Composer: the undocked card at the foot of the panel — attach strip, input,
//! agent/model chips and the square send control (Barang `composer-box`).

use super::style::dd_chip;
use super::{AgentAction, AgentData, AgentPrefs, AgentUi, Attachment};
use crate::icons::{self, Icon};
use crate::theme::Theme;
use egui::{Color32, CornerRadius, Margin, Sense, Stroke, Ui, Vec2};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Picker {
    Agent,
    Model,
    Reasoning,
}

/// One wrapped row of the prompt, matching the text field's own layout.
const ROW_H: f32 = 19.5;
/// Card padding above the text.
const PAD_TOP: f32 = 8.0;
/// Footer lane (chips, send control) plus the gap above it.
const FOOTER_H: f32 = 44.0;
/// A prompt taller than this scrolls inside the field instead of the panel.
const MAX_ROWS: usize = 8;
const MIN_ROWS: usize = 2;
const PANEL_INSET: f32 = 14.0;
const TEXT_INSET_LEFT: f32 = 16.0;
const TEXT_INSET_RIGHT: f32 = 8.0;

fn text_width(panel_w: f32) -> f32 {
    (panel_w - PANEL_INSET * 2.0 - TEXT_INSET_LEFT - TEXT_INSET_RIGHT).max(60.0)
}

/// How many rows the prompt needs at this panel width, clamped to the card.
/// Mirrors the text field's own wrap and trailing-whitespace handling so the
/// card is sized for the rows the field actually lays out.
fn rows_for(ctx: &egui::Context, text: &str, panel_w: f32) -> usize {
    if text.trim().is_empty() {
        return MIN_ROWS;
    }
    let font_id = crate::theme::ui_font(13.5);
    let line_height = ctx.fonts_mut(|f| f.row_height(&font_id));
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = text_width(panel_w);
    job.keep_trailing_whitespace = true;
    job.append(
        text,
        0.0,
        egui::TextFormat {
            font_id,
            color: Color32::WHITE,
            line_height: Some(line_height),
            ..Default::default()
        },
    );
    let rows = ctx.fonts_mut(|f| f.layout_job(job)).rows.len();
    rows.clamp(MIN_ROWS, MAX_ROWS)
}

/// Height of the card itself (attachments excluded).
pub fn card_height(ctx: &egui::Context, state: &AgentUi, panel_w: f32) -> f32 {
    PAD_TOP + rows_for(ctx, &state.composer, panel_w) as f32 * ROW_H + FOOTER_H
}

/// The box the scrolling text field lives in, in panel coordinates. The field
/// never paints outside this rect; prompts taller than `MAX_ROWS` scroll here.
pub fn text_area(
    ctx: &egui::Context,
    state: &AgentUi,
    panel: egui::Rect,
    card_top: f32,
) -> egui::Rect {
    let rows = rows_for(ctx, &state.composer, panel.width());
    let box_left = panel.left() + PANEL_INSET;
    let box_right = panel.right() - PANEL_INSET;
    let top = card_top + PAD_TOP;
    egui::Rect::from_min_max(
        egui::pos2(box_left + TEXT_INSET_LEFT, top),
        egui::pos2(box_right - TEXT_INSET_RIGHT, top + rows as f32 * ROW_H),
    )
}

/// Total height the composer needs inside the panel, attachments included.
pub fn height(ctx: &egui::Context, state: &AgentUi, panel_w: f32) -> f32 {
    let strip = if state.attachments.is_empty() {
        0.0
    } else {
        38.0
    };
    6.0 + strip + card_height(ctx, state, panel_w)
}

pub fn composer(
    ui: &mut Ui,
    data: &AgentData,
    state: &mut AgentUi,
    theme: &Theme,
    prefs: AgentPrefs<'_>,
    actions: &mut Vec<AgentAction>,
) -> bool {
    let mut send = false;
    let rect = ui.max_rect();
    let id = ui.scope_id().with("composer-edit");
    let focused = ui.memory(|m| m.has_focus(id));
    let enter = focused
        && !ui.input(|i| i.modifiers.shift)
        && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));

    let mut top = rect.top() + 6.0;

    // Attachment strip, above the card, on the same 14 px grid.
    if !state.attachments.is_empty() {
        let mut remove = None;
        let strip = egui::Rect::from_min_size(
            egui::pos2(rect.left() + 14.0, top),
            egui::vec2((rect.width() - 28.0).max(120.0), 30.0),
        );
        let mut strip_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(strip)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        strip_ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        for (i, a) in state.attachments.iter().enumerate() {
            if attach_chip(&mut strip_ui, a, theme).clicked() {
                remove = Some(i);
            }
        }
        if let Some(i) = remove {
            actions.push(AgentAction::RemoveAttachment(i));
        }
        top += 38.0;
    }

    // The card itself: an exact rect sized to the prompt, so a long draft grows
    // the card instead of spilling over the chips and the send control.
    let card_h = card_height(ui.ctx(), state, rect.width());
    let box_rect = egui::Rect::from_min_max(
        egui::pos2(rect.left() + PANEL_INSET, top),
        egui::pos2(rect.right() - PANEL_INSET, top + card_h),
    );
    ui.painter().rect(
        box_rect,
        CornerRadius::same(6),
        theme.surface,
        Stroke::new(
            1.0,
            if focused {
                super::style::tint(theme.border, theme.accent, 0.45)
            } else {
                theme.border
            },
        ),
        egui::StrokeKind::Inside,
    );

    let inner_left = box_rect.left() + TEXT_INSET_LEFT;
    let inner_right = box_rect.right() - TEXT_INSET_RIGHT;
    let rows = rows_for(ui.ctx(), &state.composer, rect.width());
    let text_rect = text_area(ui.ctx(), state, rect, top);
    let mut text_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(text_rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    text_ui.set_width(text_rect.width());

    // Paste-to-attach runs before the text field: egui-winit turns Ctrl+V on a
    // text clipboard into Event::Paste and drops the key event entirely, so an
    // image only ever arrives as Event::PasteImage (which a TextEdit ignores)
    // and a file copied in Explorer produces no event at all — the key is
    // sniffed from the OS in that case.
    let mut paste_paths: Option<Vec<std::path::PathBuf>> = None;
    let mut paste_clipboard = false;
    let ours = focused || ui.rect_contains_pointer(rect);
    let ctrl_v = crate::clipboard::take_paste_hit();
    text_ui.input_mut(|i| {
        if ours {
            if let Some(text) = i.events.iter().find_map(|e| match e {
                egui::Event::Paste(t) => Some(t.clone()),
                _ => None,
            }) {
                if let Some(paths) = super::pasted_file_paths(&text) {
                    i.events.retain(|e| !matches!(e, egui::Event::Paste(_)));
                    paste_paths = Some(paths);
                }
            }
            if i.events
                .iter()
                .any(|e| matches!(e, egui::Event::PasteImage(_)))
            {
                i.events
                    .retain(|e| !matches!(e, egui::Event::PasteImage(_)));
                paste_clipboard = true;
            }
        }
    });
    if !paste_clipboard && ours && ctrl_v && crate::clipboard::rich() {
        paste_clipboard = true;
    }
    if let Some(paths) = paste_paths {
        actions.push(AgentAction::AttachPaths(paths));
    }
    if paste_clipboard {
        actions.push(AgentAction::PasteClipboard);
    }

    // The field grows with the prompt but the viewport is pinned to the card:
    // anything past the last visible row scrolls inside `text_rect`, so it can
    // never paint over the footer chips or the send control.
    let edit = egui::ScrollArea::vertical()
        .id_salt(("composer-scroll", id))
        .max_width(text_rect.width())
        .max_height(text_rect.height())
        .auto_shrink(false)
        .show(&mut text_ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut state.composer)
                    .id(id)
                    .frame(egui::Frame::NONE)
                    .desired_width(ui.available_width())
                    .desired_rows(rows)
                    .hint_text(
                        egui::RichText::new("Ask, build, refactor…")
                            .size(13.5)
                            .color(theme.text_faint),
                    )
                    .font(crate::theme::ui_font(13.5))
                    .text_color(theme.text)
                    .margin(Vec2::ZERO),
            )
        })
        .inner;
    if state.focus_composer {
        edit.request_focus();
        state.focus_composer = false;
    }

    // Footer row: agent chip, model chip, send control — pinned to the card's
    // bottom edge with the same left inset as the text.
    let row_rect = egui::Rect::from_min_max(
        egui::pos2(inner_left, box_rect.bottom() - 38.0),
        egui::pos2(inner_right, box_rect.bottom() - 8.0),
    );
    let mut row = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(row_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let mut chip_rects: Vec<(Picker, egui::Rect)> = Vec::new();
    row.spacing_mut().item_spacing.x = 8.0;
    let agent = prefs
        .agent_name
        .filter(|a| !a.is_empty())
        .unwrap_or("build");
    let agent_label = super::upper_first(agent);
    let reserved = 32.0 + 8.0 + 12.0;
    let mut budget = (row_rect.width() - reserved).max(72.0);
    let agent_w = chip_width(ui, &agent_label);
    let agent_chip = dd_chip(
        &mut row,
        Icon::Robot,
        &agent_label,
        theme,
        state.picker == Some(Picker::Agent),
    );
    budget -= agent_w + 8.0;
    if agent_chip.clicked() {
        state.picker = if state.picker == Some(Picker::Agent) {
            None
        } else {
            Some(Picker::Agent)
        };
    }
    chip_rects.push((Picker::Agent, agent_chip.rect));
    let model_label = prefs
        .model
        .map(|m| {
            m.model_id
                .rsplit('/')
                .next()
                .unwrap_or(&m.model_id)
                .to_string()
        })
        .unwrap_or_else(|| "Auto".to_string());
    let model_text_w = (budget - CHIP_CHROME).clamp(24.0, 150.0);
    let model_chip = dd_chip(
        &mut row,
        Icon::Cpu,
        &crate::design::ellipsize(&model_label, model_text_w, 6.2),
        theme,
        state.picker == Some(Picker::Model),
    );
    if model_chip.clicked() {
        state.picker = if state.picker == Some(Picker::Model) {
            None
        } else {
            Some(Picker::Model)
        };
    }
    chip_rects.push((Picker::Model, model_chip.rect));
    budget -= model_chip.rect.width() + 8.0;
    // The effort chip only exists for models that offer a choice; the label is
    // the level itself, with the sparkle carrying the meaning.
    let variants = variants_for(data, prefs.model);
    if !variants.is_empty() && budget >= chip_width(ui, "Auto") {
        let current = prefs
            .reasoning
            .filter(|v| variants.iter().any(|x| x.eq_ignore_ascii_case(v)));
        let label = match current {
            Some(v) => super::upper_first(v),
            None => "Auto".to_string(),
        };
        let chip = dd_chip(
            &mut row,
            Icon::Sparkle,
            &label,
            theme,
            state.picker == Some(Picker::Reasoning),
        );
        if chip.clicked() {
            state.picker = if state.picker == Some(Picker::Reasoning) {
                None
            } else {
                Some(Picker::Reasoning)
            };
        }
        chip_rects.push((Picker::Reasoning, chip.rect));
    }
    row.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let busy = data.is_busy();
        let armed = !state.composer.trim().is_empty() || !state.attachments.is_empty();
        if send_button(ui, busy, armed, theme) {
            if busy {
                actions.push(AgentAction::Abort);
            } else {
                send = true;
            }
        }
    });

    for (which, rect) in chip_rects {
        if state.picker == Some(which) {
            picker(ui.ctx(), rect, data, state, theme, prefs, actions);
        }
    }
    if enter && !state.composer.trim().is_empty() {
        send = true;
    }
    send
}

/// Width `dd_chip` will take for `label` (galley plus its icons and padding).
const CHIP_CHROME: f32 = 54.0;

fn chip_width(ui: &Ui, label: &str) -> f32 {
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        crate::theme::ui_font(12.0),
        Color32::WHITE,
    );
    galley.size().x.min(200.0) + CHIP_CHROME
}

fn send_button(ui: &mut Ui, busy: bool, armed: bool, theme: &Theme) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
    let hot = resp.hovered();
    // One solid control in the theme's accent: bright while a prompt can go,
    // held back to a quiet tint when there is nothing to send, and the same
    // accent turned into a stop while a run is live.
    let (fill, glyph) = if armed || busy {
        (
            if hot {
                theme.accent_hover
            } else {
                theme.accent
            },
            crate::theme::on_accent(theme.accent),
        )
    } else {
        (
            Color32::from_rgba_unmultiplied(
                theme.accent.r(),
                theme.accent.g(),
                theme.accent.b(),
                if hot { 64 } else { 44 },
            ),
            theme.accent.gamma_multiply(0.8),
        )
    };
    ui.painter().rect_filled(rect, CornerRadius::same(9), fill);
    if busy {
        // A filled square reads as "stop" without an outline of its own.
        ui.painter().rect_filled(
            egui::Rect::from_center_size(rect.center(), Vec2::splat(9.0)),
            CornerRadius::same(2),
            glyph,
        );
    } else {
        icons::paint(
            ui.painter(),
            egui::Rect::from_center_size(rect.center(), Vec2::splat(15.0)),
            Icon::ArrowUp,
            glyph,
            1.7,
        );
    }
    if hot {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.on_hover_text(
        egui::RichText::new(if busy { "Stop" } else { "Send (Enter)" })
            .size(11.0)
            .color(theme.text_dim),
    )
    .clicked()
}

/// Reasoning variants offered by the selected model.
fn variants_for(data: &AgentData, model: Option<&crate::config::ModelChoice>) -> Vec<String> {
    let Some(model) = model else {
        return Vec::new();
    };
    data.models
        .iter()
        .find(|m| m.provider_id == model.provider_id && m.model_id == model.model_id)
        .map(|m| m.variants.clone())
        .unwrap_or_default()
}

fn attach_chip(ui: &mut Ui, a: &Attachment, theme: &Theme) -> egui::Response {
    let resp = egui::Frame::new()
        .fill(theme.surface_hi)
        .stroke(Stroke::new(1.0, theme.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(6, 3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                if let Some(image) = &a.image {
                    let tex = a.texture.clone().unwrap_or_else(|| {
                        ui.ctx().load_texture(
                            format!("chip-{}", a.name),
                            egui::ColorImage::from_rgba_unmultiplied(
                                [image.width as usize, image.height as usize],
                                &image.rgba,
                            ),
                            egui::TextureOptions::LINEAR,
                        )
                    });
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                    ui.painter().image(
                        tex.id(),
                        rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                } else {
                    icons::show(ui, Icon::File, 13.0, theme.text_dim);
                }
                ui.label(
                    egui::RichText::new(crate::design::ellipsize(&a.name, 150.0, 6.0))
                        .size(11.5)
                        .color(theme.text_dim),
                );
                icons::show(ui, Icon::Close, 11.0, theme.text_faint);
            });
        })
        .response
        .interact(Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

#[allow(clippy::too_many_arguments)]
fn picker(
    ctx: &egui::Context,
    anchor: egui::Rect,
    data: &AgentData,
    state: &mut AgentUi,
    theme: &Theme,
    prefs: AgentPrefs<'_>,
    actions: &mut Vec<AgentAction>,
) {
    let mut close = false;
    let mut chosen: Option<AgentAction> = None;
    let pos = egui::pos2(anchor.left(), anchor.top() - 6.0);
    egui::Area::new(egui::Id::unique("composer-picker"))
        .order(crate::ui::MODAL_ORDER)
        .fixed_pos(pos)
        .pivot(egui::Align2::LEFT_BOTTOM)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme.surface_hi)
                .stroke(Stroke::new(1.0, theme.border_strong))
                .corner_radius(CornerRadius::same(8))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 10],
                    blur: 26,
                    spread: 0,
                    color: Color32::from_black_alpha(90),
                })
                .inner_margin(Margin::symmetric(6, 6))
                .show(ui, |ui| {
                    ui.set_min_width(220.0);
                    ui.set_max_width(300.0);
                    match state.picker {
                        Some(Picker::Agent) => {
                            egui::ScrollArea::vertical()
                                .max_height(260.0)
                                .show(ui, |ui| {
                                    for a in &data.agents {
                                        let label = if a.name.is_empty() {
                                            a.mode.clone()
                                        } else {
                                            a.name.clone()
                                        };
                                        if row(ui, &super::upper_first(&label), theme).clicked() {
                                            chosen = Some(AgentAction::SetAgent(a.name.clone()));
                                        }
                                    }
                                });
                        }
                        Some(Picker::Reasoning) => {
                            let active = prefs.reasoning.unwrap_or("");
                            if row_hint(ui, "Auto", "model decides", theme).clicked() {
                                chosen = Some(AgentAction::SetReasoning(None));
                            }
                            for variant in variants_for(data, prefs.model) {
                                let label = super::upper_first(&variant);
                                let text = if variant.eq_ignore_ascii_case(active) {
                                    format!("✓ {label}")
                                } else {
                                    label
                                };
                                if row(ui, &text, theme).clicked() {
                                    chosen = Some(AgentAction::SetReasoning(Some(variant)));
                                }
                            }
                        }
                        Some(Picker::Model) => {
                            if row(ui, "Auto (server default)", theme).clicked() {
                                chosen =
                                    Some(AgentAction::SetModel(crate::agent::types::ModelRef {
                                        provider_id: String::new(),
                                        model_id: String::new(),
                                        label: "Auto".into(),
                                        provider_label: String::new(),
                                        variants: Vec::new(),
                                        vision: false,
                                    }));
                            }
                            ui.separator();
                            egui::ScrollArea::vertical()
                                .max_height(240.0)
                                .show(ui, |ui| {
                                    let mut provider = String::new();
                                    for m in data
                                        .models
                                        .iter()
                                        .filter(|m| !prefs.free_only || m.is_free())
                                    {
                                        if m.provider_label != provider {
                                            provider = m.provider_label.clone();
                                            ui.label(
                                                egui::RichText::new(&provider)
                                                    .size(10.0)
                                                    .color(theme.text_faint),
                                            );
                                        }
                                        if row(ui, &m.label, theme).clicked() {
                                            chosen = Some(AgentAction::SetModel(m.clone()));
                                        }
                                    }
                                });
                            ui.separator();
                            if row(ui, "Add model…", theme).clicked() {
                                chosen = Some(AgentAction::AddModel);
                            }
                            if row(ui, "Add provider…", theme).clicked() {
                                chosen = Some(AgentAction::AddProvider);
                            }
                        }
                        None => {}
                    }
                });
            let clicked_outside = ctx.input(|i| {
                i.pointer.any_click()
                    && i.pointer
                        .interact_pos()
                        .map(|p| !anchor.expand(4.0).contains(p))
                        .unwrap_or(false)
            });
            if clicked_outside {
                close = true;
            }
        });
    if let Some(action) = chosen {
        actions.push(action);
        close = true;
    }
    if close || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        state.picker = None;
    }
}

/// A picker row with a dim right-aligned hint.
fn row_hint(ui: &mut Ui, label: &str, hint: &str, theme: &Theme) -> egui::Response {
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 26.0), Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(5), super::style::hover_fill());
    }
    ui.painter().text(
        egui::pos2(rect.right() - 8.0, rect.center().y),
        egui::Align2::RIGHT_CENTER,
        hint,
        crate::theme::ui_font(10.0),
        theme.text_faint,
    );
    ui.painter().text(
        egui::pos2(rect.left() + 8.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        crate::design::ellipsize(label, rect.width() - 82.0, 6.2),
        crate::theme::ui_font(12.0),
        if resp.hovered() {
            theme.text
        } else {
            theme.text_dim
        },
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn row(ui: &mut Ui, label: &str, theme: &Theme) -> egui::Response {
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 26.0), Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(5), super::style::hover_fill());
    }
    ui.painter().text(
        egui::pos2(rect.left() + 8.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        crate::design::ellipsize(label, rect.width() - 20.0, 6.2),
        crate::theme::ui_font(12.0),
        if resp.hovered() {
            theme.text
        } else {
            theme.text_dim
        },
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}
