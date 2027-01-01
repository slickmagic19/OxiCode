//! Keyboard shortcuts: the shipped defaults, user overrides stored in
//! `Settings.keybindings`, and chord parsing/matching for the shortcut
//! handler. A chord is a single key with Ctrl/Shift/Alt modifiers, written
//! like `Ctrl+Shift+K`.

use crate::config::Settings;
use egui::{Key, Modifiers};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: Key,
    /// For a two-chord sequence like `Ctrl+K V`, the chord that opens it.
    pub prefix_ctrl: bool,
    pub prefix_shift: bool,
    pub prefix_alt: bool,
    pub prefix_key: Option<Key>,
}

#[derive(Clone, Copy, Debug)]
pub struct Action {
    /// Stable id stored as the key in `Settings.keybindings`.
    pub id: &'static str,
    pub title: &'static str,
    pub desc: &'static str,
    pub category: &'static str,
    /// Chord shipped with OxiCode.
    pub default: &'static str,
}

/// Shortcuts grouped by category, in the order the settings page shows them.
/// Every default matches the binding handled in `OxiApp::handle_shortcuts`.
pub const ACTIONS: &[Action] = &[
    // Navigation
    Action {
        id: "quick_open",
        title: "Go to File",
        desc: "Quick Open: jump to a workspace file by name.",
        category: "Navigation",
        default: "Ctrl+P",
    },
    Action {
        id: "workspace_symbols",
        title: "Go to Symbol in Workspace",
        desc: "Search every symbol across the workspace.",
        category: "Navigation",
        default: "Ctrl+T",
    },
    Action {
        id: "command_palette",
        title: "Command Palette",
        desc: "Show every OxiCode command in the palette.",
        category: "Navigation",
        default: "Ctrl+Shift+P",
    },
    Action {
        id: "workspace_search",
        title: "Workspace Search",
        desc: "Find text across every file in the folder.",
        category: "Navigation",
        default: "Ctrl+Shift+F",
    },
    Action {
        id: "open_recent",
        title: "Open Recent Workspace",
        desc: "Switch to or remove a recently opened workspace.",
        category: "Navigation",
        default: "Ctrl+Alt+O",
    },
    Action {
        id: "go_to_symbol",
        title: "Go to Symbol",
        desc: "Jump to a function, type or heading in the active file.",
        category: "Navigation",
        default: "Ctrl+Shift+O",
    },
    Action {
        id: "go_to_line",
        title: "Go to Line",
        desc: "Jump to a line number in the active file.",
        category: "Navigation",
        default: "Ctrl+G",
    },
    Action {
        id: "goto_definition",
        title: "Go to Definition",
        desc: "Open the definition of the symbol at the caret.",
        category: "Navigation",
        default: "F12",
    },
    Action {
        id: "find_references",
        title: "Find References",
        desc: "List every use of the symbol at the caret.",
        category: "Navigation",
        default: "Shift+F12",
    },
    Action {
        id: "nav_back",
        title: "Go Back",
        desc: "Return to the previous location in navigation history.",
        category: "Navigation",
        default: "Alt+Left",
    },
    Action {
        id: "nav_forward",
        title: "Go Forward",
        desc: "Move forward in navigation history.",
        category: "Navigation",
        default: "Alt+Right",
    },
    // Files
    Action {
        id: "save",
        title: "Save",
        desc: "Write the active file to disk.",
        category: "Files",
        default: "Ctrl+S",
    },
    Action {
        id: "save_as",
        title: "Save As",
        desc: "Write the active file under a new name.",
        category: "Files",
        default: "Ctrl+Shift+S",
    },
    Action {
        id: "save_all",
        title: "Save All",
        desc: "Write every dirty file to disk.",
        category: "Files",
        default: "Ctrl+Alt+S",
    },
    Action {
        id: "close_tab",
        title: "Close Tab",
        desc: "Close the active editor tab.",
        category: "Files",
        default: "Ctrl+W",
    },
    Action {
        id: "close_all_tabs",
        title: "Close All Editors",
        desc: "Close every open editor tab.",
        category: "Files",
        default: "Ctrl+K W",
    },
    Action {
        id: "reopen_closed",
        title: "Reopen Closed Tab",
        desc: "Bring back the last closed editor tab.",
        category: "Files",
        default: "Ctrl+Shift+T",
    },
    Action {
        id: "pin_tab",
        title: "Pin Tab",
        desc: "Pin or unpin the active editor tab.",
        category: "Files",
        default: "Alt+P",
    },
    Action {
        id: "new_file",
        title: "New Text File",
        desc: "Start an empty untitled buffer.",
        category: "Files",
        default: "Ctrl+N",
    },
    Action {
        id: "open_folder",
        title: "Open Folder",
        desc: "Pick another workspace folder.",
        category: "Files",
        default: "Ctrl+O",
    },
    Action {
        id: "add_folder",
        title: "Add Folder to Workspace",
        desc: "Add another root folder to the current workspace.",
        category: "Files",
        default: "Ctrl+Alt+Shift+O",
    },
    Action {
        id: "open_trash",
        title: "Open Trash",
        desc: "Browse deleted files and restore them.",
        category: "Files",
        default: "Ctrl+Alt+T",
    },
    Action {
        id: "file_history",
        title: "File History",
        desc: "Browse and restore earlier saves of the active file.",
        category: "Files",
        default: "Ctrl+Alt+H",
    },
    Action {
        id: "split_editor",
        title: "Split Editor",
        desc: "Toggle the second editor group.",
        category: "Files",
        default: "Ctrl+\\",
    },
    // Editing
    Action {
        id: "word_wrap",
        title: "Toggle Word Wrap",
        desc: "Wrap lines that run past the edge of the editor.",
        category: "Editing",
        default: "Alt+Z",
    },
    Action {
        id: "toggle_minimap",
        title: "Toggle Minimap",
        desc: "Show or hide the right-side minimap.",
        category: "Editing",
        default: "Ctrl+Alt+Shift+M",
    },
    Action {
        id: "format_document",
        title: "Format Document",
        desc: "Run the language formatter on the active file.",
        category: "Editing",
        default: "Alt+Shift+F",
    },
    Action {
        id: "find_in_file",
        title: "Find in File",
        desc: "Open the find bar for the active editor.",
        category: "Editing",
        default: "Ctrl+F",
    },
    Action {
        id: "replace_in_file",
        title: "Replace in File",
        desc: "Open find and replace for the active editor.",
        category: "Editing",
        default: "Ctrl+H",
    },
    Action {
        id: "toggle_comment",
        title: "Toggle Comment",
        desc: "Comment or uncomment the selected lines.",
        category: "Editing",
        default: "Ctrl+/",
    },
    Action {
        id: "comment_lines",
        title: "Comment Lines",
        desc: "Add line comments to the selected lines.",
        category: "Editing",
        default: "Ctrl+K Ctrl+C",
    },
    Action {
        id: "uncomment_lines",
        title: "Uncomment Lines",
        desc: "Remove line comments from the selected lines.",
        category: "Editing",
        default: "Ctrl+K Ctrl+U",
    },
    Action {
        id: "trim_whitespace",
        title: "Trim Trailing Whitespace",
        desc: "Remove trailing spaces from every line.",
        category: "Editing",
        default: "Ctrl+K Ctrl+X",
    },
    Action {
        id: "fold_region",
        title: "Fold Region",
        desc: "Collapse the region at the caret.",
        category: "Editing",
        default: "Ctrl+Shift+[",
    },
    Action {
        id: "unfold_region",
        title: "Unfold Region",
        desc: "Expand the collapsed region at the caret.",
        category: "Editing",
        default: "Ctrl+Shift+]",
    },
    Action {
        id: "fold_all",
        title: "Fold All",
        desc: "Collapse every foldable region in the file.",
        category: "Editing",
        default: "Ctrl+K Ctrl+0",
    },
    Action {
        id: "unfold_all",
        title: "Unfold All",
        desc: "Expand every collapsed region in the file.",
        category: "Editing",
        default: "Ctrl+K Ctrl+J",
    },
    Action {
        id: "edit_with_ai",
        title: "Edit with AI",
        desc: "Rewrite the selection (or current line) from an instruction.",
        category: "Editing",
        default: "Ctrl+Alt+E",
    },
    // View
    Action {
        id: "toggle_terminal",
        title: "Toggle Terminal",
        desc: "Show or hide the integrated terminal.",
        category: "View",
        default: "Ctrl+`",
    },
    Action {
        id: "split_terminal",
        title: "Split Terminal",
        desc: "Show the terminal in two panes, each with its own shell tabs.",
        category: "View",
        default: "Ctrl+Shift+5",
    },
    Action {
        id: "toggle_sidebar",
        title: "Toggle Sidebar",
        desc: "Show or hide the explorer sidebar.",
        category: "View",
        default: "Ctrl+B",
    },
    Action {
        id: "toggle_agent",
        title: "Toggle Agent Panel",
        desc: "Show or hide the agent chat panel.",
        category: "View",
        default: "Ctrl+J",
    },
    Action {
        id: "settings",
        title: "Open Settings",
        desc: "Open the Settings tab in the editor area.",
        category: "View",
        default: "Ctrl+,",
    },
    Action {
        id: "toggle_fullscreen",
        title: "Toggle Full Screen",
        desc: "Fill the display with the OxiCode window.",
        category: "View",
        default: "F11",
    },
    Action {
        id: "zoom_in",
        title: "Zoom In",
        desc: "Increase the editor font size.",
        category: "View",
        default: "Ctrl+=",
    },
    Action {
        id: "zoom_out",
        title: "Zoom Out",
        desc: "Decrease the editor font size.",
        category: "View",
        default: "Ctrl+-",
    },
    Action {
        id: "reset_zoom",
        title: "Reset Zoom",
        desc: "Return the editor font size to its saved value.",
        category: "View",
        default: "Ctrl+0",
    },
    Action {
        id: "markdown_preview",
        title: "Markdown Preview",
        desc: "Toggle the side-by-side Markdown preview.",
        category: "View",
        default: "Ctrl+K V",
    },
    // Panels
    Action {
        id: "explorer",
        title: "Show Explorer",
        desc: "Open the sidebar on the file explorer.",
        category: "Panels",
        default: "Ctrl+Shift+E",
    },
    Action {
        id: "git_view",
        title: "Show Source Control",
        desc: "Open the sidebar on the Git view.",
        category: "Panels",
        default: "Ctrl+Shift+G",
    },
    Action {
        id: "api_panel",
        title: "Toggle API Panel",
        desc: "Show or hide the API client view.",
        category: "Panels",
        default: "Ctrl+Shift+A",
    },
    Action {
        id: "problems",
        title: "Toggle Problems Panel",
        desc: "Show or hide the compiler problems panel.",
        category: "Panels",
        default: "Ctrl+Shift+M",
    },
    // Tabs
    Action {
        id: "next_tab",
        title: "Next Tab",
        desc: "Switch to the next open editor.",
        category: "Tabs",
        default: "Ctrl+Tab",
    },
    Action {
        id: "prev_tab",
        title: "Previous Tab",
        desc: "Switch to the previous open editor.",
        category: "Tabs",
        default: "Ctrl+Shift+Tab",
    },
    // Code intelligence
    Action {
        id: "show_hover",
        title: "Show Hover",
        desc: "Show the hover docs for the symbol at the caret.",
        category: "Code Intelligence",
        default: "Ctrl+I",
    },
    Action {
        id: "rename_symbol",
        title: "Rename Symbol",
        desc: "Rename the symbol at the caret with a preview.",
        category: "Code Intelligence",
        default: "F2",
    },
    Action {
        id: "quick_fix",
        title: "Quick Fix",
        desc: "Apply a code action for the diagnostic at the caret.",
        category: "Code Intelligence",
        default: "Ctrl+.",
    },
    Action {
        id: "signature_help",
        title: "Signature Help",
        desc: "Show the call signature for the call at the caret.",
        category: "Code Intelligence",
        default: "Ctrl+Shift+Space",
    },
    // Agent
    Action {
        id: "toggle_full_auto",
        title: "Toggle Full Auto Approvals",
        desc: "Approve agent tool calls automatically.",
        category: "Agent",
        default: "Ctrl+Alt+A",
    },
    Action {
        id: "new_session",
        title: "New Agent Session",
        desc: "Start a fresh agent chat.",
        category: "Agent",
        default: "Ctrl+Alt+N",
    },
    Action {
        id: "refresh_agent",
        title: "Refresh Agent",
        desc: "Reload models and agent state.",
        category: "Agent",
        default: "Ctrl+Alt+R",
    },
    Action {
        id: "restart_agent",
        title: "Restart Kilo Kernel",
        desc: "Restart the agent backend process.",
        category: "Agent",
        default: "Ctrl+Alt+Shift+K",
    },
    // Extras wired to palette commands
    Action {
        id: "format_selection",
        title: "Format Selection",
        desc: "Format the selected code with the language formatter.",
        category: "Editor",
        default: "Ctrl+K Ctrl+F",
    },
    Action {
        id: "change_language",
        title: "Change Language Mode",
        desc: "Pick the language the active buffer is highlighted as.",
        category: "Editor",
        default: "Ctrl+K M",
    },
    Action {
        id: "run_lint",
        title: "Lint Workspace",
        desc: "Lint the workspace and show problems.",
        category: "Testing",
        default: "Ctrl+Shift+L",
    },
    Action {
        id: "find_in_terminal",
        title: "Find in Terminal",
        desc: "Search the focused terminal scrollback.",
        category: "Terminal",
        default: "Ctrl+Shift+K",
    },
    Action {
        id: "run_last_command",
        title: "Run Last Command",
        desc: "Re-send the last command line to the focused terminal.",
        category: "Terminal",
        default: "Ctrl+Alt+Shift+Up",
    },
    Action {
        id: "copy_last_command_output",
        title: "Copy Last Command Output",
        desc: "Copy the output printed by the last terminal command.",
        category: "Terminal",
        default: "Ctrl+Alt+Shift+Down",
    },
    Action {
        id: "prev_prompt",
        title: "Jump to Previous Prompt",
        desc: "Scroll the terminal up to the previous command prompt.",
        category: "Terminal",
        default: "Ctrl+Up",
    },
    Action {
        id: "next_prompt",
        title: "Jump to Next Prompt",
        desc: "Scroll the terminal down to the next command prompt.",
        category: "Terminal",
        default: "Ctrl+Down",
    },
    Action {
        id: "toggle_inline_changes",
        title: "Toggle Inline Changes",
        desc: "Show or hide working-tree diff markers in the editor.",
        category: "Git",
        default: "Ctrl+Alt+I",
    },
    Action {
        id: "stash_changes",
        title: "Stash Changes",
        desc: "Stash the working tree changes.",
        category: "Git",
        default: "Ctrl+Shift+Alt+S",
    },
    Action {
        id: "pop_stash",
        title: "Pop Latest Stash",
        desc: "Restore the latest stash.",
        category: "Git",
        default: "Ctrl+Shift+Alt+P",
    },
    Action {
        id: "generate_commit_message",
        title: "Generate Commit Message",
        desc: "Ask the AI to draft a conventional commit message from the diff.",
        category: "Git",
        default: "Ctrl+Alt+M",
    },
    Action {
        id: "push_open_pr",
        title: "Push & Open PR",
        desc: "Push the branch, then draft and open a pull request.",
        category: "Git",
        default: "Ctrl+Alt+U",
    },
    Action {
        id: "open_pull_requests",
        title: "Open Pull Requests",
        desc: "Open the current branch's pull request in the browser.",
        category: "Git",
        default: "Ctrl+Alt+L",
    },
    Action {
        id: "debug_step_into",
        title: "Step Into",
        desc: "Step into the call on the current line.",
        category: "Debug",
        default: "Ctrl+F11",
    },
    Action {
        id: "debug_pause",
        title: "Pause Debugger",
        desc: "Pause the running debuggee.",
        category: "Debug",
        default: "Ctrl+Shift+F5",
    },
    Action {
        id: "manage_prompt_templates",
        title: "Manage Prompt Templates",
        desc: "Create and edit agent prompt templates.",
        category: "Agent",
        default: "Ctrl+Alt+P",
    },
    // Testing
    Action {
        id: "run_test_at_cursor",
        title: "Run Test at Cursor",
        desc: "Run the test under the caret.",
        category: "Testing",
        default: "Ctrl+Shift+R",
    },
    Action {
        id: "run_all_tests",
        title: "Run All Tests",
        desc: "Run the workspace test suite.",
        category: "Testing",
        default: "Ctrl+Shift+Alt+R",
    },
    // Debug
    Action {
        id: "toggle_breakpoint",
        title: "Toggle Breakpoint",
        desc: "Add or remove a breakpoint on the caret line.",
        category: "Debug",
        default: "F9",
    },
    Action {
        id: "debug_start",
        title: "Start / Continue Debugging",
        desc: "Start debugging, or continue to the next breakpoint.",
        category: "Debug",
        default: "F5",
    },
    Action {
        id: "debug_step_over",
        title: "Step Over",
        desc: "Run the current line and stop on the next one.",
        category: "Debug",
        default: "F10",
    },
    Action {
        id: "debug_step_out",
        title: "Step Out",
        desc: "Run until the current function returns.",
        category: "Debug",
        default: "Shift+F11",
    },
    Action {
        id: "debug_stop",
        title: "Stop Debugging",
        desc: "Disconnect from the debugger and end the session.",
        category: "Debug",
        default: "Shift+F5",
    },
    Action {
        id: "select_theme",
        title: "Select Color Theme",
        desc: "Switch between Dark, Light and imported VS Code themes.",
        category: "View",
        default: "Ctrl+K Ctrl+T",
    },
];

