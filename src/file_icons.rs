//! File-type icons: one Phosphor regular glyph and one brand color per file
//! type and language. Every surface that lists files asks this module, so the
//! explorer, open editors, search results, tab strip and git view agree.

use std::path::Path;

use egui::Color32;

use crate::icons::Icon;
use crate::theme::Theme;

/// Neutral token for files with no known type. Readable on both themes.
pub const NEUTRAL: Color32 = Color32::from_rgb(0x75, 0x75, 0x7c);

// Every family color sits at ~0.18 relative luminance so it clears WCAG 3:1
// against both `DARK` and `LIGHT` backgrounds (and their raised surfaces).
const RUST: Color32 = Color32::from_rgb(0xd4, 0x43, 0x18);
const JAVASCRIPT: Color32 = Color32::from_rgb(0x8a, 0x75, 0x0b);
const TYPESCRIPT: Color32 = Color32::from_rgb(0x1e, 0x72, 0xe6);
const PYTHON: Color32 = Color32::from_rgb(0x25, 0x7f, 0x9c);
const GO: Color32 = Color32::from_rgb(0x15, 0x83, 0x7a);
const C_LANG: Color32 = Color32::from_rgb(0x54, 0x79, 0x9d);
const CPP: Color32 = Color32::from_rgb(0x58, 0x6a, 0xe4);
const CSHARP: Color32 = Color32::from_rgb(0x9c, 0x50, 0xde);
const JAVA: Color32 = Color32::from_rgb(0xb3, 0x60, 0x0e);
const KOTLIN: Color32 = Color32::from_rgb(0x85, 0x5b, 0xe4);
const SCALA: Color32 = Color32::from_rgb(0xd9, 0x37, 0x52);
const GROOVY: Color32 = Color32::from_rgb(0x47, 0x7c, 0x93);
const RUBY: Color32 = Color32::from_rgb(0xdd, 0x2c, 0x61);
const PHP: Color32 = Color32::from_rgb(0x70, 0x68, 0xd3);
const HTML: Color32 = Color32::from_rgb(0xde, 0x35, 0x1b);
const VUE: Color32 = Color32::from_rgb(0x20, 0x86, 0x53);
const CSS: Color32 = Color32::from_rgb(0x27, 0x7b, 0xb6);
const SCSS: Color32 = Color32::from_rgb(0xcb, 0x3b, 0x96);
const JSON: Color32 = Color32::from_rgb(0x97, 0x6f, 0x13);
const YAML: Color32 = Color32::from_rgb(0xae, 0x4b, 0xc6);
const TOML: Color32 = Color32::from_rgb(0x7e, 0x65, 0xc9);
const MARKDOWN: Color32 = Color32::from_rgb(0x5a, 0x77, 0xa0);
const XML: Color32 = Color32::from_rgb(0xb2, 0x60, 0x2f);
const SQL: Color32 = Color32::from_rgb(0x92, 0x71, 0x2e);
const SHELL: Color32 = Color32::from_rgb(0x24, 0x88, 0x35);
const POWERSHELL: Color32 = Color32::from_rgb(0x2c, 0x7a, 0xbd);
const BATCH: Color32 = Color32::from_rgb(0x4d, 0x80, 0x6e);
const DOCKER: Color32 = Color32::from_rgb(0x1c, 0x7e, 0xae);
const GIT: Color32 = Color32::from_rgb(0xdb, 0x39, 0x18);
const MAKE: Color32 = Color32::from_rgb(0x77, 0x7b, 0x1a);
const CMAKE: Color32 = Color32::from_rgb(0x33, 0x80, 0x93);
const CONFIG: Color32 = Color32::from_rgb(0x86, 0x74, 0x40);
const LOCK: Color32 = Color32::from_rgb(0x65, 0x76, 0x9c);
const IMAGE: Color32 = Color32::from_rgb(0x23, 0x84, 0x70);
const SVG: Color32 = Color32::from_rgb(0xa3, 0x69, 0x1d);
const AUDIO: Color32 = Color32::from_rgb(0xc8, 0x43, 0x86);
const VIDEO: Color32 = Color32::from_rgb(0xb0, 0x44, 0xd3);
const ARCHIVE: Color32 = Color32::from_rgb(0x9d, 0x6b, 0x40);
const PDF: Color32 = Color32::from_rgb(0xdd, 0x34, 0x2b);
const DOC: Color32 = Color32::from_rgb(0x3e, 0x78, 0xb9);
const SHEET: Color32 = Color32::from_rgb(0x27, 0x87, 0x47);
const SLIDES: Color32 = Color32::from_rgb(0xc2, 0x54, 0x25);
const FONT: Color32 = Color32::from_rgb(0x87, 0x74, 0x4c);
const DATABASE: Color32 = Color32::from_rgb(0x8e, 0x60, 0xc2);
const NOTEBOOK: Color32 = Color32::from_rgb(0xa3, 0x69, 0x26);
const PLAIN: Color32 = Color32::from_rgb(0x69, 0x76, 0x90);
const KEY: Color32 = Color32::from_rgb(0x7f, 0x77, 0x2a);
const ENV: Color32 = Color32::from_rgb(0x68, 0x7e, 0x25);
const LICENSE: Color32 = Color32::from_rgb(0x87, 0x75, 0x37);
const DIFF: Color32 = Color32::from_rgb(0x3f, 0x84, 0x56);
const LOG: Color32 = Color32::from_rgb(0x63, 0x78, 0x8e);
const TERRAFORM: Color32 = Color32::from_rgb(0x98, 0x5a, 0xc5);
const OTHER: Color32 = Color32::from_rgb(0x3b, 0x83, 0x6b);
const SWIFT: Color32 = Color32::from_rgb(0xb8, 0x5c, 0x1a);
const LUA: Color32 = Color32::from_rgb(0x58, 0x6f, 0xce);
const SVELTE: Color32 = Color32::from_rgb(0xdc, 0x35, 0x2a);
const NIX: Color32 = Color32::from_rgb(0x28, 0x82, 0x8a);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileIcon {
    pub icon: Icon,
    pub color: Color32,
}

