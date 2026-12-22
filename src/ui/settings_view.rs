//! Settings modal: a fixed left navigation with icons and one page at a time,
//! so the window never turns into a long scroll of unrelated switches.

use crate::agent::types::{AgentStatus, Profile, Usage};
use crate::config::Settings;
use crate::icons::{self, Icon};
use crate::theme::{self, space, Theme};
use crate::update::{Phase, Updater};
use egui::{pos2, vec2, Color32, CornerRadius, Layout, Margin, RichText, Sense, Stroke, Ui};

#[derive(Default)]
pub struct SettingsAction {
    pub edited: bool,
    pub restart: bool,
    pub refresh: bool,
    pub sign_in: bool,
    pub sign_out: bool,
    pub test_sound: bool,
    pub add_model: bool,
    pub add_provider: bool,
    pub check_updates: bool,
    pub install_update: bool,
    pub open_releases: bool,
    pub close: bool,
}

/// One page of the modal.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Appearance,
    Agent,
    Kilo,
    Usage,
    Notifications,
    About,
}

impl Page {
    const ALL: [Page; 6] = [
        Page::Appearance,
        Page::Agent,
        Page::Kilo,
        Page::Usage,
        Page::Notifications,
        Page::About,
    ];

    fn label(self) -> &'static str {
        match self {
            Page::Appearance => "Appearance",
            Page::Agent => "Agent",
            Page::Kilo => "Kilo Code",
            Page::Usage => "Usage",
            Page::Notifications => "Notifications",
            Page::About => "About",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Page::Appearance => Icon::Palette,
            Page::Agent => Icon::Robot,
            Page::Kilo => Icon::Shield,
            Page::Usage => Icon::Chart,
            Page::Notifications => Icon::Bell,
            Page::About => Icon::Info,
        }
    }

    fn blurb(self) -> &'static str {
        match self {
            Page::Appearance => "Theme, scale and the editor's typography",
            Page::Agent => "Models, approvals and the agent catalog",
            Page::Kilo => "Your Kilo Code account and the local kernel",
            Page::Usage => "Tokens and cost for this session",
            Page::Notifications => "Toasts and sounds when a run finishes",
            Page::About => "Version and credits",
        }
    }
}

const NAV_W: f32 = 178.0;

pub struct View<'a> {
    pub status: &'a AgentStatus,
    pub model_label: &'a str,
    pub usage: Usage,
    pub profile: Option<&'a Profile>,
    pub update: &'a Updater,
}