pub fn action(id: &str) -> Option<&'static Action> {
    ACTIONS.iter().find(|action| action.id == id)
}

/// The keymap action backing each command palette command.
pub fn action_id_for_command(cmd: crate::ui::palette::Command) -> &'static str {
    use crate::ui::palette::Command as C;
    match cmd {
        C::OpenFolder => "open_folder",
        C::AddFolderToWorkspace => "add_folder",
        C::OpenRecentWorkspace => "open_recent",
        C::Save => "save",
        C::SaveAll => "save_all",
        C::ReopenTab => "reopen_closed",
        C::PinTab => "pin_tab",
        C::CloseTab => "close_tab",
        C::CloseAllTabs => "close_all_tabs",
        C::GotoLine => "go_to_line",
        C::GotoSymbol => "go_to_symbol",
        C::GotoDefinition => "goto_definition",
        C::FindReferences => "find_references",
        C::ShowHover => "show_hover",
        C::RenameSymbol => "rename_symbol",
        C::QuickFix => "quick_fix",
        C::SignatureHelp => "signature_help",
        C::FormatDocument => "format_document",
        C::FindInFile => "find_in_file",
        C::ReplaceInFile => "replace_in_file",
        C::ToggleComment => "toggle_comment",
        C::CommentLines => "comment_lines",
        C::UncommentLines => "uncomment_lines",
        C::TrimWhitespace => "trim_whitespace",
        C::FoldRegion => "fold_region",
        C::UnfoldRegion => "unfold_region",
        C::FoldAll => "fold_all",
        C::UnfoldAll => "unfold_all",
        C::SplitEditor => "split_editor",
        C::GoToNextEditor => "next_tab",
        C::GoToPreviousEditor => "prev_tab",
        C::ShowGit => "git_view",
        C::ToggleTerminal => "toggle_terminal",
        C::ToggleWrap => "word_wrap",
        C::ToggleMinimap => "toggle_minimap",
        C::MarkdownPreview => "markdown_preview",
        C::ToggleSidebar => "toggle_sidebar",
        C::ToggleAgent => "toggle_agent",
        C::ToggleFullAuto => "toggle_full_auto",
        C::NewSession => "new_session",
        C::RefreshAgent => "refresh_agent",
        C::RestartAgent => "restart_agent",
        C::Settings => "settings",
        C::OpenTrash => "open_trash",
        C::FileHistory => "file_history",
        C::RunTestAtCursor => "run_test_at_cursor",
        C::RunAllTests => "run_all_tests",
        C::EditWithAi => "edit_with_ai",
        C::FormatSelection => "format_selection",
        C::RunLint => "run_lint",
        C::SplitTerminal => "split_terminal",
        C::FindInTerminal => "find_in_terminal",
        C::RunLastCommand => "run_last_command",
        C::CopyLastCommandOutput => "copy_last_command_output",
        C::PreviousPrompt => "prev_prompt",
        C::NextPrompt => "next_prompt",
        C::ToggleInlineChanges => "toggle_inline_changes",
        C::StashChanges => "stash_changes",
        C::PopStash => "pop_stash",
        C::DebugStart => "debug_start",
        C::DebugContinue => "debug_start",
        C::DebugStepOver => "debug_step_over",
        C::DebugStepInto => "debug_step_into",
        C::DebugStepOut => "debug_step_out",
        C::DebugPause => "debug_pause",
        C::DebugStop => "debug_stop",
        C::ToggleBreakpoint => "toggle_breakpoint",
        C::ManagePromptTemplates => "manage_prompt_templates",
        C::SettingsJson => "settings",
        C::WorkspaceSettingsJson => "settings",
        C::SelectTheme => "select_theme",
        C::ChangeLanguage => "change_language",
        C::GenerateCommitMessage => "generate_commit_message",
        C::PushOpenPr => "push_open_pr",
        C::OpenPullRequests => "open_pull_requests",
    }
}

