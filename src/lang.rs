use std::io::Read;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    Rust,
    JavaScript,
    TypeScript,
    Json,
    Python,
    Go,
    C,
    Cpp,
    Java,
    Shell,
    Toml,
    Yaml,
    Html,
    Css,
    Markdown,
    Plain,
    Jsx,
    Tsx,
    CSharp,
    ObjectiveC,
    Kotlin,
    Scala,
    Groovy,
    Ruby,
    Php,
    Perl,
    Lua,
    Xml,
    Svg,
    Rst,
    Latex,
    Ini,
    Sql,
    PowerShell,
    Batch,
    Dockerfile,
    Makefile,
    CMake,
    Haskell,
    OCaml,
    Erlang,
    Elixir,
    Clojure,
    Lisp,
    Scheme,
    Racket,
    Dart,
    Swift,
    FSharp,
    VbNet,
    Julia,
    R,
    Matlab,
    Zig,
    Nim,
    Crystal,
    Vlang,
    Solidity,
    Fortran,
    FortranFixed,
    Cobol,
    Pascal,
    Delphi,
    Assembly,
    Verilog,
    SystemVerilog,
    Vhdl,
    Protobuf,
    GraphQL,
    Thrift,
    Hcl,
    Nix,
    Vue,
    Svelte,
    Astro,
    Handlebars,
    Jinja,
    Twig,
    Blade,
    Razor,
    Diff,
    GitIgnore,
    GitConfig,
    GitAttributes,
    Csv,
    DotEnv,
    Scss,
    Sass,
    Less,
    Fish,
    Erb,
    Ada,
    Awk,
    CoffeeScript,
    D,
    Elm,
    GDScript,
    Glsl,
    Jq,
    Jsonnet,
    Odin,
    Puppet,
    PureScript,
    Qml,
    Stylus,
    Typst,
    VimScript,
    Wgsl,
    Nginx,
    Crontab,
    Properties,
    Org,
    AsciiDoc,
}

