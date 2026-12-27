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
const TS_FILE: FileIcon = FileIcon::new(Icon::FileTs, TYPESCRIPT);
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
        return special_bare(base).unwrap_or_else(fallback);
    }
    by_extension(ext).unwrap_or_else(fallback)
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
    let exact =
        match lower {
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
            | "deno.lock" => LOCK_FILE,
            "package.json" => JS_FILE,
            "tsconfig.json" => TS_FILE,
            "jsconfig.json" => JS_FILE,
            "dockerfile"
            | "containerfile"
            | "docker-compose.yml"
            | "docker-compose.yaml"
            | "compose.yml"
            | "compose.yaml" => DOCKER_FILE,
            "makefile" | "gnumakefile" | "bsdmakefile" | "makefile.am" | "makefile.in"
            | "justfile" => MAKE_FILE,
            "cmakelists.txt" | "cmakecache.txt" => CMAKE_FILE,
            "gemfile" | "rakefile" | "podfile" | "vagrantfile" | "brewfile" | "fastfile"
            | "appfile" => RUBY_FILE,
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
            "procfile" | ".editorconfig" | ".npmrc" | ".yarnrc" | ".prettierrc"
            | ".prettierrc.json" | ".prettierrc.yml" | ".eslintrc" | ".eslintrc.json"
            | ".babelrc" | ".browserslistrc" | ".nvmrc" | ".tool-versions" | ".stylelintrc"
            | ".gitpod.yml" | "netlify.toml" | "vercel.json" => CONFIG_FILE,
            ".gitignore" | ".gitattributes" | ".gitmodules" | ".gitconfig" | ".mailmap" => GIT_FILE,
            ".dockerignore" => DOCKER_FILE,
            ".bashrc" | ".bash_profile" | ".bash_login" | ".bash_logout" | ".zshrc"
            | ".zprofile" | ".zshenv" | ".profile" | ".kshrc" => SHELL_FILE,
            "license" | "licence" | "license.md" | "license.txt" | "licence.md" | "copying"
            | "copying.txt" | "unlicense" => LICENSE_FILE,
            "readme" | "readme.md" | "readme.markdown" | "readme.txt" | "readme.rst"
            | "readme.org" | "changelog" | "changelog.md" | "changes.md" | "history.md"
            | "contributing" | "contributing.md" | "code_of_conduct.md" | "security.md"
            | "authors" | "authors.md" => README_FILE,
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
    if lower == ".env" || lower.starts_with(".env.") || lower == ".envrc" {
        return Some(ENV_FILE);
    }
    if lower.starts_with("dockerfile.") || lower.starts_with("dockerfile-") {
        return Some(DOCKER_FILE);
    }
    if lower.starts_with("docker-compose.") || lower.starts_with("compose.") {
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
        return Some(README_FILE);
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
    if lower.ends_with(".d.ts") {
        return Some(TS_FILE);
    }
    if lower == ".ruby-version" || lower == ".rubocop.yml" {
        return Some(RUBY_FILE);
    }
    if lower == ".python-version" {
        return Some(PYTHON_FILE);
    }
    None
}

/// Extension-less names that are still recognized (for robustness when a name
/// has no extension but is not one of the exact special files).
fn special_bare(lower: &str) -> Option<FileIcon> {
    match lower {
        "dockerfile" | "containerfile" => Some(DOCKER_FILE),
        "makefile" | "gnumakefile" => Some(MAKE_FILE),
        "gemfile" | "rakefile" => Some(RUBY_FILE),
        "readme" | "license" | "licence" | "copying" => special_name(lower),
        "cargo" | "main" => None,
        _ => None,
    }
}

fn by_extension(ext: &str) -> Option<FileIcon> {
    Some(match ext {
        "rs" => RUST_FILE,
        "c" | "h" | "m" | "mm" => C_FILE,
        "cc" | "cpp" | "cxx" | "c++" | "hh" | "hpp" | "hxx" | "h++" | "ipp" | "inl" | "tcc" => {
            CPP_FILE
        }
        "cs" | "csx" => CSHARP_FILE,
        "java" | "jsp" => JAVA_FILE,
        "kt" | "kts" => KOTLIN_FILE,
        "scala" | "sc" | "sbt" => SCALA_FILE,
        "groovy" | "gradle" => GROOVY_FILE,
        "go" => GO_FILE,
        "py" | "pyi" | "pyw" | "pyx" | "pxd" | "pyc" | "pyo" => PYTHON_FILE,
        "rb" | "rbw" | "rake" | "gemspec" | "ru" | "erb" => RUBY_FILE,
        "php" | "php3" | "php4" | "php5" | "php7" | "php8" | "phtml" | "phps" => PHP_FILE,
        "pl" | "pm" | "pod" => CODE_FILE,
        "lua" => CODE_FILE,
        "js" | "mjs" | "cjs" => JS_FILE,
        "jsx" => FileIcon::new(Icon::FileJsx, JAVASCRIPT),
        "ts" | "mts" | "cts" => TS_FILE,
        "tsx" => FileIcon::new(Icon::FileTsx, TYPESCRIPT),
        "json" | "jsonc" | "json5" | "jsonl" | "ndjson" | "geojson" | "webmanifest" | "map"
        | "avsc" => JSON_FILE,
        "html" | "htm" | "xhtml" | "shtml" | "svelte" | "astro" | "hbs" | "handlebars"
        | "mustache" | "ejs" | "pug" | "jade" | "haml" | "liquid" | "twig" | "jinja" | "jinja2"
        | "j2" | "njk" | "blade" => HTML_FILE,
        "vue" => VUE_FILE,
        "css" => CSS_FILE,
        "scss" | "sass" => SCSS_FILE,
        "less" | "styl" => CSS_FILE,
        "xml" | "xsl" | "xslt" | "xsd" | "plist" | "csproj" | "vbproj" | "fsproj" | "props"
        | "targets" | "resx" | "rss" | "atom" | "xaml" | "axaml" | "xacro" | "urdf" => XML_FILE,
        "svg" => SVG_FILE,
        "md" | "markdown" | "mdx" | "mkd" | "mdown" | "mdwn" | "rst" | "rest" | "adoc"
        | "asciidoc" | "org" => MARKDOWN_FILE,
        "tex" | "latex" | "ltx" | "sty" | "cls" | "bib" => MATH_FILE,
        "yaml" | "yml" => YAML_FILE,
        "toml" => TOML_FILE,
        "ini" | "cfg" | "conf" | "config" | "properties" | "prefs" | "rc" | "env" | "dotenv"
        | "reg" | "m4" | "ac" | "am" => {
            if matches!(ext, "ini") {
                INI_FILE
            } else {
                CONFIG_FILE
            }
        }
        "sql" | "psql" | "mysql" | "plsql" | "ddl" | "dml" => SQL_FILE,
        "sh" | "bash" | "zsh" | "fish" | "ksh" | "csh" | "tcsh" | "ash" | "dash" => SHELL_FILE,
        "ps1" | "psm1" | "psd1" => POWERSHELL_FILE,
        "bat" | "cmd" | "btm" => BATCH_FILE,
        "mk" | "mak" | "make" => MAKE_FILE,
        "cmake" => CMAKE_FILE,
        "diff" | "patch" | "rej" => DIFF_FILE,
        "csv" | "tsv" => CSV_FILE,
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
        "ipynb" | "rmd" | "qmd" => NOTEBOOK_FILE,
        "lock" | "lockb" => LOCK_FILE,
        "log" | "out" | "err" | "trace" => LOG_FILE,
        "txt" | "text" | "nfo" | "srt" | "vtt" | "sub" | "md5" | "sha1" | "sha256" => TEXT_FILE,
        "pem" | "key" | "crt" | "cer" | "p12" | "pfx" | "pub" | "gpg" | "asc" | "sig" | "csr"
        | "jks" => KEY_FILE,
        "tf" | "tfvars" | "hcl" | "nomad" | "nix" => TERRAFORM_FILE,
        "swift" | "dart" | "zig" | "nim" | "cr" | "v" | "sol" | "vb" | "vbs" => CODE_FILE,
        "hs" | "lhs" | "ml" | "mli" | "fs" | "fsi" | "fsx" | "ex" | "exs" | "erl" | "hrl"
        | "clj" | "cljs" | "cljc" | "edn" | "lisp" | "lsp" | "el" | "scm" | "ss" | "rkt"
        | "pas" | "pp" | "dpr" | "dfm" | "cob" | "cbl" | "cpy" | "asm" | "s" | "nasm" | "vh"
        | "sv" | "svh" | "vhd" | "vhdl" | "proto" | "graphql" | "gql" | "thrift" => FUNCTION_FILE,
        "r" | "jl" | "f" | "for" | "f90" | "f95" | "f03" | "f08" | "mat" => SCIENCE_FILE,
        _ => return None,
    })
}

/// Icon for a language variant, driven only by the public `Lang::label()`.
pub fn for_lang(lang: crate::lang::Lang) -> FileIcon {
    let label = lang.label().to_ascii_lowercase();
    match label.as_str() {
        "rust" => RUST_FILE,
        "javascript" | "js" => JS_FILE,
        "typescript" | "ts" => TS_FILE,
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
        "scss" | "sass" | "less" => SCSS_FILE,
        "markdown" | "mdx" | "md" => MARKDOWN_FILE,
        "plain" | "plain text" | "text" => PLAIN_FILE,
        "xml" => XML_FILE,
        "svg" => SVG_FILE,
        "sql" => SQL_FILE,
        "dockerfile" | "docker" => DOCKER_FILE,
        "makefile" | "make" => MAKE_FILE,
        "cmake" => CMAKE_FILE,
        "git" => GIT_FILE,
        "diff" | "patch" => DIFF_FILE,
        "csv" => CSV_FILE,
        "ini" => INI_FILE,
        "ruby" => RUBY_FILE,
        "php" => PHP_FILE,
        "swift" | "dart" => CODE_FILE,
        "terraform" | "terraform hcl" | "hcl" | "nix" => TERRAFORM_FILE,
        _ => for_lang_alias(&label).unwrap_or_else(fallback),
    }
}

/// Handles labels seam A adds that are not in the base table, using
/// case-insensitive substring matching so new variants degrade to the right
/// family instead of the generic file glyph.
fn for_lang_alias(label: &str) -> Option<FileIcon> {
    let contains = |needle: &str| label.contains(needle);
    if contains("typescript") || label == "tsx" || label == "jsx" {
        return Some(TS_FILE);
    }
    if contains("javascript") || label == "jsx" {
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
    if contains("scss") || contains("sass") || contains("less") {
        return Some(SCSS_FILE);
    }
    if contains("css") {
        return Some(CSS_FILE);
    }
    if contains("markdown") || contains("restructured") || label == "rst" {
        return Some(MARKDOWN_FILE);
    }
    if contains("latex") || label == "tex" {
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
    if contains("make") {
        return Some(MAKE_FILE);
    }
    if contains("cmake") {
        return Some(CMAKE_FILE);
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
    if contains("ini") {
        return Some(INI_FILE);
    }
    if contains("perl") || contains("lua") || contains("protobuf") || contains("graphql") {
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
        || contains("thrift")
        || contains("solidity")
        || contains("zig")
        || contains("nim")
        || contains("crystal")
    {
        return Some(FUNCTION_FILE);
    }
    if contains("julia")
        || contains("matlab")
        || contains("fortran")
        || label == "r"
        || contains("ada")
    {
        return Some(SCIENCE_FILE);
    }
    if contains("terraform") || contains("hcl") || contains("nix") {
        return Some(TERRAFORM_FILE);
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
