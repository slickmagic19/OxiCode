//! The API client, drawn into the editor area the way Thunder Client is: a
//! collections and history column on the left, the request builder above the
//! response on the right.

use crate::api::{self, Api, AuthKind, BodyKind, Method, Request};
use crate::icons::{self, Icon};
use crate::theme::{self, Theme};
use crate::ui::{Field, FIELD_H};
use egui::{pos2, vec2, Align, Align2, CornerRadius, Layout, Rect, Sense, Stroke, Ui};

const LEFT_W: f32 = 236.0;

/// What the surface asks the app to do after a frame.
#[derive(Default)]
pub struct ApiAction {
    pub close: bool,
}

const REQ_TABS: [&str; 5] = ["Params", "Headers", "Body", "Auth", "Env"];

/// One line of text that stops with an ellipsis at `max_w`, measured in the
/// font it is painted with so it never runs into the column beside it.
fn one_line(
    ui: &Ui,
    text: &str,
    font: egui::FontId,
    color: egui::Color32,
    max_w: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::single_section(
        text.to_string(),
        egui::TextFormat {
            font_id: font,
            color,
            ..Default::default()
        },
    );
    job.wrap = egui::text::TextWrapping {
        max_width: max_w.max(8.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    ui.ctx().fonts_mut(|f| f.layout_job(job))
}

/// Paint a laid-out line centred on `center_y` starting at `left`.
fn paint_line(
    ui: &Ui,
    galley: std::sync::Arc<egui::Galley>,
    left: f32,
    center_y: f32,
    color: egui::Color32,
) {
    let h = galley.size().y;
    ui.painter()
        .galley(pos2(left, center_y - h * 0.5), galley, color);
}

/// Colour of a verb, the way Thunder Client tints its chips.
pub fn method_color(method: Method, theme: &Theme) -> egui::Color32 {
    match method {
        Method::Get => theme.green,
        Method::Post => theme.yellow,
        Method::Put => theme.blue,
        Method::Patch => egui::Color32::from_rgb(0xb4, 0x8c, 0xff),
        Method::Delete => theme.red,
        Method::Head | Method::Options => theme.text_dim,
    }
}

pub fn show(ui: &mut Ui, api: &mut Api, theme: &Theme) -> ApiAction {
    let mut action = ApiAction::default();
    let full = ui.available_rect_before_wrap();
    ui.painter().rect_filled(full, CornerRadius::ZERO, theme.bg);

    let head = Rect::from_min_size(full.min, vec2(full.width(), 36.0));
    header(ui, api, theme, head, &mut action);

    let body = Rect::from_min_max(pos2(full.left(), head.bottom()), full.max);
    ui.painter().line_segment(
        [head.left_bottom(), head.right_bottom()],
        Stroke::new(1.0, theme.border_soft),
    );
    // A narrow editor area (sidebar plus agent panel open) gives the list less
    // room so the request builder keeps enough width to type into.
    let left_w = if body.width() < 760.0 { 186.0 } else { LEFT_W };
    let left = Rect::from_min_max(body.min, pos2(body.left() + left_w, body.bottom()));
    let right = Rect::from_min_max(pos2(left.right(), body.top()), body.max);
    ui.painter().line_segment(
        [left.right_top(), left.right_bottom()],
        Stroke::new(1.0, theme.border_soft),
    );

    let mut left_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(left.shrink2(vec2(10.0, 10.0)))
            .layout(Layout::top_down(Align::Min)),
    );
    left_ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    side(&mut left_ui, api, theme);

    let mut right_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(right.shrink2(vec2(14.0, 10.0)))
            .layout(Layout::top_down(Align::Min)),
    );
    right_ui.spacing_mut().item_spacing = vec2(0.0, 8.0);
    let env_before = api.store.env.clone();
    builder(&mut right_ui, api, theme);
    if api.store.env != env_before {
        // Environment edits are worth keeping even before the next send.
        let _ = api.save_store();
    }

    action
}