impl Lang {
    pub fn label(self) -> &'static str {
        match self {
            Lang::Rust => "Rust",
            Lang::JavaScript => "JavaScript",
            Lang::TypeScript => "TypeScript",
            Lang::Json => "JSON",
            Lang::Python => "Python",
            Lang::Go => "Go",
            Lang::C => "C",
            Lang::Cpp => "C++",
            Lang::Java => "Java",
            Lang::Shell => "Shell",
            Lang::Toml => "TOML",
            Lang::Yaml => "YAML",
            Lang::Html => "HTML",
            Lang::Css => "CSS",
            Lang::Markdown => "Markdown",
            Lang::Plain => "Plain Text",
            Lang::Jsx => "JavaScript (JSX)",
            Lang::Tsx => "TypeScript (TSX)",
            Lang::CSharp => "C#",
            Lang::ObjectiveC => "Objective-C",
            Lang::Kotlin => "Kotlin",
            Lang::Scala => "Scala",
            Lang::Groovy => "Groovy",
            Lang::Ruby => "Ruby",
            Lang::Php => "PHP",
            Lang::Perl => "Perl",
            Lang::Lua => "Lua",
            Lang::Xml => "XML",
            Lang::Svg => "SVG",
            Lang::Rst => "reStructuredText",
            Lang::Latex => "LaTeX",
            Lang::Ini => "INI",
            Lang::Sql => "SQL",
            Lang::PowerShell => "PowerShell",
            Lang::Batch => "Batch",
            Lang::Dockerfile => "Dockerfile",
            Lang::Makefile => "Makefile",
            Lang::CMake => "CMake",
            Lang::Haskell => "Haskell",
            Lang::OCaml => "OCaml",
            Lang::Erlang => "Erlang",
            Lang::Elixir => "Elixir",
            Lang::Clojure => "Clojure",
            Lang::Lisp => "Lisp",
            Lang::Scheme => "Scheme",
            Lang::Racket => "Racket",
            Lang::Dart => "Dart",
            Lang::Swift => "Swift",
            Lang::FSharp => "F#",
            Lang::VbNet => "VB.NET",
            Lang::Julia => "Julia",
            Lang::R => "R",
            Lang::Matlab => "MATLAB",
            Lang::Zig => "Zig",
            Lang::Nim => "Nim",
            Lang::Crystal => "Crystal",
            Lang::Vlang => "V",
            Lang::Solidity => "Solidity",
            Lang::Fortran => "Fortran",
            Lang::FortranFixed => "Fortran (Fixed Form)",
            Lang::Cobol => "COBOL",
            Lang::Pascal => "Pascal",
            Lang::Delphi => "Delphi",
            Lang::Assembly => "Assembly",
            Lang::Verilog => "Verilog",
            Lang::SystemVerilog => "SystemVerilog",
            Lang::Vhdl => "VHDL",
            Lang::Protobuf => "Protocol Buffers",
            Lang::GraphQL => "GraphQL",
            Lang::Thrift => "Thrift",
            Lang::Hcl => "HCL",
            Lang::Nix => "Nix",
            Lang::Vue => "Vue",
            Lang::Svelte => "Svelte",
            Lang::Astro => "Astro",
            Lang::Handlebars => "Handlebars",
            Lang::Jinja => "Jinja",
            Lang::Twig => "Twig",
            Lang::Blade => "Blade",
            Lang::Razor => "Razor",
            Lang::Diff => "Diff",
            Lang::GitIgnore => "Git Ignore",
            Lang::GitConfig => "Git Config",
            Lang::GitAttributes => "Git Attributes",
            Lang::Csv => "CSV",
            Lang::DotEnv => "Dotenv",
            Lang::Scss => "SCSS",
            Lang::Sass => "Sass",
            Lang::Less => "Less",
            Lang::Fish => "Fish",
            Lang::Erb => "ERB",
            Lang::Ada => "Ada",
            Lang::Awk => "AWK",
            Lang::CoffeeScript => "CoffeeScript",
            Lang::D => "D",
            Lang::Elm => "Elm",
            Lang::GDScript => "GDScript",
            Lang::Glsl => "GLSL",
            Lang::Jq => "jq",
            Lang::Jsonnet => "Jsonnet",
            Lang::Odin => "Odin",
            Lang::Puppet => "Puppet",
            Lang::PureScript => "PureScript",
            Lang::Qml => "QML",
            Lang::Stylus => "Stylus",
            Lang::Typst => "Typst",
            Lang::VimScript => "Vim Script",
            Lang::Wgsl => "WGSL",
            Lang::Nginx => "Nginx",
            Lang::Crontab => "Crontab",
            Lang::Properties => "Properties",
            Lang::Org => "Org",
            Lang::AsciiDoc => "AsciiDoc",
        }
    }

    /// Every language variant, for label lookups.
    pub const ALL: &'static [Lang] = &[
        Lang::Rust,
        Lang::JavaScript,
        Lang::TypeScript,
        Lang::Json,
        Lang::Python,
        Lang::Go,
        Lang::C,
        Lang::Cpp,
        Lang::Java,
        Lang::Shell,
        Lang::Toml,
        Lang::Yaml,
        Lang::Html,
        Lang::Css,
        Lang::Markdown,
        Lang::Plain,
        Lang::Jsx,
        Lang::Tsx,
        Lang::CSharp,
        Lang::ObjectiveC,
        Lang::Kotlin,
        Lang::Scala,
        Lang::Groovy,
        Lang::Ruby,
        Lang::Php,
        Lang::Perl,
        Lang::Lua,
        Lang::Xml,
        Lang::Svg,
        Lang::Rst,
        Lang::Latex,
        Lang::Ini,
        Lang::Sql,
        Lang::PowerShell,
        Lang::Batch,
        Lang::Dockerfile,
        Lang::Makefile,
        Lang::CMake,
        Lang::Haskell,
        Lang::OCaml,
        Lang::Erlang,
        Lang::Elixir,
        Lang::Clojure,
        Lang::Lisp,
        Lang::Scheme,
        Lang::Racket,
        Lang::Dart,
        Lang::Swift,
        Lang::FSharp,
        Lang::VbNet,
        Lang::Julia,
        Lang::R,
        Lang::Matlab,
        Lang::Zig,
        Lang::Nim,
        Lang::Crystal,
        Lang::Vlang,
        Lang::Solidity,
        Lang::Fortran,
        Lang::FortranFixed,
        Lang::Cobol,
        Lang::Pascal,
        Lang::Delphi,
        Lang::Assembly,
        Lang::Verilog,
        Lang::SystemVerilog,
        Lang::Vhdl,
        Lang::Protobuf,
        Lang::GraphQL,
        Lang::Thrift,
        Lang::Hcl,
        Lang::Nix,
        Lang::Vue,
        Lang::Svelte,
        Lang::Astro,
        Lang::Handlebars,
        Lang::Jinja,
        Lang::Twig,
        Lang::Blade,
        Lang::Razor,
        Lang::Diff,
        Lang::GitIgnore,
        Lang::GitConfig,
        Lang::GitAttributes,
        Lang::Csv,
        Lang::DotEnv,
        Lang::Scss,
        Lang::Sass,
        Lang::Less,
        Lang::Fish,
        Lang::Erb,
        Lang::Ada,
        Lang::Awk,
        Lang::CoffeeScript,
        Lang::D,
        Lang::Elm,
        Lang::GDScript,
        Lang::Glsl,
        Lang::Jq,
        Lang::Jsonnet,
        Lang::Odin,
        Lang::Puppet,
        Lang::PureScript,
        Lang::Qml,
        Lang::Stylus,
        Lang::Typst,
        Lang::VimScript,
        Lang::Wgsl,
        Lang::Nginx,
        Lang::Crontab,
        Lang::Properties,
        Lang::Org,
        Lang::AsciiDoc,
    ];

    /// The language whose label matches the given text, case-insensitively.
    pub fn from_label(text: &str) -> Option<Lang> {
        let want = text.trim().to_lowercase();
        if want.is_empty() {
            return None;
        }
        Lang::ALL
            .iter()
            .copied()
            .find(|lang| lang.label().to_lowercase() == want)
    }

    /// Comment tokens used by the editor's toggle-comment command.
    pub fn line_comment(self) -> &'static str {
        use Lang::*;
        match self {
            Rust | JavaScript | Jsx | TypeScript | Tsx | Go | C | Cpp | Java | CSharp
            | ObjectiveC | Kotlin | Scala | Groovy | Swift | Dart | FSharp | Vlang | Solidity
            | Zig | Php | Protobuf | GraphQL | Thrift | Glsl | Verilog | SystemVerilog | Pascal
            | Delphi | Wgsl | Odin | Qml | Jsonnet | GDScript => "//",
            Python | Shell | Fish | Toml | Yaml | Ruby | Perl | R | Julia | Nim | Crystal
            | Elixir | Nix | Dockerfile | Makefile | CMake | Hcl | PowerShell | Awk
            | CoffeeScript | Puppet | GitIgnore | GitConfig | DotEnv | Crontab | Properties
            | Jq | Nginx => "#",
            Sql | Haskell | Lua | Ada | Elm | Vhdl | PureScript => "--",
            Latex | Matlab | Erlang => "%",
            Fortran | FortranFixed => "!",
            Ini | Lisp | Scheme | Racket | Clojure | Assembly => ";",
            VbNet => "'",
            VimScript => "\"",
            Batch => "REM ",
            Html | Xml | Svg | Markdown | Vue | Svelte | Astro | Handlebars | Jinja | Twig
            | Blade | Razor | Erb => "<!--",
            Css | Scss | Sass | Less | Stylus => "/*",
            Rst => ".. ",
            Org => "#",
            AsciiDoc => "//",
            OCaml => "(*",
            Cobol => "*>",
            GitAttributes => "#",
            D => "//",
            Typst => "//",
            Json | Diff | Csv | Plain => "",
        }
    }
}