pub fn show(
    ctx: &egui::Context,
    settings: &mut Settings,
    view: View<'_>,
    page: &mut Page,
    theme: &Theme,
) -> SettingsAction {
    let View {
        status,
        model_label,
        usage,
        profile,
        update,
    } = view;
    let screen = ctx.content_rect();
    let width = (screen.width() - 24.0).clamp(320.0, 780.0);
    let compact = width < 640.0;
    let mut action = SettingsAction::default();
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        action.close = true;
    }

    egui::Area::new(egui::Id::unique("settings-scrim"))
        .order(crate::ui::SCRIM_ORDER)
        .fixed_pos(pos2(0.0, 0.0))
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter()
                .rect_filled(rect, 0.0, Color32::from_black_alpha(140));
            if resp.clicked() {
                action.close = true;
            }
        });

    let modal_h = (screen.height() - 40.0).clamp(300.0, 720.0);
    egui::Area::new(egui::Id::unique("settings-modal"))
        .order(crate::ui::MODAL_ORDER)
        .fixed_pos(pos2(
            screen.center().x - width / 2.0,
            screen.top() + ((screen.height() - modal_h) * 0.5).max(space::S),
        ))
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme.surface)
                .stroke(Stroke::new(1.0, theme.border_strong))
                .corner_radius(CornerRadius::same(space::RADIUS_L))
                .inner_margin(Margin::ZERO)
                .shadow(egui::epaint::Shadow {
                    offset: [0, 20],
                    blur: 56,
                    spread: 0,
                    color: Color32::from_black_alpha(200),
                })
                .show(ui, |ui| {
                    ui.set_width(width);
                    ui.set_height(modal_h);
                    // Header
                    ui.horizontal(|ui| {
                        ui.add_space(space::XL);
                        ui.vertical(|ui| {
                            ui.add_space(space::L);
                            ui.label(
                                RichText::new("Settings")
                                    .font(theme::ui_medium(15.0))
                                    .color(theme.text),
                            );
                            ui.add_space(2.0);
                            ui.label(
                                RichText::new(page.blurb())
                                    .size(10.5)
                                    .color(theme.text_faint),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_space(space::L);
                            if crate::ui::icon_button(ui, Icon::Close, 26.0, "Close", theme)
                                .clicked()
                            {
                                action.close = true;
                            }
                        });
                    });
                    ui.add_space(space::M);
                    crate::ui::hline(ui, theme);

                    let body_h = ui.available_height();

                    // A narrow window turns the sidebar into a tab strip on
                    // top, so the page never gets squeezed into a sliver.
                    if compact {
                        ui.horizontal(|ui| {
                            ui.add_space(space::M);
                            crate::ui::hscroll(ui, "settings-nav-compact")
                                .max_height(34.0)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = space::XS;
                                        for candidate in Page::ALL {
                                            if compact_tab(ui, candidate, *page, theme).clicked() {
                                                *page = candidate;
                                            }
                                        }
                                    });
                                });
                        });
                        ui.add_space(space::S);
                        crate::ui::hline(ui, theme);
                    }

                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        if !compact {
                            // Navigation
                            let (nav_rect, _) =
                                ui.allocate_exact_size(vec2(NAV_W, body_h), Sense::hover());
                            ui.painter()
                                .rect_filled(nav_rect, CornerRadius::ZERO, theme.bg);
                            ui.painter().line_segment(
                                [nav_rect.right_top(), nav_rect.right_bottom()],
                                Stroke::new(1.0, theme.border),
                            );
                            let mut nav_ui = ui.new_child(
                                egui::UiBuilder::new()
                                    .max_rect(nav_rect.shrink2(vec2(0.0, space::M)))
                                    .layout(Layout::top_down(egui::Align::Min)),
                            );
                            nav_ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
                            nav_ui.add_space(space::XS);
                            for candidate in Page::ALL {
                                if nav_row(&mut nav_ui, candidate, *page, theme).clicked() {
                                    *page = candidate;
                                }
                            }
                        }

                        // Content
                        let content_w = if compact { width } else { width - NAV_W };
                        let gutter = if compact { space::M } else { space::XL };
                        crate::ui::vscroll(ui, "settings-page")
                            .max_height(body_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.set_width(content_w);
                                ui.add_space(space::L);
                                ui.horizontal(|ui| {
                                    ui.add_space(gutter);
                                    ui.vertical(|ui| {
                                        ui.set_width(content_w - gutter * 2.0);
                                        match *page {
                                            Page::Appearance => {
                                                appearance(ui, settings, theme, &mut action)
                                            }
                                            Page::Agent => {
                                                agent(ui, settings, model_label, theme, &mut action)
                                            }
                                            Page::Kilo => kilo(
                                                ui,
                                                settings,
                                                status,
                                                profile,
                                                theme,
                                                &mut action,
                                            ),
                                            Page::Usage => {
                                                usage_page(ui, settings, usage, theme, &mut action)
                                            }
                                            Page::Notifications => {
                                                notifications(ui, settings, theme, &mut action)
                                            }
                                            Page::About => {
                                                about(ui, settings, theme, update, &mut action)
                                            }
                                        }
                                        ui.add_space(space::XL);
                                    });
                                });
                            });
                    });
                });
        });
    action
}

