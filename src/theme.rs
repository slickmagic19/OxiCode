//! OxiCode visual system.
//!
//! Tokens are taken from OpenCode's published design system:
//! - site/app surfaces, text and interactive colors from opencode.ai's shell tokens
//!   (dark: bg `#0c0c0e`, surface `#161618`, elevated `#1c1c1f`, accent `#007aff`,
//!   border `#38383a`, muted text `#a1a1a6`),
//! - syntax and markdown colors from the built-in `opencode` terminal theme
//!   (`packages/cli-rs/crates/ui/src/theme/generated/themes.json`).
//!
//! Everything visual in the app should reference this module (or `design`) rather
//! than literal values, so the audit tests can hold the line.

use egui::{Color32, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct Theme {
    /// App/editor background.
    pub bg: Color32,
    /// Chrome (title bar, status bar).
    pub panel: Color32,
    /// Slightly lifted panel (sidebars, code blocks).
    pub panel_soft: Color32,
    /// Card surface.
    pub surface: Color32,
    /// Higher elevation (pressed, active segment).
    pub surface_hi: Color32,
    /// Hairline dividers.
    pub border_soft: Color32,
    /// Control borders.
    pub border: Color32,
    /// Strong borders (focused inputs, code blocks).
    pub border_strong: Color32,
    pub text: Color32,
    pub text_dim: Color32,
    pub text_faint: Color32,
    pub text_disabled: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_pressed: Color32,
    /// Accent tuned for text on dark surfaces.
    pub accent_text: Color32,
    pub accent_soft: Color32,
    pub accent_line: Color32,
    pub selection: Color32,
    pub line_hl: Color32,
    pub green: Color32,
    pub red: Color32,
    pub yellow: Color32,
    pub blue: Color32,
    pub syn_kw: Color32,
    pub syn_type: Color32,
    pub syn_func: Color32,
    pub syn_str: Color32,
    pub syn_num: Color32,
    pub syn_comment: Color32,
    pub syn_macro: Color32,
    pub syn_attr: Color32,
    pub syn_punct: Color32,
    pub syn_prop: Color32,
    pub syn_heading: Color32,
    pub syn_link: Color32,
}

pub const DARK: Theme = Theme {
    bg: Color32::from_rgb(0x0c, 0x0c, 0x0e),
    panel: Color32::from_rgb(0x0c, 0x0c, 0x0e),
    panel_soft: Color32::from_rgb(0x10, 0x10, 0x12),
    surface: Color32::from_rgb(0x16, 0x16, 0x18),
    surface_hi: Color32::from_rgb(0x1c, 0x1c, 0x1f),
    border_soft: Color32::from_rgb(0x20, 0x20, 0x22),
    border: Color32::from_rgb(0x2c, 0x2c, 0x2e),
    border_strong: Color32::from_rgb(0x38, 0x38, 0x3a),
    text: Color32::from_rgb(0xff, 0xff, 0xff),
    text_dim: Color32::from_rgb(0xc7, 0xc7, 0xcc),
    text_faint: Color32::from_rgb(0xa1, 0xa1, 0xa6),
    text_disabled: Color32::from_rgb(0x68, 0x68, 0x6f),
    accent: Color32::from_rgb(0x00, 0x7a, 0xff),
    accent_hover: Color32::from_rgb(0x33, 0x95, 0xff),
    accent_pressed: Color32::from_rgb(0x00, 0x56, 0xb3),
    accent_text: Color32::from_rgb(0x4d, 0x9f, 0xff),
    accent_soft: Color32::from_rgba_unmultiplied_const(0x00, 0x7a, 0xff, 0x24),
    accent_line: Color32::from_rgba_unmultiplied_const(0x00, 0x7a, 0xff, 0x8c),
    selection: Color32::from_rgb(0x1c, 0x33, 0x54),
    line_hl: Color32::from_rgb(0x13, 0x13, 0x15),
    green: Color32::from_rgb(0x30, 0xd1, 0x58),
    red: Color32::from_rgb(0xff, 0x45, 0x3a),
    yellow: Color32::from_rgb(0xff, 0x9f, 0x0a),
    blue: Color32::from_rgb(0x76, 0x99, 0xfe),
    syn_kw: Color32::from_rgb(0x9d, 0x7c, 0xd8),
    syn_type: Color32::from_rgb(0xe5, 0xc0, 0x7b),
    syn_func: Color32::from_rgb(0xfa, 0xb2, 0x83),
    syn_str: Color32::from_rgb(0x7f, 0xd8, 0x8f),
    syn_num: Color32::from_rgb(0xf5, 0xa7, 0x42),
    syn_comment: Color32::from_rgb(0x80, 0x80, 0x80),
    syn_macro: Color32::from_rgb(0xe0, 0x6c, 0x75),
    syn_attr: Color32::from_rgb(0x56, 0xb6, 0xc2),
    syn_punct: Color32::from_rgb(0xee, 0xee, 0xee),
    syn_prop: Color32::from_rgb(0x56, 0xb6, 0xc2),
    syn_heading: Color32::from_rgb(0x9d, 0x7c, 0xd8),
    syn_link: Color32::from_rgb(0xfa, 0xb2, 0x83),
};

/// Light palette with the same token names, tuned for daylight contrast.
pub const LIGHT: Theme = Theme {
    bg: Color32::from_rgb(0xff, 0xff, 0xff),
    panel: Color32::from_rgb(0xff, 0xff, 0xff),
    panel_soft: Color32::from_rgb(0xf7, 0xf7, 0xf8),
    surface: Color32::from_rgb(0xf3, 0xf3, 0xf5),
    surface_hi: Color32::from_rgb(0xe9, 0xe9, 0xec),
    border_soft: Color32::from_rgb(0xe2, 0xe2, 0xe6),
    border: Color32::from_rgb(0xd2, 0xd2, 0xd9),
    border_strong: Color32::from_rgb(0xc9, 0xc9, 0xcf),
    text: Color32::from_rgb(0x1f, 0x1f, 0x23),
    text_dim: Color32::from_rgb(0x45, 0x45, 0x4c),
    text_faint: Color32::from_rgb(0x5f, 0x5f, 0x67),
    text_disabled: Color32::from_rgb(0x84, 0x84, 0x8d),
    accent: Color32::from_rgb(0x00, 0x7a, 0xff),
    accent_hover: Color32::from_rgb(0x00, 0x66, 0xdb),
    accent_pressed: Color32::from_rgb(0x00, 0x56, 0xb3),
    accent_text: Color32::from_rgb(0x00, 0x60, 0xd0),
    accent_soft: Color32::from_rgba_unmultiplied_const(0x00, 0x7a, 0xff, 0x1e),
    accent_line: Color32::from_rgba_unmultiplied_const(0x00, 0x7a, 0xff, 0x80),
    selection: Color32::from_rgb(0xcf, 0xe4, 0xff),
    line_hl: Color32::from_rgb(0xf2, 0xf4, 0xf8),
    green: Color32::from_rgb(0x1a, 0x7f, 0x37),
    red: Color32::from_rgb(0xcf, 0x22, 0x2e),
    yellow: Color32::from_rgb(0x9a, 0x67, 0x00),
    blue: Color32::from_rgb(0x09, 0x69, 0xda),
    syn_kw: Color32::from_rgb(0x82, 0x50, 0xdf),
    syn_type: Color32::from_rgb(0x95, 0x38, 0x00),
    syn_func: Color32::from_rgb(0x66, 0x39, 0xba),
    syn_str: Color32::from_rgb(0x0a, 0x30, 0x69),
    syn_num: Color32::from_rgb(0x05, 0x50, 0xae),
    syn_comment: Color32::from_rgb(0x6e, 0x77, 0x81),
    syn_macro: Color32::from_rgb(0x95, 0x38, 0x00),
    syn_attr: Color32::from_rgb(0x05, 0x50, 0xae),
    syn_punct: Color32::from_rgb(0x24, 0x29, 0x2f),
    syn_prop: Color32::from_rgb(0x05, 0x50, 0xae),
    syn_heading: Color32::from_rgb(0x05, 0x50, 0xae),
    syn_link: Color32::from_rgb(0x09, 0x69, 0xda),
};

/// Whether the interface follows the operating system or pins a mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    System,
    Light,
    Dark,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::System, Mode::Light, Mode::Dark];

    pub fn label(self) -> &'static str {
        match self {
            Mode::System => "System",
            Mode::Light => "Light",
            Mode::Dark => "Dark",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Mode::System => "system",
            Mode::Light => "light",
            Mode::Dark => "dark",
        }
    }

    pub fn blurb(self) -> &'static str {
        match self {
            Mode::System => "Follow the operating system appearance",
            Mode::Light => "Always use the daylight interface",
            Mode::Dark => "Always use the midnight interface",
        }
    }

    pub fn from_key(text: &str) -> Option<Mode> {
        Mode::ALL.into_iter().find(|m| m.key() == text)
    }
}

