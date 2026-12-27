//! File-type icon mapping: broad extension/filename coverage, distinct icons
//! and colors for the major language families, and the neutral fallback.

use std::collections::HashSet;
use std::path::Path;

use oxicode::file_icons::{
    fallback, for_folder, for_label, for_lang, for_name, for_path, tab_icon_color, FileIcon,
    NEUTRAL,
};
use oxicode::icons::Icon;
use oxicode::lang::Lang;
use oxicode::theme::{DARK, LIGHT};
use oxicode::ui::explorer::file_color;

const MAPPING: &[(&str, Icon)] = &[
    // Rust
    ("main.rs", Icon::FileRs),
    ("lib.rs", Icon::FileRs),
    ("build.rs", Icon::FileRs),
    ("Cargo.toml", Icon::FileRs),
    // C / C++
    ("main.c", Icon::FileC),
    ("foo.h", Icon::FileC),
    ("objc.m", Icon::FileC),
    ("objc.mm", Icon::FileC),
    ("main.cpp", Icon::FileCpp),
    ("foo.hpp", Icon::FileCpp),
    ("foo.cc", Icon::FileCpp),
    ("foo.cxx", Icon::FileCpp),
    ("foo.hh", Icon::FileCpp),
    ("foo.hxx", Icon::FileCpp),
    // C#
    ("Program.cs", Icon::FileCSharp),
    ("script.csx", Icon::FileCSharp),
    // Java family
    ("Main.java", Icon::FileJava),
    ("pom.xml", Icon::FileJava),
    ("build.gradle", Icon::FileJava),
    ("Main.kt", Icon::FileKotlin),
    ("build.gradle.kts", Icon::FileKotlin),
    ("App.scala", Icon::FileScala),
    ("build.sbt", Icon::FileScala),
    ("script.groovy", Icon::FileGroovy),
    // Go
    ("main.go", Icon::FileGo),
    ("go.mod", Icon::FileGo),
    ("go.work", Icon::FileGo),
    // Python
    ("app.py", Icon::FilePy),
    ("types.pyi", Icon::FilePy),
    ("window.pyw", Icon::FilePy),
    ("pyproject.toml", Icon::FilePy),
    ("Pipfile", Icon::FilePy),
    ("requirements.txt", Icon::FilePy),
    ("requirements-dev.txt", Icon::FilePy),
    ("setup.py", Icon::FilePy),
    ("script.pyx", Icon::FilePy),
    // Ruby
    ("app.rb", Icon::FileRuby),
    ("Gemfile", Icon::FileRuby),
    ("Rakefile", Icon::FileRuby),
    ("Podfile", Icon::FileRuby),
    ("template.erb", Icon::FileRuby),
    // PHP
    ("index.php", Icon::FilePhp),
    ("view.blade.php", Icon::FilePhp),
    ("composer.json", Icon::FilePhp),
    // JavaScript / TypeScript
    ("app.js", Icon::FileJs),
    ("app.mjs", Icon::FileJs),
    ("app.cjs", Icon::FileJs),
    ("package.json", Icon::FileJs),
    ("jsconfig.json", Icon::FileJs),
    ("App.jsx", Icon::FileJsx),
    ("app.ts", Icon::FileTs),
    ("app.mts", Icon::FileTs),
    ("app.cts", Icon::FileTs),
    ("types.d.ts", Icon::FileTs),
    ("tsconfig.json", Icon::FileTs),
    ("tsconfig.build.json", Icon::FileTs),
    ("deno.json", Icon::FileTs),
    ("App.tsx", Icon::FileTsx),
    ("config.coffee", Icon::FileCode),
    ("query.jq", Icon::FileCode),
    ("init.vim", Icon::FileCode),
    ("app.zig", Icon::FileCode),
    ("app.nim", Icon::FileCode),
    ("app.cr", Icon::FileCode),
    ("app.sol", Icon::FileCode),
    ("main.proto", Icon::FileFunction),
    ("schema.graphql", Icon::FileFunction),
    ("style.styl", Icon::FileCss),
    ("doc.org", Icon::FileMd),
    ("doc.asciidoc", Icon::FileMd),
    ("legacy.f77", Icon::FileFlask),
    ("index.cshtml", Icon::FileHtml),
    ("page.razor", Icon::FileHtml),
    ("app.v", Icon::FileFunction),
    // JSON
    ("data.json", Icon::FileJson),
    ("config.jsonc", Icon::FileJson),
    ("config.json5", Icon::FileJson),
    ("lines.jsonl", Icon::FileJson),
    ("world.geojson", Icon::FileJson),
    ("site.webmanifest", Icon::FileJson),
    ("app.js.map", Icon::FileJson),
    // HTML and templates
    ("index.html", Icon::FileHtml),
    ("index.htm", Icon::FileHtml),
    ("page.xhtml", Icon::FileHtml),
    ("Page.svelte", Icon::FileHtml),
    ("Page.astro", Icon::FileHtml),
    ("tpl.hbs", Icon::FileHtml),
    ("tpl.ejs", Icon::FileHtml),
    ("tpl.pug", Icon::FileHtml),
    ("tpl.twig", Icon::FileHtml),
    ("tpl.jinja", Icon::FileHtml),
    ("page.vue", Icon::FileVue),
    // CSS
    ("style.css", Icon::FileCss),
    ("style.scss", Icon::FileCss),
    ("style.sass", Icon::FileCss),
    ("style.less", Icon::FileCss),
    // XML / SVG
    ("data.xml", Icon::FileXml),
    ("layout.xsl", Icon::FileXml),
    ("schema.xsd", Icon::FileXml),
    ("Info.plist", Icon::FileXml),
    ("App.csproj", Icon::FileXml),
    ("form.resx", Icon::FileXml),
    ("icon.svg", Icon::FileSvg),
    // Markdown / docs
    ("notes.md", Icon::FileMd),
    ("README.md", Icon::FileBook),
    ("CHANGELOG.md", Icon::FileBook),
    ("doc.markdown", Icon::FileMd),
    ("doc.mdx", Icon::FileMd),
    ("doc.rst", Icon::FileMd),
    ("doc.adoc", Icon::FileMd),
    ("LICENSE", Icon::FileCertificate),
    ("LICENSE.md", Icon::FileCertificate),
    // LaTeX
    ("paper.tex", Icon::FileMath),
    ("style.sty", Icon::FileMath),
    ("refs.bib", Icon::FileMath),
    // YAML / TOML / config
    ("config.yaml", Icon::FileYaml),
    ("config.yml", Icon::FileYaml),
    (".github/workflows/ci.yml", Icon::FileYaml),
    ("config.toml", Icon::FileToml),
    ("netlify.toml", Icon::FileToml),
    ("config.ini", Icon::FileIni),
    ("app.cfg", Icon::FileIni),
    ("app.conf", Icon::FileIni),
    ("app.properties", Icon::FileGear),
    (".editorconfig", Icon::FileIni),
    (".npmrc", Icon::FileGear),
    (".prettierrc", Icon::FileGear),
    (".eslintrc", Icon::FileGear),
    ("Procfile", Icon::FileGear),
    ("nginx.conf", Icon::FileIni),
    ("crontab", Icon::FileGear),
    ("env", Icon::FileKey),
    // SQL
    ("schema.sql", Icon::FileSql),
    ("proc.psql", Icon::FileSql),
    // Shells
    ("run.sh", Icon::FileShell),
    ("run.bash", Icon::FileShell),
    ("run.zsh", Icon::FileShell),
    ("run.fish", Icon::FileShell),
    (".bashrc", Icon::FileShell),
    (".zshrc", Icon::FileShell),
    ("deploy.ps1", Icon::FilePowerShell),
    ("mod.psm1", Icon::FilePowerShell),
    ("build.bat", Icon::FileBatch),
    ("run.cmd", Icon::FileBatch),
    // Docker / Make / CMake
    ("Dockerfile", Icon::FileContainer),
    ("Dockerfile.dev", Icon::FileContainer),
    ("docker-compose.yml", Icon::FileContainer),
    ("docker-compose.yaml", Icon::FileContainer),
    (".dockerignore", Icon::FileContainer),
    ("Makefile", Icon::FileHammer),
    ("Makefile.am", Icon::FileHammer),
    ("GNUmakefile", Icon::FileHammer),
    ("justfile", Icon::FileHammer),
    ("rules.mk", Icon::FileHammer),
    ("CMakeLists.txt", Icon::FileWrench),
    ("rules.cmake", Icon::FileWrench),
    // Git / diff
    (".gitignore", Icon::GitBranch),
    (".gitattributes", Icon::GitBranch),
    (".gitmodules", Icon::GitBranch),
    (".gitconfig", Icon::GitBranch),
    ("fix.diff", Icon::FileDiff),
    ("fix.patch", Icon::FileDiff),
    // Data / office
    ("data.csv", Icon::FileCsv),
    ("data.tsv", Icon::FileCsv),
    ("report.xlsx", Icon::FileSheet),
    ("slides.pptx", Icon::FileSlides),
    ("letter.docx", Icon::FileDoc),
    ("doc.pdf", Icon::FilePdf),
    // Media
    ("logo.png", Icon::FileImage),
    ("photo.jpg", Icon::FileImage),
    ("anim.gif", Icon::FileImage),
    ("icon.ico", Icon::FileImage),
    ("pic.webp", Icon::FileImage),
    ("art.psd", Icon::FileImage),
    ("song.mp3", Icon::FileAudio),
    ("sound.wav", Icon::FileAudio),
    ("track.flac", Icon::FileAudio),
    ("clip.mp4", Icon::FileVideo),
    ("movie.mkv", Icon::FileVideo),
    ("clip.webm", Icon::FileVideo),
    // Archives
    ("bundle.zip", Icon::FileZip),
    ("archive.tar", Icon::FileArchive),
    ("bundle.tar.gz", Icon::FileArchive),
    ("pack.7z", Icon::FileArchive),
    ("app.jar", Icon::FileArchive),
    // Fonts / databases / notebooks / locks / keys
    ("font.ttf", Icon::FileFont),
    ("font.woff2", Icon::FileFont),
    ("font.otf", Icon::FileFont),
    ("app.db", Icon::FileDatabase),
    ("app.sqlite", Icon::FileDatabase),
    ("app.sqlite3", Icon::FileDatabase),
    ("analysis.ipynb", Icon::FileNotebook),
    ("report.rmd", Icon::FileNotebook),
    ("Cargo.lock", Icon::FileLock),
    ("package-lock.json", Icon::FileLock),
    ("yarn.lock", Icon::FileLock),
    ("pnpm-lock.yaml", Icon::FileLock),
    ("poetry.lock", Icon::FileLock),
    ("composer.lock", Icon::FileLock),
    ("server.pem", Icon::FileKey),
    ("private.key", Icon::FileKey),
    ("cert.crt", Icon::FileKey),
    (".env", Icon::FileKey),
    (".env.local", Icon::FileKey),
    (".env.production", Icon::FileKey),
    // Text and minor languages
    ("notes.txt", Icon::FileText),
    ("notes.text", Icon::FileText),
    ("server.log", Icon::FileText),
    ("main.swift", Icon::FileCode),
    ("app.dart", Icon::FileCode),
    ("script.lua", Icon::FileCode),
    ("Main.hs", Icon::FileFunction),
    ("main.tf", Icon::FileCube),
    ("flake.nix", Icon::FileCube),
    ("analysis.jl", Icon::FileFlask),
    // Unknown
    ("mystery.xyz", Icon::File),
    ("no_extension", Icon::File),
    (".hidden", Icon::File),
];