const BY_EXT: &[(&str, Lang)] = &[
    ("rs", Lang::Rust),
    ("js", Lang::JavaScript),
    ("mjs", Lang::JavaScript),
    ("cjs", Lang::JavaScript),
    ("jsx", Lang::Jsx),
    ("ts", Lang::TypeScript),
    ("mts", Lang::TypeScript),
    ("cts", Lang::TypeScript),
    ("tsx", Lang::Tsx),
    ("json", Lang::Json),
    ("jsonc", Lang::Json),
    ("json5", Lang::Json),
    ("ipynb", Lang::Json),
    ("geojson", Lang::Json),
    ("webmanifest", Lang::Json),
    ("py", Lang::Python),
    ("pyi", Lang::Python),
    ("pyw", Lang::Python),
    ("pyx", Lang::Python),
    ("pxd", Lang::Python),
    ("pxi", Lang::Python),
    ("go", Lang::Go),
    ("c", Lang::C),
    ("h", Lang::C),
    ("cc", Lang::Cpp),
    ("cpp", Lang::Cpp),
    ("cxx", Lang::Cpp),
    ("c++", Lang::Cpp),
    ("hpp", Lang::Cpp),
    ("hh", Lang::Cpp),
    ("hxx", Lang::Cpp),
    ("h++", Lang::Cpp),
    ("ipp", Lang::Cpp),
    ("inl", Lang::Cpp),
    ("ino", Lang::Cpp),
    ("cs", Lang::CSharp),
    ("csx", Lang::CSharp),
    ("mm", Lang::ObjectiveC),
    ("java", Lang::Java),
    ("kt", Lang::Kotlin),
    ("kts", Lang::Kotlin),
    ("scala", Lang::Scala),
    ("sc", Lang::Scala),
    ("sbt", Lang::Scala),
    ("groovy", Lang::Groovy),
    ("gvy", Lang::Groovy),
    ("gradle", Lang::Groovy),
    ("sh", Lang::Shell),
    ("bash", Lang::Shell),
    ("zsh", Lang::Shell),
    ("ash", Lang::Shell),
    ("ksh", Lang::Shell),
    ("fish", Lang::Fish),
    ("toml", Lang::Toml),
    ("tml", Lang::Toml),
    ("yml", Lang::Yaml),
    ("yaml", Lang::Yaml),
    ("html", Lang::Html),
    ("htm", Lang::Html),
    ("xhtml", Lang::Html),
    ("shtml", Lang::Html),
    ("css", Lang::Css),
    ("scss", Lang::Scss),
    ("sass", Lang::Sass),
    ("less", Lang::Less),
    ("styl", Lang::Stylus),
    ("stylus", Lang::Stylus),
    ("md", Lang::Markdown),
    ("markdown", Lang::Markdown),
    ("mdown", Lang::Markdown),
    ("mkd", Lang::Markdown),
    ("mdx", Lang::Markdown),
    ("rst", Lang::Rst),
    ("rest", Lang::Rst),
    ("tex", Lang::Latex),
    ("ltx", Lang::Latex),
    ("sty", Lang::Latex),
    ("cls", Lang::Latex),
    ("bib", Lang::Latex),
    ("ini", Lang::Ini),
    ("cfg", Lang::Ini),
    ("conf", Lang::Ini),
    ("reg", Lang::Ini),
    ("desktop", Lang::Ini),
    ("editorconfig", Lang::Ini),
    ("properties", Lang::Properties),
    ("sql", Lang::Sql),
    ("ddl", Lang::Sql),
    ("dml", Lang::Sql),
    ("ps1", Lang::PowerShell),
    ("psm1", Lang::PowerShell),
    ("psd1", Lang::PowerShell),
    ("ps1xml", Lang::PowerShell),
    ("bat", Lang::Batch),
    ("cmd", Lang::Batch),
    ("dockerfile", Lang::Dockerfile),
    ("mk", Lang::Makefile),
    ("mak", Lang::Makefile),
    ("make", Lang::Makefile),
    ("cmake", Lang::CMake),
    ("hs", Lang::Haskell),
    ("lhs", Lang::Haskell),
    ("ml", Lang::OCaml),
    ("mli", Lang::OCaml),
    ("mll", Lang::OCaml),
    ("mly", Lang::OCaml),
    ("erl", Lang::Erlang),
    ("hrl", Lang::Erlang),
    ("escript", Lang::Erlang),
    ("ex", Lang::Elixir),
    ("exs", Lang::Elixir),
    ("eex", Lang::Elixir),
    ("heex", Lang::Elixir),
    ("leex", Lang::Elixir),
    ("clj", Lang::Clojure),
    ("cljs", Lang::Clojure),
    ("cljc", Lang::Clojure),
    ("edn", Lang::Clojure),
    ("lisp", Lang::Lisp),
    ("lsp", Lang::Lisp),
    ("cl", Lang::Lisp),
    ("el", Lang::Lisp),
    ("scm", Lang::Scheme),
    ("ss", Lang::Scheme),
    ("sld", Lang::Scheme),
    ("rkt", Lang::Racket),
    ("dart", Lang::Dart),
    ("swift", Lang::Swift),
    ("fs", Lang::FSharp),
    ("fsi", Lang::FSharp),
    ("fsx", Lang::FSharp),
    ("fsscript", Lang::FSharp),
    ("vb", Lang::VbNet),
    ("vbs", Lang::VbNet),
    ("jl", Lang::Julia),
    ("r", Lang::R),
    ("zig", Lang::Zig),
    ("zon", Lang::Zig),
    ("nim", Lang::Nim),
    ("nims", Lang::Nim),
    ("nimble", Lang::Nim),
    ("cr", Lang::Crystal),
    ("sol", Lang::Solidity),
    ("f", Lang::FortranFixed),
    ("f77", Lang::FortranFixed),
    ("for", Lang::FortranFixed),
    ("fpp", Lang::FortranFixed),
    ("f90", Lang::Fortran),
    ("f95", Lang::Fortran),
    ("f03", Lang::Fortran),
    ("f08", Lang::Fortran),
    ("cbl", Lang::Cobol),
    ("cob", Lang::Cobol),
    ("cobol", Lang::Cobol),
    ("cpy", Lang::Cobol),
    ("ccp", Lang::Cobol),
    ("scbl", Lang::Cobol),
    ("pas", Lang::Pascal),
    ("p", Lang::Pascal),
    ("dpr", Lang::Delphi),
    ("dfm", Lang::Delphi),
    ("dpk", Lang::Delphi),
    ("dproj", Lang::Delphi),
    ("asm", Lang::Assembly),
    ("nasm", Lang::Assembly),
    ("yasm", Lang::Assembly),
    ("s", Lang::Assembly),
    ("verilog", Lang::Verilog),
    ("vh", Lang::Verilog),
    ("sv", Lang::SystemVerilog),
    ("svh", Lang::SystemVerilog),
    ("vhd", Lang::Vhdl),
    ("vhdl", Lang::Vhdl),
    ("vho", Lang::Vhdl),
    ("vht", Lang::Vhdl),
    ("proto", Lang::Protobuf),
    ("protodevel", Lang::Protobuf),
    ("protobuf", Lang::Protobuf),
    ("graphql", Lang::GraphQL),
    ("gql", Lang::GraphQL),
    ("graphqls", Lang::GraphQL),
    ("thrift", Lang::Thrift),
    ("tf", Lang::Hcl),
    ("tfvars", Lang::Hcl),
    ("hcl", Lang::Hcl),
    ("nix", Lang::Nix),
    ("vue", Lang::Vue),
    ("svelte", Lang::Svelte),
    ("svlt", Lang::Svelte),
    ("astro", Lang::Astro),
    ("hbs", Lang::Handlebars),
    ("handlebars", Lang::Handlebars),
    ("mustache", Lang::Handlebars),
    ("jinja", Lang::Jinja),
    ("jinja2", Lang::Jinja),
    ("j2", Lang::Jinja),
    ("twig", Lang::Twig),
    ("razor", Lang::Razor),
    ("cshtml", Lang::Razor),
    ("diff", Lang::Diff),
    ("patch", Lang::Diff),
    ("csv", Lang::Csv),
    ("tsv", Lang::Csv),
    ("env", Lang::DotEnv),
    ("erb", Lang::Erb),
    ("rb", Lang::Ruby),
    ("pl", Lang::Perl),
    ("pm", Lang::Perl),
    ("pod", Lang::Perl),
    ("ru", Lang::Ruby),
    ("rake", Lang::Ruby),
    ("gemspec", Lang::Ruby),
    ("cb", Lang::Ruby),
    ("ada", Lang::Ada),
    ("adb", Lang::Ada),
    ("ads", Lang::Ada),
    ("awk", Lang::Awk),
    ("coffee", Lang::CoffeeScript),
    ("cson", Lang::CoffeeScript),
    ("d", Lang::D),
    ("di", Lang::D),
    ("elm", Lang::Elm),
    ("gd", Lang::GDScript),
    ("glsl", Lang::Glsl),
    ("vert", Lang::Glsl),
    ("frag", Lang::Glsl),
    ("geom", Lang::Glsl),
    ("tesc", Lang::Glsl),
    ("tese", Lang::Glsl),
    ("comp", Lang::Glsl),
    ("vs", Lang::Glsl),
    ("vsh", Lang::Glsl),
    ("fsh", Lang::Glsl),
    ("jq", Lang::Jq),
    ("jsonnet", Lang::Jsonnet),
    ("libsonnet", Lang::Jsonnet),
    ("odin", Lang::Odin),
    ("pp", Lang::Puppet),
    ("purs", Lang::PureScript),
    ("qml", Lang::Qml),
    ("typ", Lang::Typst),
    ("vim", Lang::VimScript),
    ("wgsl", Lang::Wgsl),
    ("crontab", Lang::Crontab),
    ("org", Lang::Org),
    ("adoc", Lang::AsciiDoc),
    ("asciidoc", Lang::AsciiDoc),
];

