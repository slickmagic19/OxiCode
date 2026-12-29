use egui::pos2;
use egui::{Align, Color32, CornerRadius, Id, Layout, Margin, RichText, Sense, Stroke, Ui};

use super::{primary_button, secondary_button};
use crate::theme::{self, space, Theme};

pub struct AddModelState {
    pub provider: String,
    pub base_url: String,
    pub api_key: String,
    pub provider_mode: bool,
    pub model_id: String,
    pub name: String,
    pub error: Option<String>,
    pub providers: Vec<String>,
    /// The form is adding a local Ollama model rather than a Kilo provider.
    pub ollama: bool,
    pub submit: bool,
    pub close: bool,
}

impl AddModelState {
    pub fn new(provider: String, providers: Vec<String>) -> Self {
        Self {
            provider,
            base_url: String::new(),
            api_key: String::new(),
            provider_mode: false,
            model_id: String::new(),
            name: String::new(),
            error: None,
            providers,
            ollama: false,
            submit: false,
            close: false,
        }
    }
}

pub fn show(ctx: &egui::Context, state: &mut AddModelState) {
    let theme = theme::active();
    let screen = ctx.content_rect();
    let width = 440.0f32.min(screen.width() - 40.0);
    egui::Area::new(Id::unique("add-model-scrim"))
        .order(crate::ui::SCRIM_ORDER)
        .fixed_pos(screen.left_top())
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter()
                .rect_filled(rect, 0.0, Color32::from_black_alpha(150));
            if resp.clicked() {
                state.close = true;
            }
        });
    egui::Area::new(Id::unique("add-model"))
        .order(crate::ui::MODAL_ORDER)
        .fixed_pos(pos2(
            screen.center().x - width / 2.0,
            (screen.center().y - 170.0).max(screen.top() + 20.0),
        ))
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme.surface)
                .stroke(Stroke::new(1.0, theme.border))
                .corner_radius(CornerRadius::same(space::RADIUS_L))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 12],
                    blur: 32,
                    spread: 0,
                    color: Color32::from_black_alpha(90),
                })
                .inner_margin(Margin::same(space::L as i8))
                .show(ui, |ui| {
                    ui.set_width(width - space::L * 2.0);
                    let ollama =
                        state.ollama || state.provider.trim().eq_ignore_ascii_case("ollama");
                    let title = if ollama {
                        "Use Ollama (Local)"
                    } else if state.provider_mode {
                        "Add Provider"
                    } else {
                        "Add Model"
                    };
                    ui.label(
                        RichText::new(title)
                            .font(crate::theme::ui_medium(15.0))
                            .color(theme.text),
                    );
                    ui.add_space(space::XS);
                    ui.label(
                        RichText::new(if ollama {
                            "Sends prompts to your local Ollama server. No Kilo config is changed."
                        } else if state.provider_mode {
                            "Registers a provider and one model in Kilo's config, then restarts."
                        } else {
                            "Registers the model with Kilo's config, then restarts the kernel."
                        })
                        .size(11.0)
                        .color(theme.text_dim),
                    );
                    if !ollama {
                        ui.add_space(space::M);
                        if secondary_button(ui, "Use Ollama (Local)", theme).clicked() {
                            state.ollama = true;
                            state.provider = "ollama".into();
                        }
                    }
                    ui.add_space(space::L);

                    if !ollama {
                        field(ui, theme, "Provider", &mut state.provider, "sandbase");
                        if !state.providers.is_empty() {
                            ui.add_space(space::XS);
                            let providers = state.providers.clone();
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = space::S;
                                for p in providers {
                                    let selected = state.provider.trim() == p;
                                    let label = RichText::new(&p).size(10.5).color(if selected {
                                        theme.accent_text
                                    } else {
                                        theme.text_dim
                                    });
                                    let button = egui::Button::new(label)
                                        .fill(if selected {
                                            theme.accent_soft
                                        } else {
                                            theme.surface_hi
                                        })
                                        .stroke(Stroke::new(1.0, theme.border))
                                        .corner_radius(CornerRadius::same(10));
                                    if ui.add(button).clicked() {
                                        state.provider = p;
                                        state.ollama = false;
                                    }
                                }
                            });
                        }

                        let is_new = !state.provider.trim().is_empty()
                            && !state.providers.iter().any(|p| p == state.provider.trim());
                        if is_new || state.provider_mode {
                            if is_new {
                                ui.add_space(space::XS);
                                ui.label(
                                    RichText::new("New provider — add its connection details.")
                                        .size(10.0)
                                        .color(theme.accent_text),
                                );
                            }
                            ui.add_space(space::M);
                            field(
                                ui,
                                theme,
                                "Base URL",
                                &mut state.base_url,
                                "https://openrouter.ai/api/v1",
                            );
                            ui.add_space(space::M);
                            ui.label(
                                RichText::new("API Key")
                                    .font(crate::theme::ui_medium(11.0))
                                    .color(theme.text_dim),
                            );
                            ui.add_space(space::XS);
                            crate::ui::field(
                                ui,
                                ui.available_width(),
                                &mut state.api_key,
                                crate::ui::Field::new("add-model-api-key", 13.0, theme)
                                    .hint("Optional if the provider needs no key")
                                    .password(),
                                theme,
                            );
                            ui.add_space(space::XS);
                            ui.label(
                                RichText::new("Stored only in Kilo's local config file.")
                                    .size(10.0)
                                    .color(theme.text_faint),
                            );
                        }
                    }

                    ui.add_space(space::M);
                    field(
                        ui,
                        theme,
                        "Model ID",
                        &mut state.model_id,
                        if ollama {
                            "qwen2.5-coder:7b"
                        } else {
                            "deepseek/deepseek-v4.1"
                        },
                    );
                    if !ollama {
                        ui.add_space(space::M);
                        field(
                            ui,
                            theme,
                            "Display Name",
                            &mut state.name,
                            "Optional, defaults to the model id",
                        );
                    }

                    if let Some(err) = &state.error {
                        ui.add_space(space::M);
                        ui.add(
                            egui::Label::new(RichText::new(err).size(11.0).color(theme.red))
                                .wrap_mode(egui::TextWrapMode::Wrap),
                        );
                    }

                    ui.add_space(space::L);
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = space::M;
                            let submit_label = if ollama {
                                "Use Ollama"
                            } else if state.provider_mode {
                                "Add Provider"
                            } else {
                                "Add Model"
                            };
                            if primary_button(ui, submit_label, None, theme).clicked() {
                                state.submit = true;
                            }
                            ui.add_space(space::XS);
                            if secondary_button(ui, "Cancel", theme).clicked() {
                                state.close = true;
                            }
                        });
                    });
                    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        state.close = true;
                    }
                    if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        state.submit = true;
                    }
                });
        });
}

fn field(ui: &mut Ui, theme: &Theme, label: &str, value: &mut String, hint: &str) {
    ui.label(
        RichText::new(label)
            .font(crate::theme::ui_medium(11.0))
            .color(theme.text_dim),
    );
    ui.add_space(space::XS);
    crate::ui::field(
        ui,
        ui.available_width(),
        value,
        crate::ui::Field::new("add-model-key", 13.0, theme).hint(hint),
        theme,
    );
}