#[test]
fn maps_more_than_a_hundred_extensions_and_filenames() {
    assert!(
        MAPPING.len() >= 150,
        "mapping table covers {} entries",
        MAPPING.len()
    );
    for (name, expected) in MAPPING {
        let got = for_name(name);
        assert_eq!(
            got.icon, *expected,
            "for_name({name:?}) icon mismatch: {:?} vs {:?}",
            got.icon, expected
        );
        assert_eq!(
            for_path(Path::new("nested/dir").join(name).as_path()),
            if name.contains('/') {
                for_name(name.rsplit('/').next().unwrap())
            } else {
                got
            },
            "for_path disagrees with for_name for {name:?}"
        );
    }
}

#[test]
fn names_are_case_insensitive() {
    assert_eq!(for_name("MAIN.RS"), for_name("main.rs"));
    assert_eq!(for_name("Dockerfile"), for_name("DOCKERFILE"));
    assert_eq!(for_name("README.MD"), for_name("readme.md"));
    assert_eq!(for_name("Package.JSON"), for_name("package.json"));
    assert_eq!(for_name("config.YAML"), for_name("config.yaml"));
}

#[test]
fn canonical_paths_resolve_like_names() {
    assert_eq!(for_path(Path::new("src/main.rs")), for_name("main.rs"));
    assert_eq!(
        for_path(Path::new("project/Cargo.toml")),
        for_name("Cargo.toml")
    );
    assert_eq!(
        for_path(Path::new("web/index.html")),
        for_name("index.html")
    );
    assert_eq!(for_path(Path::new("docs/README.md")), for_name("README.md"));
}

