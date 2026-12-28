//! Wave 4 seam W4-4: explicit Markdown links, Tests panel links, and
//! preview link click-through.

use std::ops::Range;
use std::path::Path;

use egui::{
    pos2, vec2, Align, Context, Event, FullOutput, Layout, PointerButton, Pos2, RawInput, Rect,
    Shape,
};

use oxicode::links::{self, CharLink, LinkTarget};
use oxicode::test_runner::Summary;
use oxicode::theme::{self, DARK};
use oxicode::ui::markdown::{self, InlineStyle};
use oxicode::ui::preview_view;
use oxicode::ui::tests_view::{self, TestsView};

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn raw_input(size: egui::Vec2, events: Vec<Event>) -> RawInput {
    RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
        events,
        focused: true,
        ..Default::default()
    }
}

fn click_events(at: Pos2) -> Vec<Event> {
    vec![
        Event::PointerMoved(at),
        Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
    ]
}

fn char_range(text: &str, needle: &str) -> Range<usize> {
    let byte = text.find(needle).expect("needle in text");
    let start = text[..byte].chars().count();
    let end = start + needle.chars().count();
    start..end
}

fn text_link_point(out: &FullOutput, text: &str, chars: Range<usize>) -> Option<Pos2> {
    for clipped in &out.shapes {
        if let Shape::Text(t) = &clipped.shape {
            if t.galley.text() == text {
                let links = links::link_rects(
                    &t.galley,
                    t.pos,
                    &[CharLink {
                        chars,
                        target: LinkTarget::Url(String::new()),
                    }],
                );
                return links[0].first().map(|r| r.center());
            }
        }
    }
    None
}

fn detect_link_point(out: &FullOutput, wanted: &LinkTarget) -> Option<Pos2> {
    for clipped in &out.shapes {
        if let Shape::Text(t) = &clipped.shape {
            let links = links::detect_chars(t.galley.text());
            if links.is_empty() {
                continue;
            }
            let rects = links::link_rects(&t.galley, t.pos, &links);
            for (i, link) in links.iter().enumerate() {
                if &link.target == wanted {
                    if let Some(rect) = rects[i].first() {
                        return Some(rect.center());
                    }
                }
            }
        }
    }
    None
}

#[test]
fn markdown_explicit_link_keeps_href_and_emits_click_target() {
    let runs =
        markdown::parse_inline_runs("See [site](https://x.dev) and [main](src/main.rs:42:7).");
    let site = runs
        .iter()
        .find(|r| r.text == "site")
        .expect("link label run");
    assert_eq!(site.style, InlineStyle::Link);
    assert_eq!(site.href.as_deref(), Some("https://x.dev"));
    let main = runs
        .iter()
        .find(|r| r.text == "main")
        .expect("file link label run");
    assert_eq!(main.style, InlineStyle::Link);
    assert_eq!(
        markdown::link_target_from_href(main.href.as_deref().unwrap()),
        Some(LinkTarget::File {
            path: "src/main.rs".into(),
            line: Some(42),
            col: Some(7),
        })
    );

    let ctx = context();
    let size = vec2(640.0, 200.0);
    let text = "See [site](https://x.dev) and [main](src/main.rs:42).";
    let render = |ctx: &Context, events: Vec<Event>| -> (FullOutput, Option<LinkTarget>) {
        let mut clicked = None;
        let mut out = ctx.run_ui(raw_input(size, events), |ui| {
            ui.allocate_ui_with_layout(vec2(600.0, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(600.0);
                clicked = markdown::render(ui, text, &DARK, 13.0, 600.0);
            });
        });
        out.textures_delta.clear();
        (out, clicked)
    };
    let (out, clicked) = render(&ctx, Vec::new());
    assert!(clicked.is_none());
    let galley_text = out
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            Shape::Text(t) if t.galley.text().contains("See") => Some(t.galley.text().to_string()),
            _ => None,
        })
        .expect("paragraph galley");
    let at = text_link_point(&out, &galley_text, char_range(&galley_text, "site"))
        .expect("link label is laid out");
    let (_, clicked) = render(&ctx, click_events(at));
    assert_eq!(
        clicked,
        Some(LinkTarget::Url("https://x.dev".into())),
        "clicking an explicit Markdown link emits its URL"
    );

    let at = text_link_point(&out, &galley_text, char_range(&galley_text, "main"))
        .expect("file link label is laid out");
    let (_, clicked) = render(&ctx, click_events(at));
    assert_eq!(
        clicked,
        Some(LinkTarget::File {
            path: "src/main.rs".into(),
            line: Some(42),
            col: None,
        }),
        "clicking a Markdown file link emits a file target"
    );
}

#[test]
fn tests_panel_output_links_emit_open_target() {
    let ctx = context();
    let size = vec2(1000.0, 360.0);
    let lines = vec!["fail at src/main.rs:42:7 see https://example.com/x".to_string()];
    let render = |ctx: &Context, events: Vec<Event>| -> (FullOutput, Option<LinkTarget>) {
        let mut link = None;
        let mut out = ctx.run_ui(raw_input(size, events), |ui| {
            let view = TestsView {
                label: "cargo test",
                command: "cargo test",
                running: false,
                stopped: false,
                success: Some(false),
                exit_code: Some(1),
                summary: Summary::default(),
                output: &lines,
            };
            link = tests_view::show(ui, &view, &DARK).open_link;
        });
        out.textures_delta.clear();
        (out, link)
    };
    let (out, link) = render(&ctx, Vec::new());
    assert!(link.is_none());
    let file = LinkTarget::File {
        path: "src/main.rs".into(),
        line: Some(42),
        col: Some(7),
    };
    let at = detect_link_point(&out, &file).expect("test output file link laid out");
    let (out, link) = render(&ctx, click_events(at));
    assert_eq!(link, Some(file), "clicking a path:line ref opens the file");
    let url = LinkTarget::Url("https://example.com/x".into());
    let at = detect_link_point(&out, &url).expect("test output url laid out");
    let (_, link) = render(&ctx, click_events(at));
    assert_eq!(link, Some(url), "clicking a URL opens the browser");
}

#[test]
fn markdown_preview_explicit_link_is_clickable() {
    let ctx = context();
    let size = vec2(720.0, 420.0);
    let body = "[docs](https://example.com/d)";
    let render = |ctx: &Context, events: Vec<Event>| -> (FullOutput, Option<LinkTarget>) {
        let mut link = None;
        let mut out = ctx.run_ui(raw_input(size, events), |ui| {
            let preview =
                preview_view::show(ui, "README.md", Some(Path::new("README.md")), body, &DARK);
            link = preview.open_link;
        });
        out.textures_delta.clear();
        (out, link)
    };
    let (out, link) = render(&ctx, Vec::new());
    assert!(link.is_none());
    let at = text_link_point(&out, "docs", 0..4).expect("preview link label laid out");
    let (_, link) = render(&ctx, click_events(at));
    assert_eq!(link, Some(LinkTarget::Url("https://example.com/d".into())));
}
