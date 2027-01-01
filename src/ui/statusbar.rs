//! The bottom status bar: one layout and paint path for every label, glyph and
//! chip, so they share a single text baseline, a single optical icon size and
//! one vertical centre inside the bar.

use std::sync::Arc;

use egui::{pos2, vec2, Color32, CornerRadius, FontId, Painter, Rect, Sense, Stroke, Ui};

use crate::icons::{self, Icon};
use crate::theme::{self, space, Theme};

/// One body size for every label in the bar.
pub const FONT_SIZE: f32 = 11.0;
/// One optical size for every glyph in the bar.
pub const ICON_SIZE: f32 = icons::XS;
/// Gap between a glyph and the text it labels.
pub const ICON_GAP: f32 = 5.0;
/// Equal gap between neighbouring items.
pub const ITEM_GAP: f32 = space::M;
/// Gap that separates the left group from the right group.
pub const GROUP_GAP: f32 = space::L;
/// Outer horizontal padding on both ends.
pub const PAD_X: f32 = space::M;
/// Height of pill chips.
pub const CHIP_HEIGHT: f32 = 20.0;
/// Horizontal padding inside a chip.
pub const CHIP_PAD: f32 = 8.0;
/// Radius of the small state dot.
pub const DOT_RADIUS: f32 = 3.5;
/// How narrow an ellipsized label may shrink before it is dropped instead.
pub const SHRINK_FLOOR: f32 = 28.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// What clicking an item asks the app to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    ToggleProblems,
    ToggleEol,
    ChangeLanguage,
    SignIn,
    StartUpdate,
}

/// A leading mark in the uniform glyph slot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Glyph {
    Icon(Icon),
    Dot(Color32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Chip {
    Solid(Color32),
    Outline {
        border: Color32,
        hover_fill: Color32,
    },
    Progress {
        fraction: f32,
        color: Color32,
    },
}

/// The context readout shown when the token count is hovered.
#[derive(Clone, Debug)]
pub struct UsageHover {
    pub pct: String,
    pub window: String,
    pub fraction: f32,
    pub input: String,
    pub output: String,
    pub total: String,
    pub cost: String,
    pub model: String,
}

#[derive(Clone, Debug, Default)]
pub enum Hover {
    #[default]
    None,
    Text(String),
    Usage(UsageHover),
}

#[derive(Clone, Debug)]
pub struct Item {
    pub text: String,
    pub color: Color32,
    pub glyph: Option<(Glyph, Color32)>,
    pub chip: Option<Chip>,
    pub hover: Hover,
    pub action: Option<Action>,
    /// Ellipsize to fit when the bar runs out of room.
    pub shrink: bool,
    /// Ellipsize long text to this width even when the bar has room.
    pub max_width: Option<f32>,
    /// Lower priority items are dropped first when the bar cannot fit.
    pub priority: u8,
}

impl Item {
    pub fn new(text: impl Into<String>, color: Color32) -> Self {
        Self {
            text: text.into(),
            color,
            glyph: None,
            chip: None,
            hover: Hover::None,
            action: None,
            shrink: false,
            max_width: None,
            priority: 10,
        }
    }

    pub fn icon(mut self, icon: Icon, color: Color32) -> Self {
        self.glyph = Some((Glyph::Icon(icon), color));
        self
    }

    pub fn dot(mut self, color: Color32) -> Self {
        self.glyph = Some((Glyph::Dot(color), color));
        self
    }

    pub fn chip(mut self, chip: Chip) -> Self {
        self.chip = Some(chip);
        self
    }

    pub fn tooltip(mut self, text: impl Into<String>) -> Self {
        self.hover = Hover::Text(text.into());
        self
    }

    pub fn usage_hover(mut self, hover: UsageHover) -> Self {
        self.hover = Hover::Usage(hover);
        self
    }

    pub fn action(mut self, action: Action) -> Self {
        self.action = Some(action);
        self
    }

    pub fn shrink(mut self) -> Self {
        self.shrink = true;
        self
    }

    pub fn max_width(mut self, width: f32) -> Self {
        self.max_width = Some(width);
        self
    }

    pub fn priority(mut self, priority: u8) -> Self {
        self.priority = priority;
        self
    }
}

#[derive(Clone, Debug, Default)]
pub struct Model {
    pub left: Vec<Item>,
    pub right: Vec<Item>,
}

/// What the bar painted, for tests and callers.
#[derive(Clone, Debug)]
pub struct PaintedItem {
    pub side: Side,
    pub index: usize,
    pub text: String,
    /// The text as fitted (ellipsized) into the slot.
    pub fitted_text: String,
    /// Full hit rect of the item.
    pub rect: Rect,
    /// Box rect of the painted text (None when nothing was painted).
    pub text_rect: Option<Rect>,
    pub glyph: Option<Glyph>,
    /// The fixed optical glyph slot (uniform size for every glyph).
    pub glyph_rect: Option<Rect>,
}

#[derive(Clone, Debug)]
pub struct Output {
    pub bar: Rect,
    pub center_y: f32,
    pub items: Vec<PaintedItem>,
    pub clicked: Vec<Action>,
}

struct Slot<'a> {
    item: &'a Item,
    side: Side,
    index: usize,
    glyph_w: f32,
    pad: f32,
    min_w: f32,
    width: f32,
    dropped: bool,
}