fn compact_tab(ui: &mut Ui, page: Page, current: Page, theme: &Theme) -> egui::Response {
    let active = page == current;
    let galley =
        ui.painter()
            .layout_no_wrap(page.label().to_owned(), theme::ui_font(12.0), theme.text);
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 30.0, 28.0), Sense::click());
    let fill = if active {
        theme.surface_hi
    } else if resp.hovered() {
        theme.panel_soft
    } else {
        Color32::TRANSPARENT
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(space::RADIUS_S), fill);
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(pos2(rect.left() + 14.0, rect.center().y), vec2(12.0, 12.0)),
        page.icon(),
        if active {
            theme.accent
        } else {
            theme.text_faint
        },
        1.1,
    );
    ui.painter().text(
        pos2(rect.left() + 24.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        page.label(),
        theme::ui_font(12.0),
        if active { theme.text } else { theme.text_dim },
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn nav_row(ui: &mut Ui, page: Page, current: Page, theme: &Theme) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(NAV_W - space::S * 2.0, 32.0), Sense::click());
    let active = page == current;
    if active {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(space::RADIUS_S), theme.surface_hi);
    } else if resp.hovered() {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(space::RADIUS_S),
            Color32::from_white_alpha(6),
        );
    }
    let (fg, weight_color) = if active {
        (theme.accent, theme.text)
    } else {
        (theme.text_faint, theme.text_dim)
    };
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(pos2(rect.left() + 16.0, rect.center().y), vec2(14.0, 14.0)),
        page.icon(),
        fg,
        1.1,
    );
    ui.painter().text(
        pos2(rect.left() + 34.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        page.label(),
        theme::ui_font(12.5),
        weight_color,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn group(ui: &mut Ui, theme: &Theme, title: &str, add: impl FnOnce(&mut Ui)) {
    ui.label(
        RichText::new(title)
            .font(theme::ui_medium(11.0))
            .color(theme.text_faint),
    );
    ui.add_space(space::S);
    egui::Frame::new()
        .fill(theme.bg)
        .stroke(Stroke::new(1.0, theme.border))
        .corner_radius(CornerRadius::same(space::RADIUS_L))
        .inner_margin(Margin::same(space::L as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
    ui.add_space(space::XL);
}

fn row(ui: &mut Ui, theme: &Theme, label: &str, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        let control_w = 168.0f32.min(ui.available_width() * 0.6);
        let label_w = (ui.available_width() - control_w - space::S).max(40.0);
        ui.add(
            egui::Label::new(RichText::new(label).size(12.5).color(theme.text_dim))
                .truncate()
                .wrap_mode(egui::TextWrapMode::Truncate),
        );
        ui.scope(|ui| {
            ui.set_max_width(label_w.max(40.0));
        });
        ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| add(ui));
    });
}

fn title_case(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

fn hint(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.add(
        egui::Label::new(RichText::new(text).size(10.5).color(theme.text_faint))
            .wrap_mode(egui::TextWrapMode::Wrap),
    );
}

fn toggle(ui: &mut Ui, theme: &Theme, label: &str, description: &str, value: &mut bool) -> bool {
    let mut changed = false;
    row(ui, theme, label, |ui| {
        changed = crate::ui::switch(ui, value, theme).changed();
    });
    ui.add_space(2.0);
    hint(ui, theme, description);
    ui.add_space(space::M);
    changed
}

fn slider(ui: &mut Ui, theme: &Theme, add: impl FnOnce(&mut Ui) -> egui::Response) {
    ui.scope(|ui| {
        let widgets = &mut ui.style_mut().visuals.widgets;
        widgets.inactive.bg_fill = theme.border_strong;
        widgets.inactive.corner_radius = egui::CornerRadius::same(2);
        ui.style_mut().spacing.slider_width = 150.0;
        ui.style_mut().spacing.slider_rail_height = 4.0;
        let _ = add(ui);
    });
}

fn section_divider(ui: &mut Ui, theme: &Theme) {
    ui.add_space(space::M);
    crate::ui::hline(ui, theme);
    ui.add_space(space::M);
}

fn segmented(ui: &mut Ui, theme: &Theme, labels: &[&str], selected: &mut usize) -> bool {
    let height = 32.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let radius = CornerRadius::same(space::RADIUS_M);
    ui.painter().rect_filled(rect, radius, theme.surface);
    ui.painter().rect_stroke(
        rect,
        radius,
        Stroke::new(1.0, theme.border),
        egui::StrokeKind::Inside,
    );
    let count = labels.len().max(1);
    let cell_w = rect.width() / count as f32;
    let mut changed = false;
    for (i, label) in labels.iter().enumerate() {
        let cell = egui::Rect::from_min_size(
            pos2(rect.left() + cell_w * i as f32 + 3.0, rect.top() + 3.0),
            vec2(cell_w - 6.0, height - 6.0),
        );
        let resp = ui.interact(cell, ui.scope_id().with(("segmented", i)), Sense::click());
        let active = i == *selected;
        if active {
            ui.painter()
                .rect_filled(cell, CornerRadius::same(space::RADIUS_S), theme.accent);
        } else if resp.hovered() {
            ui.painter()
                .rect_filled(cell, CornerRadius::same(space::RADIUS_S), theme.surface_hi);
        }
        let color = if active {
            theme::on_accent(theme.accent)
        } else {
            theme.text_dim
        };
        ui.painter().text(
            cell.center(),
            egui::Align2::CENTER_CENTER,
            *label,
            theme::ui_medium(12.0),
            color,
        );
        if resp.clicked() && !active {
            *selected = i;
            changed = true;
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
    }
    changed
}

fn theme_card(
    ui: &mut Ui,
    theme: &Theme,
    accent: theme::Accent,
    selected: bool,
    width: f32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 46.0), Sense::click());
    let border = if selected {
        Stroke::new(1.5, theme.accent)
    } else if resp.hovered() {
        Stroke::new(1.0, theme.border_strong)
    } else {
        Stroke::new(1.0, theme.border)
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(space::RADIUS_M),
        theme.surface,
        border,
        egui::StrokeKind::Inside,
    );
    ui.painter().circle_filled(
        pos2(rect.left() + 20.0, rect.center().y),
        7.0,
        accent.swatch(),
    );
    ui.painter().text(
        pos2(rect.left() + 36.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        accent.label(),
        theme::ui_font(12.0),
        if selected { theme.text } else { theme.text_dim },
    );
    if selected {
        icons::paint(
            ui.painter(),
            egui::Rect::from_center_size(
                pos2(rect.right() - 16.0, rect.center().y),
                vec2(12.0, 12.0),
            ),
            Icon::Check,
            theme.accent,
            1.2,
        );
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn theme_cards(ui: &mut Ui, theme: &Theme, settings: &mut Settings, action: &mut SettingsAction) {
    let cols = 3usize;
    let gap = space::S;
    let width = ui.available_width();
    let card_w = (width - gap * (cols as f32 - 1.0)) / cols as f32;
    let current = settings.accent();
    let accents = theme::Accent::ALL;
    for start in (0..accents.len()).step_by(cols) {
        if start > 0 {
            ui.add_space(gap);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for accent in accents.iter().skip(start).take(cols) {
                let selected = *accent == current;
                let resp = theme_card(ui, theme, *accent, selected, card_w);
                if resp.clicked() && !selected {
                    settings.set_accent(*accent);
                    action.edited = true;
                }
            }
        });
    }
}

fn appearance(ui: &mut Ui, settings: &mut Settings, theme: &Theme, action: &mut SettingsAction) {
    group(ui, theme, "Mode", |ui| {
        let labels: Vec<&str> = theme::Mode::ALL.iter().map(|m| m.label()).collect();
        let mut selected = theme::Mode::ALL
            .iter()
            .position(|m| *m == settings.mode())
            .unwrap_or(0);
        if segmented(ui, theme, &labels, &mut selected) {
            settings.set_mode(theme::Mode::ALL[selected]);
            action.edited = true;
        }
        ui.add_space(space::S);
        hint(ui, theme, settings.mode().blurb());
    });

    group(ui, theme, "Color Theme", |ui| {
        theme_cards(ui, theme, settings, action);
        ui.add_space(space::S);
        hint(
            ui,
            theme,
            "Tints buttons, focus rings, links and the selection.",
        );
    });

    group(ui, theme, "Display", |ui| {
        row(ui, theme, "UI Scale", |ui| {
            let before = settings.ui_scale;
            slider(ui, theme, |ui| {
                ui.add(
                    egui::Slider::new(&mut settings.ui_scale, 0.85..=1.35)
                        .step_by(0.05)
                        .custom_formatter(|v, _| format!("{:.0}%", v * 100.0))
                        .trailing_fill(true),
                )
            });
            if (settings.ui_scale - before).abs() > f32::EPSILON {
                action.edited = true;
            }
        });
        ui.add_space(space::M);

        row(ui, theme, "Editor Font", |ui| {
            let before = settings.mono_size;
            slider(ui, theme, |ui| {
                ui.add(
                    egui::Slider::new(&mut settings.mono_size, 10.0..=22.0)
                        .step_by(0.5)
                        .custom_formatter(|v, _| format!("{v:.1} pt"))
                        .trailing_fill(true),
                )
            });
            if (settings.mono_size - before).abs() > f32::EPSILON {
                action.edited = true;
            }
        });
        ui.add_space(space::S);
        action.edited |= toggle(
            ui,
            theme,
            "Line Numbers",
            "Show gutter line numbers in the editor.",
            &mut settings.show_line_numbers,
        );
        action.edited |= toggle(
            ui,
            theme,
            "Open Maximized",
            "Start OxiCode filling the screen. On by default.",
            &mut settings.maximized,
        );
        action.edited |= toggle(
            ui,
            theme,
            "Word Wrap",
            "Soft-wrap long lines in the editor. Alt+Z toggles it from anywhere.",
            &mut settings.word_wrap,
        );
        action.edited |= toggle(
            ui,
            theme,
            "Preview Tabs",
            "Single click opens a reusable tab; double click or editing pins it. Ctrl+\\ splits the editor.",
            &mut settings.preview_tabs,
        );
        action.edited |= toggle(
            ui,
            theme,
            "Open Editors",
            "Show the OPEN EDITORS list above the folder tree.",
            &mut settings.open_editors,
        );
        action.edited |= toggle(
            ui,
            theme,
            "Split Below",
            "Stack the second editor pane under the first instead of beside it.",
            &mut settings.split_below,
        );
        action.edited |= toggle(
            ui,
            theme,
            "Show Usage",
            "Session token and cost totals in the status bar.",
            &mut settings.show_usage,
        );
    });
}

fn agent(
    ui: &mut Ui,
    settings: &mut Settings,
    model_label: &str,
    theme: &Theme,
    action: &mut SettingsAction,
) {
    group(ui, theme, "Model", |ui| {
        row(ui, theme, "Current", |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(title_case(model_label))
                        .size(12.0)
                        .color(theme.text),
                )
                .truncate(),
            );
        });
        ui.add_space(space::M);
        row(ui, theme, "Catalog", |ui| {
            ui.spacing_mut().item_spacing.x = space::M;
            if crate::ui::secondary_button(ui, "Add Provider", theme).clicked() {
                action.add_provider = true;
            }
            ui.add_space(space::XS);
            if crate::ui::secondary_button(ui, "Add Model", theme).clicked() {
                action.add_model = true;
            }
        });
        ui.add_space(space::S);
        hint(
            ui,
            theme,
            "Providers and models are written to Kilo's own configuration, so the CLI sees them too.",
        );
        section_divider(ui, theme);
        action.edited |= toggle(
            ui,
            theme,
            "Show Only Free Agents",
            "Hide paid models in the model picker. On by default.",
            &mut settings.free_agents_only,
        );
        action.edited |= toggle(
            ui,
            theme,
            "Full Auto Approvals",
            "Let the agent run tools without asking. Use with care.",
            &mut settings.full_auto,
        );
    });
}