pub fn detect(path: &Path) -> Lang {
    if let Some(lang) = crate::config::association_lang(path) {
        return lang;
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();

    if let Some(lang) = detect_special(&name) {
        return lang;
    }

    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();

    if ext == "m" || ext == "v" {
        if let Some(lang) = sniff(path, &ext) {
            return lang;
        }
        return if ext == "m" {
            Lang::ObjectiveC
        } else {
            Lang::Verilog
        };
    }

    for (e, lang) in BY_EXT {
        if *e == ext {
            return *lang;
        }
    }
    for (alias, lang) in BY_ALIAS {
        if *alias == ext {
            return *lang;
        }
    }
    Lang::Plain
}

/// Language names used in fenced chat code blocks (`x.python`, `x.rust`).
const BY_ALIAS: &[(&str, Lang)] = &[
    ("rust", Lang::Rust),
    ("python", Lang::Python),
    ("javascript", Lang::JavaScript),
    ("typescript", Lang::TypeScript),
    ("jsx", Lang::Jsx),
    ("tsx", Lang::Tsx),
    ("golang", Lang::Go),
    ("csharp", Lang::CSharp),
    ("c#", Lang::CSharp),
    ("cpp", Lang::Cpp),
    ("cplusplus", Lang::Cpp),
    ("objective-c", Lang::ObjectiveC),
    ("objectivec", Lang::ObjectiveC),
    ("objc", Lang::ObjectiveC),
    ("kotlin", Lang::Kotlin),
    ("kotlinscript", Lang::Kotlin),
    ("shell", Lang::Shell),
    ("shellscript", Lang::Shell),
    ("console", Lang::Shell),
    ("zsh", Lang::Shell),
    ("powershell", Lang::PowerShell),
    ("ps", Lang::PowerShell),
    ("bat", Lang::Batch),
    ("batch", Lang::Batch),
    ("batchfile", Lang::Batch),
    ("vb", Lang::VbNet),
    ("vbnet", Lang::VbNet),
    ("visualbasic", Lang::VbNet),
    ("fsharp", Lang::FSharp),
    ("f#", Lang::FSharp),
    ("cobol", Lang::Cobol),
    ("fortran", Lang::Fortran),
    ("dockerfile", Lang::Dockerfile),
    ("docker", Lang::Dockerfile),
    ("makefile", Lang::Makefile),
    ("make", Lang::Makefile),
    ("cmake", Lang::CMake),
    ("protobuf", Lang::Protobuf),
    ("proto", Lang::Protobuf),
    ("graphql", Lang::GraphQL),
    ("thrift", Lang::Thrift),
    ("terraform", Lang::Hcl),
    ("hcl", Lang::Hcl),
    ("nix", Lang::Nix),
    ("vue", Lang::Vue),
    ("svelte", Lang::Svelte),
    ("astro", Lang::Astro),
    ("handlebars", Lang::Handlebars),
    ("hbs", Lang::Handlebars),
    ("jinja", Lang::Jinja),
    ("jinja2", Lang::Jinja),
    ("twig", Lang::Twig),
    ("blade", Lang::Blade),
    ("razor", Lang::Razor),
    ("diff", Lang::Diff),
    ("patch", Lang::Diff),
    ("gitignore", Lang::GitIgnore),
    ("gitconfig", Lang::GitConfig),
    ("dotenv", Lang::DotEnv),
    ("scss", Lang::Scss),
    ("sass", Lang::Sass),
    ("less", Lang::Less),
    ("stylus", Lang::Stylus),
    ("fish", Lang::Fish),
    ("erb", Lang::Erb),
    ("ada", Lang::Ada),
    ("awk", Lang::Awk),
    ("coffeescript", Lang::CoffeeScript),
    ("elm", Lang::Elm),
    ("gdscript", Lang::GDScript),
    ("glsl", Lang::Glsl),
    ("jq", Lang::Jq),
    ("jsonnet", Lang::Jsonnet),
    ("odin", Lang::Odin),
    ("puppet", Lang::Puppet),
    ("purescript", Lang::PureScript),
    ("qml", Lang::Qml),
    ("typst", Lang::Typst),
    ("vim", Lang::VimScript),
    ("vimscript", Lang::VimScript),
    ("wgsl", Lang::Wgsl),
    ("nginx", Lang::Nginx),
    ("properties", Lang::Properties),
    ("org", Lang::Org),
    ("asciidoc", Lang::AsciiDoc),
    ("latex", Lang::Latex),
    ("tex", Lang::Latex),
    ("rst", Lang::Rst),
    ("restructuredtext", Lang::Rst),
    ("markdown", Lang::Markdown),
    ("md", Lang::Markdown),
    ("mdx", Lang::Markdown),
    ("html", Lang::Html),
    ("xml", Lang::Xml),
    ("svg", Lang::Svg),
    ("css", Lang::Css),
    ("json", Lang::Json),
    ("jsonc", Lang::Json),
    ("json5", Lang::Json),
    ("yaml", Lang::Yaml),
    ("toml", Lang::Toml),
    ("ini", Lang::Ini),
    ("csv", Lang::Csv),
    ("sql", Lang::Sql),
    ("java", Lang::Java),
    ("ruby", Lang::Ruby),
    ("php", Lang::Php),
    ("perl", Lang::Perl),
    ("pl", Lang::Perl),
    ("pm", Lang::Perl),
    ("pod", Lang::Perl),
    ("lua", Lang::Lua),
    ("swift", Lang::Swift),
    ("dart", Lang::Dart),
    ("scala", Lang::Scala),
    ("groovy", Lang::Groovy),
    ("haskell", Lang::Haskell),
    ("ocaml", Lang::OCaml),
    ("erlang", Lang::Erlang),
    ("elixir", Lang::Elixir),
    ("clojure", Lang::Clojure),
    ("lisp", Lang::Lisp),
    ("scheme", Lang::Scheme),
    ("racket", Lang::Racket),
    ("julia", Lang::Julia),
    ("matlab", Lang::Matlab),
    ("zig", Lang::Zig),
    ("nim", Lang::Nim),
    ("crystal", Lang::Crystal),
    ("vlang", Lang::Vlang),
    ("v", Lang::Vlang),
    ("solidity", Lang::Solidity),
    ("pascal", Lang::Pascal),
    ("delphi", Lang::Delphi),
    ("assembly", Lang::Assembly),
    ("asm", Lang::Assembly),
    ("verilog", Lang::Verilog),
    ("systemverilog", Lang::SystemVerilog),
    ("vhdl", Lang::Vhdl),
    ("c", Lang::C),
    ("go", Lang::Go),
    ("plaintext", Lang::Plain),
    ("text", Lang::Plain),
];

fn detect_special(name: &str) -> Option<Lang> {
    use Lang::*;
    if name == "dockerfile"
        || name.starts_with("dockerfile.")
        || name == "containerfile"
        || name.starts_with("containerfile.")
    {
        return Some(Dockerfile);
    }
    if name.ends_with(".blade.php") {
        return Some(Blade);
    }
    if name.ends_with(".html.erb") || name.ends_with(".html.eex") {
        return Some(Html);
    }
    if name.ends_with(".d.ts") || name.ends_with(".d.mts") || name.ends_with(".d.cts") {
        return Some(TypeScript);
    }
    if name.ends_with(".cmake.in") {
        return Some(CMake);
    }
    if name.ends_with(".apache.conf") || name == "nginx.conf" {
        return Some(if name == "nginx.conf" { Nginx } else { Ini });
    }
    let named = match name {
        "cmakelists.txt" => CMake,
        "makefile" | "gnumakefile" | "bsdmakefile" | "makefile.am" | "makefile.in" | "justfile" => {
            Makefile
        }
        "cargo.toml" => Toml,
        "cargo.lock" | "pipfile" | "poetry.lock" | "uv.lock" | "pdm.lock" | "gopkg.lock" => Toml,
        "package.json" | "package-lock.json" | "tsconfig.json" | "tsconfig.base.json"
        | "jsconfig.json" | "composer.json" | "deno.json" | "deno.jsonc" | ".babelrc"
        | ".eslintrc" | ".prettierrc" | ".swcrc" => Json,
        ".gitignore" | ".dockerignore" | ".npmignore" | ".eslintignore" | ".prettierignore"
        | ".hgignore" | ".rgignore" => GitIgnore,
        ".gitattributes" | ".mailmap" | "gitattributes" => GitAttributes,
        ".gitconfig" | ".gitmodules" | "gitconfig" => GitConfig,
        ".editorconfig" | ".pylintrc" | ".coveragerc" | ".flake8" | ".hgrc" | ".gitlint" => Ini,
        ".bashrc" | ".bash_profile" | ".bash_login" | ".bash_logout" | ".bash_aliases"
        | ".bash_completions" | ".bash_functions" | ".bash_variables" | ".profile" | ".zshrc"
        | ".zprofile" | ".zshenv" | ".zlogin" | ".zlogout" => Shell,
        ".vimrc" | ".gvimrc" | "_vimrc" | "_gvimrc" | ".exrc" | ".nvimrc" => VimScript,
        "rakefile" | "gemfile" | "guardfile" | "vagrantfile" | "podfile" | "brewfile"
        | "fastfile" | "appfile" | "deliverfile" | "berksfile" | "cheffile" | "thorfile"
        | "capfile" | "snapfile" | "scanfile" | "rantfile" | "puppetfile" | "pkgbuild"
        | "ebuild" | "config.ru" => Ruby,
        "jenkinsfile" => Groovy,
        "procfile" => Shell,
        "go.mod" | "go.work" => Go,
        "httpd.conf" | "apache2.conf" | "mime.types" | "fastcgi_params" | "scgi_params"
        | "uwsgi_params" => Ini,
        "crontab" => Crontab,
        _ => {
            if name == ".env"
                || name.starts_with(".env.")
                || name.ends_with(".env")
                || name == "env"
                || name == ".envrc"
            {
                DotEnv
            } else {
                return None;
            }
        }
    };
    Some(named)
}

/// `.m` and `.v` are shared between unrelated languages; a tiny peek at the
/// file's head separates Objective-C from MATLAB and Verilog from V.
fn sniff(path: &Path, ext: &str) -> Option<Lang> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut buf = [0u8; 4096];
    let n = file.read(&mut buf).ok()?;
    let head = String::from_utf8_lossy(&buf[..n]);
    if ext == "m" {
        let objc = [
            "@interface",
            "@implementation",
            "@protocol",
            "@property",
            "@end",
            "#import",
            "NSString",
            "NSObject",
        ];
        if objc.iter().any(|m| head.contains(m)) {
            return Some(Lang::ObjectiveC);
        }
        if head.contains("function ")
            || head.lines().any(|l| l.trim_start().starts_with('%'))
            || head.contains("end\n")
        {
            return Some(Lang::Matlab);
        }
        Some(Lang::ObjectiveC)
    } else {
        if head.contains("endmodule")
            || head.contains("always @")
            || head.contains("posedge")
            || head.contains("negedge")
            || head.contains("assign ")
            || head.contains("wire ")
            || head.contains("reg ")
        {
            return Some(Lang::Verilog);
        }
        if head.contains("fn main")
            || head.contains("println(")
            || head.contains("mut ")
            || head.contains("pub fn")
            || head.contains("module main")
        {
            return Some(Lang::Vlang);
        }
        Some(Lang::Verilog)
    }
}