/// The colour theme layered on top of the mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Accent {
    #[default]
    Blue,
    Violet,
    Emerald,
    Amber,
    Rose,
    Teal,
    Graphite,
}

#[derive(Clone, Copy)]
struct AccentColors {
    accent: Color32,
    hover: Color32,
    pressed: Color32,
    text: Color32,
    soft: Color32,
    line: Color32,
    selection: Color32,
}

impl Accent {
    pub const ALL: [Accent; 7] = [
        Accent::Blue,
        Accent::Violet,
        Accent::Emerald,
        Accent::Amber,
        Accent::Rose,
        Accent::Teal,
        Accent::Graphite,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Accent::Blue => "Capy Blue",
            Accent::Violet => "Violet",
            Accent::Emerald => "Emerald",
            Accent::Amber => "Amber",
            Accent::Rose => "Rose",
            Accent::Teal => "Teal",
            Accent::Graphite => "Graphite",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Accent::Blue => "blue",
            Accent::Violet => "violet",
            Accent::Emerald => "emerald",
            Accent::Amber => "amber",
            Accent::Rose => "rose",
            Accent::Teal => "teal",
            Accent::Graphite => "graphite",
        }
    }

    pub fn from_key(text: &str) -> Option<Accent> {
        Accent::ALL.into_iter().find(|a| a.key() == text)
    }

    /// The dot drawn in the theme picker.
    pub fn swatch(self) -> Color32 {
        let (r, g, b) = self.base();
        Color32::from_rgb(r, g, b)
    }

    const fn base(self) -> (u8, u8, u8) {
        match self {
            Accent::Blue => (0x00, 0x7a, 0xff),
            Accent::Violet => (0x7c, 0x5c, 0xff),
            Accent::Emerald => (0x10, 0xb9, 0x81),
            Accent::Amber => (0xf5, 0x9e, 0x0b),
            Accent::Rose => (0xf4, 0x3f, 0x5e),
            Accent::Teal => (0x06, 0xb6, 0xd4),
            Accent::Graphite => (0x8e, 0x8e, 0x93),
        }
    }

    const fn hover(self) -> (u8, u8, u8) {
        match self {
            Accent::Blue => (0x33, 0x95, 0xff),
            Accent::Violet => (0x9a, 0x80, 0xff),
            Accent::Emerald => (0x34, 0xd3, 0x99),
            Accent::Amber => (0xfb, 0xbf, 0x24),
            Accent::Rose => (0xfb, 0x71, 0x85),
            Accent::Teal => (0x22, 0xd3, 0xee),
            Accent::Graphite => (0xae, 0xae, 0xb2),
        }
    }

    const fn pressed(self) -> (u8, u8, u8) {
        match self {
            Accent::Blue => (0x00, 0x56, 0xb3),
            Accent::Violet => (0x5a, 0x3f, 0xd6),
            Accent::Emerald => (0x0b, 0x8f, 0x63),
            Accent::Amber => (0xb9, 0x7a, 0x06),
            Accent::Rose => (0xc0, 0x2a, 0x45),
            Accent::Teal => (0x08, 0x91, 0xb2),
            Accent::Graphite => (0x63, 0x63, 0x66),
        }
    }

    const fn text_on_dark(self) -> (u8, u8, u8) {
        match self {
            Accent::Blue => (0x4d, 0x9f, 0xff),
            Accent::Violet => (0xa4, 0x8b, 0xff),
            Accent::Emerald => (0x34, 0xd3, 0x99),
            Accent::Amber => (0xfb, 0xbf, 0x24),
            Accent::Rose => (0xfb, 0x71, 0x85),
            Accent::Teal => (0x4d, 0xd8, 0xec),
            Accent::Graphite => (0xae, 0xae, 0xb2),
        }
    }

    const fn text_on_light(self) -> (u8, u8, u8) {
        match self {
            Accent::Blue => (0x00, 0x60, 0xd0),
            Accent::Violet => (0x5b, 0x3f, 0xd6),
            Accent::Emerald => (0x08, 0x7a, 0x55),
            Accent::Amber => (0x8a, 0x5a, 0x00),
            Accent::Rose => (0xb4, 0x13, 0x35),
            Accent::Teal => (0x06, 0x6f, 0x85),
            Accent::Graphite => (0x4a, 0x4a, 0x4f),
        }
    }

    const fn selection(self, light: bool) -> (u8, u8, u8) {
        match (self, light) {
            (Accent::Blue, false) => (0x1c, 0x33, 0x54),
            (Accent::Violet, false) => (0x24, 0x1d, 0x40),
            (Accent::Emerald, false) => (0x12, 0x35, 0x2b),
            (Accent::Amber, false) => (0x3a, 0x2a, 0x08),
            (Accent::Rose, false) => (0x3d, 0x16, 0x20),
            (Accent::Teal, false) => (0x0d, 0x2f, 0x36),
            (Accent::Graphite, false) => (0x2a, 0x2a, 0x2e),
            (Accent::Blue, true) => (0xcf, 0xe4, 0xff),
            (Accent::Violet, true) => (0xe2, 0xdb, 0xff),
            (Accent::Emerald, true) => (0xcc, 0xf3, 0xe5),
            (Accent::Amber, true) => (0xfd, 0xec, 0xc8),
            (Accent::Rose, true) => (0xff, 0xd9, 0xe0),
            (Accent::Teal, true) => (0xc9, 0xf0, 0xf7),
            (Accent::Graphite, true) => (0xe2, 0xe2, 0xe6),
        }
    }

    const fn colors(self, light: bool) -> AccentColors {
        let (r, g, b) = self.base();
        let (hr, hg, hb) = self.hover();
        let (pr, pg, pb) = self.pressed();
        let (tr, tg, tb) = if light {
            self.text_on_light()
        } else {
            self.text_on_dark()
        };
        let (sr, sg, sb) = self.selection(light);
        AccentColors {
            accent: Color32::from_rgb(r, g, b),
            hover: Color32::from_rgb(hr, hg, hb),
            pressed: Color32::from_rgb(pr, pg, pb),
            text: Color32::from_rgb(tr, tg, tb),
            soft: Color32::from_rgba_unmultiplied_const(r, g, b, if light { 0x1e } else { 0x24 }),
            line: Color32::from_rgba_unmultiplied_const(r, g, b, if light { 0x80 } else { 0x8c }),
            selection: Color32::from_rgb(sr, sg, sb),
        }
    }
}