#[test]
fn major_families_have_distinct_icons_and_colors() {
    let families: &[(&str, &str)] = &[
        ("rust", "main.rs"),
        ("javascript", "app.js"),
        ("typescript", "app.ts"),
        ("python", "app.py"),
        ("go", "main.go"),
        ("java", "Main.java"),
        ("kotlin", "Main.kt"),
        ("c", "main.c"),
        ("cpp", "main.cpp"),
        ("csharp", "Program.cs"),
        ("ruby", "app.rb"),
        ("php", "index.php"),
        ("html", "index.html"),
        ("css", "style.css"),
        ("json", "data.json"),
        ("yaml", "config.yaml"),
        ("toml", "config.toml"),
        ("markdown", "notes.md"),
        ("xml", "data.xml"),
        ("sql", "schema.sql"),
        ("shell", "run.sh"),
        ("docker", "Dockerfile"),
        ("git", ".gitignore"),
        ("make", "Makefile"),
        ("config", ".editorconfig"),
        ("lock", "Cargo.lock"),
        ("image", "logo.png"),
        ("audio", "song.mp3"),
        ("video", "clip.mp4"),
        ("archive", "bundle.zip"),
        ("pdf", "doc.pdf"),
        ("font", "font.ttf"),
        ("database", "app.db"),
        ("notebook", "analysis.ipynb"),
        ("plain", "notes.txt"),
    ];
    let mut icons = HashSet::new();
    let mut colors = HashSet::new();
    for (label, name) in families {
        let fi = for_name(name);
        assert_ne!(
            fi.icon,
            Icon::File,
            "{label} ({name}) should not use the generic file glyph"
        );
        assert_ne!(
            fi.color, NEUTRAL,
            "{label} ({name}) should not use the neutral fallback color"
        );
        assert!(
            icons.insert(fi.icon),
            "{label} ({name}) reuses glyph {:?}",
            fi.icon
        );
        assert!(
            colors.insert(fi.color),
            "{label} ({name}) reuses color {:?}",
            fi.color
        );
    }
    assert_eq!(icons.len(), families.len());
    assert_eq!(colors.len(), families.len());
}