impl FileIcon {
    const fn new(icon: Icon, color: Color32) -> Self {
        Self { icon, color }
    }
}

const RUST_FILE: FileIcon = FileIcon::new(Icon::FileRs, RUST);
const JS_FILE: FileIcon = FileIcon::new(Icon::FileJs, JAVASCRIPT);
const JSX_FILE: FileIcon = FileIcon::new(Icon::FileJsx, JAVASCRIPT);
const TS_FILE: FileIcon = FileIcon::new(Icon::FileTs, TYPESCRIPT);
const TSX_FILE: FileIcon = FileIcon::new(Icon::FileTsx, TYPESCRIPT);
const PYTHON_FILE: FileIcon = FileIcon::new(Icon::FilePy, PYTHON);
const GO_FILE: FileIcon = FileIcon::new(Icon::FileGo, GO);
const C_FILE: FileIcon = FileIcon::new(Icon::FileC, C_LANG);
const CPP_FILE: FileIcon = FileIcon::new(Icon::FileCpp, CPP);
const CSHARP_FILE: FileIcon = FileIcon::new(Icon::FileCSharp, CSHARP);
const JAVA_FILE: FileIcon = FileIcon::new(Icon::FileJava, JAVA);
const KOTLIN_FILE: FileIcon = FileIcon::new(Icon::FileKotlin, KOTLIN);
const SCALA_FILE: FileIcon = FileIcon::new(Icon::FileScala, SCALA);
const GROOVY_FILE: FileIcon = FileIcon::new(Icon::FileGroovy, GROOVY);
const RUBY_FILE: FileIcon = FileIcon::new(Icon::FileRuby, RUBY);
const PHP_FILE: FileIcon = FileIcon::new(Icon::FilePhp, PHP);
const HTML_FILE: FileIcon = FileIcon::new(Icon::FileHtml, HTML);
const VUE_FILE: FileIcon = FileIcon::new(Icon::FileVue, VUE);
const CSS_FILE: FileIcon = FileIcon::new(Icon::FileCss, CSS);
const SCSS_FILE: FileIcon = FileIcon::new(Icon::FileCss, SCSS);
const JSON_FILE: FileIcon = FileIcon::new(Icon::FileJson, JSON);
const YAML_FILE: FileIcon = FileIcon::new(Icon::FileYaml, YAML);
const TOML_FILE: FileIcon = FileIcon::new(Icon::FileToml, TOML);
const MARKDOWN_FILE: FileIcon = FileIcon::new(Icon::FileMd, MARKDOWN);
const XML_FILE: FileIcon = FileIcon::new(Icon::FileXml, XML);
const SQL_FILE: FileIcon = FileIcon::new(Icon::FileSql, SQL);
const SHELL_FILE: FileIcon = FileIcon::new(Icon::FileShell, SHELL);
const POWERSHELL_FILE: FileIcon = FileIcon::new(Icon::FilePowerShell, POWERSHELL);
const BATCH_FILE: FileIcon = FileIcon::new(Icon::FileBatch, BATCH);
const DOCKER_FILE: FileIcon = FileIcon::new(Icon::FileContainer, DOCKER);
const GIT_FILE: FileIcon = FileIcon::new(Icon::GitBranch, GIT);
const MAKE_FILE: FileIcon = FileIcon::new(Icon::FileHammer, MAKE);
const CMAKE_FILE: FileIcon = FileIcon::new(Icon::FileWrench, CMAKE);
const CONFIG_FILE: FileIcon = FileIcon::new(Icon::FileGear, CONFIG);
const INI_FILE: FileIcon = FileIcon::new(Icon::FileIni, CONFIG);
const LOCK_FILE: FileIcon = FileIcon::new(Icon::FileLock, LOCK);
const IMAGE_FILE: FileIcon = FileIcon::new(Icon::FileImage, IMAGE);
const SVG_FILE: FileIcon = FileIcon::new(Icon::FileSvg, SVG);
const AUDIO_FILE: FileIcon = FileIcon::new(Icon::FileAudio, AUDIO);
const VIDEO_FILE: FileIcon = FileIcon::new(Icon::FileVideo, VIDEO);
const ARCHIVE_FILE: FileIcon = FileIcon::new(Icon::FileArchive, ARCHIVE);
const ZIP_FILE: FileIcon = FileIcon::new(Icon::FileZip, ARCHIVE);
const PDF_FILE: FileIcon = FileIcon::new(Icon::FilePdf, PDF);
const DOC_FILE: FileIcon = FileIcon::new(Icon::FileDoc, DOC);
const SHEET_FILE: FileIcon = FileIcon::new(Icon::FileSheet, SHEET);
const SLIDES_FILE: FileIcon = FileIcon::new(Icon::FileSlides, SLIDES);
const FONT_FILE: FileIcon = FileIcon::new(Icon::FileFont, FONT);
const DATABASE_FILE: FileIcon = FileIcon::new(Icon::FileDatabase, DATABASE);
const NOTEBOOK_FILE: FileIcon = FileIcon::new(Icon::FileNotebook, NOTEBOOK);
const PLAIN_FILE: FileIcon = FileIcon::new(Icon::FileText, PLAIN);
const TEXT_FILE: FileIcon = FileIcon::new(Icon::FileText, PLAIN);
const LOG_FILE: FileIcon = FileIcon::new(Icon::FileText, LOG);
const CSV_FILE: FileIcon = FileIcon::new(Icon::FileCsv, SHEET);
const KEY_FILE: FileIcon = FileIcon::new(Icon::FileKey, KEY);
const ENV_FILE: FileIcon = FileIcon::new(Icon::FileKey, ENV);
const LICENSE_FILE: FileIcon = FileIcon::new(Icon::FileCertificate, LICENSE);
const README_FILE: FileIcon = FileIcon::new(Icon::FileBook, MARKDOWN);
const DIFF_FILE: FileIcon = FileIcon::new(Icon::FileDiff, DIFF);
const TERRAFORM_FILE: FileIcon = FileIcon::new(Icon::FileCube, TERRAFORM);
const MATH_FILE: FileIcon = FileIcon::new(Icon::FileMath, OTHER);
const CODE_FILE: FileIcon = FileIcon::new(Icon::FileCode, OTHER);
const FUNCTION_FILE: FileIcon = FileIcon::new(Icon::FileFunction, OTHER);
const SCIENCE_FILE: FileIcon = FileIcon::new(Icon::FileFlask, OTHER);
const SWIFT_FILE: FileIcon = FileIcon::new(Icon::FileCode, SWIFT);
const LUA_FILE: FileIcon = FileIcon::new(Icon::FileCode, LUA);
const SVELTE_FILE: FileIcon = FileIcon::new(Icon::FileHtml, SVELTE);
const NIX_FILE: FileIcon = FileIcon::new(Icon::FileCube, NIX);