pub fn detect_name(name: &str) -> Lang {
    detect(Path::new(name))
}

/// How many leading lines the content sniff reads, so a huge buffer costs the
/// same as a short one while the person types.
pub const SNIFF_LINES: usize = 120;

/// The language a buffer's text looks like, for a tab with no filename to go
/// by: a new unsaved file, or a file whose extension says nothing. `Plain`
/// when the text gives nothing away.
pub fn detect_language_from_content(text: &str) -> Lang {
    let body = text.strip_prefix('\u{feff}').unwrap_or(text);
    let sample: Vec<&str> = body.lines().take(SNIFF_LINES).collect();
    let trimmed = sample.join("\n");
    let trimmed = trimmed.trim();
    if trimmed.is_empty() {
        return Lang::Plain;
    }
    let lower = trimmed.to_lowercase();
    let first = trimmed.lines().next().unwrap_or("").trim();

    if let Some(shebang) = first.strip_prefix("#!") {
        let s = shebang.to_lowercase();
        if s.contains("python") {
            return Lang::Python;
        }
        if s.contains("node") {
            return Lang::JavaScript;
        }
        if s.contains("php") {
            return Lang::Php;
        }
        if s.contains("ruby") {
            return Lang::Ruby;
        }
        if s.contains("perl") {
            return Lang::Perl;
        }
        if s.contains("bash")
            || s.contains("zsh")
            || s.contains("fish")
            || s.ends_with("/sh")
            || s.ends_with(" sh")
            || s == "sh"
        {
            return Lang::Shell;
        }
    }
    if lower.contains("<?php") {
        return Lang::Php;
    }
    if lower.lines().any(|l| l.trim_start().starts_with("```")) {
        return Lang::Markdown;
    }
    if looks_like_html(&lower) {
        return Lang::Html;
    }
    if looks_like_sql(&lower) {
        return Lang::Sql;
    }
    if looks_like_json(trimmed) {
        return Lang::Json;
    }
    if looks_like_css(&lower) {
        return Lang::Css;
    }
    if looks_like_rust(&lower) {
        return Lang::Rust;
    }
    if looks_like_python(&lower) {
        return Lang::Python;
    }
    if looks_like_go(&lower) {
        return Lang::Go;
    }
    if looks_like_typescript(&lower) {
        return Lang::TypeScript;
    }
    if looks_like_js(&lower) {
        return Lang::JavaScript;
    }
    if looks_like_java(&lower) {
        return Lang::Java;
    }
    if looks_like_markdown(&lower) {
        return Lang::Markdown;
    }
    Lang::Plain
}