#[test]
fn variants_within_a_family_keep_their_color() {
    assert_eq!(for_name("App.jsx").color, for_name("app.js").color);
    assert_eq!(for_name("App.tsx").color, for_name("app.ts").color);
    assert_eq!(for_name("style.scss").color, for_name("style.scss").color);
    assert_ne!(for_name("App.jsx").icon, for_name("app.js").icon);
    assert_ne!(for_name("App.tsx").icon, for_name("app.ts").icon);
    assert_eq!(for_name("style.scss").icon, for_name("style.css").icon);
    assert_eq!(for_name("main.h").icon, for_name("main.c").icon);
}

#[test]
fn unknown_types_fall_back_to_neutral_file() {
    let expected = FileIcon {
        icon: Icon::File,
        color: NEUTRAL,
    };
    assert_eq!(fallback(), expected);
    for name in [
        "mystery.xyz",
        "no_extension",
        ".hidden",
        "something.unknownext",
        "",
    ] {
        assert_eq!(for_name(name), expected, "fallback for {name:?}");
    }
    assert_eq!(
        for_name("mystery.xyz").color,
        NEUTRAL,
        "unknown files use the neutral color"
    );
}

#[test]
fn language_variants_map_to_their_icons() {
    let cases = [
        (Lang::Rust, Icon::FileRs),
        (Lang::JavaScript, Icon::FileJs),
        (Lang::TypeScript, Icon::FileTs),
        (Lang::Json, Icon::FileJson),
        (Lang::Python, Icon::FilePy),
        (Lang::Go, Icon::FileGo),
        (Lang::C, Icon::FileC),
        (Lang::Cpp, Icon::FileCpp),
        (Lang::Java, Icon::FileJava),
        (Lang::Shell, Icon::FileShell),
        (Lang::Toml, Icon::FileToml),
        (Lang::Yaml, Icon::FileYaml),
        (Lang::Html, Icon::FileHtml),
        (Lang::Css, Icon::FileCss),
        (Lang::Markdown, Icon::FileMd),
        (Lang::Plain, Icon::FileText),
    ];
    for (lang, expected) in cases {
        assert_eq!(
            for_lang(lang).icon,
            expected,
            "for_lang({:?})",
            lang.label()
        );
    }
    assert_ne!(for_lang(Lang::Plain), fallback());
}

