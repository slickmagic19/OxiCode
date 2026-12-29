//! Wave 5 terminal seam: prompt/command boundary detection, decorations,
//! cwd tracking, last-command actions, prompt jumping, docking settings and
//! palette/keymap wiring.

use std::path::Path;

use oxicode::config::Settings;
use oxicode::keymap;
use oxicode::terminal::{
    analyze, detect_prompt, detect_prompts, last_command_output, ExecRecord, PromptKind,
    PromptStep, Terminal,
};
use oxicode::ui::palette::{self, Command};
use oxicode::ui::terminal_view::{self, TermTab, TerminalUi};

fn stub(cwd: &Path, title: &str) -> TermTab {
    #[cfg(windows)]
    let term = Terminal::spawn_program(cwd, title, "cmd", &["/C", "exit"]);
    #[cfg(not(windows))]
    let term = Terminal::spawn_program(cwd, title, "/bin/sh", &["-c", "exit"]);
    TermTab::new(term.expect("stub process starts"))
}

fn project_fixture(output: &str) -> TerminalUi {
    let cwd = std::env::temp_dir();
    let mut ui = TerminalUi::new(190.0);
    ui.visible = true;
    ui.push_tab(stub(&cwd, "powershell"));
    ui.tabs[0].term.inject_output(output);
    ui
}

// ── prompt detection ────────────────────────────────────────────────────────

#[test]
fn synthetic_output_prompt_lines_are_detected_per_shell() {
    let bash = "user@dev:~/repo$ cargo test\nrunning 2 tests\nuser@dev:~/repo$ ";
    let prompts = detect_prompts(bash);
    assert_eq!(prompts.len(), 2);
    assert!(prompts.iter().all(|p| p.kind == PromptKind::Bash));
    assert_eq!(prompts[0].line, 0);
    assert_eq!(prompts[0].cwd.as_deref(), Some("~/repo"));
    assert_eq!(prompts[0].command.as_deref(), Some("cargo test"));
    assert_eq!(prompts[1].line, 2);
    assert_eq!(prompts[1].command, None);

    let pwsh = "PS C:\\work> cargo check\nwarning: unused\nPS C:\\work>";
    let prompts = detect_prompts(pwsh);
    assert_eq!(prompts.len(), 2);
    assert_eq!(prompts[0].kind, PromptKind::PowerShell);
    assert_eq!(prompts[0].cwd.as_deref(), Some("C:\\work"));
    assert_eq!(prompts[0].command.as_deref(), Some("cargo check"));
    assert_eq!(prompts[1].command, None);

    let cmd = "C:\\Users\\dev>dir /b\nCargo.toml\nC:\\Users\\dev>";
    let prompts = detect_prompts(cmd);
    assert_eq!(prompts.len(), 2);
    assert_eq!(prompts[0].kind, PromptKind::Cmd);
    assert_eq!(prompts[0].cwd.as_deref(), Some("C:\\Users\\dev"));
    assert_eq!(prompts[0].command.as_deref(), Some("dir /b"));

    let oxi = "❯ echo hi\nhi\n";
    let prompts = detect_prompts(oxi);
    assert_eq!(prompts.len(), 1);
    assert_eq!(prompts[0].kind, PromptKind::Oxi);
    assert_eq!(prompts[0].command.as_deref(), Some("echo hi"));
}

#[test]
fn ordinary_output_lines_are_not_prompts() {
    for line in [
        "error[E0425]: cannot find value `foo` in this scope",
        "  --> src/main.rs:12:5",
        "warning: unused variable: bar",
        "Downloading $crate from crates.io",
        "Cargo.toml",
        "PS odd output without a prompt",
    ] {
        assert!(detect_prompt(line).is_none(), "false prompt: {line}");
    }
}

// ── decorations + exit codes ────────────────────────────────────────────────

#[test]
fn decorations_map_exit_codes_onto_typed_commands() {
    let cwd = std::env::temp_dir();
    #[cfg(windows)]
    let mut term = Terminal::spawn_program(&cwd, "stub", "cmd", &["/C", "exit"]).unwrap();
    #[cfg(not(windows))]
    let mut term = Terminal::spawn_program(&cwd, "stub", "/bin/sh", &["-c", "exit"]).unwrap();
    term.run("cargo test");
    term.inject_output("running 3 tests\ntest result: FAILED\n");
    term.run("echo done");
    term.inject_output("done\n");
    term.run("cargo build");
    term.record_exit(101);
    term.record_exit(0);

    let (_, text) = term.snapshot();
    let analysis = term.analyze_output(&text);
    assert_eq!(analysis.decorations.len(), 3);
    assert_eq!(analysis.decorations[0].line, 0);
    assert_eq!(analysis.decorations[0].command, "cargo test");
    assert_eq!(analysis.decorations[0].exit_code, Some(101));
    assert_eq!(
        analysis.decorations[0].status,
        oxicode::terminal::CommandStatus::Failure
    );
    assert_eq!(analysis.decorations[1].line, 3);
    assert_eq!(
        analysis.decorations[1].status,
        oxicode::terminal::CommandStatus::Success
    );
    assert_eq!(analysis.decorations[2].line, 5);
    assert_eq!(
        analysis.decorations[2].status,
        oxicode::terminal::CommandStatus::Unknown
    );
}

