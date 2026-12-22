//! Welcome surface: what the empty editor shows instead of tabs. A mark, the
//! name and one line of positioning, optically centred in the editor area.
//! Opening a folder or a recent lives on the rail control and in the menus, so
//! nothing here competes with the editor for attention.

use crate::icons;
use crate::theme::{self, space, Theme};
use egui::{vec2, RichText, Sense, Ui};

const LOGO: f32 = 58.0;
const NAME: &str = "OxiCode";
const TAGLINE: &str = "A fast, native editor with an agent built in";

pub fn show(ui: &mut Ui, theme: &Theme) {
    let full = ui.available_rect_before_wrap();
    // Measure the three lines so the block lands dead centre instead of
    // starting from a guessed height.
    let name = ui
        .painter()
        .layout_no_wrap(NAME.to_owned(), theme::ui_medium(27.0), theme.text);
    let tagline =
        ui.painter()
            .layout_no_wrap(TAGLINE.to_owned(), theme::ui_font(12.5), theme.text_faint);
    let gaps = space::L + space::S + ui.spacing().item_spacing.y * 4.0;
    let hero = LOGO + name.size().y + tagline.size().y + gaps;
    let top = ((full.height() - hero) * 0.5).max(space::S);
    ui.allocate_ui(full.size(), |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(top);
            let (rect, _) = ui.allocate_exact_size(vec2(LOGO, LOGO), Sense::hover());
            icons::logo(ui.painter(), rect, theme.text);
            ui.add_space(space::L);
            ui.label(
                RichText::new(NAME)
                    .font(theme::ui_medium(27.0))
                    .color(theme.text),
            );
            ui.add_space(space::S);
            ui.label(RichText::new(TAGLINE).size(12.5).color(theme.text_faint));
        });
    });
}