fn header(ui: &mut Ui, api: &mut Api, theme: &Theme, rect: Rect, action: &mut ApiAction) {
    let eyebrow = ui.painter().layout_no_wrap(
        "API CLIENT".to_string(),
        theme::ui_medium(11.0),
        theme.text_dim,
    );
    let eyebrow_w = eyebrow.size().x;
    ui.painter().galley(
        pos2(rect.left() + 14.0, rect.center().y - eyebrow.size().y * 0.5),
        eyebrow,
        theme.text_dim,
    );
    let title = if api.current.name.is_empty() {
        api.current.url.clone()
    } else {
        api.current.name.clone()
    };
    let title = if title.is_empty() {
        "Untitled request".to_string()
    } else {
        title
    };
    let title_x = rect.left() + 14.0 + eyebrow_w + 14.0;
    let title_galley = one_line(
        ui,
        &title,
        theme::ui_font(12.5),
        theme.text,
        rect.right() - 36.0 - title_x,
    );
    paint_line(ui, title_galley, title_x, rect.center().y, theme.text);
    let close =
        Rect::from_center_size(pos2(rect.right() - 22.0, rect.center().y), vec2(22.0, 22.0));
    let hit = ui.interact(close, ui.scope_id().with("api-close"), Sense::click());
    if hit.hovered() {
        ui.painter()
            .rect_filled(close, CornerRadius::same(4), theme.wash(14));
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    icons::paint(
        ui.painter(),
        Rect::from_center_size(close.center(), vec2(12.0, 12.0)),
        Icon::Close,
        if hit.hovered() {
            theme.text
        } else {
            theme.text_dim
        },
        1.2,
    );
    if hit.clicked() {
        action.close = true;
    }
}

/// Collections and history down the left side.
fn side(ui: &mut Ui, api: &mut Api, theme: &Theme) {
    let width = ui.available_width();
    let mut open_request: Option<Request> = None;
    let mut delete: Option<String> = None;
    let pad = 4.0;

    crate::ui::section_label(ui, "Collections", theme);
    ui.add_space(6.0);
    let (new_rect, new_hit) = ui.allocate_exact_size(vec2(width, 26.0), Sense::click());
    if new_hit.hovered() {
        ui.painter()
            .rect_filled(new_rect, CornerRadius::same(4), theme.wash(12));
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    icons::paint(
        ui.painter(),
        Rect::from_center_size(
            pos2(new_rect.left() + 13.0, new_rect.center().y),
            vec2(12.0, 12.0),
        ),
        Icon::Plus,
        if new_hit.hovered() {
            theme.text
        } else {
            theme.text_dim
        },
        1.2,
    );
    let new_label = if new_hit.hovered() {
        theme.text
    } else {
        theme.text_dim
    };
    let new_galley = one_line(
        ui,
        "New Request",
        theme::ui_font(12.0),
        new_label,
        width - 34.0,
    );
    paint_line(
        ui,
        new_galley,
        new_rect.left() + 26.0,
        new_rect.center().y,
        new_label,
    );
    if new_hit.clicked() {
        api.new_request();
    }
    ui.add_space(12.0);

    if api.store.collections.is_empty() {
        ui.label(
            egui::RichText::new("Saved requests show up here.")
                .size(11.0)
                .color(theme.text_faint),
        );
        ui.add_space(4.0);
    }
    for (ci, collection) in api.store.collections.iter().enumerate() {
        let head = Rect::from_min_size(ui.cursor().min, vec2(width, 18.0));
        let name_galley = one_line(
            ui,
            &collection.name,
            theme::ui_medium(11.5),
            theme.text,
            width - pad * 2.0,
        );
        paint_line(
            ui,
            name_galley,
            head.left() + pad,
            head.center().y,
            theme.text,
        );
        ui.allocate_rect(head, Sense::hover());
        ui.add_space(2.0);
        for request in &collection.requests {
            let (rect, resp) = ui.allocate_exact_size(vec2(width, 26.0), Sense::click());
            let active = api.current.id == request.id;
            if active || resp.hovered() {
                ui.painter().rect_filled(
                    rect,
                    CornerRadius::same(4),
                    if active {
                        theme.wash(16)
                    } else {
                        theme.wash(9)
                    },
                );
            }
            chip(
                ui,
                theme,
                request.method,
                pos2(rect.left() + pad + 2.0, rect.center().y),
            );
            let name_x = rect.left() + pad + 48.0;
            let name_color = if active { theme.text } else { theme.text_dim };
            let name_galley = one_line(
                ui,
                &request.name,
                theme::ui_font(11.5),
                name_color,
                rect.right() - pad - 22.0 - name_x,
            );
            paint_line(ui, name_galley, name_x, rect.center().y, name_color);
            let del = Rect::from_center_size(
                pos2(rect.right() - pad - 10.0, rect.center().y),
                vec2(18.0, 18.0),
            );
            let del_hit = ui.interact(
                del,
                ui.scope_id().with(("api-del", ci, &request.id)),
                Sense::click(),
            );
            if resp.hovered() || del_hit.hovered() {
                icons::paint(
                    ui.painter(),
                    Rect::from_center_size(del.center(), vec2(11.0, 11.0)),
                    Icon::Trash,
                    if del_hit.hovered() {
                        theme.red
                    } else {
                        theme.text_faint
                    },
                    1.1,
                );
            }
            if del_hit.clicked() {
                delete = Some(request.id.clone());
            } else if resp.clicked() {
                open_request = Some(request.clone());
            }
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
        }
        ui.add_space(8.0);
    }

    ui.add_space(6.0);
    crate::ui::section_label(ui, "History", theme);
    ui.add_space(6.0);
    if api.store.history.is_empty() {
        ui.label(
            egui::RichText::new("Requests you send land here.")
                .size(11.0)
                .color(theme.text_faint),
        );
    }
    for (hi, entry) in api.store.history.iter().enumerate() {
        let (rect, resp) = ui.allocate_exact_size(vec2(width, 26.0), Sense::click());
        if resp.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(4), theme.wash(10));
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        chip(
            ui,
            theme,
            entry.method,
            pos2(rect.left() + pad + 2.0, rect.center().y),
        );
        let status_color = if entry.status == 0 {
            theme.red
        } else if entry.status < 300 {
            theme.green
        } else if entry.status < 400 {
            theme.blue
        } else if entry.status < 500 {
            theme.yellow
        } else {
            theme.red
        };
        let status = if entry.status == 0 {
            "err".to_string()
        } else {
            entry.status.to_string()
        };
        let status_galley =
            ui.painter()
                .layout_no_wrap(status.clone(), theme::mono_font(10.5), status_color);
        let status_w = status_galley.size().x;
        let right_edge = rect.right() - pad - 2.0;
        ui.painter().galley(
            pos2(
                right_edge - status_w,
                rect.center().y - status_galley.size().y * 0.5,
            ),
            status_galley,
            status_color,
        );
        let url = entry.url.replace("https://", "").replace("http://", "");
        let url_x = rect.left() + pad + 48.0;
        let url_color = if resp.hovered() {
            theme.text
        } else {
            theme.text_dim
        };
        let url_galley = one_line(
            ui,
            &url,
            theme::ui_font(11.0),
            url_color,
            right_edge - status_w - 8.0 - url_x,
        );
        paint_line(ui, url_galley, url_x, rect.center().y, url_color);
        if resp.clicked() {
            open_request = Some(entry.request.clone());
        }
        let _ = hi;
    }

    if let Some(request) = open_request {
        api.open(request);
    }
    if let Some(id) = delete {
        api.delete_request(&id);
    }
}

/// A small coloured verb chip.
fn chip(ui: &mut Ui, theme: &Theme, method: Method, left_center: egui::Pos2) {
    let color = method_color(method, theme);
    let galley =
        ui.painter()
            .layout_no_wrap(method.label().to_string(), theme::mono_font(9.5), color);
    let rect = Rect::from_min_size(
        pos2(left_center.x, left_center.y - 8.0),
        vec2((galley.size().x + 10.0).max(40.0), 16.0),
    );
    ui.painter()
        .rect_filled(rect, CornerRadius::same(3), color.gamma_multiply(0.22));
    ui.painter().galley(
        pos2(rect.left() + 5.0, rect.center().y - galley.size().y * 0.5),
        galley,
        color,
    );
}

/// The request builder on top, the response under it.
fn builder(ui: &mut Ui, api: &mut Api, theme: &Theme) {
    let width = ui.available_width();

    // Method, URL, Send.
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let current = Method::ALL
            .iter()
            .position(|m| *m == api.current.method)
            .unwrap_or(0);
        let labels: Vec<&str> = Method::ALL.iter().map(|m| m.label()).collect();
        let picker_w = if width < 520.0 { 84.0 } else { 96.0 };
        let picker = Rect::from_min_size(ui.cursor().min, vec2(picker_w, FIELD_H));
        ui.allocate_rect(picker, Sense::hover());
        let tint = method_color(api.current.method, theme);
        let picked = crate::ui::settings_view::dropdown_tinted(
            ui,
            theme,
            "api-method",
            &labels,
            current,
            picker,
            picker_w,
            tint,
        );
        if let Some(index) = picked {
            api.current.method = Method::ALL[index];
        }
        let used = picker_w + 8.0 + 86.0 + 16.0;
        let url_w = (width - used).max(120.0);
        let hint = "https://api.example.com/users";
        let field_resp = crate::ui::field(
            ui,
            url_w,
            &mut api.current.url,
            Field::new("api-url", 12.5, theme).hint(hint).mono(),
            theme,
        );
        if field_resp.changed() {
            api.response = None;
        }
        // Enter in the URL is Thunder Client's fastest path to a response.
        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
        if field_resp.lost_focus() && enter && !api.running {
            api.send();
        }
        let busy = api.running;
        let label = if busy { "Sending…" } else { "Send" };
        if crate::ui::primary_button(ui, label, Some(Icon::Send), theme).clicked() && !busy {
            api.send();
        }
    });

    // Request tabs, Save at the far right, over a hairline like the editor's
    // tab strip.
    let mut switch: Option<usize> = None;
    let strip = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (i, label) in REQ_TABS.iter().enumerate() {
            let active = api.req_tab == i;
            let galley = ui.painter().layout_no_wrap(
                label.to_string(),
                theme::ui_font(12.0),
                if active { theme.text } else { theme.text_dim },
            );
            let tab_w = (galley.size().x + 24.0).max(56.0);
            let (rect, resp) = ui.allocate_exact_size(vec2(tab_w, 28.0), Sense::click());
            if resp.hovered() && !active {
                ui.painter()
                    .rect_filled(rect, CornerRadius::same(4), theme.wash(8));
            }
            let color = if active { theme.text } else { theme.text_dim };
            ui.painter().galley(
                pos2(
                    rect.center().x - galley.size().x * 0.5,
                    rect.center().y - galley.size().y * 0.5,
                ),
                galley,
                color,
            );
            if active {
                let line = Rect::from_min_size(
                    pos2(rect.left() + 6.0, rect.bottom() - 2.0),
                    vec2(rect.width() - 12.0, 2.0),
                );
                ui.painter()
                    .rect_filled(line, CornerRadius::same(1), theme.accent);
            }
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp.clicked() {
                switch = Some(i);
            }
        }
        if let Some(i) = switch {
            api.req_tab = i;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if crate::ui::secondary_button_icon(ui, "Save", Icon::Save, theme).clicked() {
                api.save_open = !api.save_open;
                if api.save_open {
                    api.save_name = api.current.name.clone();
                    api.save_collection = api
                        .store
                        .collections
                        .first()
                        .map(|c| c.name.clone())
                        .unwrap_or_else(|| "Requests".to_string());
                    api.message = None;
                }
            }
        });
    });
    ui.painter().line_segment(
        [
            pos2(
                strip.response.rect.left(),
                strip.response.rect.bottom() + 1.0,
            ),
            pos2(
                strip.response.rect.right(),
                strip.response.rect.bottom() + 1.0,
            ),
        ],
        Stroke::new(1.0, theme.border_soft),
    );

    if api.save_open {
        save_row(ui, api, theme);
    } else {
        ui.add_space(2.0);
    }

    // The tab body, sized to leave room for the response.
    let pane_h = (ui.available_height() * 0.42).max(160.0);
    let pane_top = ui.cursor().min.y;
    let pane = Rect::from_min_size(pos2(ui.cursor().min.x, pane_top), vec2(width, pane_h));
    ui.painter().rect(
        pane,
        CornerRadius::same(4),
        theme.bg,
        Stroke::new(1.0, theme.border_soft),
        egui::StrokeKind::Inside,
    );
    let inner = pane.shrink(10.0);
    let mut body_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::top_down(Align::Min)),
    );
    body_ui.spacing_mut().item_spacing = vec2(0.0, 6.0);
    match api.req_tab {
        0 => kv_table(
            &mut body_ui,
            theme,
            "Query parameters",
            &mut api.current.params,
        ),
        1 => kv_table(&mut body_ui, theme, "Headers", &mut api.current.headers),
        2 => body_tab(&mut body_ui, api, theme, inner.width()),
        3 => auth_tab(&mut body_ui, api, theme, inner.width()),
        _ => env_tab(&mut body_ui, api, theme),
    }
    ui.allocate_rect(pane, Sense::hover());
    ui.add_space(12.0);
    let sep = ui.cursor().min;
    ui.painter().line_segment(
        [pos2(sep.x, sep.y), pos2(sep.x + width, sep.y)],
        Stroke::new(1.0, theme.border_soft),
    );
    ui.add_space(10.0);

    response_pane(ui, api, theme, width);
}

