//! Sidebar chrome in the Visual Studio Code idiom: a narrow activity rail, a
//! header that names the view and carries its actions, and collapsible section
//! titles. Explorer, Search and Source Control all sit on these primitives so
//! the three views read as one panel.

use egui::{pos2, vec2, CornerRadius, Response, RichText, Sense, Stroke, Ui};

use crate::icons::{self, Icon};
use crate::theme::{self, space, Theme};

/// Width of the icon rail on the left edge of the sidebar.
pub const RAIL_W: f32 = 44.0;
/// Height of a view header ("EXPLORER", "SEARCH", …).
pub const HEADER_H: f32 = 36.0;
/// Height of a tree row or a collapsible section title.
pub const ROW_H: f32 = 22.0;
/// Left padding shared by headers, sections and rows.
pub const PAD: f32 = 12.0;
/// Width of the trailing action zone on a section header.
pub const ACTION_ZONE: f32 = 28.0;

/// Which view the sidebar is showing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum View {
    #[default]
    Files,
    Search,
    Git,
    /// The HTTP client: it takes over the editor area rather than the sidebar,
    /// the way Thunder Client's panel does.
    Api,
}

impl View {
    const ALL: [View; 4] = [View::Files, View::Search, View::Git, View::Api];

    pub fn title(self) -> &'static str {
        match self {
            View::Files => "Explorer",
            View::Search => "Search",
            View::Git => "Source Control",
            View::Api => "API Client",
        }
    }

    fn icon(self) -> Icon {
        match self {
            View::Files => Icon::Files,
            View::Search => Icon::Search,
            View::Git => Icon::GitBranch,
            View::Api => Icon::Send,
        }
    }

    fn tip(self) -> &'static str {
        match self {
            View::Files => "Explorer (Ctrl+Shift+E)",
            View::Search => "Search (Ctrl+Shift+F)",
            View::Git => "Source Control (Ctrl+Shift+G)",
            View::Api => "API Client (Ctrl+Shift+A)",
        }
    }
}

/// What the rail's foot control asked the app to do.
pub enum RailEvent {
    OpenFolder,
    OpenRecent(std::path::PathBuf),
}

/// The activity rail: the three views and the folder control.
///
/// Returns the view to switch to and, when the folder menu was used, what it
/// picked.
pub fn rail(
    ui: &mut Ui,
    current: View,
    theme: &Theme,
    recents: &[String],
) -> (Option<View>, Option<RailEvent>) {
    let mut picked = None;
    let (rect, _) = ui.allocate_exact_size(vec2(RAIL_W, ui.available_height()), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, theme.bg);
    ui.painter().line_segment(
        [rect.right_top(), rect.right_bottom()],
        Stroke::new(1.0, theme.border_soft),
    );

    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Center)),
    );
    child.spacing_mut().item_spacing = vec2(0.0, 2.0);
    child.add_space(space::S);

    for view in View::ALL {
        if rail_button(&mut child, view.icon(), view == current, view.tip(), theme).clicked() {
            picked = Some(view);
        }
    }

    let mut event = None;
    child.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
        ui.add_space(space::S);
        let resp = chrome_button(ui, Icon::Folder, "Open folder or recent (Ctrl+O)", theme);
        let mut just_opened = false;
        if resp.clicked() {
            just_opened = !menu_open(ui.ctx());
            set_menu_open(ui.ctx(), just_opened);
        }
        if menu_open(ui.ctx()) {
            if let Some(picked) = folder_menu(ui.ctx(), resp.rect, theme, recents, just_opened) {
                event = Some(picked);
                set_menu_open(ui.ctx(), false);
            }
        }
    });
    (picked, event)
}

fn menu_id() -> egui::Id {
    egui::Id::unique("sidebar-rail-folder-menu")
}

fn menu_open(ctx: &egui::Context) -> bool {
    ctx.memory(|m| m.data.get_temp::<bool>(menu_id()).unwrap_or(false))
}