/// The neutral fallback for files whose type is unknown.
pub fn fallback() -> FileIcon {
    FileIcon::new(Icon::File, NEUTRAL)
}

/// Icon for a file path: special filenames first, then its extension.
pub fn for_path(path: &Path) -> FileIcon {
    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
        return for_name(name);
    }
    for_name(&path.to_string_lossy())
}

/// Icon for a bare filename or a path-like string.
pub fn for_name(name: &str) -> FileIcon {
    let lower = name.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return fallback();
    }
    if let Some(icon) = special_name(&lower) {
        return icon;
    }
    let base = lower
        .rsplit(|c| c == '/' || c == '\\')
        .next()
        .unwrap_or(&lower);
    let ext = base.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    if ext.is_empty() {
        return fallback();
    }
    by_extension(ext).unwrap_or_else(fallback)
}

/// Icon for a language variant, driven only by the public `Lang::label()`.
pub fn for_lang(lang: crate::lang::Lang) -> FileIcon {
    for_label(lang.label())
}

/// Icon for a human-readable language label, case-insensitively. Unknown
/// labels use a small alias pass before falling back to the neutral file.
pub fn for_label(label: &str) -> FileIcon {
    let lower = label.trim().to_ascii_lowercase();
    if let Some(icon) = label_exact(&lower) {
        return icon;
    }
    for_label_alias(&lower).unwrap_or_else(fallback)
}

fn label_exact(lower: &str) -> Option<FileIcon> {
    Some(match lower {
        "rust" => RUST_FILE,
        "javascript" | "js" => JS_FILE,
        "javascript (jsx)" | "jsx" => JSX_FILE,
        "typescript" | "ts" => TS_FILE,
        "typescript (tsx)" | "tsx" => TSX_FILE,
        "json" | "jsonc" | "json5" => JSON_FILE,
        "python" | "py" => PYTHON_FILE,
        "go" | "golang" => GO_FILE,
        "c" => C_FILE,
        "c++" | "cpp" | "cxx" => CPP_FILE,
        "c#" | "csharp" | "c sharp" => CSHARP_FILE,
        "java" => JAVA_FILE,
        "kotlin" => KOTLIN_FILE,
        "scala" => SCALA_FILE,
        "groovy" => GROOVY_FILE,
        "shell" | "bash" | "sh" | "zsh" | "fish" => SHELL_FILE,
        "powershell" => POWERSHELL_FILE,
        "batch" | "cmd" => BATCH_FILE,
        "toml" => TOML_FILE,
        "yaml" | "yml" => YAML_FILE,
        "html" => HTML_FILE,
        "vue" => VUE_FILE,
        "css" => CSS_FILE,
        "scss" | "sass" => SCSS_FILE,
        "less" | "stylus" => CSS_FILE,
        "markdown" | "mdx" | "md" => MARKDOWN_FILE,
        "restructuredtext" | "rst" | "org" | "asciidoc" | "adoc" => MARKDOWN_FILE,
        "plain" | "plain text" | "text" => PLAIN_FILE,
        "xml" => XML_FILE,
        "svg" => SVG_FILE,
        "latex" | "tex" | "typst" => MATH_FILE,
        "ini" | "nginx" => INI_FILE,
        "properties" | "crontab" => CONFIG_FILE,
        "sql" => SQL_FILE,
        "dockerfile" | "docker" => DOCKER_FILE,
        "makefile" | "make" => MAKE_FILE,
        "cmake" => CMAKE_FILE,
        "git ignore" | "git config" | "git attributes" | "git" => GIT_FILE,
        "diff" | "patch" => DIFF_FILE,
        "csv" => CSV_FILE,
        "dotenv" => ENV_FILE,
        "ruby" | "erb" => RUBY_FILE,
        "php" | "blade" => PHP_FILE,
        "objective-c" | "objectivec" => C_FILE,
        "lua" => LUA_FILE,
        "swift" => SWIFT_FILE,
        "svelte" => SVELTE_FILE,
        "nix" => NIX_FILE,
        "perl" | "dart" | "vb.net" | "vb" | "zig" | "nim" | "crystal" | "solidity" | "awk"
        | "coffeescript" | "d" | "gdscript" | "glsl" | "jq" | "jsonnet" | "odin" | "qml"
        | "vim script" | "wgsl" => CODE_FILE,
        "v" | "verilog" | "systemverilog" | "haskell" | "ocaml" | "erlang" | "elixir"
        | "clojure" | "lisp" | "scheme" | "racket" | "f#" | "cobol" | "pascal" | "delphi"
        | "assembly" | "vhdl" | "protocol buffers" | "graphql" | "thrift" | "ada" | "elm"
        | "puppet" | "purescript" => FUNCTION_FILE,
        "julia" | "r" | "matlab" | "fortran" | "fortran (fixed form)" => SCIENCE_FILE,
        "terraform" | "terraform hcl" | "hcl" => TERRAFORM_FILE,
        "astro" | "handlebars" | "jinja" | "twig" | "razor" => HTML_FILE,
        _ => return None,
    })
}