/// The inline save bar: collection name and request name.
fn save_row(ui: &mut Ui, api: &mut Api, theme: &Theme) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        crate::ui::field(
            ui,
            150.0,
            &mut api.save_collection,
            Field::new("api-save-collection", 12.0, theme).hint("Collection"),
            theme,
        );
        crate::ui::field(
            ui,
            190.0,
            &mut api.save_name,
            Field::new("api-save-name", 12.0, theme).hint("Request name"),
            theme,
        );
        if crate::ui::primary_button(ui, "Save", None, theme).clicked() {
            let collection = api.save_collection.clone();
            let name = api.save_name.clone();
            match api.save_current(&collection, &name) {
                Ok(()) => {
                    api.save_open = false;
                    api.message = Some(format!("Saved to {collection}"));
                }
                Err(err) => api.message = Some(err),
            }
        }
        if crate::ui::secondary_button(ui, "Cancel", theme).clicked() {
            api.save_open = false;
        }
        if let Some(note) = &api.message {
            ui.label(
                egui::RichText::new(note)
                    .size(11.0)
                    .color(if note.starts_with("Saved") {
                        theme.green
                    } else {
                        theme.red
                    }),
            );
        }
    });
    ui.add_space(2.0);
}

/// A key/value table: one row per pair plus a spare empty row to type into,
/// with a delete button on each filled row.
fn kv_table(ui: &mut Ui, theme: &Theme, hint: &str, rows: &mut Vec<api::Kv>) {
    if rows
        .last()
        .is_none_or(|r| !r.key.is_empty() || !r.value.is_empty())
    {
        rows.push(api::Kv::new());
    }
    let width = ui.available_width();
    let key_w = (width * 0.34).clamp(84.0, 260.0);
    let value_w = (width - key_w - 62.0).max(70.0);
    let mut remove: Option<usize> = None;
    egui::ScrollArea::vertical()
        .id_salt("api-kv")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (i, row) in rows.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    check(ui, theme, &mut row.on);
                    crate::ui::field(
                        ui,
                        key_w,
                        &mut row.key,
                        Field::new(&format!("api-k{i}"), 11.5, theme)
                            .hint(if i == 0 { hint } else { "key" })
                            .mono(),
                        theme,
                    );
                    crate::ui::field(
                        ui,
                        value_w,
                        &mut row.value,
                        Field::new(&format!("api-v{i}"), 11.5, theme)
                            .hint("value")
                            .mono(),
                        theme,
                    );
                    if !row.key.is_empty() || !row.value.is_empty() {
                        if crate::ui::icon_button(ui, Icon::Trash, 22.0, "Remove row", theme)
                            .clicked()
                        {
                            remove = Some(i);
                        }
                    } else {
                        ui.add_space(22.0);
                    }
                });
            }
        });
    if let Some(i) = remove {
        rows.remove(i);
    }
}