#[test]
fn decorations_align_when_old_scrollback_was_trimmed() {
    let output = "❯ second\nout\n❯ third\n";
    let execs = vec![
        ExecRecord {
            command: "first".into(),
            exit_code: Some(1),
        },
        ExecRecord {
            command: "second".into(),
            exit_code: Some(0),
        },
        ExecRecord {
            command: "third".into(),
            exit_code: None,
        },
    ];
    let analysis = analyze(output, &execs);
    assert_eq!(analysis.decorations.len(), 2);
    assert_eq!(analysis.decorations[0].command, "second");
    assert_eq!(analysis.decorations[0].exit_code, Some(0));
    assert_eq!(analysis.decorations[1].command, "third");
}

// ── output between prompts ──────────────────────────────────────────────────

#[test]
fn last_command_output_is_the_text_between_the_last_prompts() {
    let text = "❯ echo one\none\n❯ echo two\ntwo\nthree\n";
    assert_eq!(
        last_command_output(text, &detect_prompts(text)),
        "two\nthree"
    );

    let with_prompt = "❯ ls\nCargo.toml\nsrc\nuser@host:~/repo$ ";
    assert_eq!(
        last_command_output(with_prompt, &detect_prompts(with_prompt)),
        "Cargo.toml\nsrc"
    );

    let ps = "PS C:\\work> cargo test\nerror: boom\n\nerror: second\nPS C:\\work> ";
    assert_eq!(
        last_command_output(ps, &detect_prompts(ps)),
        "error: boom\n\nerror: second"
    );

    assert_eq!(last_command_output("plain output", &[]), "");
}

#[test]
fn last_output_action_copies_from_the_focused_pane() {
    let mut ui = project_fixture("");
    let term = &mut ui.tabs[0].term;
    term.run("echo alpha");
    term.inject_output("alpha\n");
    term.run("echo beta");
    term.inject_output("beta\nsecond line\n");
    assert_eq!(ui.last_output().as_deref(), Some("beta\nsecond line"));

    ui.tabs[0].term.run("echo gamma");
    assert_eq!(
        ui.last_output(),
        None,
        "a command with no output yields none"
    );

    let mut empty = project_fixture("nothing ran yet");
    assert_eq!(empty.last_output(), None);
}

// ── last-command tracking ───────────────────────────────────────────────────

#[test]
fn run_last_re_sends_the_last_typed_command() {
    let mut ui = TerminalUi::new(190.0);
    assert!(!ui.run_last(), "nothing to re-run without a session");
    let cwd = std::env::temp_dir();
    ui.push_tab(stub(&cwd, "stub"));
    assert!(!ui.run_last(), "no command has been typed yet");

    ui.run_in(0, "cargo test --lib");
    ui.run_in(0, "echo hi");
    let before = ui.tabs[0].term.execs.len();
    assert!(ui.run_last());
    assert_eq!(ui.tabs[0].term.execs.len(), before + 1);
    assert_eq!(ui.tabs[0].term.execs.last().unwrap().command, "echo hi");
    assert_eq!(ui.tabs[0].term.last_command().as_deref(), Some("echo hi"));
}

// ── cwd tracking ────────────────────────────────────────────────────────────

#[test]
fn cwd_comes_from_prompt_hook_and_cd_fallback() {
    let from_prompt = analyze("PS D:\\projects> echo hi\nhi\nPS D:\\projects> ", &[]);
    assert_eq!(from_prompt.cwd.as_deref(), Some("D:\\projects"));

    let from_cd = analyze("❯ cd crates\n❯ cd ui\n", &[]);
    assert_eq!(from_cd.cwd.as_deref(), Some("crates/ui"));

    let cwd = std::env::temp_dir();
    #[cfg(windows)]
    let mut term = Terminal::spawn_program(&cwd, "stub", "cmd", &["/C", "exit"]).unwrap();
    #[cfg(not(windows))]
    let mut term = Terminal::spawn_program(&cwd, "stub", "/bin/sh", &["-c", "exit"]).unwrap();
    term.run("echo hi");
    term.inject_output("hi\n");
    let (_, text) = term.snapshot();
    term.set_tracked_cwd("C:\\hooked\\dir");
    let analysis = term.analyze_output(&text);
    assert_eq!(analysis.cwd.as_deref(), Some("C:\\hooked\\dir"));
}