/// Handles labels added after this table was written, using case-insensitive
/// substring matching so new variants degrade to the right family instead of
/// the generic file glyph.
fn for_label_alias(label: &str) -> Option<FileIcon> {
    let contains = |needle: &str| label.contains(needle);
    if contains("typescript") {
        return Some(TS_FILE);
    }
    if contains("javascript") {
        return Some(JS_FILE);
    }
    if contains("json") {
        return Some(JSON_FILE);
    }
    if contains("python") {
        return Some(PYTHON_FILE);
    }
    if contains("c++") || contains("cpp") {
        return Some(CPP_FILE);
    }
    if contains("c#") || contains("csharp") {
        return Some(CSHARP_FILE);
    }
    if contains("objective") {
        return Some(C_FILE);
    }
    if contains("kotlin") {
        return Some(KOTLIN_FILE);
    }
    if contains("scala") {
        return Some(SCALA_FILE);
    }
    if contains("groovy") {
        return Some(GROOVY_FILE);
    }
    if contains("java") {
        return Some(JAVA_FILE);
    }
    if label == "go" || contains("golang") {
        return Some(GO_FILE);
    }
    if contains("ruby") {
        return Some(RUBY_FILE);
    }
    if contains("php") {
        return Some(PHP_FILE);
    }
    if contains("html")
        || contains("handlebars")
        || contains("jinja")
        || contains("twig")
        || contains("blade")
        || contains("razor")
        || contains("svelte")
        || contains("astro")
    {
        return Some(HTML_FILE);
    }
    if contains("vue") {
        return Some(VUE_FILE);
    }
    if contains("scss") || contains("sass") || contains("less") || contains("stylus") {
        return Some(SCSS_FILE);
    }
    if contains("css") {
        return Some(CSS_FILE);
    }
    if contains("markdown") || contains("restructured") || contains("asciidoc") {
        return Some(MARKDOWN_FILE);
    }
    if contains("latex") {
        return Some(MATH_FILE);
    }
    if contains("yaml") {
        return Some(YAML_FILE);
    }
    if contains("toml") {
        return Some(TOML_FILE);
    }
    if contains("sql") {
        return Some(SQL_FILE);
    }
    if contains("shell") || contains("bash") || contains("zsh") || contains("fish") {
        return Some(SHELL_FILE);
    }
    if contains("powershell") {
        return Some(POWERSHELL_FILE);
    }
    if contains("batch") {
        return Some(BATCH_FILE);
    }
    if contains("docker") {
        return Some(DOCKER_FILE);
    }
    if contains("cmake") {
        return Some(CMAKE_FILE);
    }
    if contains("make") {
        return Some(MAKE_FILE);
    }
    if contains("xml") {
        return Some(XML_FILE);
    }
    if contains("svg") {
        return Some(SVG_FILE);
    }
    if contains("diff") || contains("patch") {
        return Some(DIFF_FILE);
    }
    if contains("git") {
        return Some(GIT_FILE);
    }
    if contains("csv") {
        return Some(CSV_FILE);
    }
    if contains("proto") || contains("graphql") || contains("thrift") {
        return Some(FUNCTION_FILE);
    }
    if contains("terraform") || contains("hcl") || contains("nix") {
        return Some(TERRAFORM_FILE);
    }
    if contains("ini") {
        return Some(INI_FILE);
    }
    if contains("propert") || contains("config") || contains("cron") {
        return Some(CONFIG_FILE);
    }
    if contains("perl")
        || contains("lua")
        || contains("zig")
        || contains("nim")
        || contains("crystal")
        || contains("solidity")
        || contains("dart")
        || contains("swift")
        || contains("awk")
        || contains("coffee")
        || contains("gdscript")
        || contains("glsl")
        || contains("jsonnet")
        || contains("odin")
        || contains("qml")
        || contains("vim")
        || contains("wgsl")
    {
        return Some(CODE_FILE);
    }
    if contains("haskell")
        || contains("ocaml")
        || contains("erlang")
        || contains("elixir")
        || contains("clojure")
        || contains("lisp")
        || contains("scheme")
        || contains("racket")
        || contains("f#")
        || contains("vb")
        || contains("assembly")
        || contains("verilog")
        || contains("vhdl")
        || contains("pascal")
        || contains("delphi")
        || contains("cobol")
        || contains("ada")
        || contains("elm")
        || contains("puppet")
        || contains("purescript")
        || contains("typst")
    {
        return Some(FUNCTION_FILE);
    }
    if contains("julia") || contains("matlab") || contains("fortran") || label == "r" {
        return Some(SCIENCE_FILE);
    }
    None
}