fn glyph_w(item: &Item) -> f32 {
    if item.glyph.is_some() {
        ICON_SIZE + ICON_GAP
    } else {
        0.0
    }
}

fn chip_pad(item: &Item) -> f32 {
    if item.chip.is_some() {
        CHIP_PAD
    } else {
        0.0
    }
}

fn prepare<'a>(
    painter: &Painter,
    font: &FontId,
    item: &'a Item,
    side: Side,
    index: usize,
) -> Slot<'a> {
    let glyph_w = glyph_w(item);
    let pad = chip_pad(item);
    let natural = painter
        .layout_no_wrap(item.text.clone(), font.clone(), item.color)
        .size()
        .x;
    let text_w = match item.max_width {
        Some(max) => natural.min(max),
        None => natural,
    };
    let content = glyph_w + text_w;
    let nat_w = if item.chip.is_some() {
        content + 2.0 * pad
    } else {
        content
    };
    let min_text = if item.shrink {
        text_w.min(SHRINK_FLOOR)
    } else {
        text_w
    };
    let min_content = glyph_w + min_text;
    let min_w = if item.chip.is_some() {
        min_content + 2.0 * pad
    } else {
        min_content
    };
    Slot {
        item,
        side,
        index,
        glyph_w,
        pad,
        min_w,
        width: nat_w,
        dropped: false,
    }
}

fn side_width(slots: &[Slot], side: Side) -> f32 {
    let count = slots
        .iter()
        .filter(|s| s.side == side && !s.dropped)
        .count();
    if count == 0 {
        return 0.0;
    }
    let widths: f32 = slots
        .iter()
        .filter(|s| s.side == side && !s.dropped)
        .map(|s| s.width)
        .sum();
    widths + ITEM_GAP * (count as f32 - 1.0)
}

fn total_width(slots: &[Slot]) -> f32 {
    let left = side_width(slots, Side::Left);
    let right = side_width(slots, Side::Right);
    if left > 0.0 && right > 0.0 {
        left + GROUP_GAP + right
    } else {
        left + right
    }
}