const ACCENT_COUNT: usize = Accent::ALL.len();

const fn themed(base: Theme, colors: AccentColors) -> Theme {
    Theme {
        accent: colors.accent,
        accent_hover: colors.hover,
        accent_pressed: colors.pressed,
        accent_text: colors.text,
        accent_soft: colors.soft,
        accent_line: colors.line,
        selection: colors.selection,
        ..base
    }
}

const fn build_themes(base: Theme, light: bool) -> [Theme; ACCENT_COUNT] {
    let mut out = [base; ACCENT_COUNT];
    let mut i = 0;
    while i < ACCENT_COUNT {
        out[i] = themed(base, Accent::ALL[i].colors(light));
        i += 1;
    }
    out
}

static DARK_THEMES: [Theme; ACCENT_COUNT] = build_themes(DARK, false);
static LIGHT_THEMES: [Theme; ACCENT_COUNT] = build_themes(LIGHT, true);

static MODE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
static ACCENT_INDEX: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
static SYSTEM_DARK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Imported colour theme currently in use. Each switch leaks one `Theme`
/// (a few hundred bytes, manual switches only) so the `&'static Theme` every
/// surface holds stays valid without locking.
static CUSTOM: std::sync::atomic::AtomicPtr<Theme> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());
static CUSTOM_NAME: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Use an imported theme verbatim instead of the built-in dark/light palettes.
pub fn set_custom(theme: Theme, name: &str) {
    let leaked: &'static Theme = Box::leak(Box::new(theme));
    CUSTOM.store(
        leaked as *const Theme as *mut Theme,
        std::sync::atomic::Ordering::Release,
    );
    if let Ok(mut slot) = CUSTOM_NAME.lock() {
        *slot = Some(name.to_string());
    }
}