fn default_chord(action: &Action) -> Chord {
    parse_chord(action.default).expect("shipped shortcut chords are valid")
}

/// The chord an action currently uses: the user's override when it parses,
/// otherwise the shipped default.
pub fn effective_chord(settings: &Settings, action: &Action) -> Chord {
    settings
        .keybindings
        .get(action.id)
        .and_then(|text| parse_chord(text))
        .unwrap_or_else(|| default_chord(action))
}

pub fn chord_text(settings: &Settings, action: &Action) -> String {
    format_chord(&effective_chord(settings, action))
}

/// True when the action's chord differs from the shipped default.
pub fn is_overridden(settings: &Settings, action: &Action) -> bool {
    effective_chord(settings, action) != default_chord(action)
}

/// Titles of the other actions currently bound to the same chord.
pub fn conflicts(settings: &Settings, id: &str) -> Vec<&'static str> {
    let Some(me) = action(id) else {
        return Vec::new();
    };
    let chord = effective_chord(settings, me);
    ACTIONS
        .iter()
        .filter(|other| other.id != me.id && effective_chord(settings, other) == chord)
        .map(|other| other.title)
        .collect()
}

/// Parse `Ctrl+Shift+K` into a chord, or a two-step sequence like
/// `Ctrl+K V` into a prefixed chord. Modifier names are case-insensitive;
/// the final token is the key (`A`-`Z`, `0`-`9`, `F1`-`F12`, `Backtick`,
/// `Backslash`, `Comma`, `=` and the like).
pub fn parse_chord(text: &str) -> Option<Chord> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let segments: Vec<&str> = trimmed.split_whitespace().collect();
    if segments.len() == 2 {
        let first = parse_single_chord(segments[0])?;
        if first.prefix_key.is_some() {
            return None;
        }
        let mut second = parse_single_chord(segments[1])?;
        if second.prefix_key.is_some() {
            return None;
        }
        second.prefix_ctrl = first.ctrl;
        second.prefix_shift = first.shift;
        second.prefix_alt = first.alt;
        second.prefix_key = Some(first.key);
        return Some(second);
    }
    if segments.len() > 2 {
        return None;
    }
    parse_single_chord(trimmed)
}