fn fit_galley(
    painter: &Painter,
    text: &str,
    font: &FontId,
    color: Color32,
    max_w: f32,
) -> Arc<egui::Galley> {
    let full = painter.layout_no_wrap(text.to_owned(), font.clone(), color);
    if full.size().x <= max_w + 0.01 || text.is_empty() {
        return full;
    }
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        let mut probe: String = chars[..mid].iter().collect();
        probe.push('…');
        if painter.layout_no_wrap(probe, font.clone(), color).size().x <= max_w + 0.01 {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    if lo == 0 {
        let ell = painter.layout_no_wrap("…".to_owned(), font.clone(), color);
        if ell.size().x <= max_w + 0.01 {
            return ell;
        }
        return painter.layout_no_wrap(String::new(), font.clone(), color);
    }
    let mut s: String = chars[..lo].iter().collect();
    s.push('…');
    painter.layout_no_wrap(s, font.clone(), color)
}

pub fn show(ui: &mut Ui, model: &Model, theme: &Theme) -> Output {
    let bar = ui.max_rect();
    let center_y = (bar.center().y * 2.0).round() * 0.5;
    let font = theme::ui_font(FONT_SIZE);
    let painter = ui.painter().clone();

    let left_x0 = bar.left() + PAD_X;
    let right_x1 = bar.right() - PAD_X;
    let available = (right_x1 - left_x0).max(0.0);

    let mut slots: Vec<Slot> = Vec::new();
    for (i, item) in model.left.iter().enumerate() {
        slots.push(prepare(&painter, &font, item, Side::Left, i));
    }
    for (i, item) in model.right.iter().enumerate() {
        slots.push(prepare(&painter, &font, item, Side::Right, i));
    }

    let mut excess = total_width(&slots) - available;
    if excess > 0.01 {
        // Shrink ellipsizable labels proportionally before giving anything up.
        let reducible: Vec<(usize, f32)> = slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let r = s.width - s.min_w;
                (r > 0.01).then_some((i, r))
            })
            .collect();
        let total_reducible: f32 = reducible.iter().map(|(_, r)| *r).sum();
        if total_reducible > 0.0 {
            let take = excess.min(total_reducible);
            for (i, r) in reducible {
                slots[i].width -= take * (r / total_reducible);
            }
            excess = total_width(&slots) - available;
        }
        // Still too wide: drop the least important items, right side first.
        if excess > 0.01 {
            let mut order: Vec<usize> = (0..slots.len()).collect();
            order.sort_by_key(|&i| {
                let s = &slots[i];
                let side_rank: u8 = if s.side == Side::Right { 0 } else { 1 };
                (s.item.priority, side_rank, u16::MAX - s.index as u16)
            });
            for i in order {
                if excess <= 0.01 {
                    break;
                }
                if slots[i].dropped {
                    continue;
                }
                slots[i].dropped = true;
                excess = total_width(&slots) - available;
            }
        }
    }

    let mut out = Output {
        bar,
        center_y,
        items: Vec::new(),
        clicked: Vec::new(),
    };

    let mut x = left_x0;
    for slot in slots.iter().filter(|s| s.side == Side::Left && !s.dropped) {
        paint_slot(ui, &painter, &font, theme, bar, center_y, slot, x, &mut out);
        x += slot.width + ITEM_GAP;
    }
    let mut xr = right_x1;
    let right_slots: Vec<&Slot> = slots
        .iter()
        .filter(|s| s.side == Side::Right && !s.dropped)
        .collect();
    for slot in right_slots.into_iter().rev() {
        let x = xr - slot.width;
        paint_slot(ui, &painter, &font, theme, bar, center_y, slot, x, &mut out);
        xr = x - ITEM_GAP;
    }

    out
}

