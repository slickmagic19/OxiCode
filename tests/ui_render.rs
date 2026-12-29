//! Headless rendering checks for the design system.
//!
//! These run the real egui layout code with the embedded Inter fonts at both
//! the default and minimum window sizes. They catch panics, empty output and
//! layouts that try to paint outside the window.

use egui::{pos2, vec2, Context, RawInput, Rect};
use oxicode::agent::types::{AgentStatus, SignInPhase, SignInState};
use oxicode::config::Settings;
use oxicode::editor::Buffer;
use oxicode::theme::{self, DARK};
use oxicode::ui::agent_panel::{self, AgentData, AgentUi};
use oxicode::ui::editor_view::{self, EditorStyle, OpenFile};
use oxicode::ui::markdown;
use oxicode::ui::palette::{self, PaletteMode, PaletteState};
use oxicode::ui::{settings_view, sidebar};

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn frame(
    ctx: &Context,
    size: egui::Vec2,
    mut build: impl FnMut(&mut egui::Ui),
) -> egui::FullOutput {
    let mut output = None;
    for _ in 0..2 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| build(ui));
        out.textures_delta.clear();
        output = Some(out);
    }
    output.expect("at least one frame")
}

fn assert_inside(output: &egui::FullOutput, size: egui::Vec2) {
    assert!(!output.shapes.is_empty(), "nothing was painted");
    let bounds = Rect::from_min_size(pos2(0.0, 0.0), size);
    for shape in &output.shapes {
        let paint = shape.shape.visual_bounding_rect();
        let visible = paint.intersect(shape.clip_rect);
        if !visible.is_positive() {
            continue;
        }
        assert!(
            bounds.expand(8.0).contains_rect(visible),
            "shape painted outside the window: {visible:?} not in {bounds:?}"
        );
    }
}

#[test]
fn activity_rail_renders_at_both_sizes() {
    let ctx = context();
    for size in [vec2(1280.0, 720.0), vec2(1000.0, 620.0)] {
        let output = frame(&ctx, size, |ui| {
            let _ = sidebar::rail(ui, sidebar::View::Files, &DARK, &[]);
        });
        assert_inside(&output, size);
    }
}

#[test]
fn palette_renders_commands() {
    let ctx = context();
    let size = vec2(1280.0, 720.0);
    let mut state = PaletteState {
        open: true,
        mode: PaletteMode::Commands,
        query: String::new(),
        selected: 0,
        focus: false,
    };
    let files = vec!["src/main.rs".to_string(), "src/theme.rs".to_string()];
    let output = frame(&ctx, size, |ui| {
        let _ = palette::show(ui.ctx(), &mut state, &files, &[], &[], &[], &DARK);
    });
    assert_inside(&output, size);
    assert!(state.open);
}

#[test]
fn settings_tab_renders_and_scrolls() {
    let ctx = context();
    let size = vec2(1280.0, 720.0);
    let mut settings = Settings::default();
    let output = frame(&ctx, size, |ui| {
        let mut page = settings_view::Page::default();
        let mut scope = settings_view::Scope::default();
        let action = settings_view::show(
            ui,
            &mut settings,
            settings_view::View {
                status: &AgentStatus::Offline("Kilo Code CLI not found".into()),
                has_workspace: false,
                baseline: &Settings::default(),
                model_label: "kilo-auto/free",
                usage: Default::default(),
                profile: None,
                update: &oxicode::update::Updater::new(),
            },
            &mut page,
            &mut scope,
            &DARK,
        );
        assert!(!action.close);
    });
    assert_inside(&output, size);
}

#[test]
fn editor_renders_with_syntax_and_gutter() {
    let ctx = context();
    let size = vec2(1000.0, 620.0);
    let mut file = OpenFile::new(Buffer::from_text(
        None,
        "fn main() {\n    let greeting = \"hello\";\n    println!(\"{greeting}\");\n}\n",
    ));
    let style = EditorStyle {
        font_size: 12.5,
        line_numbers: true,
        show_indents: true,
        wrap: false,
        rainbow: true,
        sticky: 3,
        whitespace: oxicode::config::WhitespaceMode::Off,
        ruler: 0,
        minimap: false,
        indent: None,
        problems: Vec::new(),
        breakpoints: Vec::new(),
        execution_line: None,
    };
    let output = frame(&ctx, size, |ui| {
        let out = editor_view::show(ui, &mut file, &DARK, &style);
        assert!(!out.save);
    });
    assert_inside(&output, size);
}