fn kilo(
    ui: &mut Ui,
    settings: &mut Settings,
    status: &AgentStatus,
    profile: Option<&Profile>,
    theme: &Theme,
    action: &mut SettingsAction,
) {
    group(ui, theme, "Account", |ui| {
        match profile {
            Some(profile) => {
                ui.horizontal(|ui| {
                    let (avatar, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
                    ui.painter()
                        .circle_filled(avatar.center(), 15.0, theme.surface_hi);
                    let initial = profile
                        .display()
                        .chars()
                        .next()
                        .map(|c| c.to_uppercase().to_string())
                        .unwrap_or_else(|| "K".into());
                    ui.painter().text(
                        avatar.center(),
                        egui::Align2::CENTER_CENTER,
                        initial,
                        theme::ui_medium(13.0),
                        theme.text,
                    );
                    ui.add_space(space::M);
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(profile.display())
                                .size(12.5)
                                .color(theme.text),
                        );
                        if !profile.email.is_empty() && profile.email != profile.display() {
                            ui.label(
                                RichText::new(&profile.email)
                                    .size(10.5)
                                    .color(theme.text_faint),
                            );
                        }
                    });
                    ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                        // Only a real account session can be signed out of; a
                        // bare configured username has nothing to revoke.
                        if !profile.email.is_empty()
                            && crate::ui::ghost_button(ui, "Sign out", theme).clicked()
                        {
                            action.sign_out = true;
                        }
                    });
                });
            }
            None => {
                row(ui, theme, "Not signed in", |ui| {
                    if crate::ui::primary_button(ui, "Sign in to Kilo Code", None, theme).clicked()
                    {
                        action.sign_in = true;
                    }
                });
                ui.add_space(space::S);
                hint(
                    ui,
                    theme,
                    "Sign-in opens Kilo's device page and shows a code in the agent panel — no terminal needed.",
                );
            }
        }
    });

    group(ui, theme, "Kernel", |ui| {
        let (dot, text) = match status {
            AgentStatus::Ready { version, .. } => {
                (theme.green, format!("Kilo Code {version} connected"))
            }
            AgentStatus::Starting => (theme.yellow, "Starting the Kilo kernel…".to_string()),
            AgentStatus::Offline(msg) => (theme.red, msg.clone()),
        };
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
            ui.painter().circle_filled(rect.center(), 3.5, dot);
            ui.add(
                egui::Label::new(RichText::new(text).size(11.5).color(theme.text_dim))
                    .wrap_mode(egui::TextWrapMode::Wrap),
            );
        });
        ui.add_space(space::M);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::M;
            if crate::ui::secondary_button(ui, "Restart", theme).clicked() {
                action.restart = true;
            }
            if crate::ui::secondary_button(ui, "Refresh Catalog", theme).clicked() {
                action.refresh = true;
            }
        });
        section_divider(ui, theme);
        ui.label(
            RichText::new("Kilo Binary")
                .size(12.5)
                .color(theme.text_dim),
        );
        ui.add_space(space::S);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::M;
            let mut path = settings.kilo_bin.clone().unwrap_or_default();
            let edit = ui.add(
                egui::TextEdit::singleline(&mut path)
                    .hint_text("Auto-detect")
                    .desired_width((ui.available_width() - 96.0).max(120.0))
                    .margin(vec2(space::S, 5.0)),
            );
            if edit.changed() {
                settings.kilo_bin = if path.trim().is_empty() {
                    None
                } else {
                    Some(path.trim().to_string())
                };
                action.edited = true;
            }
            if crate::ui::secondary_button(ui, "Browse", theme).clicked() {
                if let Some(file) = rfd::FileDialog::new()
                    .set_title("Select the Kilo Code executable")
                    .pick_file()
                {
                    settings.kilo_bin = Some(file.to_string_lossy().to_string());
                    action.edited = true;
                    action.restart = true;
                }
            }
        });
        ui.add_space(space::XS);
        hint(
            ui,
            theme,
            "Leave empty to use the bundled CLI, then PATH, npm and bun installs.",
        );
    });
}