/// Go back to the built-in palette for the current mode and accent.
pub fn clear_custom() {
    CUSTOM.store(std::ptr::null_mut(), std::sync::atomic::Ordering::Release);
    if let Ok(mut slot) = CUSTOM_NAME.lock() {
        *slot = None;
    }
}

/// The active imported theme, when one is selected.
pub fn custom() -> Option<&'static Theme> {
    let ptr = CUSTOM.load(std::sync::atomic::Ordering::Acquire);
    if ptr.is_null() {
        None
    } else {
        Some(unsafe { &*ptr })
    }
}

/// Display name of the active imported theme.
pub fn custom_name() -> Option<String> {
    CUSTOM_NAME.lock().ok().and_then(|slot| slot.clone())
}

fn mode_code(mode: Mode) -> u8 {
    match mode {
        Mode::System => 0,
        Mode::Light => 1,
        Mode::Dark => 2,
    }
}

fn mode_from_code(code: u8) -> Mode {
    match code {
        1 => Mode::Light,
        2 => Mode::Dark,
        _ => Mode::System,
    }
}

pub fn set_mode(mode: Mode) {
    MODE.store(mode_code(mode), std::sync::atomic::Ordering::Relaxed);
}

pub fn mode() -> Mode {
    mode_from_code(MODE.load(std::sync::atomic::Ordering::Relaxed))
}

fn accent_index(accent: Accent) -> u8 {
    Accent::ALL.iter().position(|a| *a == accent).unwrap_or(0) as u8
}

pub fn set_accent(accent: Accent) {
    ACCENT_INDEX.store(accent_index(accent), std::sync::atomic::Ordering::Relaxed);
}

pub fn accent() -> Accent {
    let idx = ACCENT_INDEX.load(std::sync::atomic::Ordering::Relaxed) as usize;
    Accent::ALL.get(idx).copied().unwrap_or(Accent::Blue)
}