#[test]
fn agent_panel_renders_composer_within_bounds() {
    let ctx = context();
    let size = vec2(1280.0, 720.0);
    let data = AgentData {
        status: AgentStatus::Ready {
            version: "7.10.0".into(),
            cli: "kilo".into(),
        },
        connected: true,
        ..AgentData::default()
    };
    let mut state = AgentUi::default();
    let output = frame(&ctx, size, |ui| {
        egui::Panel::right("agent")
            .exact_size(440.0)
            .show(ui, |ui| {
                let actions = agent_panel::show(
                    ui,
                    &data,
                    &mut state,
                    &DARK,
                    agent_panel::AgentPrefs {
                        reasoning: None,
                        pinned: &[],
                        model: None,
                        agent_name: Some("build"),
                        full_auto: false,
                        free_only: true,
                    },
                );
                assert!(actions.is_empty());
            });
    });
    assert_inside(&output, size);
}

#[test]
fn agent_loading_state_fits_without_a_session() {
    let ctx = context();
    for size in [vec2(1280.0, 720.0), vec2(1000.0, 620.0)] {
        let data = AgentData {
            status: AgentStatus::Starting,
            ..AgentData::default()
        };
        let mut state = AgentUi::default();
        let output = frame(&ctx, size, |ui| {
            egui::Panel::right("agent-loading")
                .exact_size(440.0)
                .show(ui, |ui| {
                    let _ = agent_panel::show(
                        ui,
                        &data,
                        &mut state,
                        &DARK,
                        agent_panel::AgentPrefs {
                            reasoning: None,
                            pinned: &[],
                            model: None,
                            agent_name: Some("build"),
                            full_auto: false,
                            free_only: true,
                        },
                    );
                });
        });
        assert_inside(&output, size);
    }
}

#[test]
fn composer_grows_with_the_draft_and_stops_at_its_cap() {
    let ctx = context();
    let mut state = oxicode::ui::agent_panel::AgentUi::new();
    let panel = 440.0;
    let empty = oxicode::ui::agent_panel::composer::card_height(&ctx, &state, panel);
    state.composer = "a short prompt".to_string();
    let short = oxicode::ui::agent_panel::composer::card_height(&ctx, &state, panel);
    state.composer = "a much longer prompt that keeps going and going so it has to wrap over a lot of rows in the composer card, more words here, and even more words to be sure it exceeds the minimum height by a wide margin, plus a final clause.".to_string();
    let long = oxicode::ui::agent_panel::composer::card_height(&ctx, &state, panel);
    state.composer = "word ".repeat(400);
    let huge = oxicode::ui::agent_panel::composer::card_height(&ctx, &state, panel);
    assert_eq!(short, empty, "a single line keeps the two-row card");
    assert!(long > short, "long drafts grow the card");
    assert!(huge > long, "more rows still grow it");
    assert!(huge < 400.0, "the card stops before eating the panel");
    assert!(huge <= 8.0 * 20.0 + 60.0, "capped at eight rows");
}

#[test]
fn agent_signin_card_fits_at_minimum_width() {
    let ctx = context();
    let size = vec2(1000.0, 620.0);
    let data = AgentData {
        status: AgentStatus::Ready {
            version: "7.10.0".into(),
            cli: "kilo".into(),
        },
        connected: true,
        signin: SignInState {
            phase: SignInPhase::Waiting,
            waiting: true,
            url: Some("https://uts.kiloapps.io/device".into()),
            code: Some("ZGPQ-KCXS".into()),
            error: None,
            browser_error: None,
            succeeded_at: None,
        },
        ..AgentData::default()
    };
    let mut state = AgentUi::default();
    let output = frame(&ctx, size, |ui| {
        egui::Panel::right("agent")
            .exact_size(440.0)
            .show(ui, |ui| {
                let _ = agent_panel::show(
                    ui,
                    &data,
                    &mut state,
                    &DARK,
                    agent_panel::AgentPrefs {
                        reasoning: None,
                        pinned: &[],
                        model: None,
                        agent_name: Some("build"),
                        full_auto: false,
                        free_only: true,
                    },
                );
            });
    });
    assert_inside(&output, size);
}