fn check(ui: &mut Ui, theme: &Theme, on: &mut bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::click());
    let box_rect = Rect::from_center_size(rect.center(), vec2(14.0, 14.0));
    let fill = if *on { theme.accent } else { theme.surface };
    ui.painter()
        .rect_filled(box_rect, CornerRadius::same(3), fill);
    if !*on {
        ui.painter().rect_stroke(
            box_rect,
            CornerRadius::same(3),
            Stroke::new(1.0, theme.border_strong),
            egui::StrokeKind::Inside,
        );
    } else {
        icons::paint(
            ui.painter(),
            Rect::from_center_size(box_rect.center(), vec2(10.0, 10.0)),
            Icon::Check,
            theme::on_accent(theme.accent),
            1.4,
        );
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.clicked() {
        *on = !*on;
    }
    resp.clicked()
}

fn body_tab(ui: &mut Ui, api: &mut Api, theme: &Theme, width: f32) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let labels: Vec<&str> = BodyKind::ALL.iter().map(|k| k.label()).collect();
        let current = BodyKind::ALL
            .iter()
            .position(|k| *k == api.current.body_kind)
            .unwrap_or(0);
        let rect = Rect::from_min_size(ui.cursor().min, vec2(190.0, FIELD_H));
        ui.allocate_rect(rect, Sense::hover());
        if let Some(index) = crate::ui::settings_view::dropdown_in(
            ui,
            theme,
            "api-body-kind",
            &labels,
            current,
            rect,
            190.0,
        ) {
            api.current.body_kind = BodyKind::ALL[index];
        }
        if api.current.body_kind == BodyKind::Json
            && crate::ui::secondary_button(ui, "Pretty", theme).clicked()
        {
            api.current.body = api::pretty_body(&api.current.body);
        }
    });
    match api.current.body_kind {
        BodyKind::None => {
            ui.label(
                egui::RichText::new("This request sends no body.")
                    .size(11.5)
                    .color(theme.text_faint),
            );
        }
        BodyKind::Form => kv_table(ui, theme, "field", &mut api.current.form),
        _ => {
            let rect = Rect::from_min_size(
                ui.cursor().min,
                vec2(width, (ui.available_height() - 4.0).max(80.0)),
            );
            ui.painter().rect(
                rect,
                CornerRadius::same(4),
                theme.surface,
                Stroke::new(1.0, theme.border),
                egui::StrokeKind::Inside,
            );
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(rect.shrink(6.0))
                    .layout(Layout::top_down(Align::Min)),
            );
            egui::ScrollArea::vertical()
                .id_salt("api-body")
                .auto_shrink([false, false])
                .show(&mut child, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut api.current.body)
                            .id_salt("api-body-edit")
                            .frame(egui::Frame::NONE)
                            .desired_width(f32::INFINITY)
                            .font(theme::mono_font(12.0))
                            .text_color(theme.text)
                            .hint_text(
                                egui::RichText::new("{\n  \"name\": \"OxiCode\"\n}")
                                    .color(theme.text_faint),
                            ),
                    );
                });
            ui.allocate_rect(rect, Sense::hover());
        }
    }
}