/// What the operating system wants, as reported at launch.
pub fn set_system_dark(on: bool) {
    SYSTEM_DARK.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn set_light(on: bool) {
    set_mode(if on { Mode::Light } else { Mode::Dark });
}

pub fn is_light() -> bool {
    if let Some(theme) = custom() {
        return !theme.is_dark();
    }
    match mode() {
        Mode::Light => true,
        Mode::Dark => false,
        Mode::System => !SYSTEM_DARK.load(std::sync::atomic::Ordering::Relaxed),
    }
}

/// The palette every surface should paint with.
pub fn active() -> &'static Theme {
    if let Some(theme) = custom() {
        return theme;
    }
    let idx = ACCENT_INDEX.load(std::sync::atomic::Ordering::Relaxed) as usize;
    let idx = if idx < ACCENT_COUNT { idx } else { 0 };
    if is_light() {
        &LIGHT_THEMES[idx]
    } else {
        &DARK_THEMES[idx]
    }
}

/// OpenCode's 4px spacing scale plus the fixed chrome heights.
pub mod space {
    pub const XS: f32 = 4.0;
    pub const S: f32 = 8.0;
    pub const M: f32 = 12.0;
    pub const L: f32 = 16.0;
    pub const XL: f32 = 24.0;
    pub const XXL: f32 = 32.0;

    pub const TITLEBAR: f32 = 36.0;
    pub const STATUSBAR: f32 = 28.0;
    pub const TAB: f32 = 36.0;
    pub const ROW: f32 = 28.0;
    pub const INPUT: f32 = 32.0;

    pub const RADIUS_S: u8 = 6;
    pub const RADIUS_M: u8 = 8;
    pub const RADIUS_L: u8 = 12;

    pub const SIDEBAR_WIDTH: f32 = 248.0;
    pub const AGENT_WIDTH: f32 = 440.0;
}

pub fn syntax_color(theme: &Theme, tok: crate::highlight::Tok) -> Color32 {
    use crate::highlight::Tok;
    match tok {
        Tok::Plain => theme.text,
        Tok::Keyword => theme.syn_kw,
        Tok::Type => theme.syn_type,
        Tok::Func => theme.syn_func,
        Tok::Str => theme.syn_str,
        Tok::Num => theme.syn_num,
        Tok::Comment => theme.syn_comment,
        Tok::Macro => theme.syn_macro,
        Tok::Attr => theme.syn_attr,
        Tok::Punct => theme.syn_punct,
        Tok::Prop => theme.syn_prop,
        Tok::Heading => theme.syn_heading,
        Tok::Link => theme.syn_link,
    }
}

pub fn ui_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

/// Inter Medium — used for titles, buttons and section labels.
pub fn ui_medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("Inter Medium".into()))
}

pub fn mono_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

/// One editor monospace choice the Font Family setting can pick.
pub struct MonoFontOption {
    pub key: &'static str,
    pub label: &'static str,
    /// Font files probed on disk; `system` is handled by [`system_mono_paths`].
    pub candidates: &'static [&'static str],
}

/// Curated editor fonts. Only the ones installed on this machine are offered,
/// plus "System default", which auto-picks the best available monospace.
pub const MONO_FONTS: &[MonoFontOption] = &[
    MonoFontOption {
        key: "system",
        label: "System default",
        candidates: &[],
    },
    MonoFontOption {
        key: "cascadia-code",
        label: "Cascadia Code",
        candidates: &[
            "C:/Windows/Fonts/CascadiaCode.ttf",
            "C:/Windows/Fonts/CascadiaMono.ttf",
        ],
    },
    MonoFontOption {
        key: "consolas",
        label: "Consolas",
        candidates: &["C:/Windows/Fonts/consola.ttf"],
    },
    MonoFontOption {
        key: "courier-new",
        label: "Courier New",
        candidates: &[
            "C:/Windows/Fonts/cour.ttf",
            "/System/Library/Fonts/Courier.ttc",
            "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
        ],
    },
    MonoFontOption {
        key: "lucida-console",
        label: "Lucida Console",
        candidates: &["C:/Windows/Fonts/lucon.ttf"],
    },
    MonoFontOption {
        key: "jetbrains-mono",
        label: "JetBrains Mono",
        candidates: &[
            "/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-Regular.ttf",
            "C:/Windows/Fonts/JetBrainsMono-Regular.ttf",
        ],
    },
    MonoFontOption {
        key: "fira-code",
        label: "Fira Code",
        candidates: &["/usr/share/fonts/truetype/fira-code/FiraCode-Regular.ttf"],
    },
    MonoFontOption {
        key: "menlo",
        label: "Menlo",
        candidates: &["/System/Library/Fonts/Menlo.ttc"],
    },
    MonoFontOption {
        key: "dejavu-sans-mono",
        label: "DejaVu Sans Mono",
        candidates: &["/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"],
    },
];