fn usage_page(
    ui: &mut Ui,
    settings: &mut Settings,
    usage: Usage,
    theme: &Theme,
    action: &mut SettingsAction,
) {
    group(ui, theme, "This Session", |ui| {
        let total = usage.total().max(1) as f32;
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(3), theme.border);
        if usage.total() > 0 {
            let min = 4.0f32.min(rect.width() * 0.4);
            let mut input_w = (rect.width() * usage.input as f32 / total).max(min);
            let mut output_w = (rect.width() * usage.output as f32 / total).max(min);
            let gap = if usage.output > 0 { 2.0 } else { 0.0 };
            if input_w + output_w + gap > rect.width() {
                let fit = rect.width() - gap;
                let scale = fit / (input_w + output_w);
                input_w *= scale;
                output_w *= scale;
            }
            let split = rect.left() + input_w;
            painter.rect_filled(
                egui::Rect::from_min_max(rect.min, pos2(split, rect.bottom())),
                CornerRadius::same(3),
                theme.accent,
            );
            if usage.output > 0 {
                painter.rect_filled(
                    egui::Rect::from_min_max(
                        pos2(split + gap, rect.top()),
                        pos2(split + gap + output_w, rect.bottom()),
                    ),
                    CornerRadius::same(3),
                    theme.accent.gamma_multiply(0.45),
                );
            }
        }
        ui.add_space(space::M);
        stat_row(ui, theme, "Input", &format_tokens(usage.input));
        stat_row(ui, theme, "Output", &format_tokens(usage.output));
        stat_row(ui, theme, "Total", &format_tokens(usage.total()));
        stat_row(ui, theme, "Cost", &format_cost(usage.cost));
        ui.add_space(space::S);
        hint(
            ui,
            theme,
            "Counted from every message in the active session, including tool runs.",
        );
    });

    group(ui, theme, "Display", |ui| {
        action.edited |= toggle(
            ui,
            theme,
            "Status Bar Usage",
            "Show the session token count and cost in the status bar.",
            &mut settings.show_usage,
        );
    });
}