/// Extension-to-label table mirroring the highlighter's detection, so the icon
/// for `for_path("x.ext")` and `for_lang(detect("x.ext"))` always agree.
const EXT_LABELS: &[(&str, &str)] = &[
    ("rs", "Rust"),
    ("js", "JavaScript"),
    ("mjs", "JavaScript"),
    ("cjs", "JavaScript"),
    ("jsx", "JavaScript (JSX)"),
    ("ts", "TypeScript"),
    ("mts", "TypeScript"),
    ("cts", "TypeScript"),
    ("tsx", "TypeScript (TSX)"),
    ("json", "JSON"),
    ("jsonc", "JSON"),
    ("json5", "JSON"),
    ("ipynb", "JSON"),
    ("geojson", "JSON"),
    ("webmanifest", "JSON"),
    ("py", "Python"),
    ("pyi", "Python"),
    ("pyw", "Python"),
    ("pyx", "Python"),
    ("pxd", "Python"),
    ("pxi", "Python"),
    ("go", "Go"),
    ("c", "C"),
    ("h", "C"),
    ("cc", "C++"),
    ("cpp", "C++"),
    ("cxx", "C++"),
    ("c++", "C++"),
    ("hpp", "C++"),
    ("hh", "C++"),
    ("hxx", "C++"),
    ("h++", "C++"),
    ("ipp", "C++"),
    ("inl", "C++"),
    ("ino", "C++"),
    ("cs", "C#"),
    ("csx", "C#"),
    ("mm", "Objective-C"),
    ("java", "Java"),
    ("kt", "Kotlin"),
    ("kts", "Kotlin"),
    ("scala", "Scala"),
    ("sc", "Scala"),
    ("sbt", "Scala"),
    ("groovy", "Groovy"),
    ("gvy", "Groovy"),
    ("gradle", "Groovy"),
    ("sh", "Shell"),
    ("bash", "Shell"),
    ("zsh", "Shell"),
    ("ash", "Shell"),
    ("ksh", "Shell"),
    ("fish", "Fish"),
    ("toml", "TOML"),
    ("tml", "TOML"),
    ("yml", "YAML"),
    ("yaml", "YAML"),
    ("html", "HTML"),
    ("htm", "HTML"),
    ("xhtml", "HTML"),
    ("shtml", "HTML"),
    ("css", "CSS"),
    ("scss", "SCSS"),
    ("sass", "Sass"),
    ("less", "Less"),
    ("styl", "Stylus"),
    ("stylus", "Stylus"),
    ("md", "Markdown"),
    ("markdown", "Markdown"),
    ("mdown", "Markdown"),
    ("mkd", "Markdown"),
    ("mdx", "Markdown"),
    ("rst", "reStructuredText"),
    ("rest", "reStructuredText"),
    ("tex", "LaTeX"),
    ("ltx", "LaTeX"),
    ("sty", "LaTeX"),
    ("cls", "LaTeX"),
    ("bib", "LaTeX"),
    ("ini", "INI"),
    ("cfg", "INI"),
    ("conf", "INI"),
    ("reg", "INI"),
    ("desktop", "INI"),
    ("editorconfig", "INI"),
    ("properties", "Properties"),
    ("sql", "SQL"),
    ("ddl", "SQL"),
    ("dml", "SQL"),
    ("ps1", "PowerShell"),
    ("psm1", "PowerShell"),
    ("psd1", "PowerShell"),
    ("ps1xml", "PowerShell"),
    ("bat", "Batch"),
    ("cmd", "Batch"),
    ("dockerfile", "Dockerfile"),
    ("mk", "Makefile"),
    ("mak", "Makefile"),
    ("make", "Makefile"),
    ("cmake", "CMake"),
    ("hs", "Haskell"),
    ("lhs", "Haskell"),
    ("ml", "OCaml"),
    ("mli", "OCaml"),
    ("mll", "OCaml"),
    ("mly", "OCaml"),
    ("erl", "Erlang"),
    ("hrl", "Erlang"),
    ("escript", "Erlang"),
    ("ex", "Elixir"),
    ("exs", "Elixir"),
    ("eex", "Elixir"),
    ("heex", "Elixir"),
    ("leex", "Elixir"),
    ("clj", "Clojure"),
    ("cljs", "Clojure"),
    ("cljc", "Clojure"),
    ("edn", "Clojure"),
    ("lisp", "Lisp"),
    ("lsp", "Lisp"),
    ("cl", "Lisp"),
    ("el", "Lisp"),
    ("scm", "Scheme"),
    ("ss", "Scheme"),
    ("sld", "Scheme"),
    ("rkt", "Racket"),
    ("dart", "Dart"),
    ("swift", "Swift"),
    ("fs", "F#"),
    ("fsi", "F#"),
    ("fsx", "F#"),
    ("fsscript", "F#"),
    ("vb", "VB.NET"),
    ("vbs", "VB.NET"),
    ("jl", "Julia"),
    ("r", "R"),
    ("zig", "Zig"),
    ("zon", "Zig"),
    ("nim", "Nim"),
    ("nims", "Nim"),
    ("nimble", "Nim"),
    ("cr", "Crystal"),
    ("sol", "Solidity"),
    ("f", "Fortran (Fixed Form)"),
    ("f77", "Fortran (Fixed Form)"),
    ("for", "Fortran (Fixed Form)"),
    ("fpp", "Fortran (Fixed Form)"),
    ("f90", "Fortran"),
    ("f95", "Fortran"),
    ("f03", "Fortran"),
    ("f08", "Fortran"),
    ("cbl", "COBOL"),
    ("cob", "COBOL"),
    ("cobol", "COBOL"),
    ("cpy", "COBOL"),
    ("ccp", "COBOL"),
    ("scbl", "COBOL"),
    ("pas", "Pascal"),
    ("p", "Pascal"),
    ("dpr", "Delphi"),
    ("dfm", "Delphi"),
    ("dpk", "Delphi"),
    ("dproj", "Delphi"),
    ("asm", "Assembly"),
    ("nasm", "Assembly"),
    ("yasm", "Assembly"),
    ("s", "Assembly"),
    ("verilog", "Verilog"),
    ("vh", "Verilog"),
    ("sv", "SystemVerilog"),
    ("svh", "SystemVerilog"),
    ("vhd", "VHDL"),
    ("vhdl", "VHDL"),
    ("vho", "VHDL"),
    ("vht", "VHDL"),
    ("proto", "Protocol Buffers"),
    ("protodevel", "Protocol Buffers"),
    ("protobuf", "Protocol Buffers"),
    ("graphql", "GraphQL"),
    ("gql", "GraphQL"),
    ("graphqls", "GraphQL"),
    ("thrift", "Thrift"),
    ("tf", "HCL"),
    ("tfvars", "HCL"),
    ("hcl", "HCL"),
    ("nix", "Nix"),
    ("vue", "Vue"),
    ("svelte", "Svelte"),
    ("svlt", "Svelte"),
    ("astro", "Astro"),
    ("hbs", "Handlebars"),
    ("handlebars", "Handlebars"),
    ("mustache", "Handlebars"),
    ("jinja", "Jinja"),
    ("jinja2", "Jinja"),
    ("j2", "Jinja"),
    ("twig", "Twig"),
    ("razor", "Razor"),
    ("cshtml", "Razor"),
    ("diff", "Diff"),
    ("patch", "Diff"),
    ("csv", "CSV"),
    ("tsv", "CSV"),
    ("env", "Dotenv"),
    ("erb", "ERB"),
    ("ru", "Ruby"),
    ("rake", "Ruby"),
    ("gemspec", "Ruby"),
    ("cb", "Ruby"),
    ("ada", "Ada"),
    ("adb", "Ada"),
    ("ads", "Ada"),
    ("awk", "AWK"),
    ("coffee", "CoffeeScript"),
    ("cson", "CoffeeScript"),
    ("d", "D"),
    ("di", "D"),
    ("elm", "Elm"),
    ("gd", "GDScript"),
    ("glsl", "GLSL"),
    ("vert", "GLSL"),
    ("frag", "GLSL"),
    ("geom", "GLSL"),
    ("tesc", "GLSL"),
    ("tese", "GLSL"),
    ("comp", "GLSL"),
    ("vs", "GLSL"),
    ("vsh", "GLSL"),
    ("fsh", "GLSL"),
    ("jq", "jq"),
    ("jsonnet", "Jsonnet"),
    ("libsonnet", "Jsonnet"),
    ("odin", "Odin"),
    ("pp", "Puppet"),
    ("purs", "PureScript"),
    ("qml", "QML"),
    ("typ", "Typst"),
    ("vim", "Vim Script"),
    ("wgsl", "WGSL"),
    ("crontab", "Crontab"),
    ("org", "Org"),
    ("adoc", "AsciiDoc"),
    ("asciidoc", "AsciiDoc"),
    ("rust", "Rust"),
    ("python", "Python"),
    ("javascript", "JavaScript"),
    ("typescript", "TypeScript"),
    ("golang", "Go"),
    ("csharp", "C#"),
    ("c#", "C#"),
    ("cplusplus", "C++"),
    ("objective-c", "Objective-C"),
    ("objectivec", "Objective-C"),
    ("objc", "Objective-C"),
    ("kotlin", "Kotlin"),
    ("kotlinscript", "Kotlin"),
    ("shell", "Shell"),
    ("shellscript", "Shell"),
    ("console", "Shell"),
    ("powershell", "PowerShell"),
    ("ps", "PowerShell"),
    ("batch", "Batch"),
    ("batchfile", "Batch"),
    ("vbnet", "VB.NET"),
    ("visualbasic", "VB.NET"),
    ("fsharp", "F#"),
    ("f#", "F#"),
    ("fortran", "Fortran"),
    ("docker", "Dockerfile"),
    ("makefile", "Makefile"),
    ("terraform", "HCL"),
    ("blade", "Blade"),
    ("gitignore", "Git Ignore"),
    ("gitconfig", "Git Config"),
    ("dotenv", "Dotenv"),
    ("coffeescript", "CoffeeScript"),
    ("gdscript", "GDScript"),
    ("puppet", "Puppet"),
    ("purescript", "PureScript"),
    ("typst", "Typst"),
    ("vimscript", "Vim Script"),
    ("nginx", "Nginx"),
    ("latex", "LaTeX"),
    ("restructuredtext", "reStructuredText"),
    ("xml", "XML"),
    ("svg", "SVG"),
    ("ruby", "Ruby"),
    ("php", "PHP"),
    ("perl", "Perl"),
    ("lua", "Lua"),
    ("haskell", "Haskell"),
    ("ocaml", "OCaml"),
    ("erlang", "Erlang"),
    ("elixir", "Elixir"),
    ("clojure", "Clojure"),
    ("scheme", "Scheme"),
    ("racket", "Racket"),
    ("julia", "Julia"),
    ("matlab", "MATLAB"),
    ("crystal", "Crystal"),
    ("vlang", "V"),
    ("v", "V"),
    ("solidity", "Solidity"),
    ("pascal", "Pascal"),
    ("delphi", "Delphi"),
    ("assembly", "Assembly"),
    ("systemverilog", "SystemVerilog"),
    ("plaintext", "Plain Text"),
    ("text", "Plain Text"),
];