#[allow(clippy::too_many_arguments)]
fn paint_slot(
    ui: &mut Ui,
    painter: &Painter,
    font: &FontId,
    theme: &Theme,
    bar: Rect,
    center_y: f32,
    slot: &Slot,
    x: f32,
    out: &mut Output,
) {
    let item = slot.item;
    let width = slot.width;
    let item_rect = Rect::from_min_max(pos2(x, bar.top()), pos2(x + width, bar.bottom()));
    let sense = if item.action.is_some() {
        Sense::click()
    } else {
        Sense::hover()
    };
    let id = ui
        .scope_id()
        .with(("statusbar", slot.side == Side::Right, slot.index));
    let resp = ui.interact(item_rect, id, sense);
    let hovered = resp.hovered();

    if hovered && item.action.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let text_color = match item.chip {
        Some(Chip::Solid(_)) => Color32::WHITE,
        _ => item.color,
    };

    if let Some(chip) = item.chip {
        let chip_rect =
            Rect::from_center_size(pos2(x + width * 0.5, center_y), vec2(width, CHIP_HEIGHT));
        let radius = CornerRadius::same((CHIP_HEIGHT * 0.5) as u8);
        match chip {
            Chip::Solid(fill) => {
                let fill = if hovered {
                    fill.gamma_multiply(1.18)
                } else {
                    fill
                };
                painter.rect_filled(chip_rect, radius, fill);
            }
            Chip::Outline { border, hover_fill } => {
                painter.rect(
                    chip_rect,
                    radius,
                    if hovered {
                        hover_fill
                    } else {
                        Color32::TRANSPARENT
                    },
                    Stroke::new(1.0, border),
                    egui::StrokeKind::Inside,
                );
            }
            Chip::Progress { fraction, color } => {
                crate::ui::progress_track(painter, chip_rect, theme, fraction, color);
            }
        }
    }

    let mut cursor_x = x + slot.pad;
    let mut glyph_rect = None;
    if let Some((glyph, color)) = item.glyph {
        let rect = Rect::from_center_size(
            pos2(cursor_x + ICON_SIZE * 0.5, center_y),
            vec2(ICON_SIZE, ICON_SIZE),
        );
        match glyph {
            Glyph::Icon(icon) => icons::paint(painter, rect, icon, color, 1.1),
            Glyph::Dot(dot) => {
                painter.circle_filled(rect.center(), DOT_RADIUS, dot);
            }
        }
        glyph_rect = Some(rect);
        cursor_x += slot.glyph_w;
    }

    let text_budget = (x + width - slot.pad - cursor_x).max(0.0);
    let galley = fit_galley(painter, &item.text, font, text_color, text_budget);
    let mut fitted_text = String::new();
    let text_rect = if galley.size().x > 0.0 && !item.text.is_empty() {
        let pos = pos2(cursor_x, center_y - galley.size().y * 0.5);
        fitted_text = galley.job.text.clone();
        painter.galley(pos, galley.clone(), text_color);
        Some(Rect::from_min_size(pos, galley.size()))
    } else {
        None
    };

    out.items.push(PaintedItem {
        side: slot.side,
        index: slot.index,
        text: item.text.clone(),
        fitted_text,
        rect: item_rect,
        text_rect,
        glyph: item.glyph.map(|(g, _)| g),
        glyph_rect,
    });

    if let Some(action) = item.action {
        if resp.clicked() {
            out.clicked.push(action);
        }
    }
    match &item.hover {
        Hover::None => {}
        Hover::Text(tip) => {
            let _ = resp.on_hover_text(
                egui::RichText::new(tip.clone())
                    .size(FONT_SIZE)
                    .color(theme.text_dim),
            );
        }
        Hover::Usage(info) => {
            let _ = resp.on_hover_ui(|ui| usage_tooltip(ui, info, theme));
        }
    }
}

fn usage_tooltip(ui: &mut Ui, info: &UsageHover, t: &Theme) {
    ui.set_width(186.0);
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(format!("Context · {}", info.pct))
                .size(FONT_SIZE)
                .color(t.text_faint),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                egui::RichText::new(&info.window)
                    .size(FONT_SIZE)
                    .color(t.text_dim),
            );
        });
    });
    let frac = info.fraction.clamp(0.0, 1.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(2), t.surface_hi);
    if frac > 0.0 {
        ui.painter().rect_filled(
            Rect::from_min_size(rect.min, vec2(rect.width() * frac, rect.height())),
            CornerRadius::same(2),
            if frac > 0.9 { t.red } else { t.accent },
        );
    }
    ui.add_space(6.0);
    usage_row(ui, "Input", &info.input);
    usage_row(ui, "Output", &info.output);
    usage_row(ui, "Total", &info.total);
    usage_row(ui, "Cost", &info.cost);
    usage_row(ui, "Model", &info.model);
}

fn usage_row(ui: &mut Ui, key: &str, value: &str) {
    let t = theme::active();
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 15.0), Sense::hover());
    let painter = ui.painter();
    painter.text(
        pos2(rect.left(), rect.center().y),
        egui::Align2::LEFT_CENTER,
        key,
        theme::ui_font(FONT_SIZE),
        t.text_faint,
    );
    painter.text(
        pos2(rect.right(), rect.center().y),
        egui::Align2::RIGHT_CENTER,
        crate::design::ellipsize(value, 118.0, 6.2),
        theme::ui_font(FONT_SIZE),
        t.text_dim,
    );
}
