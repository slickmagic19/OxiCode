//! The inline AI edit popup: a small instruction box above the selection, a
//! requesting state, a unified-diff preview with Accept / Reject / Regenerate,
//! and inline error states.

use crate::ai_edit::{AiEdit, RowTag, Stage};
use crate::theme::{self, space, Theme};
use egui::{pos2, vec2, Align2, Color32, CornerRadius, Margin, RichText, Sense, Stroke, Ui};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiEditAction {
    None,
    Submit,
    Accept,
    Reject,
    Regenerate,
    Dismiss,
}

fn anchor_position(
    screen: egui::Rect,
    anchor: Option<egui::Rect>,
    width: f32,
) -> (Align2, egui::Pos2) {
    let Some(anchor) = anchor else {
        return (
            Align2::CENTER_TOP,
            pos2(
                screen.center().x,
                (screen.top() + 110.0).max(screen.top() + 24.0),
            ),
        );
    };
    let x = anchor.left().clamp(
        screen.left() + 12.0,
        (screen.right() - width - 12.0).max(screen.left() + 12.0),
    );
    let above = pos2(x, anchor.top() - 8.0);
    if above.y > screen.top() + 230.0 {
        (Align2::LEFT_BOTTOM, above)
    } else {
        (Align2::LEFT_TOP, pos2(x, anchor.bottom() + 8.0))
    }
}

fn header(ui: &mut Ui, title: &str, detail: &str, theme: &Theme, action: &mut AiEditAction) {
    ui.horizontal(|ui| {
        ui.add_space(space::M);
        ui.label(
            RichText::new(title)
                .size(10.5)
                .color(theme.text_faint)
                .extra_letter_spacing(0.6),
        );
        if !detail.is_empty() {
            ui.add_space(8.0);
            ui.label(
                RichText::new(detail)
                    .size(11.5)
                    .color(theme.text_dim)
                    .family(egui::FontFamily::Monospace),
            );
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(space::S);
            if crate::ui::icon_button(ui, crate::icons::Icon::Close, 22.0, "Close", theme).clicked()
            {
                *action = AiEditAction::Dismiss;
            }
        });
    });
}

fn target_detail(state: &AiEdit) -> String {
    let Some(target) = state.target.as_ref() else {
        return String::new();
    };
    let file = target
        .path
        .as_deref()
        .and_then(|p| std::path::Path::new(p).file_name())
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "untitled".to_string());
    format!("{}:{}", file, target.start.line + 1)
}

fn diff_row(ui: &mut Ui, tag: RowTag, no: Option<usize>, text: &str, width: f32, theme: &Theme) {
    let row_h = 17.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
    let bg = match tag {
        RowTag::Add => Color32::from_rgba_unmultiplied(0x30, 0xd1, 0x58, 26),
        RowTag::Remove => Color32::from_rgba_unmultiplied(0xf4, 0x45, 0x3a, 26),
        RowTag::Context => Color32::TRANSPARENT,
    };
    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, 0.0, bg);
    }
    let sign = match tag {
        RowTag::Add => "+",
        RowTag::Remove => "-",
        RowTag::Context => " ",
    };
    let sign_color = match tag {
        RowTag::Add => theme.green,
        RowTag::Remove => theme.red,
        RowTag::Context => theme.text_faint,
    };
    let number = no.map(|n| n.to_string()).unwrap_or_default();
    ui.painter().text(
        pos2(rect.left() + 30.0, rect.center().y),
        Align2::RIGHT_CENTER,
        number,
        theme::mono_font(10.5),
        theme.text_faint,
    );
    ui.painter().text(
        pos2(rect.left() + 38.0, rect.center().y),
        Align2::LEFT_CENTER,
        sign,
        theme::mono_font(11.5),
        sign_color,
    );
    ui.painter().text(
        pos2(rect.left() + 48.0, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        theme::mono_font(11.5),
        theme.text,
    );
}