fn system_mono_paths() -> Vec<std::path::PathBuf> {
    let raw: &[&str] = if cfg!(windows) {
        &[
            "C:/Windows/Fonts/CascadiaCode.ttf",
            "C:/Windows/Fonts/CascadiaMono.ttf",
            "C:/Windows/Fonts/consola.ttf",
        ]
    } else if cfg!(target_os = "macos") {
        &["/System/Library/Fonts/Menlo.ttc"]
    } else {
        &[
            "/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        ]
    };
    raw.iter().map(std::path::PathBuf::from).collect()
}

fn font_candidates(key: &str) -> Vec<std::path::PathBuf> {
    if key == "system" {
        return system_mono_paths();
    }
    let mut paths: Vec<std::path::PathBuf> = MONO_FONTS
        .iter()
        .find(|f| f.key == key)
        .map(|f| f.candidates.iter().map(std::path::PathBuf::from).collect())
        .unwrap_or_default();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let dir = std::path::PathBuf::from(local)
            .join("Microsoft")
            .join("Windows")
            .join("Fonts");
        for file in [
            "CascadiaCode.ttf",
            "CascadiaMono.ttf",
            "JetBrainsMono-Regular.ttf",
            "FiraCode-Regular.ttf",
        ] {
            let p = dir.join(file);
            if !paths.contains(&p) {
                paths.push(p);
            }
        }
    }
    paths
}

/// True when `key` names a font installed on this machine (or system default).
pub fn mono_font_installed(key: &str) -> bool {
    key == "system"
        || MONO_FONTS.iter().any(|f| f.key == key)
            && font_candidates(key).iter().any(|p| p.is_file())
}

/// The Font Family choices to offer: system default plus every installed font.
pub fn mono_font_options() -> Vec<(&'static str, &'static str)> {
    MONO_FONTS
        .iter()
        .filter(|f| mono_font_installed(f.key))
        .map(|f| (f.key, f.label))
        .collect()
}

/// Embed Inter (OFL) so every platform renders with OpenCode's typeface.
pub fn install_fonts(ctx: &egui::Context) {
    install_fonts_for(ctx, "system");
}

/// Install the interface fonts with `family` (a [`MONO_FONTS`] key) as the
/// editor monospace face. Unknown or missing keys fall back to the system pick.
pub fn install_fonts_for(ctx: &egui::Context, family: &str) {
    let mut defs = FontDefinitions::default();

    egui_phosphor::add_to_fonts(&mut defs, egui_phosphor::Variant::Regular);

    let regular = include_bytes!("../assets/fonts/Inter-Regular.ttf");
    let medium = include_bytes!("../assets/fonts/Inter-Medium.ttf");
    defs.font_data.insert(
        "inter-regular".to_owned(),
        Arc::new(FontData::from_static(regular)),
    );
    defs.font_data.insert(
        "inter-medium".to_owned(),
        Arc::new(FontData::from_static(medium)),
    );
    defs.families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "inter-regular".to_owned());
    defs.families.insert(
        FontFamily::Name("Inter Medium".into()),
        vec!["inter-medium".to_owned(), "inter-regular".to_owned()],
    );

    let chosen = font_candidates(family)
        .iter()
        .find_map(|p| std::fs::read(p).ok())
        .or_else(|| {
            font_candidates("system")
                .iter()
                .find_map(|p| std::fs::read(p).ok())
        });
    if let Some(bytes) = chosen {
        defs.font_data.insert(
            "oxicode-mono".to_owned(),
            Arc::new(FontData::from_owned(bytes)),
        );
        defs.families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "oxicode-mono".to_owned());
    }

    ctx.set_fonts(defs);
}

/// Width of the app-wide slim scrollbar, in points.
pub const SLIM_SCROLL_WIDTH: f32 = 6.0;

/// The app-wide slim scrollbar: one constant-width handle with rounded ends,
/// a low-contrast gutter, and a handle that only brightens on hover or drag —
/// it never widens, so `floating_width` is pinned to `bar_width`.
pub fn slim_scroll_style() -> egui::style::ScrollStyle {
    let mut scroll = egui::style::ScrollStyle::thin();
    scroll.floating = true;
    scroll.bar_width = SLIM_SCROLL_WIDTH;
    scroll.floating_width = SLIM_SCROLL_WIDTH;
    scroll.floating_allocated_width = SLIM_SCROLL_WIDTH;
    scroll.bar_inner_margin = 2.0;
    scroll.bar_outer_margin = 1.0;
    scroll.handle_min_length = 24.0;
    scroll.foreground_color = true;
    scroll.dormant_background_opacity = 0.45;
    scroll.active_background_opacity = 0.65;
    scroll.interact_background_opacity = 0.85;
    scroll.dormant_handle_opacity = 0.9;
    scroll.active_handle_opacity = 1.0;
    scroll.interact_handle_opacity = 1.0;
    scroll
}