fn looks_like_html(lower: &str) -> bool {
    const MARKS: &[&str] = &[
        "<!doctype html",
        "<html",
        "<head>",
        "<head ",
        "<body",
        "<div",
        "<span",
        "<p>",
        "<h1>",
        "<h2>",
        "<ul>",
        "<ol>",
        "<li>",
        "<table",
        "<form",
        "<button",
        "<section",
        "<article",
        "<header",
        "<footer",
        "<nav",
        "<script",
        "<style",
        "<meta ",
        "<link ",
        "<img ",
        "<input",
        "<a href",
        "</div>",
        "</p>",
        "</span>",
        "</body>",
        "</html>",
        "</h1>",
        "</script>",
        "</style>",
    ];
    MARKS.iter().any(|m| lower.contains(m))
}

fn looks_like_sql(lower: &str) -> bool {
    let Some(head) = lower
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with("--"))
    else {
        return false;
    };
    let query = head.starts_with("select ")
        || head.starts_with("insert into ")
        || head.starts_with("update ")
        || head.starts_with("delete from ")
        || head.starts_with("create table ")
        || head.starts_with("alter table ");
    if !query {
        return false;
    }
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|w| !w.is_empty())
        .collect();
    words.windows(2).any(|pair| {
        matches!(
            pair[0],
            "from" | "into" | "set" | "values" | "table" | "where" | "join"
        )
    })
}