fn parse_single_chord(text: &str) -> Option<Chord> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    // `Ctrl++` cannot be split on `+` as-is: the key is a literal plus.
    if let Some(head) = trimmed.strip_suffix("++") {
        let mut chord = parse_single_chord(head)?;
        chord.key = Key::Equals;
        return Some(chord);
    }
    let mut ctrl = false;
    let mut shift = false;
    let mut alt = false;
    let parts: Vec<&str> = trimmed
        .split('+')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    let (last, modifiers) = parts.split_last()?;
    for part in modifiers {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" | "cmd" | "command" => ctrl = true,
            "shift" => shift = true,
            "alt" | "option" => alt = true,
            _ => return None,
        }
    }
    let key = parse_key(last)?;
    Some(Chord {
        ctrl,
        shift,
        alt,
        key,
        prefix_ctrl: false,
        prefix_shift: false,
        prefix_alt: false,
        prefix_key: None,
    })
}

fn format_single(ctrl: bool, shift: bool, alt: bool, key: Key) -> String {
    let mut parts: Vec<String> = Vec::new();
    if ctrl {
        parts.push("Ctrl".into());
    }
    if shift {
        parts.push("Shift".into());
    }
    if alt {
        parts.push("Alt".into());
    }
    parts.push(key_name(key).to_string());
    parts.join("+")
}