pub fn apply_style(ctx: &egui::Context, mono_size: f32, ui_scale: f32) {
    let t = active();
    let light = is_light();
    let kind = if light {
        egui::Theme::Light
    } else {
        egui::Theme::Dark
    };
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    ctx.set_theme(if light {
        egui::ThemePreference::Light
    } else {
        egui::ThemePreference::Dark
    });
    let mut style = (*ctx.style_of(kind)).clone();
    style.visuals = if light {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };
    let v = &mut style.visuals;
    v.interact_cursor = Some(egui::CursorIcon::PointingHand);
    v.panel_fill = t.panel;
    v.window_fill = t.surface;
    v.extreme_bg_color = t.bg;
    v.faint_bg_color = t.surface;
    v.override_text_color = Some(t.text);
    v.window_stroke = Stroke::new(1.0, t.border_strong);
    v.window_corner_radius = egui::CornerRadius::same(space::RADIUS_L);
    v.menu_corner_radius = egui::CornerRadius::same(space::RADIUS_M);
    v.selection = egui::style::Selection {
        bg_fill: t.selection,
        stroke: Stroke::new(1.0, t.accent),
    };
    v.hyperlink_color = t.syn_link;
    v.warn_fg_color = t.yellow;
    v.error_fg_color = t.red;
    v.window_shadow = egui::epaint::Shadow {
        offset: [0, 16],
        blur: 48,
        spread: 0,
        color: Color32::from_black_alpha(180),
    };
    v.popup_shadow = egui::epaint::Shadow {
        offset: [0, 10],
        blur: 30,
        spread: 0,
        color: Color32::from_black_alpha(160),
    };
    v.widgets.noninteractive.bg_fill = t.panel;
    v.widgets.noninteractive.weak_bg_fill = t.panel;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, t.border);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, t.text);
    v.widgets.inactive.bg_fill = t.surface;
    v.widgets.inactive.weak_bg_fill = t.surface;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, t.border_strong);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, t.text_dim);
    v.widgets.hovered.bg_fill = t.surface_hi;
    v.widgets.hovered.weak_bg_fill = t.surface_hi;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, t.border_strong);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, t.text);
    v.widgets.active.bg_fill = t.surface_hi;
    v.widgets.active.weak_bg_fill = t.surface_hi;
    v.widgets.active.bg_stroke = Stroke::new(1.0, t.accent);
    v.widgets.active.fg_stroke = Stroke::new(1.0, t.text);

    v.widgets.open.bg_fill = t.surface_hi;
    v.widgets.open.weak_bg_fill = t.surface_hi;
    v.widgets.open.fg_stroke = Stroke::new(1.0, t.text);

    style.spacing.item_spacing = egui::vec2(space::S, space::S);
    style.spacing.button_padding = egui::vec2(space::M, 5.0);
    style.spacing.interact_size.y = space::ROW;
    style.spacing.scroll = slim_scroll_style();
    style.spacing.menu_margin = egui::Margin::same(space::S as i8);
    style.spacing.window_margin = egui::Margin::same(space::L as i8);
    style.spacing.indent = space::L;

    style.text_styles = [
        (TextStyle::Heading, ui_medium(17.0)),
        (TextStyle::Body, ui_font(13.0)),
        (TextStyle::Button, ui_font(12.5)),
        (TextStyle::Small, ui_font(11.5)),
        (TextStyle::Monospace, mono_font(mono_size)),
    ]
    .into();

    ctx.set_style_of(kind, style);
    ctx.set_pixels_per_point(ui_scale);
}

/// Blend `color` into `base` at `t` and keep it opaque, for selection fills.
impl Theme {
    /// True for the dark palette, judged from the background luminance.
    pub fn is_dark(&self) -> bool {
        u32::from(self.bg.r()) + u32::from(self.bg.g()) + u32::from(self.bg.b()) < 384
    }

    /// Translucent overlay that reads on either palette: a white wash darkens
    /// nothing, so light mode leans on black instead.
    pub fn wash(&self, alpha: u8) -> Color32 {
        if self.is_dark() {
            Color32::from_white_alpha(alpha)
        } else {
            Color32::from_black_alpha(alpha)
        }
    }
}

pub fn tint_alpha(color: Color32, t: f32, base: Color32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |a: u8, b: u8| (b as f32 + (a as f32 - b as f32) * t).round() as u8;
    Color32::from_rgb(
        mix(color.r(), base.r()),
        mix(color.g(), base.g()),
        mix(color.b(), base.b()),
    )
}

