pub mod add_model;
pub mod agent_panel;
pub mod ai_edit_view;
pub mod api_view;
pub mod debug_view;
pub mod diagnostics_view;
pub mod diff_view;
pub mod editor_view;
pub mod explorer;
pub mod folding;
pub mod git_view;
pub mod history_view;
pub mod image_view;
pub mod markdown;
pub mod minimap;
pub mod palette;
pub mod preview_view;
pub mod problems_view;
pub mod settings_view;
pub mod sidebar;
pub mod task_palette;
pub mod terminal_view;
pub mod tests_view;
pub mod trash_view;

use crate::icons::{self, Icon};
use crate::theme::{self, space, Theme};
use egui::{vec2, Color32, CornerRadius, Order, Response, RichText, Sense, Stroke, Ui, Vec2};

/// Width every dropdown row shares, so shortcuts line up in a column.
pub const MENU_W: f32 = 250.0;

/// One row of a dropdown menu: label left, shortcut right, dimmed when the
/// action is not available here.
pub fn menu_item(ui: &mut Ui, theme: &Theme, label: &str, shortcut: &str, enabled: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(MENU_W, 22.0), Sense::click());
    if enabled && resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), theme.wash(14));
    }
    let color = if enabled {
        theme.text
    } else {
        theme.text_disabled
    };
    let painter = ui.painter();
    painter.text(
        egui::pos2(rect.left() + 9.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        theme::ui_font(11.5),
        color,
    );
    if !shortcut.is_empty() {
        painter.text(
            egui::pos2(rect.right() - 9.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            shortcut,
            theme::ui_font(10.5),
            theme.text_faint,
        );
    }
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    enabled && resp.clicked()
}

/// Height of every single-line field in the app.
pub const FIELD_H: f32 = 26.0;

/// What a single-line field reads. Everything that differs between fields lives
/// here; the geometry does not.
pub struct Field<'a> {
    pub id: &'a str,
    pub hint: &'a str,
    pub size: f32,
    pub mono: bool,
    pub password: bool,
    pub color: Color32,
    pub hint_color: Color32,
}

impl<'a> Field<'a> {
    pub fn new(id: &'a str, size: f32, theme: &Theme) -> Self {
        Self {
            id,
            hint: "",
            size,
            mono: false,
            password: false,
            color: theme.text,
            hint_color: theme.text_faint,
        }
    }

    pub fn hint(mut self, hint: &'a str) -> Self {
        self.hint = hint;
        self
    }

    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }

    pub fn password(mut self) -> Self {
        self.password = true;
        self
    }

    pub fn color(mut self, color: Color32) -> Self {
        self.color = color;
        self
    }

    pub fn hint_color(mut self, color: Color32) -> Self {
        self.hint_color = color;
        self
    }

    fn font(&self) -> egui::FontId {
        if self.mono {
            theme::mono_font(self.size)
        } else {
            theme::ui_font(self.size)
        }
    }
}

/// The rect one line of text occupies, centred in `field`.
///
/// Every input goes through this: egui draws a single-line edit from the top of
/// its box, so a box taller than the text row shows the text riding high with a
/// gap underneath. Sizing the row to the font and centring it keeps the padding
/// above and below identical at any font size or scale.
pub fn text_row(ui: &Ui, field: &egui::Rect, font: &egui::FontId) -> egui::Rect {
    let row = ui.ctx().fonts_mut(|f| f.row_height(font));
    egui::Rect::from_center_size(field.center(), vec2(field.width(), row.min(field.height())))
}