pub fn format_chord(chord: &Chord) -> String {
    let tail = format_single(chord.ctrl, chord.shift, chord.alt, chord.key);
    if let Some(prefix_key) = chord.prefix_key {
        let head = format_single(
            chord.prefix_ctrl,
            chord.prefix_shift,
            chord.prefix_alt,
            prefix_key,
        );
        format!("{head} {tail}")
    } else {
        tail
    }
}

/// Build a chord from an egui key event's modifiers and key.
pub fn chord_from_event(modifiers: &Modifiers, key: Key) -> Chord {
    Chord {
        ctrl: modifiers.command || modifiers.ctrl,
        shift: modifiers.shift,
        alt: modifiers.alt,
        key,
        prefix_ctrl: false,
        prefix_shift: false,
        prefix_alt: false,
        prefix_key: None,
    }
}

pub fn parse_key(name: &str) -> Option<Key> {
    let up = name.trim().to_ascii_uppercase();
    let named = match up.as_str() {
        "BACKTICK" | "`" => Some(Key::Backtick),
        "BACKSLASH" | "\\" => Some(Key::Backslash),
        "COMMA" | "," => Some(Key::Comma),
        "PERIOD" | "." => Some(Key::Period),
        "SLASH" | "/" => Some(Key::Slash),
        "MINUS" | "-" => Some(Key::Minus),
        "EQUALS" | "=" | "PLUS" | "+" => Some(Key::Equals),
        "SEMICOLON" | ";" => Some(Key::Semicolon),
        "QUOTE" | "'" => Some(Key::Quote),
        "OPENBRACKET" | "[" => Some(Key::OpenBracket),
        "CLOSEBRACKET" | "]" => Some(Key::CloseBracket),
        "TAB" => Some(Key::Tab),
        "ENTER" | "RETURN" => Some(Key::Enter),
        "SPACE" => Some(Key::Space),
        "ESCAPE" | "ESC" => Some(Key::Escape),
        "BACKSPACE" => Some(Key::Backspace),
        "DELETE" | "DEL" => Some(Key::Delete),
        "INSERT" => Some(Key::Insert),
        "HOME" => Some(Key::Home),
        "END" => Some(Key::End),
        "PAGEUP" | "PGUP" => Some(Key::PageUp),
        "PAGEDOWN" | "PGDN" => Some(Key::PageDown),
        "UP" | "ARROWUP" => Some(Key::ArrowUp),
        "DOWN" | "ARROWDOWN" => Some(Key::ArrowDown),
        "LEFT" | "ARROWLEFT" => Some(Key::ArrowLeft),
        "RIGHT" | "ARROWRIGHT" => Some(Key::ArrowRight),
        _ => None,
    };
    if named.is_some() {
        return named;
    }
    if up.len() == 1 {
        let ch = up.chars().next()?;
        return match ch {
            'A' => Some(Key::A),
            'B' => Some(Key::B),
            'C' => Some(Key::C),
            'D' => Some(Key::D),
            'E' => Some(Key::E),
            'F' => Some(Key::F),
            'G' => Some(Key::G),
            'H' => Some(Key::H),
            'I' => Some(Key::I),
            'J' => Some(Key::J),
            'K' => Some(Key::K),
            'L' => Some(Key::L),
            'M' => Some(Key::M),
            'N' => Some(Key::N),
            'O' => Some(Key::O),
            'P' => Some(Key::P),
            'Q' => Some(Key::Q),
            'R' => Some(Key::R),
            'S' => Some(Key::S),
            'T' => Some(Key::T),
            'U' => Some(Key::U),
            'V' => Some(Key::V),
            'W' => Some(Key::W),
            'X' => Some(Key::X),
            'Y' => Some(Key::Y),
            'Z' => Some(Key::Z),
            '0' => Some(Key::Num0),
            '1' => Some(Key::Num1),
            '2' => Some(Key::Num2),
            '3' => Some(Key::Num3),
            '4' => Some(Key::Num4),
            '5' => Some(Key::Num5),
            '6' => Some(Key::Num6),
            '7' => Some(Key::Num7),
            '8' => Some(Key::Num8),
            '9' => Some(Key::Num9),
            _ => None,
        };
    }
    let number = up.strip_prefix('F')?.parse::<u8>().ok()?;
    Some(match number {
        1 => Key::F1,
        2 => Key::F2,
        3 => Key::F3,
        4 => Key::F4,
        5 => Key::F5,
        6 => Key::F6,
        7 => Key::F7,
        8 => Key::F8,
        9 => Key::F9,
        10 => Key::F10,
        11 => Key::F11,
        12 => Key::F12,
        13 => Key::F13,
        14 => Key::F14,
        15 => Key::F15,
        16 => Key::F16,
        17 => Key::F17,
        18 => Key::F18,
        19 => Key::F19,
        20 => Key::F20,
        _ => return None,
    })
}