/// Text colour that stays legible on top of `fill` (accents vary in lightness).
pub fn on_accent(fill: Color32) -> Color32 {
    if luminance(fill) > 0.45 {
        Color32::from_rgb(0x0c, 0x0c, 0x0e)
    } else {
        Color32::WHITE
    }
}

fn channel(c: u8) -> f32 {
    let s = c as f32 / 255.0;
    if s <= 0.039_28 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

/// WCAG relative luminance.
pub fn luminance(c: Color32) -> f32 {
    0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
}

/// WCAG contrast ratio between two opaque colors.
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(c: Color32) -> String {
        format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
    }

    #[test]
    fn surfaces_match_opencode_dark() {
        assert_eq!(hex(DARK.bg), "#0c0c0e");
        assert_eq!(hex(DARK.surface), "#161618");
        assert_eq!(hex(DARK.surface_hi), "#1c1c1f");
        assert_eq!(hex(DARK.text), "#ffffff");
        assert_eq!(hex(DARK.text_dim), "#c7c7cc");
        assert_eq!(hex(DARK.text_faint), "#a1a1a6");
        assert_eq!(hex(DARK.text_disabled), "#68686f");
        assert_eq!(hex(DARK.accent), "#007aff");
        assert_eq!(hex(DARK.border), "#2c2c2e");
        assert_eq!(hex(DARK.border_strong), "#38383a");
        assert_eq!(hex(DARK.green), "#30d158");
        assert_eq!(hex(DARK.yellow), "#ff9f0a");
        assert_eq!(hex(DARK.red), "#ff453a");
    }

    #[test]
    fn syntax_matches_opencode_theme() {
        assert_eq!(hex(DARK.syn_kw), "#9d7cd8");
        assert_eq!(hex(DARK.syn_func), "#fab283");
        assert_eq!(hex(DARK.syn_str), "#7fd88f");
        assert_eq!(hex(DARK.syn_num), "#f5a742");
        assert_eq!(hex(DARK.syn_type), "#e5c07b");
        assert_eq!(hex(DARK.syn_comment), "#808080");
        assert_eq!(hex(DARK.syn_prop), "#56b6c2");
        assert_eq!(hex(DARK.syn_macro), "#e06c75");
        assert_eq!(hex(DARK.syn_heading), "#9d7cd8");
        assert_eq!(hex(DARK.syn_link), "#fab283");
    }

    #[test]
    fn light_palette_keeps_text_legible() {
        assert_eq!(hex(LIGHT.bg), "#ffffff");
        assert_eq!(hex(LIGHT.text), "#1f1f23");
        for (name, fg) in [
            ("text", LIGHT.text),
            ("text_dim", LIGHT.text_dim),
            ("text_faint", LIGHT.text_faint),
            ("accent_text", LIGHT.accent_text),
        ] {
            for bg in [LIGHT.bg, LIGHT.surface, LIGHT.surface_hi] {
                let ratio = contrast(fg, bg);
                assert!(ratio >= 4.5, "{name} on {bg:?} only reaches {ratio:.2}:1");
            }
        }
    }

    #[test]
    fn text_contrast_is_readable() {
        for (name, fg) in [
            ("text", DARK.text),
            ("text_dim", DARK.text_dim),
            ("text_faint", DARK.text_faint),
            ("accent_text", DARK.accent_text),
        ] {
            for bg in [DARK.bg, DARK.surface, DARK.surface_hi] {
                let ratio = contrast(fg, bg);
                assert!(ratio >= 4.5, "{name} on {bg:?} only reaches {ratio:.2}:1");
            }
        }
    }

    #[test]
    fn syntax_colors_stay_legible_on_the_editor() {
        for (name, color) in [
            ("keyword", DARK.syn_kw),
            ("function", DARK.syn_func),
            ("string", DARK.syn_str),
            ("number", DARK.syn_num),
            ("type", DARK.syn_type),
            ("comment", DARK.syn_comment),
            ("macro", DARK.syn_macro),
            ("prop", DARK.syn_prop),
        ] {
            let ratio = contrast(color, DARK.bg);
            assert!(ratio >= 3.0, "{name} is too dim ({ratio:.2}:1)");
        }
    }

    #[test]
    fn spacing_scale_is_multiples_of_four() {
        for value in [
            space::XS,
            space::S,
            space::M,
            space::L,
            space::XL,
            space::XXL,
            space::TITLEBAR,
            space::STATUSBAR,
            space::TAB,
            space::ROW,
            space::INPUT,
        ] {
            assert_eq!(value % 4.0, 0.0, "{value} is off the 4px grid");
        }
    }

    #[test]
    fn selection_is_visible_against_the_editor() {
        assert_ne!(DARK.selection, DARK.bg);
        assert!(contrast(DARK.selection, DARK.bg) > 1.2);
    }
}