fn ext_label(ext: &str) -> Option<&'static str> {
    EXT_LABELS
        .iter()
        .find(|(e, _)| *e == ext)
        .map(|(_, label)| *label)
}

fn by_extension(ext: &str) -> Option<FileIcon> {
    // Notebooks keep their dedicated glyph even though their payload is JSON.
    if ext == "ipynb" {
        return Some(NOTEBOOK_FILE);
    }
    if let Some(label) = ext_label(ext) {
        return Some(for_label(label));
    }
    extra_extension(ext)
}

/// Extensions the highlighter treats as plain text (media, archives, data,
/// fonts) plus a few aliases beyond the detection table.
fn extra_extension(ext: &str) -> Option<FileIcon> {
    Some(match ext {
        "c" | "h" | "m" => C_FILE,
        "tcc" => CPP_FILE,
        "xsl" | "xslt" | "xsd" | "plist" | "csproj" | "vbproj" | "fsproj" | "props" | "targets"
        | "resx" | "rss" | "atom" | "xaml" | "axaml" => XML_FILE,
        "nomad" => TERRAFORM_FILE,
        "jsp" => JAVA_FILE,
        "pyc" | "pyo" => PYTHON_FILE,
        "rb" | "rbw" => RUBY_FILE,
        "php3" | "php4" | "php5" | "php7" | "php8" | "phtml" | "phps" => PHP_FILE,
        "pl" | "pm" | "pod" => CODE_FILE,
        "lua" => CODE_FILE,
        "shtml" => HTML_FILE,
        "mustache" | "ejs" | "pug" | "jade" | "haml" | "liquid" | "njk" => HTML_FILE,
        "xacro" | "urdf" => XML_FILE,
        "mkd" | "mdown" | "mdwn" => MARKDOWN_FILE,
        "jsonl" | "ndjson" | "avsc" => JSON_FILE,
        "map" => JSON_FILE,
        "prefs" | "rc" | "env" | "dotenv" | "reg" | "m4" | "ac" | "am" => CONFIG_FILE,
        "psql" | "mysql" | "plsql" => SQL_FILE,
        "csh" | "tcsh" | "dash" => SHELL_FILE,
        "btm" => BATCH_FILE,
        "rej" => DIFF_FILE,
        "xls" | "xlsx" | "xlsm" | "xlsb" | "ods" => SHEET_FILE,
        "ppt" | "pptx" | "odp" => SLIDES_FILE,
        "doc" | "docx" | "odt" | "rtf" | "pages" | "ps" => DOC_FILE,
        "pdf" => PDF_FILE,
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "ico" | "tif" | "tiff" | "avif"
        | "heic" | "heif" | "psd" | "ai" | "eps" | "raw" | "cr2" | "nef" => IMAGE_FILE,
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "opus" | "mid" | "midi" | "wma"
        | "aiff" | "aif" => AUDIO_FILE,
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" | "flv" | "m4v" | "mpg" | "mpeg" | "3gp"
        | "ogv" => VIDEO_FILE,
        "zip" => ZIP_FILE,
        "tar" | "gz" | "tgz" | "bz2" | "tbz2" | "xz" | "txz" | "7z" | "rar" | "zst" | "lz4"
        | "lzma" | "jar" | "war" | "ear" | "cab" | "iso" | "dmg" | "deb" | "rpm" | "apk" => {
            ARCHIVE_FILE
        }
        "ttf" | "otf" | "woff" | "woff2" | "eot" | "fon" | "fnt" => FONT_FILE,
        "db" | "sqlite" | "sqlite3" | "mdb" | "accdb" | "dbf" | "parquet" | "realm" | "lmdb" => {
            DATABASE_FILE
        }
        "rmd" | "qmd" => NOTEBOOK_FILE,
        "lock" | "lockb" => LOCK_FILE,
        "log" | "out" | "err" | "trace" => LOG_FILE,
        "txt" | "text" | "nfo" | "srt" | "vtt" | "sub" | "md5" | "sha1" | "sha256" => TEXT_FILE,
        "pem" | "key" | "crt" | "cer" | "p12" | "pfx" | "pub" | "gpg" | "asc" | "sig" | "csr"
        | "jks" => KEY_FILE,
        "mat" => SCIENCE_FILE,
        _ => return None,
    })
}