fn looks_like_json(trimmed: &str) -> bool {
    if trimmed.starts_with('{') && trimmed.contains('"') {
        if serde_json::from_str::<serde_json::Value>(trimmed).is_ok() {
            return true;
        }
        return trimmed.contains("\":") && !trimmed.contains("=>");
    }
    trimmed.starts_with('[')
        && trimmed.ends_with(']')
        && serde_json::from_str::<serde_json::Value>(trimmed).is_ok()
}

fn looks_like_css(lower: &str) -> bool {
    const AT: &[&str] = &[
        "@media",
        "@import",
        "@keyframes",
        "@font-face",
        "@supports",
        "@charset",
        "@layer",
    ];
    let lines: Vec<&str> = lower.lines().map(str::trim).collect();
    let at_rule = lines.iter().any(|l| AT.iter().any(|a| l.starts_with(a)));
    let mut in_block = false;
    for l in &lines {
        if !in_block {
            if let Some(sel) = l.strip_suffix('{') {
                let sel = sel.trim();
                let control = sel.starts_with("if ")
                    || sel.starts_with("if(")
                    || sel.starts_with("for ")
                    || sel.starts_with("for(")
                    || sel.starts_with("while ")
                    || sel.starts_with("while(")
                    || sel.starts_with("else")
                    || sel.starts_with("switch ");
                // `interface Row {` and `type Row = {` are declarations, not
                // selectors: a selector only carries whitespace around a
                // combinator or a comma.
                let declaration =
                    sel.contains(char::is_whitespace) && !sel.contains(['>', '+', '~', ',', ':']);
                if !sel.is_empty()
                    && !sel.contains('=')
                    && !sel.contains("=>")
                    && !sel.contains("return")
                    && !sel.starts_with("function")
                    && !control
                    && !declaration
                {
                    in_block = true;
                }
            }
        } else if l.starts_with('}') {
            in_block = false;
        } else if l.ends_with(';') && l.contains(':') && !l.starts_with("//") {
            return true;
        }
    }
    at_rule && lower.contains('{')
}

fn looks_like_rust(lower: &str) -> bool {
    let fn_decl = lower.lines().any(|l| {
        let t = l.trim();
        (t.starts_with("fn ") || t.starts_with("pub fn ") || t.starts_with("async fn "))
            && t.contains('(')
    });
    fn_decl
        || lower.contains("use std::")
        || lower.contains("let mut ")
        || lower.contains("println!(")
        || lower.contains("fn main()")
}

fn looks_like_python(lower: &str) -> bool {
    let def = lower
        .lines()
        .any(|l| l.trim().starts_with("def ") && l.trim().ends_with(':'));
    let imports = lower.lines().any(|l| {
        let t = l.trim();
        (t.starts_with("import ") && !t.contains(" from "))
            || (t.starts_with("from ") && t.contains(" import "))
    });
    def || imports || lower.contains("if __name__") || lower.contains("print(")
}

fn looks_like_go(lower: &str) -> bool {
    let package = lower.lines().any(|l| l.trim().starts_with("package "));
    (package && lower.contains("func ")) || (lower.contains("func ") && lower.contains(":="))
}

fn looks_like_typescript(lower: &str) -> bool {
    const ANNOT: &[&str] = &[": string", ": number", ": boolean", ": void", ": unknown"];
    let js = [
        "const ",
        "let ",
        "function ",
        "=>",
        "import ",
        "export ",
        "class ",
    ]
    .iter()
    .any(|m| lower.contains(m));
    let annotated = lower.contains("interface ") && lower.contains('{')
        || ANNOT.iter().any(|a| lower.contains(a));
    js && annotated
}

fn looks_like_js(lower: &str) -> bool {
    const MARKS: &[&str] = &[
        "=>",
        "function ",
        "console.log",
        "document.",
        "window.",
        "const ",
        "let ",
        "var ",
        "require(",
        "module.exports",
        "export default",
        "export function",
        "export const",
        "queryselector",
        "addeventlistener",
        "===",
        "!==",
    ];
    MARKS.iter().any(|m| lower.contains(m))
        || (lower.contains("import ") && lower.contains(" from "))
}

fn looks_like_java(lower: &str) -> bool {
    lower.contains("public static void main")
        || (lower.contains("public class ") && lower.contains('{'))
}