fn stat_row(ui: &mut Ui, theme: &Theme, label: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(12.0).color(theme.text_faint));
        ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                RichText::new(value)
                    .font(theme::mono_font(12.0))
                    .color(theme.text),
            );
        });
    });
    ui.add_space(space::XS);
}

fn format_tokens(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.2}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

fn format_cost(cost: f64) -> String {
    if cost > 0.0 {
        format!("${cost:.4}")
    } else {
        "—".to_string()
    }
}

fn notifications(ui: &mut Ui, settings: &mut Settings, theme: &Theme, action: &mut SettingsAction) {
    group(ui, theme, "Notifications", |ui| {
        action.edited |= toggle(
            ui,
            theme,
            "Desktop Notifications",
            "Show a toast when an agent run finishes or needs approval.",
            &mut settings.notifications,
        );
        action.edited |= toggle(
            ui,
            theme,
            "Notification Sound",
            "Play the OxiCode chime with each notification.",
            &mut settings.notification_sound,
        );
        action.edited |= toggle(
            ui,
            theme,
            "Only When Unfocused",
            "Skip toasts and sound while OxiCode is the active window.",
            &mut settings.notify_only_unfocused,
        );
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::M;
            if crate::ui::secondary_button(ui, "Test Sound", theme).clicked() {
                action.test_sound = true;
            }
            ui.label(
                RichText::new("Uses the bundled OxiCode chime.")
                    .size(10.5)
                    .color(theme.text_faint),
            );
        });
    });
}