fn auth_tab(ui: &mut Ui, api: &mut Api, theme: &Theme, width: f32) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let labels: Vec<&str> = AuthKind::ALL.iter().map(|k| k.label()).collect();
        let current = AuthKind::ALL
            .iter()
            .position(|k| *k == api.current.auth)
            .unwrap_or(0);
        let rect = Rect::from_min_size(ui.cursor().min, vec2(170.0, FIELD_H));
        ui.allocate_rect(rect, Sense::hover());
        if let Some(index) = crate::ui::settings_view::dropdown_in(
            ui,
            theme,
            "api-auth-kind",
            &labels,
            current,
            rect,
            170.0,
        ) {
            api.current.auth = AuthKind::ALL[index];
        }
    });
    match api.current.auth {
        AuthKind::None => {
            ui.label(
                egui::RichText::new("No authorization is sent with this request.")
                    .size(11.5)
                    .color(theme.text_faint),
            );
        }
        AuthKind::Bearer => {
            ui.label(
                egui::RichText::new("Bearer Token")
                    .size(11.0)
                    .color(theme.text_faint),
            );
            crate::ui::field(
                ui,
                (width - 4.0).min(460.0),
                &mut api.current.auth_value,
                Field::new("api-auth-value", 12.0, theme)
                    .hint("token, or {{token}} from the environment")
                    .mono(),
                theme,
            );
        }
        AuthKind::Basic => {
            ui.label(
                egui::RichText::new("Base64 of user:password")
                    .size(11.0)
                    .color(theme.text_faint),
            );
            crate::ui::field(
                ui,
                (width - 4.0).min(460.0),
                &mut api.current.auth_value,
                Field::new("api-auth-value", 12.0, theme)
                    .hint("user:password")
                    .mono(),
                theme,
            );
        }
    }
    ui.add_space(6.0);
    ui.label(
        egui::RichText::new(
            "Use {{name}} in the URL, headers, body or auth to pull from the Env tab.",
        )
        .size(11.0)
        .color(theme.text_faint),
    );
}

