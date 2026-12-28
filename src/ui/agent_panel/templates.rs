//! Prompt templates manager: create, edit (name + body), delete and reorder
//! saved templates. Changes are returned to the app, which persists them to
//! `prompt_templates.json`.

use super::style::small_button;
use crate::config::PromptTemplate;
use crate::theme::Theme;
use egui::{CornerRadius, Stroke};

pub struct ManagerDraft {
    pub name: String,
    pub body: String,
}

impl Default for ManagerDraft {
    fn default() -> Self {
        Self {
            name: String::new(),
            body: String::new(),
        }
    }
}

/// Draw the manager window. Returns `true` when the template list changed and
/// should be saved.
pub fn manager(
    ctx: &egui::Context,
    templates: &mut Vec<PromptTemplate>,
    draft: &mut ManagerDraft,
    open: &mut bool,
    theme: &Theme,
) -> bool {
    let mut changed = false;
    let mut is_open = *open;
    egui::Window::new("Prompt Templates")
        .id(egui::Id::unique("prompt-templates-manager"))
        .order(crate::ui::MODAL_ORDER)
        .open(&mut is_open)
        .collapsible(false)
        .resizable(true)
        .default_width(580.0)
        .default_height(460.0)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .frame(
            egui::Frame::new()
                .fill(theme.surface)
                .stroke(Stroke::new(1.0, theme.border_strong))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::same(14)),
        )
        .show(ctx, |ui| {
            ui.set_min_width(520.0);
            ui.label(
                egui::RichText::new("Create, edit, delete and reorder saved prompts")
                    .size(11.0)
                    .color(theme.text_faint),
            );
            ui.add_space(8.0);

            let mut delete: Option<String> = None;
            let mut move_from: Option<(usize, isize)> = None;
            egui::ScrollArea::vertical()
                .id_salt("templates-manager-list")
                .max_height(280.0)
                .show(ui, |ui| {
                    if templates.is_empty() {
                        ui.label(
                            egui::RichText::new("No saved templates yet")
                                .size(11.5)
                                .color(theme.text_faint),
                        );
                    }
                    let count = templates.len();
                    for i in 0..count {
                        let orig_name = templates[i].name.clone();
                        let orig_prompt = templates[i].prompt.clone();
                        let mut name = orig_name.clone();
                        let mut body = orig_prompt.clone();
                        ui.push_id(("template-row", i), |ui| {
                            ui.horizontal(|ui| {
                                let name_w = (ui.available_width() - 132.0).max(60.0);
                                let _ = crate::ui::field(
                                    ui,
                                    name_w,
                                    &mut name,
                                    crate::ui::Field::new("template-name", 11.5, theme)
                                        .hint("Template name"),
                                    theme,
                                );
                                if small_button(ui, "↑", theme, i > 0).clicked() && i > 0 {
                                    move_from = Some((i, -1));
                                }
                                if small_button(ui, "↓", theme, i + 1 < count).clicked()
                                    && i + 1 < count
                                {
                                    move_from = Some((i, 1));
                                }
                                if small_button(ui, "Delete", theme, true).clicked() {
                                    delete = Some(orig_name.clone());
                                }
                            });
                            let body_id = ui.scope_id().with(("template-body", i));
                            let resp = ui.add(
                                egui::TextEdit::multiline(&mut body)
                                    .id(body_id)
                                    .desired_rows(3)
                                    .desired_width(ui.available_width())
                                    .hint_text("Prompt body")
                                    .font(crate::theme::ui_font(12.0))
                                    .text_color(theme.text_dim)
                                    .background_color(theme.surface_hi),
                            );
                            if name != orig_name || body != orig_prompt || resp.changed() {
                                if crate::config::update_template(templates, i, &name, &body) {
                                    changed = true;
                                }
                            }
                            ui.add_space(4.0);
                        });
                    }
                });

            if let Some(name) = delete {
                if crate::config::delete_template(templates, &name) {
                    changed = true;
                }
            }
            if let Some((from, delta)) = move_from {
                let to = if delta < 0 { from - 1 } else { from + 1 };
                if crate::config::move_template(templates, from, to) {
                    changed = true;
                }
            }

            ui.separator();
            ui.label(
                egui::RichText::new("New template")
                    .size(11.0)
                    .color(theme.text_faint),
            );
            let new_name_w = ui.available_width();
            let _ = crate::ui::field(
                ui,
                new_name_w,
                &mut draft.name,
                crate::ui::Field::new("template-new-name", 11.5, theme).hint("Template name"),
                theme,
            );
            ui.add_space(4.0);
            ui.add(
                egui::TextEdit::multiline(&mut draft.body)
                    .id(ui.scope_id().with("template-new-body"))
                    .desired_rows(3)
                    .desired_width(ui.available_width())
                    .hint_text("Prompt body")
                    .font(crate::theme::ui_font(12.0))
                    .text_color(theme.text_dim)
                    .background_color(theme.surface_hi),
            );
            let name_taken = templates.iter().any(|t| t.name == draft.name.trim())
                && !draft.name.trim().is_empty();
            ui.horizontal(|ui| {
                let ready =
                    !draft.name.trim().is_empty() && !draft.body.trim().is_empty() && !name_taken;
                if small_button(ui, "Add template", theme, ready).clicked() && ready {
                    let name = draft.name.trim().to_string();
                    let body = draft.body.trim().to_string();
                    if crate::config::upsert_template(templates, &name, &body) {
                        draft.name.clear();
                        draft.body.clear();
                        changed = true;
                    }
                }
                if name_taken {
                    ui.label(
                        egui::RichText::new("That name already exists")
                            .size(11.0)
                            .color(theme.yellow),
                    );
                }
            });
        });
    *open = is_open;
    changed
}