fn special_name(lower: &str) -> Option<FileIcon> {
    // Path-like input: only look at the final component.
    let base = lower
        .rsplit(|c| c == '/' || c == '\\')
        .next()
        .unwrap_or(lower);
    if base != lower {
        return special_name(base);
    }
    let exact = match lower {
        "cargo.toml" => RUST_FILE,
        "cargo.lock"
        | "go.sum"
        | "go.work.sum"
        | "flake.lock"
        | "poetry.lock"
        | "pipfile.lock"
        | "composer.lock"
        | "gemfile.lock"
        | "package-lock.json"
        | "npm-shrinkwrap.json"
        | "pnpm-lock.yaml"
        | "yarn.lock"
        | "bun.lock"
        | "bun.lockb"
        | "mix.lock"
        | "podfile.lock"
        | "pubspec.lock"
        | "uv.lock"
        | "pdm.lock"
        | "deno.lock"
        | "gopkg.lock" => LOCK_FILE,
        "package.json" => JS_FILE,
        "tsconfig.json" => TS_FILE,
        "jsconfig.json" => JS_FILE,
        "dockerfile" | "containerfile" => DOCKER_FILE,
        "makefile" | "gnumakefile" | "bsdmakefile" | "makefile.am" | "makefile.in" | "justfile" => {
            MAKE_FILE
        }
        "cmakelists.txt" | "cmakecache.txt" => CMAKE_FILE,
        "gemfile" | "rakefile" | "podfile" | "vagrantfile" | "brewfile" | "fastfile"
        | "appfile" | "guardfile" | "config.ru" | "pkgbuild" | "ebuild" => RUBY_FILE,
        "jenkinsfile" => GROOVY_FILE,
        "go.mod" | "go.work" => GO_FILE,
        "pipfile"
        | "pyproject.toml"
        | "requirements.txt"
        | "requirements.in"
        | "requirements-dev.txt"
        | "constraints.txt" => PYTHON_FILE,
        "pom.xml" | "build.gradle" | "settings.gradle" | "gradle.properties" => JAVA_FILE,
        "build.gradle.kts" | "settings.gradle.kts" => KOTLIN_FILE,
        "composer.json" => PHP_FILE,
        "package.swift" => CODE_FILE,
        "deno.json" | "deno.jsonc" => TS_FILE,
        "procfile" | ".npmrc" | ".yarnrc" | ".prettierrc" | ".prettierrc.json"
        | ".prettierrc.yml" | ".eslintrc" | ".eslintrc.json" | ".babelrc" | ".browserslistrc"
        | ".nvmrc" | ".tool-versions" | ".stylelintrc" | ".swcrc" | "vercel.json" => CONFIG_FILE,
        ".editorconfig" | ".pylintrc" | ".coveragerc" | ".flake8" | ".hgrc" | ".gitlint"
        | ".gitpod.yml" => INI_FILE,
        ".gitignore" | ".gitattributes" | ".gitmodules" | ".gitconfig" | ".mailmap"
        | ".hgignore" | ".npmignore" | ".eslintignore" | ".prettierignore" | ".rgignore" => {
            GIT_FILE
        }
        ".dockerignore" => DOCKER_FILE,
        ".bashrc" | ".bash_profile" | ".bash_login" | ".bash_logout" | ".zshrc" | ".zprofile"
        | ".zshenv" | ".profile" | ".kshrc" => SHELL_FILE,
        ".vimrc" | ".gvimrc" | "_vimrc" | "_gvimrc" | ".exrc" | ".nvimrc" => CODE_FILE,
        "license" | "licence" | "license.md" | "license.txt" | "licence.md" | "copying"
        | "copying.txt" | "unlicense" => LICENSE_FILE,
        "readme" | "changelog" | "contributing" | "authors" => README_FILE,
        "readme.md" | "readme.markdown" | "readme.txt" | "readme.rst" | "readme.org"
        | "changelog.md" | "changes.md" | "history.md" | "contributing.md"
        | "code_of_conduct.md" | "security.md" | "authors.md" => MARKDOWN_FILE,
        "crontab" => CONFIG_FILE,
        "env" => ENV_FILE,
        "nginx.conf" | "httpd.conf" | "apache2.conf" | "mime.types" | "fastcgi_params"
        | "scgi_params" | "uwsgi_params" => INI_FILE,
        _ => {
            if let Some(icon) = special_prefix(lower) {
                return Some(icon);
            }
            return None;
        }
    };
    Some(exact)
}