fn looks_like_markdown(lower: &str) -> bool {
    let mut headings = 0;
    let mut lists = 0;
    let mut fences = 0;
    let mut quotes = 0;
    for line in lower.lines() {
        let t = line.trim_start();
        let heading = ["# ", "## ", "### ", "#### ", "##### "]
            .iter()
            .any(|h| t.starts_with(h));
        let numbered = t.split_once(". ").is_some_and(|(n, rest)| {
            !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) && !rest.is_empty()
        });
        if heading {
            headings += 1;
        } else if t.starts_with("- ") || t.starts_with("* ") || t.starts_with("+ ") || numbered {
            lists += 1;
        } else if t.starts_with("```") {
            fences += 1;
        } else if t.starts_with("> ") {
            quotes += 1;
        }
    }
    fences > 0
        || (headings > 0 && (lists > 0 || quotes > 0 || headings > 1))
        || lists >= 2
        || (quotes > 0 && lists > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_common_languages() {
        assert_eq!(detect(Path::new("src/main.rs")), Lang::Rust);
        assert_eq!(detect(Path::new("index.tsx")), Lang::Tsx);
        assert_eq!(detect(Path::new("Cargo.toml")), Lang::Toml);
        assert_eq!(detect(Path::new("README.md")), Lang::Markdown);
        assert_eq!(detect(Path::new("Dockerfile")), Lang::Dockerfile);
        assert_eq!(detect(Path::new("weird.xyz")), Lang::Plain);
    }

    #[test]
    fn comment_tokens_by_language() {
        assert_eq!(Lang::Rust.line_comment(), "//");
        assert_eq!(Lang::Python.line_comment(), "#");
        assert_eq!(Lang::Json.line_comment(), "");
    }

    #[test]
    fn sniffs_html_from_tags_as_they_are_typed() {
        let html = "<!DOCTYPE html>\n<html>\n<head>\n  <title>Hi</title>\n</head>\n<body>\n  <div class=\"a\">hello</div>\n</body>\n</html>";
        assert_eq!(detect_language_from_content(html), Lang::Html);
        assert_eq!(
            detect_language_from_content("<div class=\"card\">\n  <p>Draft</p>"),
            Lang::Html
        );
    }

    #[test]
    fn sniffs_php_open_tag() {
        assert_eq!(
            detect_language_from_content("<?php\n\necho \"hello\";\n"),
            Lang::Php
        );
        assert_eq!(
            detect_language_from_content("<!DOCTYPE html>\n<?php echo 1; ?>"),
            Lang::Php
        );
    }

    #[test]
    fn sniffs_json_objects() {
        assert_eq!(
            detect_language_from_content("{\n  \"name\": \"oxicode\",\n  \"version\": 1\n}"),
            Lang::Json
        );
        assert_eq!(detect_language_from_content("[1, 2, 3]"), Lang::Json);
        assert_eq!(
            detect_language_from_content("{\n  \"name\": \"oxicode\",\n"),
            Lang::Json,
            "an object still being typed is JSON too"
        );
        assert_eq!(
            detect_language_from_content("const x = { a: 1 };"),
            Lang::JavaScript
        );
    }

    #[test]
    fn sniffs_sql_queries() {
        assert_eq!(
            detect_language_from_content("SELECT id, name\nFROM users\nWHERE active = 1;"),
            Lang::Sql
        );
        assert_eq!(
            detect_language_from_content("INSERT INTO notes (body) VALUES ('hi');"),
            Lang::Sql
        );
        assert_eq!(
            detect_language_from_content("select * from"),
            Lang::Plain,
            "a lone select with nothing after it is not a query yet"
        );
    }

    #[test]
    fn sniffs_shell_shebangs() {
        assert_eq!(
            detect_language_from_content("#!/bin/bash\necho hello\n"),
            Lang::Shell
        );
        assert_eq!(
            detect_language_from_content("#!/usr/bin/env bash\nls -la"),
            Lang::Shell
        );
        assert_eq!(
            detect_language_from_content("#!/usr/bin/env python3\nprint('hi')"),
            Lang::Python
        );
    }

    #[test]
    fn sniffs_css_rules_and_at_rules() {
        assert_eq!(
            detect_language_from_content("body {\n  color: #fff;\n  margin: 0;\n}"),
            Lang::Css
        );
        assert_eq!(
            detect_language_from_content(".card {\n  display: flex;\n}"),
            Lang::Css
        );
        assert_eq!(
            detect_language_from_content(
                "@media (max-width: 600px) {\n  body {\n    padding: 0;\n  }\n}"
            ),
            Lang::Css
        );
        assert_eq!(
            detect_language_from_content("@import url(\"base.css\");"),
            Lang::Plain,
            "a bare @import without a block is not enough"
        );
    }

    #[test]
    fn sniffs_javascript_and_typescript() {
        assert_eq!(
            detect_language_from_content("function greet(name) {\n  console.log(name);\n}"),
            Lang::JavaScript
        );
        assert_eq!(
            detect_language_from_content("const add = (a, b) => a + b;\n"),
            Lang::JavaScript
        );
        assert_eq!(
            detect_language_from_content("console.log('ready');"),
            Lang::JavaScript
        );
        assert_eq!(
            detect_language_from_content(
                "import { readFile } from 'node:fs';\ndocument.title = 'x';"
            ),
            Lang::JavaScript
        );
        assert_eq!(
            detect_language_from_content(
                "const total: number = 0;\ninterface Row {\n  id: number;\n}"
            ),
            Lang::TypeScript
        );
    }

    #[test]
    fn sniffs_python_rust_and_go() {
        assert_eq!(
            detect_language_from_content("def greet(name):\n    print(name)"),
            Lang::Python
        );
        assert_eq!(
            detect_language_from_content("import os\n\nos.getcwd()"),
            Lang::Python
        );
        assert_eq!(
            detect_language_from_content(
                "fn main() {\n    let mut x = 1;\n    println!(\"{x}\");\n}"
            ),
            Lang::Rust
        );
        assert_eq!(
            detect_language_from_content("package main\n\nfunc main() {\n\tn := 1\n}\n"),
            Lang::Go
        );
    }

    #[test]
    fn sniffs_markdown_headings_and_lists() {
        assert_eq!(
            detect_language_from_content(
                "# Release notes\n\n- fixed the editor\n- added formats\n"
            ),
            Lang::Markdown
        );
        assert_eq!(
            detect_language_from_content("```rust\nfn main() {}\n```\n"),
            Lang::Markdown
        );
        assert_eq!(
            detect_language_from_content("# just a shell comment\nset -e\n"),
            Lang::Plain,
            "a lone hash line is not a markdown heading"
        );
    }

    #[test]
    fn falls_back_to_plain_when_nothing_is_recognisable() {
        assert_eq!(detect_language_from_content(""), Lang::Plain);
        assert_eq!(detect_language_from_content("   \n\n"), Lang::Plain);
        assert_eq!(
            detect_language_from_content("just some notes about the day"),
            Lang::Plain
        );
    }

    #[test]
    fn sniff_reads_only_the_first_lines() {
        let mut text = String::from("<!DOCTYPE html>\n<body>\n");
        for _ in 0..SNIFF_LINES * 2 {
            text.push_str("plain prose line\n");
        }
        assert_eq!(detect_language_from_content(&text), Lang::Html);
    }
}
