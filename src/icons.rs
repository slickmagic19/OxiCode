//! One icon source for the whole app: Phosphor (regular).
//!
//! Every icon goes through [`Icon`] and one of the fixed [`XS`]..[`XL`] sizes,
//! so glyph weight, baseline and optical size stay consistent everywhere.

use egui::{Color32, FontFamily, FontId, Painter, Rect, Response, RichText, Sense, Ui, Vec2};

pub use egui_phosphor::regular as ph;

/// Optical sizes. Use these instead of ad-hoc numbers.
pub const XS: f32 = 12.0;
pub const SM: f32 = 14.0;
pub const MD: f32 = 16.0;
pub const LG: f32 = 18.0;
pub const XL: f32 = 20.0;

/// Standard click targets for icon-only controls.
pub const BTN_SM: f32 = 24.0;
pub const BTN_MD: f32 = 28.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    ArrowDown,
    ArrowUp,
    Attach,
    Chat,
    Check,
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    ChevronUp,
    Clock,
    Close,
    Code,
    Copy,
    Cpu,
    Download,
    File,
    Folder,
    FolderOpen,
    Layers,
    Minus,
    More,
    PanelLeft,
    PanelRight,
    Play,
    Plus,
    Refresh,
    Robot,
    Save,
    Search,
    Send,
    SignIn,
    SignOut,
    Sliders,
    Sparkle,
    Stop,
    Terminal,
    Text,
    Trash,
    Undo,
    Warning,
    ThumbUp,
    ThumbDown,
    Shield,
    History,
    Pencil,
    Compass,
    Prompt,
    External,
    Palette,
    Files,
    GitBranch,
    FilePlus,
    FolderPlus,
    Collapse,
    Chart,
    Bell,
    Info,
    User,
    // File-type glyphs. Semantic names; the glyph comes from Phosphor regular.
    FileRs,
    FileC,
    FileCpp,
    FileCSharp,
    FileJava,
    FileKotlin,
    FileScala,
    FileGroovy,
    FileGo,
    FileJs,
    FileJsx,
    FileTs,
    FileTsx,
    FilePy,
    FileRuby,
    FilePhp,
    FileHtml,
    FileVue,
    FileCss,
    FileXml,
    FileJson,
    FileYaml,
    FileToml,
    FileIni,
    FileMd,
    FileSql,
    FileCsv,
    FileImage,
    FileSvg,
    FileAudio,
    FileVideo,
    FileArchive,
    FileZip,
    FilePdf,
    FileDoc,
    FileSheet,
    FileSlides,
    FileText,
    FileCode,
    FileDiff,
    FileLock,
    FileKey,
    FileGear,
    FileWrench,
    FileHammer,
    FileContainer,
    FileShell,
    FilePowerShell,
    FileBatch,
    FileDatabase,
    FileNotebook,
    FileFont,
    FileBook,
    FileCertificate,
    FileMath,
    FileFlask,
    FileCube,
    FileFunction,
}