#[test]
fn folder_icons_follow_the_theme() {
    let closed = for_folder(false, &DARK);
    let open = for_folder(true, &DARK);
    assert_eq!(closed.icon, Icon::Folder);
    assert_eq!(open.icon, Icon::FolderOpen);
    assert_eq!(closed.color, DARK.text_dim);
    assert_eq!(open.color, DARK.text_dim);
}

fn channel_linear(c: u8) -> f64 {
    let c = c as f64 / 255.0;
    if c <= 0.03928 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn luminance(c: egui::Color32) -> f64 {
    0.2126 * channel_linear(c.r()) + 0.7152 * channel_linear(c.g()) + 0.0722 * channel_linear(c.b())
}

fn contrast(a: egui::Color32, b: egui::Color32) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

#[test]
fn mapped_icon_colors_clear_three_to_one_on_both_themes() {
    for (name, expected) in MAPPING {
        let color = for_name(name).color;
        for (label, bg) in [
            ("DARK.bg", DARK.bg),
            ("DARK.surface_hi", DARK.surface_hi),
            ("LIGHT.bg", LIGHT.bg),
            ("LIGHT.surface_hi", LIGHT.surface_hi),
        ] {
            let ratio = contrast(color, bg);
            assert!(
                ratio >= 3.0,
                "{name} ({expected:?}) color {color:?} has {ratio:.2} contrast on {label}, below 3:1"
            );
        }
    }
}

#[test]
fn label_lookup_matches_detected_extensions() {
    let cases: &[(&str, &str)] = &[
        ("jsx", "JavaScript (JSX)"),
        ("tsx", "TypeScript (TSX)"),
        ("less", "Less"),
        ("proto", "Protocol Buffers"),
        ("cshtml", "Razor"),
        ("razor", "Razor"),
        ("cfg", "INI"),
        ("conf", "INI"),
        ("properties", "Properties"),
        ("adoc", "AsciiDoc"),
        ("vb", "VB.NET"),
        ("zig", "Zig"),
        ("nim", "Nim"),
        ("cr", "Crystal"),
        ("v", "V"),
        ("sol", "Solidity"),
        ("graphql", "GraphQL"),
        ("gql", "GraphQL"),
        ("f77", "Fortran (Fixed Form)"),
        ("blade.php", "Blade"),
        ("erb", "ERB"),
        ("env", "Dotenv"),
        ("styl", "Stylus"),
        ("typ", "Typst"),
        ("wgsl", "WGSL"),
        ("jsonnet", "Jsonnet"),
    ];
    for (ext, label) in cases {
        let by_path = for_name(&format!("file.{ext}"));
        let by_label = for_label(label);
        assert_eq!(
            by_path, by_label,
            "file.{ext} maps to {by_path:?} by path but {by_label:?} by label {label:?}"
        );
        assert_ne!(
            by_path,
            fallback(),
            "file.{ext} ({label}) should not fall back"
        );
    }
}

#[test]
fn all_shipped_language_labels_are_mapped() {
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
    for label in labels {
        let icon = for_label(label);
        assert_ne!(
            icon,
            fallback(),
            "language label {label:?} must have a dedicated icon"
        );
    }
}

#[test]
fn inactive_tab_icons_keep_contrast_on_both_themes() {
    for (name, expected) in MAPPING {
        let icon = for_name(name);
        let active = tab_icon_color(icon, true);
        let inactive = tab_icon_color(icon, false);
        assert_eq!(active, inactive, "inactive tab color for {name}");
        assert_eq!(inactive.a(), 255, "inactive tab color must stay opaque");
        for (label, bg) in [
            ("DARK.bg", DARK.bg),
            ("DARK.surface_hi", DARK.surface_hi),
            ("LIGHT.bg", LIGHT.bg),
            ("LIGHT.surface_hi", LIGHT.surface_hi),
        ] {
            let ratio = contrast(inactive, bg);
            assert!(
                ratio >= 3.0,
                "{name} ({expected:?}) tab color {inactive:?} has {ratio:.2} contrast on {label}"
            );
        }
    }
}

#[test]
fn explorer_file_color_delegates_to_the_icon_table() {
    for name in [
        "src/main.rs",
        "web/app.ts",
        "README.md",
        "Dockerfile",
        "unknown.xyz",
        "logo.png",
    ] {
        let path = Path::new(name);
        assert_eq!(
            file_color(path, &DARK),
            for_path(path).color,
            "file_color must delegate for {name}"
        );
    }
}