// ── prompt jumping ──────────────────────────────────────────────────────────

#[test]
fn jump_prompt_walks_previous_and_next_prompts() {
    let mut ui = project_fixture("❯ one\n1\n❯ two\n2\n❯ three\n3\n");
    assert!(ui.jump_prompt(PromptStep::Previous));
    assert_eq!(ui.tabs[0].prompt_jump(), Some(2));
    assert!(ui.jump_prompt(PromptStep::Previous));
    assert_eq!(ui.tabs[0].prompt_jump(), Some(0));
    assert!(ui.jump_prompt(PromptStep::Next));
    assert_eq!(ui.tabs[0].prompt_jump(), Some(2));
    assert!(ui.jump_prompt(PromptStep::Next));
    assert_eq!(ui.tabs[0].prompt_jump(), Some(4));
    ui.reset_prompt_jump();
    assert_eq!(ui.tabs[0].prompt_jump(), None);

    let mut plain = project_fixture("no prompts here\n");
    assert!(!plain.jump_prompt(PromptStep::Previous));
}

// ── placement settings + layout ─────────────────────────────────────────────

#[test]
fn terminal_position_and_integration_settings_round_trip() {
    let defaults = Settings::default();
    assert_eq!(defaults.terminal_position, "bottom");
    assert!(defaults.terminal_integration);

    let mut settings = Settings::default();
    settings.terminal_position = "right".into();
    settings.terminal_integration = false;
    let json = serde_json::to_string(&settings).unwrap();
    let back: Settings = serde_json::from_str(&json).unwrap();
    assert_eq!(back.terminal_position, "right");
    assert!(!back.terminal_integration);

    let legacy: Settings = serde_json::from_str(r#"{"terminal_height": 200.0}"#).unwrap();
    assert_eq!(legacy.terminal_position, "bottom");
    assert!(legacy.terminal_integration);
}

#[test]
fn right_dock_layout_state_is_clamped() {
    assert_eq!(terminal_view::right_dock_width(1280.0, 420.0), 420.0);
    assert_eq!(terminal_view::right_dock_width(1280.0, 0.0), 420.0);
    assert_eq!(terminal_view::right_dock_width(1280.0, 2000.0), 960.0);
    assert_eq!(terminal_view::right_dock_width(1000.0, 720.0), 680.0);
    assert_eq!(terminal_view::right_dock_width(500.0, 720.0), 260.0);
    assert_eq!(terminal_view::bottom_dock_height(720.0, 190.0), 190.0);
    assert_eq!(terminal_view::bottom_dock_height(720.0, 900.0), 540.0);
    assert_eq!(terminal_view::bottom_dock_height(300.0, 400.0), 150.0);

    let mut ui = TerminalUi::new(190.0);
    assert!(!ui.dock_right, "bottom dock by default");
    assert!(ui.integration, "shell integration on by default");
    ui.dock_right = true;
    ui.width = 360.0;
    assert_eq!(ui.side_width(), 360.0);
}

// ── palette + keymap wiring ─────────────────────────────────────────────────

#[test]
fn palette_and_keymap_expose_terminal_shell_commands() {
    let commands = palette::commands();
    let label_for = |cmd: Command| {
        commands
            .iter()
            .find(|(_, c, _)| *c == cmd)
            .map(|(label, _, _)| *label)
    };
    assert_eq!(label_for(Command::RunLastCommand), Some("Run Last Command"));
    assert_eq!(
        label_for(Command::CopyLastCommandOutput),
        Some("Copy Last Command Output")
    );
    assert_eq!(
        label_for(Command::PreviousPrompt),
        Some("Jump to Previous Prompt")
    );
    assert_eq!(label_for(Command::NextPrompt), Some("Jump to Next Prompt"));

    for cmd in [
        Command::RunLastCommand,
        Command::CopyLastCommandOutput,
        Command::PreviousPrompt,
        Command::NextPrompt,
    ] {
        let id = keymap::action_id_for_command(cmd);
        assert!(
            keymap::action(id).is_some(),
            "missing keymap action for {cmd:?} ({id})"
        );
    }
    let keys = keymap::Keymap::from_settings(&Settings::default());
    assert_eq!(
        keys.chord("prev_prompt").map(|c| keymap::format_chord(&c)),
        Some("Ctrl+Up".to_string())
    );
    assert_eq!(
        keys.chord("next_prompt").map(|c| keymap::format_chord(&c)),
        Some("Ctrl+Down".to_string())
    );
}