/// The environment: named values that `{{name}}` resolves to. Saved with the
/// collections so a workspace carries its own hosts and tokens.
fn env_tab(ui: &mut Ui, api: &mut Api, theme: &Theme) {
    ui.label(
        egui::RichText::new("Environment")
            .size(11.0)
            .color(theme.text_faint),
    );
    ui.add_space(4.0);
    kv_table(ui, theme, "variable", &mut api.store.env);
    ui.add_space(6.0);
    ui.label(
        egui::RichText::new("Reference a value anywhere as {{name}}, e.g. {{host}}/users.")
            .size(11.0)
            .color(theme.text_faint),
    );
}

/// Status, timing, size and the body or headers that came back.
fn response_pane(ui: &mut Ui, api: &mut Api, theme: &Theme, width: f32) {
    let Some(response) = api.response.clone() else {
        let rect = Rect::from_min_size(ui.cursor().min, vec2(width, 46.0));
        ui.painter().text(
            pos2(rect.center().x, rect.center().y),
            Align2::CENTER_CENTER,
            if api.running {
                "Sending the request…"
            } else {
                "Send a request to see the response here"
            },
            theme::ui_font(12.0),
            theme.text_faint,
        );
        ui.allocate_rect(rect, Sense::hover());
        return;
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if let Some(err) = &response.error {
            ui.label(egui::RichText::new(err).size(12.0).color(theme.red));
            return;
        }
        let color = if response.ok() {
            theme.green
        } else if response.status < 400 {
            theme.blue
        } else if response.status < 500 {
            theme.yellow
        } else {
            theme.red
        };
        let label = format!("{} {}", response.status, response.status_text);
        let galley = ui
            .painter()
            .layout_no_wrap(label, theme::mono_font(11.5), color);
        let (rect, _) = ui.allocate_exact_size(vec2(galley.size().x + 16.0, 20.0), Sense::hover());
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), color.gamma_multiply(0.2));
        ui.painter().galley(
            pos2(rect.left() + 8.0, rect.center().y - galley.size().y * 0.5),
            galley,
            color,
        );
        ui.label(
            egui::RichText::new(format!("{} ms", response.time_ms))
                .size(11.5)
                .color(theme.text_dim),
        );
        ui.label(
            egui::RichText::new(api::size_label(response.size))
                .size(11.5)
                .color(theme.text_dim),
        );
    });
    let mut tab = api.resp_tab;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (i, label) in ["Body", "Headers"].iter().enumerate() {
            let active = tab == i;
            let (rect, resp) = ui.allocate_exact_size(vec2(66.0, 24.0), Sense::click());
            if active || resp.hovered() {
                ui.painter().rect_filled(
                    rect,
                    CornerRadius::same(4),
                    if active {
                        theme.surface_hi
                    } else {
                        theme.wash(8)
                    },
                );
            }
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                *label,
                theme::ui_font(11.5),
                if active { theme.text } else { theme.text_dim },
            );
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp.clicked() {
                tab = i;
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if crate::ui::ghost_button(ui, "Copy", theme).clicked() {
                let text = if tab == 0 {
                    if response.is_json() {
                        api::pretty_body(&response.body)
                    } else {
                        response.body.clone()
                    }
                } else {
                    response
                        .headers
                        .iter()
                        .map(|(k, v)| format!("{k}: {v}"))
                        .collect::<Vec<_>>()
                        .join("\n")
                };
                ui.ctx().copy_text(text);
            }
        });
    });
    api.resp_tab = tab;

    let height = ui.available_height().max(80.0);
    let area = Rect::from_min_size(ui.cursor().min, vec2(width, height));
    ui.painter().rect(
        area,
        CornerRadius::same(4),
        theme.surface,
        Stroke::new(1.0, theme.border_soft),
        egui::StrokeKind::Inside,
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(area.shrink(8.0))
            .layout(Layout::top_down(Align::Min)),
    );
    egui::ScrollArea::both()
        .id_salt("api-response")
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            if api.resp_tab == 0 {
                let text = if response.is_json() {
                    api::pretty_body(&response.body)
                } else {
                    response.body.clone()
                };
                if text.is_empty() {
                    ui.label(
                        egui::RichText::new("(empty body)")
                            .size(11.5)
                            .color(theme.text_faint),
                    );
                    return;
                }
                for line in text.lines() {
                    ui.label(
                        egui::RichText::new(line)
                            .font(theme::mono_font(11.5))
                            .color(json_line_color(line, theme)),
                    );
                }
            } else {
                for (key, value) in &response.headers {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!("{key}:"))
                                .font(theme::mono_font(11.5))
                                .color(theme.syn_prop),
                        );
                        ui.label(
                            egui::RichText::new(value)
                                .font(theme::mono_font(11.5))
                                .color(theme.text_dim),
                        );
                    });
                }
            }
        });
    ui.allocate_rect(area, Sense::hover());
}