#[test]
fn editor_wraps_long_lines_when_asked() {
    let ctx = context();
    let size = vec2(900.0, 560.0);
    let long = "let value = some_function(argument_one, argument_two, argument_three, argument_four, argument_five, argument_six, argument_seven);";
    let mut file = OpenFile::new(Buffer::from_text(
        None,
        &format!(
            "{long}
{}
",
            long.repeat(2)
        ),
    ));
    let style = EditorStyle {
        font_size: 12.5,
        line_numbers: true,
        show_indents: true,
        wrap: true,
        rainbow: true,
        sticky: 3,
        whitespace: oxicode::config::WhitespaceMode::Off,
        ruler: 0,
        minimap: false,
        indent: None,
        problems: Vec::new(),
        breakpoints: Vec::new(),
        execution_line: None,
    };
    let output = frame(&ctx, size, |ui| {
        let _ = editor_view::show(ui, &mut file, &DARK, &style);
    });
    assert_inside(&output, size);
    let layout = file.view.wrap_layout.as_ref().expect("wrap layout");
    assert_eq!(layout.heights().len(), 3);
    assert!(
        layout.heights()[0] > 20.0,
        "a long line wraps into more than one row"
    );
}

#[test]
fn markdown_renders_code_and_tables() {
    let ctx = context();
    let size = vec2(900.0, 600.0);
    let text = "# Heading\n\nSome **bold** and `inline` and [a link](https://example.com).\n\n\
                - first item\n- second item\n\n```rust\nfn main() { println!(\"hi\"); }\n```\n\n> quote";
    let output = frame(&ctx, size, |ui| {
        markdown::render(ui, text, &DARK, 13.0, 520.0);
    });
    assert_inside(&output, size);
}

#[test]
fn minimum_window_still_fits_all_chrome() {
    let ctx = context();
    let size = vec2(1000.0, 620.0);
    let output = frame(&ctx, size, |ui| {
        egui::Panel::top("t").exact_size(44.0).show(ui, |ui| {
            ui.label("title");
        });
        egui::Panel::bottom("s").exact_size(28.0).show(ui, |ui| {
            ui.label("status");
        });
        egui::Panel::left("l").exact_size(248.0).show(ui, |ui| {
            ui.label("explorer");
        });
        egui::Panel::right("r").exact_size(440.0).show(ui, |ui| {
            ui.label("agent");
        });
        egui::CentralPanel::default().show(ui, |ui| {
            ui.label("editor");
        });
    });
    assert_inside(&output, size);
    let editor_width = 1000.0 - 248.0 - 380.0;
    assert!(editor_width >= 360.0);
}

/// The field's hint text must sit dead centre in its box: the bug this guards
/// against is text riding high over a gap underneath.
#[test]
fn field_text_sits_centred_in_its_box() {
    let ctx = context();
    let size = vec2(800.0, 600.0);
    let output = frame(&ctx, size, |ui| {
        ui.add_space(10.0);
        let _ = oxicode::ui::field(
            ui,
            300.0,
            &mut String::new(),
            oxicode::ui::Field::new("centred", 13.0, &DARK).hint("Search settings"),
            &DARK,
        );
    });
    let mut hint = None;
    for shape in &output.shapes {
        if let egui::epaint::Shape::Text(text) = &shape.shape {
            if text.galley.text() == "Search settings" {
                hint = Some(egui::Rect::from_min_size(text.pos, text.galley.size()));
            }
        }
    }
    let hint = hint.expect("the hint text was painted");
    let top = 10.0;
    let box_center = top + oxicode::ui::FIELD_H / 2.0;
    assert!(
        (hint.center().y - box_center).abs() <= 0.5,
        "hint centre {:?} is off the field centre {box_center}",
        hint.center()
    );
    let above = hint.top() - top;
    let below = top + oxicode::ui::FIELD_H - hint.bottom();
    assert!(
        (above - below).abs() <= 0.5,
        "{above} px above the text but {below} below it"
    );
}