/// A centred single-line input inside `rect`, which the caller has already drawn
/// as a field.
pub fn input(ui: &mut Ui, rect: egui::Rect, value: &mut String, field: Field) -> Response {
    let font = field.font();
    let row = text_row(ui, &rect, &font);
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(row)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.spacing_mut().interact_size.y = row.height();
    let mut edit = egui::TextEdit::singleline(value)
        .id_salt(field.id)
        .frame(egui::Frame::NONE)
        .margin(Vec2::ZERO)
        .desired_width(row.width())
        .font(font)
        .text_color(field.color)
        .password(field.password)
        .align(egui::Align2::LEFT_CENTER);
    if !field.hint.is_empty() {
        edit = edit.hint_text(
            RichText::new(field.hint)
                .size(field.size)
                .color(field.hint_color),
        );
    }
    child.add(edit)
}

/// The app's framed field: [`FIELD_H`] tall, drawn by us and hosting a centred
/// [`input`].
pub fn field(ui: &mut Ui, width: f32, value: &mut String, field: Field, theme: &Theme) -> Response {
    let (rect, _) = ui.allocate_exact_size(vec2(width, FIELD_H), Sense::hover());
    ui.painter().rect(
        rect,
        CornerRadius::same(space::RADIUS_S),
        theme.surface,
        Stroke::new(1.0, theme.border),
        egui::StrokeKind::Inside,
    );
    let inner = egui::Rect::from_min_max(
        egui::pos2(rect.left() + space::S, rect.top()),
        egui::pos2(rect.right() - space::S, rect.bottom()),
    );
    input(ui, inner, value, field)
}

/// Separator between groups inside a dropdown menu.
pub fn menu_gap(ui: &mut Ui) {
    ui.add_space(5.0);
    ui.separator();
    ui.add_space(5.0);
}

/// Thin scrollbar that only thickens while the pointer is on the bar itself.
///
/// Scrims sit above the app, dialogs above their scrim.
///
/// egui paints areas of the same order in id order, so a dialog that shares
/// its backdrop's order can land underneath it; dialogs therefore use the
/// tooltip layer, which is always painted last.
pub const SCRIM_ORDER: Order = Order::Foreground;
pub const MODAL_ORDER: Order = Order::Tooltip;

pub fn vscroll(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug) -> egui::ScrollArea {
    let rect = ui.available_rect_before_wrap();
    let on_bar = ui
        .input(|i| i.pointer.interact_pos())
        .is_some_and(|p| p.y >= rect.top() && p.y <= rect.bottom() && p.x >= rect.right() - 12.0);
    let scroll = &mut ui.style_mut().spacing.scroll;
    scroll.bar_width = if on_bar { 8.0 } else { 4.0 };
    scroll.bar_inner_margin = 2.0;
    scroll.handle_min_length = 24.0;
    egui::ScrollArea::vertical().id_salt(id)
}

pub fn hscroll(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug) -> egui::ScrollArea {
    let rect = ui.available_rect_before_wrap();
    let on_bar = ui
        .input(|i| i.pointer.interact_pos())
        .is_some_and(|p| p.x >= rect.left() && p.x <= rect.right() && p.y >= rect.bottom() - 12.0);
    let scroll = &mut ui.style_mut().spacing.scroll;
    scroll.bar_width = if on_bar { 8.0 } else { 4.0 };
    scroll.bar_inner_margin = 2.0;
    scroll.handle_min_length = 24.0;
    egui::ScrollArea::horizontal().id_salt(id)
}

pub fn icon_button(ui: &mut Ui, icon: Icon, size: f32, tip: &str, theme: &Theme) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let (fill, color) = if resp.is_pointer_button_down_on() {
        (Color32::from_white_alpha(14), theme.text)
    } else if resp.hovered() {
        (Color32::from_white_alpha(9), theme.text)
    } else {
        (Color32::TRANSPARENT, theme.text_dim)
    };
    if fill != Color32::TRANSPARENT {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(space::RADIUS_S), fill);
    }
    icons::paint(ui.painter(), rect.shrink(size * 0.29), icon, color, 1.4);
    if tip.is_empty() {
        resp
    } else {
        resp.on_hover_text(RichText::new(tip).size(11.5).color(theme.text_dim))
    }
}