fn about(
    ui: &mut Ui,
    settings: &mut Settings,
    theme: &Theme,
    update: &Updater,
    action: &mut SettingsAction,
) {
    group(ui, theme, "About", |ui| {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
            icons::logo(ui.painter(), rect, theme.text);
            ui.add_space(space::M);
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(format!("OxiCode {}", crate::VERSION))
                        .font(theme::ui_medium(12.5))
                        .color(theme.text),
                );
                ui.add_space(2.0);
                ui.label(
                    RichText::new("Pure Rust · egui · Kilo Code agents")
                        .size(10.5)
                        .color(theme.text_faint),
                );
            });
        });
        ui.add_space(space::M);
        hint(
            ui,
            theme,
            "Kilo Code ships with OxiCode: the kernel runs from the bundled CLI, so there is nothing to install.",
        );
    });

    group(ui, theme, "Updates", |ui| {
        row(ui, theme, "Current version", |ui| {
            ui.label(
                RichText::new(format!("v{}", crate::VERSION))
                    .font(theme::mono_font(12.0))
                    .color(theme.text),
            );
        });
        ui.add_space(space::M);

        let (dot_color, status) = match update.phase {
            Phase::Idle => (theme.text_disabled, "Not checked yet".to_string()),
            Phase::Checking => (theme.yellow, "Checking GitHub…".to_string()),
            Phase::UpToDate => (
                theme.green,
                if update.note.is_empty() {
                    format!("Version {} is the latest", crate::VERSION)
                } else {
                    update.note.clone()
                },
            ),
            Phase::Available => (
                theme.accent,
                format!(
                    "Version {} is available",
                    update
                        .release
                        .as_ref()
                        .map(|r| r.version.clone())
                        .unwrap_or_default()
                ),
            ),
            Phase::Downloading => (
                theme.accent,
                format!("Downloading… {:.0}%", update.progress * 100.0),
            ),
            Phase::Ready => (theme.green, "Update ready — restart to install".to_string()),
            Phase::Failed => {
                let color = if update.note.starts_with("No releases") {
                    theme.yellow
                } else {
                    theme.red
                };
                (color, update.note.clone())
            }
        };
        ui.horizontal(|ui| {
            crate::ui::dot(ui, dot_color, 7.0);
            ui.add_space(space::XS);
            ui.label(RichText::new(status).size(11.5).color(theme.text_dim));
        });

        if update.phase == Phase::Downloading {
            ui.add_space(space::S);
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0), Sense::hover());
            ui.painter()
                .rect_filled(rect, CornerRadius::same(2), theme.border);
            let filled = rect.width() * update.progress.clamp(0.0, 1.0);
            ui.painter().rect_filled(
                egui::Rect::from_min_max(rect.min, pos2(rect.left() + filled, rect.bottom())),
                CornerRadius::same(2),
                theme.accent,
            );
        }

        if update.update_available() {
            if let Some(release) = update.release.as_ref() {
                if !release.notes.is_empty() {
                    ui.add_space(space::M);
                    let notes: String =
                        release.notes.lines().take(8).collect::<Vec<_>>().join("\n");
                    egui::Frame::new()
                        .fill(theme.panel_soft)
                        .stroke(Stroke::new(1.0, theme.border_soft))
                        .corner_radius(CornerRadius::same(space::RADIUS_M))
                        .inner_margin(Margin::same(space::S as i8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new(notes)
                                    .font(theme::mono_font(10.5))
                                    .color(theme.text_dim),
                            );
                        });
                }
            }
        }

        ui.add_space(space::M);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::M;
            match update.phase {
                Phase::Available => {
                    if crate::ui::primary_button(
                        ui,
                        "Download and install",
                        Some(Icon::Download),
                        theme,
                    )
                    .clicked()
                    {
                        action.install_update = true;
                    }
                }
                Phase::Ready => {
                    if crate::ui::primary_button(
                        ui,
                        "Restart and install",
                        Some(Icon::Refresh),
                        theme,
                    )
                    .clicked()
                    {
                        action.install_update = true;
                    }
                }
                Phase::Downloading | Phase::Checking => {}
                _ => {
                    if crate::ui::secondary_button_icon(
                        ui,
                        "Check for updates",
                        Icon::Refresh,
                        theme,
                    )
                    .clicked()
                    {
                        action.check_updates = true;
                    }
                }
            }
            if update.release.is_some()
                && crate::ui::secondary_button(ui, "View release", theme).clicked()
            {
                action.open_releases = true;
            }
        });
        ui.add_space(space::S);
        hint(
            ui,
            theme,
            "OxiCode updates in place: the new build downloads to your local app data, then swaps in when you restart.",
        );
        ui.add_space(space::S);
        action.edited |= toggle(
            ui,
            theme,
            "Check at Startup",
            "Ask GitHub for a new release once when OxiCode opens.",
            &mut settings.auto_check_updates,
        );
    });
}