/// Tone a pretty-printed line by what it carries: keys, strings, numbers,
/// punctuation, so a response reads like the editor's JSON.
fn json_line_color(line: &str, theme: &Theme) -> egui::Color32 {
    let trimmed = line.trim_start();
    if trimmed.starts_with('"') {
        return if trimmed.contains("\": ") || trimmed.ends_with("\":") {
            theme.syn_prop
        } else {
            theme.syn_str
        };
    }
    if trimmed.starts_with('{')
        || trimmed.starts_with('}')
        || trimmed.starts_with('[')
        || trimmed.starts_with(']')
    {
        return theme.syn_punct;
    }
    let rest = trimmed
        .split_once(':')
        .map(|(_, v)| v.trim())
        .unwrap_or(trimmed)
        .trim_end_matches(',');
    if rest.parse::<f64>().is_ok() {
        theme.syn_num
    } else if rest.starts_with("true") || rest.starts_with("false") || rest.starts_with("null") {
        theme.syn_kw
    } else if rest.starts_with('"') {
        theme.syn_str
    } else {
        theme.text_dim
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The save bar's two fields have to take the keyboard; a bar that cannot
    /// be typed into leaves the request unnamed forever.
    #[test]
    fn the_save_bar_takes_typing() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        crate::theme::apply_style(&ctx, 12.5, 1.0);
        let mut api = Api::new(std::env::temp_dir().join("oxicode-api-ui-test.json"));
        api.save_open = true;
        api.current.url = "https://api.test/x".into();
        let size = vec2(980.0, 620.0);
        let base = |events: Vec<egui::Event>| egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            events,
            ..Default::default()
        };
        let mut frame = ctx.run_ui(base(vec![]), |ui| {
            let _ = show(ui, &mut api, &crate::theme::DARK);
        });
        // Where the name field was drawn.
        let mut target = None;
        for shape in &frame.shapes {
            if let egui::epaint::Shape::Text(t) = &shape.shape {
                if t.galley.text() == "Request name" {
                    target = Some(Rect::from_min_size(t.pos, t.galley.size()));
                }
            }
        }
        let hit = target.expect("the name field drew its hint").center();
        frame.textures_delta.clear();

        let click = egui::Event::PointerButton {
            pos: hit,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::default(),
        };
        let press = egui::Event::Key {
            key: egui::Key::Z,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::default(),
        };
        let mut frame = ctx.run_ui(base(vec![egui::Event::PointerMoved(hit), click]), |ui| {
            let _ = show(ui, &mut api, &crate::theme::DARK);
        });
        frame.textures_delta.clear();
        // The next frame carries the keystrokes, as a real session does.
        let mut frame = ctx.run_ui(base(vec![egui::Event::Text("zeta".into())]), |ui| {
            let _ = show(ui, &mut api, &crate::theme::DARK);
        });
        frame.textures_delta.clear();
        let _ = press;
        assert_eq!(
            api.save_name,
            "zeta",
            "the save bar's name field took no text (open={}, hit={hit:?}, focused={:?})",
            api.save_open,
            ctx.memory(|m| m.focused())
        );
    }

    #[test]
    fn verbs_are_tinted_like_a_client_should() {
        let theme = &crate::theme::DARK;
        assert_eq!(method_color(Method::Get, theme), theme.green);
        assert_eq!(method_color(Method::Delete, theme), theme.red);
        assert_ne!(
            method_color(Method::Post, theme),
            method_color(Method::Get, theme)
        );
    }

    #[test]
    fn json_lines_are_toned_by_what_they_carry() {
        let theme = &crate::theme::DARK;
        assert_eq!(json_line_color("  \"name\": \"x\",", theme), theme.syn_prop);
        assert_eq!(json_line_color("  \"x\"", theme), theme.syn_str);
        assert_eq!(json_line_color("  12,", theme), theme.syn_num);
        assert_eq!(json_line_color("  true", theme), theme.syn_kw);
        assert_eq!(json_line_color("}", theme), theme.syn_punct);
    }
}