fn set_menu_open(ctx: &egui::Context, open: bool) {
    ctx.memory_mut(|m| m.data.insert_temp(menu_id(), open));
}

/// The rail's folder menu: open a folder, or jump to a recent one.
fn folder_menu(
    ctx: &egui::Context,
    anchor: egui::Rect,
    theme: &Theme,
    recents: &[String],
    just_opened: bool,
) -> Option<RailEvent> {
    let mut chosen = None;
    let mut rect = egui::Rect::NOTHING;
    egui::Area::new(menu_id().with("popup"))
        .order(crate::ui::MODAL_ORDER)
        .fixed_pos(pos2(anchor.right() + 6.0, anchor.bottom()))
        .pivot(egui::Align2::LEFT_BOTTOM)
        .show(ctx, |ui| {
            let frame = egui::Frame::new()
                .fill(theme.surface_hi)
                .stroke(Stroke::new(1.0, theme.border_strong))
                .corner_radius(CornerRadius::same(8))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 8],
                    blur: 22,
                    spread: 0,
                    color: egui::Color32::from_black_alpha(90),
                })
                .inner_margin(egui::Margin::symmetric(6, 6));
            frame.show(ui, |ui| {
                ui.set_min_width(252.0);
                ui.set_max_width(300.0);
                if menu_row(
                    ui,
                    Some(Icon::Folder),
                    "Open folder…",
                    Some("Ctrl+O"),
                    theme,
                )
                .clicked()
                {
                    chosen = Some(RailEvent::OpenFolder);
                }
                let live: Vec<&String> = recents
                    .iter()
                    .filter(|r| std::path::Path::new(r).is_dir())
                    .take(6)
                    .collect();
                if !live.is_empty() {
                    ui.add_space(4.0);
                    ui.separator();
                    ui.add_space(2.0);
                    ui.label(RichText::new("RECENT").size(9.5).color(theme.text_faint));
                    for path in live {
                        let name = std::path::Path::new(path)
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| path.clone());
                        if menu_row(ui, Some(Icon::History), &name, Some(path), theme).clicked() {
                            chosen = Some(RailEvent::OpenRecent(std::path::PathBuf::from(path)));
                        }
                    }
                }
            });
            rect = ui.min_rect();
        });
    // The press that opened the menu is still in this frame's input; it lands
    // on the button, so ignore it until the next one.
    let clicked_out = !just_opened
        && ctx.input(|i| {
            i.pointer.any_click()
                && i.pointer
                    .interact_pos()
                    .map(|p| !rect.expand(6.0).contains(p))
                    .unwrap_or(false)
        });
    if clicked_out || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        set_menu_open(ctx, false);
    }
    chosen
}

fn menu_row(
    ui: &mut Ui,
    icon: Option<Icon>,
    label: &str,
    hint: Option<&str>,
    theme: &Theme,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(5), theme.surface);
    }
    let mut left = rect.left() + 8.0;
    if let Some(icon) = icon {
        icons::paint(
            ui.painter(),
            egui::Rect::from_center_size(pos2(left + 6.0, rect.center().y), vec2(12.0, 12.0)),
            icon,
            theme.text_faint,
            1.1,
        );
        left += 20.0;
    }
    let mut right = rect.right() - 8.0;
    if let Some(hint) = hint {
        let galley =
            ui.painter()
                .layout_no_wrap(hint.to_owned(), theme::ui_font(10.0), theme.text_disabled);
        right -= galley.size().x + 10.0;
        ui.painter().galley(
            pos2(
                rect.right() - 8.0 - galley.size().x,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            theme.text_disabled,
        );
    }
    ui.painter().text(
        pos2(left, rect.center().y),
        egui::Align2::LEFT_CENTER,
        crate::design::ellipsize(label, (right - left).max(20.0), 6.2),
        theme::ui_font(12.0),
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

fn rail_button(ui: &mut Ui, icon: Icon, active: bool, tip: &str, theme: &Theme) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(RAIL_W, 38.0), Sense::click());
    if active {
        ui.painter().rect_filled(
            egui::Rect::from_min_max(
                pos2(rect.left(), rect.top() + 7.0),
                pos2(rect.left() + 2.0, rect.bottom() - 7.0),
            ),
            CornerRadius::same(1),
            theme.accent,
        );
    }
    let color = if active {
        theme.text
    } else if resp.hovered() {
        theme.text_dim
    } else {
        theme.text_faint
    };
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(rect.center(), vec2(20.0, 20.0)),
        icon,
        color,
        1.2,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.on_hover_text(RichText::new(tip).size(11.0).color(theme.text_dim))
}