/// The canonical name for a key, used in stored overrides and shown in the UI.
pub fn key_name(key: Key) -> &'static str {
    match key {
        Key::A => "A",
        Key::B => "B",
        Key::C => "C",
        Key::D => "D",
        Key::E => "E",
        Key::F => "F",
        Key::G => "G",
        Key::H => "H",
        Key::I => "I",
        Key::J => "J",
        Key::K => "K",
        Key::L => "L",
        Key::M => "M",
        Key::N => "N",
        Key::O => "O",
        Key::P => "P",
        Key::Q => "Q",
        Key::R => "R",
        Key::S => "S",
        Key::T => "T",
        Key::U => "U",
        Key::V => "V",
        Key::W => "W",
        Key::X => "X",
        Key::Y => "Y",
        Key::Z => "Z",
        Key::Num0 => "0",
        Key::Num1 => "1",
        Key::Num2 => "2",
        Key::Num3 => "3",
        Key::Num4 => "4",
        Key::Num5 => "5",
        Key::Num6 => "6",
        Key::Num7 => "7",
        Key::Num8 => "8",
        Key::Num9 => "9",
        Key::F1 => "F1",
        Key::F2 => "F2",
        Key::F3 => "F3",
        Key::F4 => "F4",
        Key::F5 => "F5",
        Key::F6 => "F6",
        Key::F7 => "F7",
        Key::F8 => "F8",
        Key::F9 => "F9",
        Key::F10 => "F10",
        Key::F11 => "F11",
        Key::F12 => "F12",
        Key::F13 => "F13",
        Key::F14 => "F14",
        Key::F15 => "F15",
        Key::F16 => "F16",
        Key::F17 => "F17",
        Key::F18 => "F18",
        Key::F19 => "F19",
        Key::F20 => "F20",
        Key::Backtick => "Backtick",
        Key::Backslash => "\\",
        Key::Comma => "Comma",
        Key::Period => "Period",
        Key::Slash => "Slash",
        Key::Minus => "Minus",
        Key::Equals | Key::Plus => "=",
        Key::Semicolon => "Semicolon",
        Key::Quote => "Quote",
        Key::OpenBracket => "OpenBracket",
        Key::CloseBracket => "CloseBracket",
        Key::Tab => "Tab",
        Key::Enter => "Enter",
        Key::Space => "Space",
        Key::Escape => "Escape",
        Key::Backspace => "Backspace",
        Key::Delete => "Delete",
        Key::Insert => "Insert",
        Key::Home => "Home",
        Key::End => "End",
        Key::PageUp => "PageUp",
        Key::PageDown => "PageDown",
        Key::ArrowUp => "Up",
        Key::ArrowDown => "Down",
        Key::ArrowLeft => "Left",
        Key::ArrowRight => "Right",
        other => {
            let _ = other;
            "Key"
        }
    }
}