/// Animated switch used wherever a boolean is set, in place of a checkbox.
pub fn switch(ui: &mut Ui, on: &mut bool, theme: &Theme) -> Response {
    const W: f32 = 34.0;
    const H: f32 = 18.0;
    const KNOB: f32 = 7.0;
    let (rect, mut resp) = ui.allocate_exact_size(vec2(W, H), Sense::click());
    let hovered = resp.hovered();
    let t = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("knob"), *on, 0.14);
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let track = if *on {
        if resp.is_pointer_button_down_on() {
            theme.accent_pressed
        } else if hovered {
            theme.accent_hover
        } else {
            theme.accent
        }
    } else if resp.is_pointer_button_down_on() {
        theme.border_strong
    } else if hovered {
        theme.surface_hi.gamma_multiply(1.35)
    } else {
        theme.surface_hi
    };
    let radius = CornerRadius::same((H / 2.0) as u8);
    let painter = ui.painter();
    painter.rect_filled(rect, radius, track);
    if !*on {
        let edge = if hovered {
            theme.text_faint
        } else {
            theme.border_strong
        };
        painter.rect_stroke(
            rect.shrink(0.5),
            radius,
            Stroke::new(1.0, edge),
            egui::StrokeKind::Inside,
        );
    }
    let x = egui::lerp((rect.left() + H / 2.0)..=(rect.right() - H / 2.0), t);
    painter.circle_filled(
        egui::pos2(x, rect.center().y),
        KNOB,
        if *on { Color32::WHITE } else { theme.text_dim },
    );
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// A progress track with a rounded fill, shared by the update chip and the
/// settings row so both read the same way.
pub fn progress_track(
    painter: &egui::Painter,
    rect: egui::Rect,
    theme: &Theme,
    fraction: f32,
    color: egui::Color32,
) {
    let radius = egui::CornerRadius::same((rect.height() * 0.5).clamp(1.0, 9.0) as u8);
    painter.rect_filled(rect, radius, theme.wash(22));
    let done = rect.width() * fraction.clamp(0.0, 1.0);
    if done <= 0.5 {
        return;
    }
    let fill = egui::Rect::from_min_size(rect.min, vec2(done, rect.height()));
    painter
        .with_clip_rect(rect.intersect(fill))
        .rect_filled(rect, radius, color);
}

/// How the update affordance reads at this moment.
pub struct UpdateChip {
    pub label: String,
    pub tip: String,
    pub color: egui::Color32,
    /// `Some` while a build is being fetched or swapped in.
    pub fraction: Option<f32>,
    pub clickable: bool,
}

/// The chip for the updater's current phase, or `None` when there is nothing
/// to say: one click downloads, installs and restarts, so the label spells out
/// what the click does at every stage.
pub fn update_chip(updater: &crate::update::Updater, theme: &Theme) -> Option<UpdateChip> {
    use crate::update::Phase;
    let version = updater
        .release
        .as_ref()
        .map(|r| r.version.clone())
        .unwrap_or_default();
    let chip = match updater.phase {
        Phase::Available => UpdateChip {
            label: format!("Update {version}"),
            tip: format!("Download OxiCode {version} and restart into it"),
            color: theme.accent,
            fraction: None,
            clickable: true,
        },
        Phase::Downloading => {
            let pct = (updater.progress * 100.0).round() as i32;
            UpdateChip {
                label: format!("Updating {pct}%"),
                tip: format!("Downloading OxiCode {version} — {pct}%"),
                color: theme.accent,
                fraction: Some(updater.progress),
                clickable: false,
            }
        }
        Phase::Installing => UpdateChip {
            label: "Installing…".to_string(),
            tip: format!("Swapping in OxiCode {version}; the editor restarts itself"),
            color: theme.accent,
            fraction: Some(1.0),
            clickable: false,
        },
        Phase::Ready => UpdateChip {
            label: format!("Restart to update {version}"),
            tip: "The new build is staged: restart now to run it".to_string(),
            color: theme.accent,
            fraction: None,
            clickable: true,
        },
        Phase::Failed if updater.release.is_some() => UpdateChip {
            label: "Update failed · retry".to_string(),
            tip: if updater.note.is_empty() {
                "The update did not finish".to_string()
            } else {
                updater.note.clone()
            },
            color: theme.red,
            fraction: None,
            clickable: true,
        },
        _ => return None,
    };
    Some(chip)
}