/// A 24 px rail-style chrome button (used at the foot of the rail).
fn chrome_button(ui: &mut Ui, icon: Icon, tip: &str, theme: &Theme) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(RAIL_W, 32.0), Sense::click());
    let color = if resp.hovered() {
        theme.text
    } else {
        theme.text_faint
    };
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(rect.center(), vec2(18.0, 18.0)),
        icon,
        color,
        1.1,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.on_hover_text(RichText::new(tip).size(11.0).color(theme.text_dim))
}

/// The view header: an uppercase title with room for actions on the right.
///
/// Returns the rect the caller can paint action buttons into (right to left).
pub fn header(ui: &mut Ui, title: &str, theme: &Theme) -> egui::Rect {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEADER_H), Sense::hover());
    let galley =
        ui.painter()
            .layout_no_wrap(title.to_uppercase(), theme::ui_medium(10.5), theme.text_dim);
    ui.painter().galley(
        pos2(rect.left() + PAD, rect.center().y - galley.size().y * 0.5),
        galley,
        theme.text_dim,
    );
    rect
}

/// Small icon button for a header lane, right-aligned by the caller.
pub fn action(ui: &mut Ui, icon: Icon, tip: &str, theme: &Theme) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
    let color = if resp.hovered() {
        theme.text
    } else {
        theme.text_faint
    };
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(space::RADIUS_S), theme.wash(10));
    }
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(rect.center(), vec2(14.0, 14.0)),
        icon,
        color,
        1.1,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.on_hover_text(RichText::new(tip).size(11.0).color(theme.text_dim))
}