impl Chord {
    pub fn matches(&self, ctrl: bool, shift: bool, alt: bool, key: Key) -> bool {
        self.prefix_key.is_none()
            && self.ctrl == ctrl
            && self.shift == shift
            && self.alt == alt
            && key_matches(self.key, key)
    }

    fn matches_pressed(&self, pressed: impl Fn(Key) -> bool) -> bool {
        if self.key == Key::Equals {
            pressed(Key::Equals) || pressed(Key::Plus)
        } else {
            pressed(self.key)
        }
    }
}

fn key_matches(bound: Key, key: Key) -> bool {
    bound == key || (bound == Key::Equals && key == Key::Plus)
}

/// The shortcuts as the app runs them: defaults overlaid with overrides.
#[derive(Clone, Debug, Default)]
pub struct Keymap {
    chords: BTreeMap<&'static str, Chord>,
}

impl Keymap {
    pub fn from_settings(settings: &Settings) -> Self {
        let chords = ACTIONS
            .iter()
            .map(|action| (action.id, effective_chord(settings, action)))
            .collect();
        Self { chords }
    }

    pub fn chord(&self, id: &str) -> Option<Chord> {
        self.chords.get(id).copied()
    }

    /// Whether `id` is bound to the given modifiers and a key this frame
    /// reports as pressed.
    pub fn hit(
        &self,
        id: &str,
        ctrl: bool,
        shift: bool,
        alt: bool,
        pressed: impl Fn(Key) -> bool,
    ) -> bool {
        match self.chords.get(id) {
            Some(chord) => {
                chord.prefix_key.is_none()
                    && chord.ctrl == ctrl
                    && chord.shift == shift
                    && chord.alt == alt
                    && chord.matches_pressed(pressed)
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_format_chords() {
        let chord = parse_chord("Ctrl+Shift+K").unwrap();
        assert!(chord.ctrl && chord.shift && !chord.alt);
        assert_eq!(chord.key, Key::K);
        assert_eq!(format_chord(&chord), "Ctrl+Shift+K");

        let chord = parse_chord("alt+z").unwrap();
        assert!(chord.alt && !chord.ctrl && !chord.shift);
        assert_eq!(chord.key, Key::Z);
        assert_eq!(format_chord(&chord), "Alt+Z");

        let chord = parse_chord("Ctrl+\\").unwrap();
        assert_eq!(chord.key, Key::Backslash);
        assert_eq!(format_chord(&chord), "Ctrl+\\");

        let chord = parse_chord("F12").unwrap();
        assert!(!chord.ctrl && chord.key == Key::F12);
        assert_eq!(format_chord(&chord), "F12");

        assert!(parse_chord("").is_none());
        assert!(parse_chord("Hyper+K").is_none());
        assert!(parse_chord("Ctrl+").is_none());
        assert!(parse_chord("Ctrl+NotAKey").is_none());
    }

    #[test]
    fn every_default_parses_and_is_unique() {
        let mut seen: Vec<Chord> = Vec::new();
        for action in ACTIONS {
            let chord = parse_chord(action.default).unwrap_or_else(|| {
                panic!("{} default `{}` does not parse", action.id, action.default)
            });
            assert!(
                !seen.contains(&chord),
                "duplicate default chord on {}",
                action.id
            );
            assert_eq!(
                parse_chord(&format_chord(&chord)),
                Some(chord),
                "{} round-trips",
                action.id
            );
            seen.push(chord);
        }
    }

    #[test]
    fn chord_matching() {
        let chord = parse_chord("Ctrl+Shift+K").unwrap();
        assert!(chord.matches(true, true, false, Key::K));
        assert!(!chord.matches(true, false, false, Key::K));
        assert!(!chord.matches(true, true, false, Key::J));
        assert!(!chord.matches(false, true, true, Key::K));

        let zoom = parse_chord("Ctrl+=").unwrap();
        assert!(zoom.matches(true, false, false, Key::Equals));
        assert!(zoom.matches(true, false, false, Key::Plus));
    }

    #[test]
    fn overrides_apply_and_reset_falls_back_to_default() {
        let mut settings = Settings::default();
        let quick = action("quick_open").unwrap();
        assert_eq!(chord_text(&settings, quick), "Ctrl+P");
        assert!(!is_overridden(&settings, quick));
        settings
            .keybindings
            .insert("quick_open".into(), "Ctrl+Shift+K".into());
        assert_eq!(chord_text(&settings, quick), "Ctrl+Shift+K");
        assert!(is_overridden(&settings, quick));

        let keys = Keymap::from_settings(&settings);
        assert!(keys.hit("quick_open", true, true, false, |k| k == Key::K));
        assert!(!keys.hit("quick_open", true, false, false, |k| k == Key::P));
        assert!(!keys.hit("save", true, true, false, |k| k == Key::K));

        settings.keybindings.remove("quick_open");
        assert_eq!(chord_text(&settings, quick), "Ctrl+P");
    }

    #[test]
    fn bad_override_falls_back_to_default() {
        let mut settings = Settings::default();
        settings
            .keybindings
            .insert("save".into(), "not a chord".into());
        let save = action("save").unwrap();
        assert_eq!(chord_text(&settings, save), "Ctrl+S");
        assert!(!is_overridden(&settings, save));
    }

    #[test]
    fn sequences_parse_and_format() {
        let chord = parse_chord("Ctrl+K V").unwrap();
        assert!(chord.prefix_key.is_some());
        assert_eq!(chord.key, Key::V);
        assert_eq!(format_chord(&chord), "Ctrl+K V");
        assert_eq!(parse_chord(&format_chord(&chord)), Some(chord));
        assert!(!chord.matches(false, false, false, Key::V));

        let comment = parse_chord("Ctrl+K Ctrl+C").unwrap();
        assert_eq!(comment.key, Key::C);
        assert!(comment.ctrl);
        assert_eq!(format_chord(&comment), "Ctrl+K Ctrl+C");
    }

    #[test]
    fn every_palette_command_has_a_keymap_entry() {
        for (label, cmd, _) in crate::ui::palette::commands() {
            let id = action_id_for_command(cmd);
            assert!(
                action(id).is_some(),
                "palette command `{label}` maps to missing keymap action `{id}`"
            );
        }
        let preview = action("markdown_preview").expect("Markdown Preview action");
        assert_eq!(preview.default, "Ctrl+K V");
    }

    #[test]
    fn conflicts_are_reported_both_ways() {
        let mut settings = Settings::default();
        assert!(conflicts(&settings, "save").is_empty());
        settings
            .keybindings
            .insert("save".into(), "Ctrl+Shift+F".into());
        let hit = conflicts(&settings, "save");
        assert_eq!(hit, vec!["Workspace Search"]);
        let other = conflicts(&settings, "workspace_search");
        assert_eq!(other, vec!["Save"]);
        settings
            .keybindings
            .insert("save".into(), "Ctrl+Alt+W".into());
        assert!(conflicts(&settings, "save").is_empty());
    }
}