/// Borderless low-emphasis button with a hover surface.
pub fn ghost_button(ui: &mut Ui, text: &str, theme: &Theme) -> Response {
    button(ui, text, None, theme, ButtonKind::Ghost)
}

/// Filled accent button for the single primary action on a surface.
pub fn primary_button(ui: &mut Ui, text: &str, icon: Option<Icon>, theme: &Theme) -> Response {
    button(ui, text, icon, theme, ButtonKind::Primary)
}

/// Outlined button for secondary actions.
pub fn secondary_button(ui: &mut Ui, text: &str, theme: &Theme) -> Response {
    button(ui, text, None, theme, ButtonKind::Secondary)
}

/// Outlined button with a leading icon.
pub fn secondary_button_icon(ui: &mut Ui, text: &str, icon: Icon, theme: &Theme) -> Response {
    button(ui, text, Some(icon), theme, ButtonKind::Secondary)
}

enum ButtonKind {
    Primary,
    Secondary,
    Ghost,
}

fn button(
    ui: &mut Ui,
    text: &str,
    icon: Option<Icon>,
    theme: &Theme,
    kind: ButtonKind,
) -> Response {
    let font = theme::ui_medium(12.0);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), theme.text);
    let icon_w = if icon.is_some() { 19.0 } else { 0.0 };
    let pad_x = match kind {
        ButtonKind::Primary => 15.0,
        _ => 11.0,
    };
    let min_h = match kind {
        ButtonKind::Primary => 30.0,
        _ => 28.0,
    };
    let size = vec2(
        galley.size().x + pad_x * 2.0 + icon_w,
        galley.size().y.max(16.0) + 10.0,
    )
    .max(vec2(0.0, min_h));
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter();
    match kind {
        ButtonKind::Primary => {
            let fill = if resp.is_pointer_button_down_on() {
                theme.accent_pressed
            } else if resp.hovered() {
                theme.accent_hover
            } else {
                theme.accent
            };
            painter.rect_filled(rect, CornerRadius::same(space::RADIUS_M), fill);
        }
        ButtonKind::Secondary => {
            let fill = if resp.hovered() {
                theme.surface_hi
            } else {
                theme.surface
            };
            painter.rect_filled(rect, CornerRadius::same(space::RADIUS_M), fill);
            painter.rect_stroke(
                rect,
                CornerRadius::same(space::RADIUS_M),
                Stroke::new(1.0, theme.border_strong),
                egui::StrokeKind::Inside,
            );
        }
        ButtonKind::Ghost => {
            if resp.hovered() {
                painter.rect_filled(rect, CornerRadius::same(space::RADIUS_S), theme.surface_hi);
            }
        }
    }
    let text_color = match kind {
        ButtonKind::Primary => Color32::WHITE,
        _ => theme.text_dim,
    };
    let galley = painter.layout_no_wrap(text.to_owned(), font, text_color);
    let mut x = rect.center().x - (galley.size().x + icon_w) * 0.5;
    if let Some(icon) = icon {
        icons::paint(
            painter,
            egui::Rect::from_center_size(egui::pos2(x + 7.0, rect.center().y), Vec2::splat(14.0)),
            icon,
            text_color,
            1.3,
        );
        x += icon_w;
    }
    painter.galley(
        egui::pos2(x, rect.center().y - galley.size().y * 0.5),
        galley,
        text_color,
    );
    resp
}