/// Draw the popup when an edit is open. Keyboard: Esc cancels/rejects,
/// Enter submits the instruction or accepts the preview.
pub fn show(ctx: &egui::Context, state: &mut AiEdit, theme: &Theme) -> AiEditAction {
    if !state.is_open() {
        return AiEditAction::None;
    }
    let screen = ctx.content_rect();
    let width = 620.0f32.min(screen.width() - 32.0);
    let (pivot, pos) = anchor_position(screen, state.anchor, width);
    let detail = target_detail(state);
    let mut action = AiEditAction::None;

    egui::Area::new(egui::Id::unique("ai-edit-popup"))
        .order(crate::ui::MODAL_ORDER)
        .pivot(pivot)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme.panel)
                .stroke(Stroke::new(1.0, theme.border_strong))
                .corner_radius(CornerRadius::same(space::RADIUS_L))
                .inner_margin(Margin::ZERO)
                .shadow(egui::epaint::Shadow {
                    offset: [0, 12],
                    blur: 32,
                    spread: 0,
                    color: Color32::from_black_alpha(130),
                })
                .show(ui, |ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                    match state.stage.clone() {
                        Stage::Idle => {}
                        Stage::Prompting => {
                            header(ui, "EDIT WITH AI", &detail, theme, &mut action);
                            crate::ui::hline(ui, theme);
                            ui.add_space(space::S);
                            ui.horizontal(|ui| {
                                ui.add_space(space::M);
                                let field = crate::ui::Field::new("ai-edit-instruction", 12.0, theme)
                                    .hint("Describe the change — e.g. make this async, add error handling");
                                let resp = crate::ui::field(
                                    ui,
                                    width - space::M * 2.0,
                                    &mut state.instruction,
                                    field,
                                    theme,
                                );
                                if state.focus_prompt {
                                    resp.request_focus();
                                    state.focus_prompt = false;
                                }
                            });
                            ui.add_space(space::S);
                            ui.horizontal(|ui| {
                                ui.add_space(space::M);
                                if crate::ui::ghost_button(ui, "Cancel", theme).clicked() {
                                    action = AiEditAction::Dismiss;
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.add_space(space::M);
                                        let ready = !state.instruction.trim().is_empty();
                                        if crate::ui::primary_button(
                                            ui,
                                            "Generate",
                                            None,
                                            theme,
                                        )
                                        .clicked()
                                            && ready
                                        {
                                            action = AiEditAction::Submit;
                                        }
                                        ui.add_space(space::S);
                                        ui.label(
                                            RichText::new("Enter to generate · Esc to cancel")
                                                .size(10.5)
                                                .color(theme.text_faint),
                                        );
                                    },
                                );
                            });
                            ui.add_space(space::S);
                        }
                        Stage::Requesting => {
                            header(ui, "EDIT WITH AI", &detail, theme, &mut action);
                            crate::ui::hline(ui, theme);
                            ui.add_space(space::M);
                            ui.horizontal(|ui| {
                                ui.add_space(space::M);
                                ui.add(egui::Spinner::new().size(14.0));
                                ui.add_space(space::S);
                                ui.label(
                                    RichText::new("Asking the model for a rewrite…")
                                        .size(12.0)
                                        .color(theme.text_dim),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.add_space(space::M);
                                        if crate::ui::ghost_button(ui, "Cancel", theme).clicked() {
                                            action = AiEditAction::Dismiss;
                                        }
                                    },
                                );
                            });
                            ui.add_space(space::M);
                        }
                        Stage::Preview(preview) => {
                            let detail = format!(
                                "{}  +{} −{}",
                                detail, preview.additions, preview.removals
                            );
                            header(ui, "EDIT PREVIEW", &detail, theme, &mut action);
                            crate::ui::hline(ui, theme);
                            let line = state
                                .target
                                .as_ref()
                                .map(|t| t.start.line + 1)
                                .unwrap_or(1);
                            let inner_w = width - 2.0;
                            ui.horizontal(|ui| {
                                ui.add_space(space::M);
                                ui.label(
                                    RichText::new(preview.hunk_header(line))
                                        .size(10.5)
                                        .color(theme.text_faint)
                                        .family(egui::FontFamily::Monospace),
                                );
                            });
                            crate::ui::vscroll(ui, "ai-edit-diff")
                                .max_height(210.0)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    ui.set_width(inner_w);
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    for row in &preview.rows {
                                        diff_row(
                                            ui,
                                            row.tag,
                                            row.old_no.or(row.new_no),
                                            &row.text,
                                            inner_w,
                                            theme,
                                        );
                                    }
                                });
                            crate::ui::hline(ui, theme);
                            ui.add_space(space::S);
                            ui.horizontal(|ui| {
                                ui.add_space(space::M);
                                if crate::ui::ghost_button(ui, "Reject", theme).clicked() {
                                    action = AiEditAction::Reject;
                                }
                                if crate::ui::ghost_button(ui, "Regenerate", theme).clicked() {
                                    action = AiEditAction::Regenerate;
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.add_space(space::M);
                                        if crate::ui::primary_button(
                                            ui,
                                            "Accept",
                                            None,
                                            theme,
                                        )
                                        .clicked()
                                        {
                                            action = AiEditAction::Accept;
                                        }
                                        ui.add_space(space::S);
                                        ui.label(
                                            RichText::new("Enter to accept · Esc to reject")
                                                .size(10.5)
                                                .color(theme.text_faint),
                                        );
                                    },
                                );
                            });
                            ui.add_space(space::S);
                        }
                        Stage::Error(message) => {
                            header(ui, "EDIT WITH AI", &detail, theme, &mut action);
                            crate::ui::hline(ui, theme);
                            ui.add_space(space::M);
                            ui.horizontal(|ui| {
                                ui.add_space(space::M);
                                ui.allocate_ui_with_layout(
                                    vec2(width - space::M * 2.0, 0.0),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                                        ui.label(RichText::new(message).size(12.0).color(theme.red));
                                    },
                                );
                            });
                            ui.add_space(space::S);
                            ui.horizontal(|ui| {
                                ui.add_space(space::M);
                                if crate::ui::ghost_button(ui, "Close", theme).clicked() {
                                    action = AiEditAction::Dismiss;
                                }
                                if state.target.is_some()
                                    && crate::ui::ghost_button(ui, "Retry", theme).clicked()
                                {
                                    action = AiEditAction::Regenerate;
                                }
                            });
                            ui.add_space(space::S);
                        }
                    }
                });
        });

    if action == AiEditAction::None {
        let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let enter = ctx.input(|i| i.key_pressed(egui::Key::Enter));
        match state.stage {
            Stage::Prompting => {
                if esc {
                    action = AiEditAction::Dismiss;
                } else if enter && !state.instruction.trim().is_empty() {
                    action = AiEditAction::Submit;
                }
            }
            Stage::Preview(_) => {
                if esc {
                    action = AiEditAction::Reject;
                } else if enter {
                    action = AiEditAction::Accept;
                }
            }
            Stage::Requesting => {
                if esc {
                    action = AiEditAction::Dismiss;
                }
            }
            Stage::Error(_) => {
                if esc {
                    action = AiEditAction::Dismiss;
                }
            }
            Stage::Idle => {}
        }
    }
    action
}