impl Icon {
    pub fn glyph(self) -> &'static str {
        match self {
            Self::ArrowDown => ph::ARROW_DOWN,
            Self::ArrowUp => ph::ARROW_UP,
            Self::Attach => ph::PAPERCLIP,
            Self::Chat => ph::CHAT_CIRCLE,
            Self::Check => ph::CHECK,
            Self::ChevronDown => ph::CARET_DOWN,
            Self::ChevronLeft => ph::CARET_LEFT,
            Self::ChevronRight => ph::CARET_RIGHT,
            Self::ChevronUp => ph::CARET_UP,
            Self::Clock => ph::CLOCK,
            Self::Close => ph::X,
            Self::Code => ph::CODE,
            Self::Copy => ph::COPY,
            Self::Cpu => ph::CPU,
            Self::Download => ph::DOWNLOAD_SIMPLE,
            Self::File => ph::FILE,
            Self::Folder => ph::FOLDER_SIMPLE,
            Self::FolderOpen => ph::FOLDER_OPEN,
            Self::Layers => ph::STACK,
            Self::Minus => ph::MINUS,
            Self::More => ph::DOTS_THREE,
            Self::PanelLeft => ph::SIDEBAR_SIMPLE,
            Self::Play => ph::PLAY,
            Self::PanelRight => ph::SIDEBAR,
            Self::Plus => ph::PLUS,
            Self::Refresh => ph::ARROW_CLOCKWISE,
            Self::Robot => ph::ROBOT,
            Self::Save => ph::FLOPPY_DISK,
            Self::Search => ph::MAGNIFYING_GLASS,
            Self::Send => ph::PAPER_PLANE_RIGHT,
            Self::SignIn => ph::SIGN_IN,
            Self::SignOut => ph::SIGN_OUT,
            Self::Sliders => ph::SLIDERS_HORIZONTAL,
            Self::Sparkle => ph::SPARKLE,
            Self::Stop => ph::STOP,
            Self::Terminal => ph::TERMINAL_WINDOW,
            Self::Text => ph::TEXT_T,
            Self::Trash => ph::TRASH,
            Self::Undo => ph::ARROW_COUNTER_CLOCKWISE,
            Self::Warning => ph::WARNING,
            Self::ThumbUp => ph::THUMBS_UP,
            Self::ThumbDown => ph::THUMBS_DOWN,
            Self::Shield => ph::SHIELD_CHECK,
            Self::History => ph::CLOCK_COUNTER_CLOCKWISE,
            Self::Pencil => ph::PENCIL_SIMPLE,
            Self::Compass => ph::COMPASS,
            Self::Prompt => ph::TERMINAL,
            Self::External => ph::ARROW_SQUARE_OUT,
            Self::Palette => ph::PALETTE,
            Self::Files => ph::FILES,
            Self::GitBranch => ph::GIT_BRANCH,
            Self::FilePlus => ph::FILE_PLUS,
            Self::FolderPlus => ph::FOLDER_PLUS,
            Self::Collapse => ph::CARET_DOUBLE_UP,
            Self::Chart => ph::CHART_BAR,
            Self::Bell => ph::BELL,
            Self::Info => ph::INFO,
            Self::User => ph::USER,
            Self::FileRs => ph::FILE_RS,
            Self::FileC => ph::FILE_C,
            Self::FileCpp => ph::FILE_CPP,
            Self::FileCSharp => ph::FILE_C_SHARP,
            Self::FileJava => ph::COFFEE,
            Self::FileKotlin => ph::CODE_BLOCK,
            Self::FileScala => ph::CODE_SIMPLE,
            Self::FileGroovy => ph::CODE_SIMPLE,
            Self::FileGo => ph::FILE_CODE,
            Self::FileJs => ph::FILE_JS,
            Self::FileJsx => ph::FILE_JSX,
            Self::FileTs => ph::FILE_TS,
            Self::FileTsx => ph::FILE_TSX,
            Self::FilePy => ph::FILE_PY,
            Self::FileRuby => ph::DIAMOND,
            Self::FilePhp => ph::CODE,
            Self::FileHtml => ph::FILE_HTML,
            Self::FileVue => ph::FILE_VUE,
            Self::FileCss => ph::FILE_CSS,
            Self::FileXml => ph::BRACKETS_ANGLE,
            Self::FileJson => ph::BRACKETS_CURLY,
            Self::FileYaml => ph::LIST_BULLETS,
            Self::FileToml => ph::SLIDERS_HORIZONTAL,
            Self::FileIni => ph::FILE_INI,
            Self::FileMd => ph::FILE_MD,
            Self::FileSql => ph::FILE_SQL,
            Self::FileCsv => ph::FILE_CSV,
            Self::FileImage => ph::FILE_IMAGE,
            Self::FileSvg => ph::FILE_SVG,
            Self::FileAudio => ph::FILE_AUDIO,
            Self::FileVideo => ph::FILE_VIDEO,
            Self::FileArchive => ph::FILE_ARCHIVE,
            Self::FileZip => ph::FILE_ZIP,
            Self::FilePdf => ph::FILE_PDF,
            Self::FileDoc => ph::FILE_DOC,
            Self::FileSheet => ph::FILE_XLS,
            Self::FileSlides => ph::FILE_PPT,
            Self::FileText => ph::FILE_TEXT,
            Self::FileCode => ph::FILE_CODE,
            Self::FileDiff => ph::GIT_DIFF,
            Self::FileLock => ph::LOCK_SIMPLE,
            Self::FileKey => ph::KEY,
            Self::FileGear => ph::GEAR,
            Self::FileWrench => ph::WRENCH,
            Self::FileHammer => ph::HAMMER,
            Self::FileContainer => ph::SHIPPING_CONTAINER,
            Self::FileShell => ph::TERMINAL_WINDOW,
            Self::FilePowerShell => ph::TERMINAL,
            Self::FileBatch => ph::COMMAND,
            Self::FileDatabase => ph::DATABASE,
            Self::FileNotebook => ph::NOTEBOOK,
            Self::FileFont => ph::TEXT_AA,
            Self::FileBook => ph::BOOK_OPEN,
            Self::FileCertificate => ph::CERTIFICATE,
            Self::FileMath => ph::MATH_OPERATIONS,
            Self::FileFlask => ph::FLASK,
            Self::FileCube => ph::CUBE,
            Self::FileFunction => ph::FUNCTION,
        }
    }
}

fn family() -> FontFamily {
    FontFamily::Name("phosphor".into())
}

/// Edit-ready label carrying an icon at one of the fixed optical sizes.
pub fn rich(icon: Icon, size: f32, color: Color32) -> RichText {
    RichText::new(icon.glyph())
        .font(FontId::new(size, family()))
        .color(color)
}

/// Paint an icon centered in `rect`.
pub fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32, _weight: f32) {
    let galley = painter.layout_no_wrap(
        icon.glyph().to_owned(),
        FontId::new(rect.height().min(rect.width()), family()),
        color,
    );
    // Centre the glyph's ink, not its line box: an icon glyph has no
    // descender, so centring the box left every icon in the app a couple of
    // pixels high next to the text it sits beside.
    let pos = crate::design::ink_centered_pos(&galley, rect.center());
    painter.galley(pos, galley, color);
}

/// Allocate a fixed-size icon widget (for inline rows).
pub fn show(ui: &mut Ui, icon: Icon, size: f32, color: Color32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint(ui.painter(), rect, icon, color, 1.0);
    resp
}

/// Clickable icon with a standard hit target and hover surface.
pub fn button(ui: &mut Ui, icon: Icon, target: f32, tip: &str, color: Color32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(target), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(
            rect,
            egui::CornerRadius::same(crate::theme::space::RADIUS_S),
            Color32::from_white_alpha(9),
        );
    }
    let glyph_size = (target * 0.58).clamp(XS, LG);
    let size = Vec2::splat(glyph_size);
    paint(
        ui.painter(),
        Rect::from_center_size(rect.center(), size),
        icon,
        if resp.hovered() {
            Color32::WHITE
        } else {
            color
        },
        1.0,
    );
    if tip.is_empty() {
        resp
    } else {
        resp.on_hover_text(RichText::new(tip).size(11.0).color(color))
    }
}

/// OxiCode brand mark: dark tile, white ring, one brand-blue segment.
pub fn logo(painter: &Painter, rect: Rect, glyph: Color32) {
    crate::brand::draw(painter, rect, glyph);
}