fn special_prefix(lower: &str) -> Option<FileIcon> {
    if lower.starts_with(".env") || lower == ".envrc" {
        return Some(ENV_FILE);
    }
    if lower.starts_with("dockerfile.") || lower.starts_with("dockerfile-") {
        return Some(DOCKER_FILE);
    }
    if lower.starts_with("containerfile.") {
        return Some(DOCKER_FILE);
    }
    if lower.starts_with("makefile.") {
        return Some(MAKE_FILE);
    }
    if lower.starts_with("tsconfig.") && lower.ends_with(".json") {
        return Some(TS_FILE);
    }
    if lower.starts_with("jsconfig.") && lower.ends_with(".json") {
        return Some(JS_FILE);
    }
    if lower.starts_with("readme.") {
        return Some(MARKDOWN_FILE);
    }
    if lower.starts_with("license.") || lower.starts_with("licence.") {
        return Some(LICENSE_FILE);
    }
    if lower.starts_with("requirements") && lower.ends_with(".txt") {
        return Some(PYTHON_FILE);
    }
    if lower.starts_with(".eslintrc.") || lower.starts_with(".prettierrc.") {
        return Some(CONFIG_FILE);
    }
    if lower.ends_with(".cmake.in") {
        return Some(CMAKE_FILE);
    }
    if lower.ends_with(".blade.php") {
        return Some(PHP_FILE);
    }
    if lower.ends_with(".d.ts") || lower.ends_with(".d.mts") || lower.ends_with(".d.cts") {
        return Some(TS_FILE);
    }
    if lower == ".ruby-version" || lower == ".rubocop.yml" {
        return Some(RUBY_FILE);
    }
    if lower == ".python-version" {
        return Some(PYTHON_FILE);
    }
    if lower.ends_with(".apache.conf") {
        return Some(INI_FILE);
    }
    if lower.ends_with(".html.erb") || lower.ends_with(".html.eex") {
        return Some(HTML_FILE);
    }
    None
}

/// Folder icon, open or closed, tinted with the theme's dim text token.
pub fn for_folder(open: bool, theme: &Theme) -> FileIcon {
    FileIcon::new(
        if open { Icon::FolderOpen } else { Icon::Folder },
        theme.text_dim,
    )
}

/// Color an icon takes on an editor tab. Inactive tabs keep the opaque family
/// color so the icon stays above 3:1 contrast on both themes; inactive state
/// is already carried by the label weight and the top accent line.
pub fn tab_icon_color(icon: FileIcon, _active: bool) -> Color32 {
    icon.color
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_detected_extension_agrees_with_its_language_icon() {
        for (ext, label) in EXT_LABELS {
            if *ext == "ipynb" {
                continue; // notebooks keep their dedicated glyph
            }
            let by_path = for_name(&format!("file.{ext}"));
            let by_lang = for_label(label);
            assert_eq!(
                by_path, by_lang,
                "x.{ext} ({label}) maps to {by_path:?} by path but {by_lang:?} by label"
            );
        }
    }

    #[test]
    fn every_shipped_language_label_has_a_non_neutral_icon() {
        let labels = [
            "Rust",
            "JavaScript",
            "TypeScript",
            "JSON",
            "Python",
            "Go",
            "C",
            "C++",
            "Java",
            "Shell",
            "TOML",
            "YAML",
            "HTML",
            "CSS",
            "Markdown",
            "Plain Text",
            "JavaScript (JSX)",
            "TypeScript (TSX)",
            "C#",
            "Objective-C",
            "Kotlin",
            "Scala",
            "Groovy",
            "Ruby",
            "PHP",
            "Perl",
            "Lua",
            "XML",
            "SVG",
            "reStructuredText",
            "LaTeX",
            "INI",
            "SQL",
            "PowerShell",
            "Batch",
            "Dockerfile",
            "Makefile",
            "CMake",
            "Haskell",
            "OCaml",
            "Erlang",
            "Elixir",
            "Clojure",
            "Lisp",
            "Scheme",
            "Racket",
            "Dart",
            "Swift",
            "F#",
            "VB.NET",
            "Julia",
            "R",
            "MATLAB",
            "Zig",
            "Nim",
            "Crystal",
            "V",
            "Solidity",
            "Fortran",
            "Fortran (Fixed Form)",
            "COBOL",
            "Pascal",
            "Delphi",
            "Assembly",
            "Verilog",
            "SystemVerilog",
            "VHDL",
            "Protocol Buffers",
            "GraphQL",
            "Thrift",
            "HCL",
            "Nix",
            "Vue",
            "Svelte",
            "Astro",
            "Handlebars",
            "Jinja",
            "Twig",
            "Blade",
            "Razor",
            "Diff",
            "Git Ignore",
            "Git Config",
            "Git Attributes",
            "CSV",
            "Dotenv",
            "SCSS",
            "Sass",
            "Less",
            "Fish",
            "ERB",
            "Ada",
            "AWK",
            "CoffeeScript",
            "D",
            "Elm",
            "GDScript",
            "GLSL",
            "jq",
            "Jsonnet",
            "Odin",
            "Puppet",
            "PureScript",
            "QML",
            "Stylus",
            "Typst",
            "Vim Script",
            "WGSL",
            "Nginx",
            "Crontab",
            "Properties",
            "Org",
            "AsciiDoc",
        ];
        assert_eq!(labels.len(), 113);
        for label in labels {
            let icon = for_label(label);
            assert_ne!(
                icon,
                fallback(),
                "language label {label:?} fell back to the generic file icon"
            );
        }
    }

    #[test]
    fn blade_and_razor_are_consistent() {
        assert_eq!(for_name("view.blade.php"), for_label("Blade"));
        assert_eq!(for_name("index.cshtml"), for_label("Razor"));
        assert_eq!(for_name("page.razor"), for_label("Razor"));
    }
}