pub fn chip(ui: &mut Ui, label: &str, active: bool, theme: &Theme) -> Response {
    let (text_color, fill, stroke) = if active {
        (theme.accent_text, theme.accent_soft, theme.accent_line)
    } else {
        (theme.text_dim, Color32::TRANSPARENT, theme.border_strong)
    };
    ui.add(
        egui::Button::new(RichText::new(label).size(11.0).color(text_color))
            .fill(fill)
            .stroke(Stroke::new(1.0, stroke))
            .corner_radius(CornerRadius::same(12))
            .min_size(vec2(0.0, 24.0)),
    )
}

pub fn hline(ui: &mut Ui, theme: &Theme) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, theme.border_soft);
}

pub fn section_label(ui: &mut Ui, text: &str, theme: &Theme) {
    ui.label(
        RichText::new(text.to_uppercase())
            .size(10.0)
            .font(theme::ui_medium(10.0))
            .color(theme.text_faint)
            .extra_letter_spacing(0.9),
    );
}

pub fn dot(ui: &mut Ui, color: Color32, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    ui.painter().circle_filled(rect.center(), size * 0.5, color);
}

/// Small rounded tag used for statuses and file types.
pub fn badge(ui: &mut Ui, text: &str, color: Color32, theme: &Theme) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), theme::ui_medium(10.0), color);
    let pad = Vec2::new(7.0, 2.5);
    let size = galley.size() + pad * 2.0;
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(5), color.gamma_multiply(0.14));
    ui.painter().galley(rect.min + pad, galley, color);
    let _ = theme;
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, Rect};

    fn context() -> egui::Context {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        crate::theme::apply_style(&ctx, 12.5, 1.0);
        ctx
    }

    fn release() -> crate::update::Release {
        crate::update::Release {
            tag: "v0.1.17".into(),
            version: "0.1.17".into(),
            notes: String::new(),
            page: String::new(),
            asset_name: Some("OxiCode-0.1.17-windows-x64.exe".into()),
            asset_url: Some("https://example.com/a.exe".into()),
            asset_size: 8_000_000,
        }
    }

    fn chip_at(phase: crate::update::Phase) -> (crate::update::Updater, Option<UpdateChip>) {
        let mut updater = crate::update::Updater::new();
        updater.release = Some(release());
        updater.phase = phase;
        let chip = update_chip(&updater, &crate::theme::DARK);
        (updater, chip)
    }

    #[test]
    fn the_chip_offers_the_whole_update_in_one_click() {
        let (_u, chip) = chip_at(crate::update::Phase::Available);
        let chip = chip.expect("a chip once a release is known");
        assert!(chip.clickable, "it must be clickable");
        assert_eq!(chip.label, "Update 0.1.17");
        assert!(chip.fraction.is_none(), "no bar until it is working");
        assert!(
            chip.tip.contains("restart"),
            "the tooltip says what happens: {}",
            chip.tip
        );
    }

    #[test]
    fn the_chip_turns_into_a_bar_while_it_works() {
        let (mut updater, _) = chip_at(crate::update::Phase::Downloading);
        updater.progress = 0.37;
        let chip = update_chip(&updater, &crate::theme::DARK).expect("a chip");
        assert_eq!(chip.label, "Updating 37%");
        assert_eq!(chip.fraction, Some(0.37));
        assert!(!chip.clickable, "clicking again while it runs does nothing");

        updater.phase = crate::update::Phase::Installing;
        let chip = update_chip(&updater, &crate::theme::DARK).expect("a chip");
        assert_eq!(chip.label, "Installing…");
        assert_eq!(chip.fraction, Some(1.0));
        assert!(!chip.clickable);
    }

    #[test]
    fn a_staged_build_offers_the_restart_and_a_failure_offers_a_retry() {
        let (mut updater, _) = chip_at(crate::update::Phase::Ready);
        let chip = update_chip(&updater, &crate::theme::DARK).expect("a chip");
        assert_eq!(chip.label, "Restart to update 0.1.17");
        assert!(chip.clickable);

        updater.phase = crate::update::Phase::Failed;
        updater.note = "Download failed: timeout".into();
        let chip = update_chip(&updater, &crate::theme::DARK).expect("a chip");
        assert_eq!(chip.label, "Update failed · retry");
        assert!(chip.clickable);
        assert!(chip.tip.contains("timeout"), "the reason is in the tooltip");
    }

    #[test]
    fn nothing_is_shown_when_there_is_nothing_to_do() {
        let mut updater = crate::update::Updater::new();
        for phase in [
            crate::update::Phase::Idle,
            crate::update::Phase::Checking,
            crate::update::Phase::UpToDate,
        ] {
            updater.phase = phase.clone();
            assert!(
                update_chip(&updater, &crate::theme::DARK).is_none(),
                "{phase:?} must not claim attention"
            );
        }
        // A failure with no release to retry is silent too.
        updater.phase = crate::update::Phase::Failed;
        updater.release = None;
        assert!(update_chip(&updater, &crate::theme::DARK).is_none());
    }

    #[test]
    fn a_text_row_sits_centred_in_its_field() {
        let ctx = context();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
            ..Default::default()
        };
        let mut rows = Vec::new();
        let mut out = ctx.run_ui(input, |ui| {
            for height in [18.0, crate::ui::FIELD_H, 40.0] {
                for size in [12.0, 13.0, 14.0] {
                    let field = Rect::from_min_size(pos2(10.0, 10.0), vec2(200.0, height));
                    let row = text_row(ui, &field, &crate::theme::ui_font(size));
                    rows.push((height, field, row));
                }
            }
        });
        out.textures_delta.clear();
        assert!(!rows.is_empty());
        for (height, field, row) in rows {
            assert!(
                (row.center().y - field.center().y).abs() < 0.01,
                "field {height} tall centres at {} but its text row centres at {}",
                field.center().y,
                row.center().y
            );
            assert!(
                (row.center().x - field.center().x).abs() < 0.01,
                "text row drifted horizontally in a {height} tall field"
            );
            assert!(
                row.height() <= field.height(),
                "text row {} is taller than its {height} field",
                row.height()
            );
            let top = row.top() - field.top();
            let bottom = field.bottom() - row.bottom();
            assert!(
                (top - bottom).abs() < 0.01,
                "{top} above the text but {bottom} below it"
            );
        }
    }

    #[test]
    fn a_short_field_clamps_its_row_instead_of_overflowing() {
        let ctx = context();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
            ..Default::default()
        };
        let mut row = Rect::NOTHING;
        let mut field = Rect::NOTHING;
        let mut out = ctx.run_ui(input, |ui| {
            field = Rect::from_min_size(pos2(0.0, 0.0), vec2(120.0, 6.0));
            row = text_row(ui, &field, &crate::theme::ui_font(13.0));
        });
        out.textures_delta.clear();
        assert!(row.height() <= field.height());
        assert!((row.center().y - field.center().y).abs() < 0.01);
    }

    /// One gate for single-line inputs: anything that builds its own TextEdit
    /// can drift out of the field again, so the whole tree goes through
    /// [`input`].
    #[test]
    fn single_line_inputs_go_through_the_shared_field() {
        fn walk(dir: &std::path::Path, hits: &mut Vec<String>) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, hits);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let Ok(text) = std::fs::read_to_string(&path) else {
                        continue;
                    };
                    if text.contains("TextEdit::singleline") {
                        hits.push(path.display().to_string());
                    }
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut hits = Vec::new();
        walk(&root, &mut hits);
        assert_eq!(
            hits.len(),
            1,
            "single-line inputs must be built by ui::input only, found in: {hits:?}"
        );
        assert!(
            hits[0].ends_with("ui\\mod.rs") || hits[0].ends_with("ui/mod.rs"),
            "the one TextEdit::singleline belongs in ui/mod.rs, found it in {}",
            hits[0]
        );
    }
}