/// Collapsible section title, like VS Code's "OPEN EDITORS" and folder rows.
/// Returns `true` when the section was toggled this frame.
pub fn section_title(
    ui: &mut Ui,
    label: &str,
    open: bool,
    hovered_icon: bool,
    theme: &Theme,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, theme.wash(6));
    }
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(
            pos2(rect.left() + PAD + 3.0, rect.center().y),
            vec2(12.0, 12.0),
        ),
        if open {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        },
        if resp.hovered() || hovered_icon {
            theme.text_dim
        } else {
            theme.text_faint
        },
        1.0,
    );
    let galley =
        ui.painter()
            .layout_no_wrap(label.to_uppercase(), theme::ui_medium(10.5), theme.text_dim);
    ui.painter().galley(
        pos2(
            rect.left() + PAD + 18.0,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        theme.text_dim,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

/// Result of clicking a counted section header.
pub struct SectionResponse {
    pub clicked: bool,
    pub secondary: bool,
}

/// Section header with a count and an optional trailing action, like VS Code's
/// "Changes (3)" with its "Stage All" button.
pub fn section_title_with_count(
    ui: &mut Ui,
    label: &str,
    count: usize,
    open: bool,
    action: Option<(Icon, &str)>,
    theme: &Theme,
) -> SectionResponse {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, theme.wash(6));
    }
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(
            pos2(rect.left() + PAD + 3.0, rect.center().y),
            vec2(12.0, 12.0),
        ),
        if open {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        },
        if resp.hovered() {
            theme.text_dim
        } else {
            theme.text_faint
        },
        1.0,
    );
    let galley =
        ui.painter()
            .layout_no_wrap(label.to_uppercase(), theme::ui_medium(10.5), theme.text_dim);
    let label_x = rect.left() + PAD + 18.0;
    let label_w = galley.size().x;
    ui.painter().galley(
        pos2(label_x, rect.center().y - galley.size().y * 0.5),
        galley,
        theme.text_dim,
    );
    let count_galley =
        ui.painter()
            .layout_no_wrap(count.to_string(), theme::ui_font(10.0), theme.text_disabled);
    ui.painter().galley(
        pos2(
            label_x + label_w + 5.0,
            rect.center().y - count_galley.size().y * 0.5,
        ),
        count_galley,
        theme.text_disabled,
    );

    // The action zone is resolved from the click position rather than a nested
    // widget, so pressing it never also toggles the section.
    let mut secondary = false;
    if let Some((icon, tip)) = action {
        let zone = egui::Rect::from_min_max(
            pos2(rect.right() - ACTION_ZONE, rect.top()),
            rect.right_bottom(),
        );
        let hovering = resp.hovered()
            && ui
                .ctx()
                .pointer_hover_pos()
                .is_some_and(|p| zone.contains(p));
        if resp.hovered() || hovering {
            if hovering {
                ui.painter().rect_filled(
                    zone.shrink2(vec2(4.0, 3.0)),
                    CornerRadius::same(4),
                    theme.wash(10),
                );
            }
            icons::paint(
                ui.painter(),
                egui::Rect::from_center_size(zone.center(), vec2(12.0, 12.0)),
                icon,
                if hovering {
                    theme.text
                } else {
                    theme.text_faint
                },
                1.0,
            );
            if hovering {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                resp.clone().on_hover_text(tip);
            }
        }
        if resp.clicked()
            && resp
                .interact_pointer_pos()
                .is_some_and(|p| p.x > rect.right() - ACTION_ZONE)
        {
            secondary = true;
        }
    }
    SectionResponse {
        clicked: resp.clicked() && !secondary,
        secondary,
    }
}

/// A row highlight for lists: selection tint or hover wash.
pub fn row_background(ui: &Ui, rect: egui::Rect, selected: bool, hovered: bool, theme: &Theme) {
    if selected {
        ui.painter().rect_filled(
            rect,
            CornerRadius::ZERO,
            theme::tint_alpha(theme.accent, 0.16, theme.surface),
        );
    } else if hovered {
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, theme.wash(6));
    }
}

/// Compact styling for context menus, so they read like a native menu rather
/// than a stack of default buttons.
pub fn style_menu(ui: &mut Ui, theme: &Theme) {
    let style = ui.style_mut();
    style.spacing.button_padding = vec2(10.0, 4.0);
    style.spacing.item_spacing = vec2(0.0, 1.0);
    style.spacing.menu_margin = egui::Margin::same(4);
    style.visuals.widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
    style.visuals.widgets.hovered.weak_bg_fill = theme.wash(12);
    style.visuals.widgets.active.weak_bg_fill = theme.wash(18);
    style.visuals.widgets.inactive.bg_stroke = Stroke::NONE;
    style
        .text_styles
        .insert(egui::TextStyle::Button, theme::ui_font(12.0));
}

/// Empty view message, centred and quiet.
pub fn empty(ui: &mut Ui, text: &str, theme: &Theme) {
    empty_with(ui, text, theme, space::XL);
}

/// The same note, tucked straight under whatever explains it rather than
/// floating in the middle of the panel.
pub fn empty_near(ui: &mut Ui, text: &str, theme: &Theme) {
    empty_with(ui, text, theme, space::M);
}

fn empty_with(ui: &mut Ui, text: &str, theme: &Theme, gap: f32) {
    ui.add_space(gap);
    ui.vertical_centered(|ui| {
        ui.add(
            egui::Label::new(RichText::new(text).size(11.5).color(theme.text_faint))
                .wrap_mode(egui::TextWrapMode::Wrap),
        );
    });
}
