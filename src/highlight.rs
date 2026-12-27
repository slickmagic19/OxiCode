use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet};

use crate::lang::Lang;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tok {
    Plain,
    Keyword,
    Type,
    Func,
    Str,
    Num,
    Comment,
    Macro,
    Attr,
    Punct,
    Prop,
    Heading,
    Link,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub tok: Tok,
    /// Char offsets within the line.
    pub start: usize,
    pub end: usize,
}

/// The scanner's cursor between lines. Grammar-backed languages carry the
/// parser's stack here; the older variants stay for callers that build their
/// own cursor values.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum LexState {
    #[default]
    Normal,
    BlockComment(&'static str),
    Str(char),
    RawStr(usize),
    Triple(char),
    Template,
    Fence,
    Grammar(Box<GrammarState>),
    CustomStr(&'static str),
}

/// Parse stack of a grammar-backed line scan, carried across lines.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrammarState {
    parse: ParseState,
    stack: ScopeStack,
}

static SYNTAXES: OnceLock<SyntaxSet> = OnceLock::new();

const LINE_CACHE_CAP: usize = 50_000;

#[derive(Clone, PartialEq, Eq, Hash)]
struct LineKey {
    syntax: &'static str,
    state: String,
    line: String,
}

struct CacheEntry {
    spans: Vec<Span>,
    next: Box<GrammarState>,
    next_debug: String,
}

static LINE_CACHE: OnceLock<Mutex<HashMap<LineKey, CacheEntry>>> = OnceLock::new();

fn grammar_debug(gs: &GrammarState) -> String {
    format!("{:?}|{:?}", gs.parse, gs.stack)
}

fn syntaxes() -> &'static SyntaxSet {
    SYNTAXES.get_or_init(two_face::syntax::extra_newlines)
}

/// Grammar scope for each language that ships with the bundled syntax set.
/// Languages without one are handled by the small fallback lexer below.
pub(crate) fn syntax_scope(lang: Lang) -> Option<&'static str> {
    use Lang::*;
    Some(match lang {
        Rust => "source.rust",
        JavaScript => "source.js",
        TypeScript => "source.ts",
        Json => "source.json",
        Python => "source.python",
        Go => "source.go",
        C => "source.c",
        Cpp => "source.c++",
        Java => "source.java",
        Shell => "source.shell.bash",
        Toml => "source.toml",
        Yaml => "source.yaml",
        Html => "text.html.basic",
        Css => "source.css",
        Markdown => "text.html.markdown",
        Jsx => "source.tsx",
        Tsx => "source.tsx",
        CSharp => "source.cs",
        ObjectiveC => "source.objc",
        Kotlin => "source.kotlin",
        Scala => "source.scala",
        Groovy => "source.groovy",
        Ruby => "source.ruby",
        Php => "embedding.php",
        Perl => "source.perl",
        Lua => "source.lua",
        Xml => "text.xml",
        Svg => "text.xml",
        Rst => "text.restructuredtext",
        Latex => "text.tex.latex",
        Ini => "source.ini",
        Sql => "source.sql",
        Batch => "source.dosbatch",
        Dockerfile => "source.dockerfile",
        Makefile => "source.makefile",
        CMake => "source.cmake",
        Haskell => "source.haskell",
        OCaml => "source.ocaml",
        Erlang => "source.erlang",
        Elixir => "source.elixir",
        Clojure => "source.clojure",
        Lisp => "source.lisp",
        Scheme => "source.lisp",
        Racket => "source.racket",
        Dart => "source.dart",
        Swift => "source.swift",
        FSharp => "source.fsharp",
        Julia => "source.julia",
        R => "source.r",
        Matlab => "source.matlab",
        Zig => "source.zig",
        Nim => "source.nim",
        Crystal => "source.crystal",
        Solidity => "source.solidity",
        Fortran => "source.modern-fortran",
        FortranFixed => "source.fixedform-fortran",
        Cobol => "source.cobol",
        Pascal => "source.pascal",
        Delphi => "source.pascal",
        Assembly => "source.asm.x86_64",
        Verilog => "source.verilog",
        SystemVerilog => "source.systemverilog",
        Vhdl => "source.vhdl",
        Protobuf => "source.proto",
        GraphQL => "source.graphql",
        Hcl => "source.terraform",
        Nix => "source.nix",
        Vue => "text.html.vue",
        Svelte => "text.html.svelte",
        Astro => "text.html.basic",
        Handlebars => "text.html.basic",
        Jinja => "source.jinja2",
        Twig => "text.html.twig",
        Blade => "embedding.php",
        Razor => "text.html.basic",
        Diff => "source.diff",
        GitIgnore => "text.git.ignore",
        GitConfig => "text.git.config",
        GitAttributes => "text.git.attributes",
        Csv => "text.csv",
        DotEnv => "source.env",
        Scss => "source.scss",
        Sass => "source.sass",
        Less => "source.less",
        Fish => "source.shell.fish",
        Erb => "text.html.ruby",
        Ada => "source.ada",
        Awk => "source.awk",
        CoffeeScript => "source.coffee",
        D => "source.d",
        Elm => "source.elm",
        GDScript => "source.gdscript",
        Glsl => "source.glsl",
        Jq => "source.jq",
        Jsonnet => "source.jsonnet",
        Odin => "source.odin",
        Puppet => "source.puppet",
        PureScript => "source.purescript",
        Qml => "source.qml",
        Stylus => "source.stylus",
        Typst => "text.typst",
        VimScript => "source.viml",
        Wgsl => "source.wgsl",
        Nginx => "source.nginx",
        Crontab => "source.crontab",
        Properties => "source.java-props",
        Org => "text.orgmode",
        AsciiDoc => "text.asciidoc",
        PowerShell | VbNet | Thrift | Vlang | Plain => return None,
    })
}

pub struct Highlighter {
    lang: Lang,
    syntax: Option<&'static SyntaxReference>,
}

impl Highlighter {
    pub fn new(lang: Lang) -> Self {
        let syntax = syntax_scope(lang)
            .and_then(|scope| Scope::new(scope).ok())
            .and_then(|scope| syntaxes().find_syntax_by_scope(scope));
        Highlighter { lang, syntax }
    }

    pub fn highlight(&self, lines: &[String]) -> Vec<Vec<Span>> {
        if self.lang == Lang::Plain {
            return vec![Vec::new(); lines.len()];
        }
        let mut out = Vec::with_capacity(lines.len());
        if let Some(syntax) = self.syntax {
            let mut cache = ScopeCache::default();
            let mut state: Option<GrammarState> = None;
            let mut state_debug = String::new();
            let mut guard = LINE_CACHE
                .get_or_init(|| Mutex::new(HashMap::new()))
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            for line in lines {
                let key = LineKey {
                    syntax: syntax.name.as_str(),
                    state: state_debug,
                    line: line.clone(),
                };
                if let Some(entry) = guard.get(&key) {
                    out.push(entry.spans.clone());
                    state = Some((*entry.next).clone());
                    state_debug = entry.next_debug.clone();
                    continue;
                }
                let lex = state
                    .take()
                    .map(|g| LexState::Grammar(Box::new(g)))
                    .unwrap_or(LexState::Normal);
                let (spans, next) = grammar_line(line, lex, syntax, &mut cache);
                let next_gs = match next {
                    LexState::Grammar(g) => *g,
                    _ => GrammarState {
                        parse: ParseState::new(syntax),
                        stack: ScopeStack::new(),
                    },
                };
                let next_debug = grammar_debug(&next_gs);
                out.push(spans);
                if guard.len() >= LINE_CACHE_CAP {
                    guard.clear();
                }
                guard.insert(
                    key,
                    CacheEntry {
                        spans: out.last().cloned().unwrap_or_default(),
                        next: Box::new(next_gs.clone()),
                        next_debug: next_debug.clone(),
                    },
                );
                state = Some(next_gs);
                state_debug = next_debug;
            }
            return out;
        }
        if let Some(spec) = custom_spec(self.lang) {
            let mut state = LexState::Normal;
            for line in lines {
                let (spans, next) = custom_line(&spec, line, state);
                out.push(spans);
                state = next;
            }
            return out;
        }
        vec![Vec::new(); lines.len()]
    }

    pub fn line(&self, text: &str, state: LexState) -> (Vec<Span>, LexState) {
        if let Some(syntax) = self.syntax {
            let mut cache = ScopeCache::default();
            return grammar_line(text, state, syntax, &mut cache);
        }
        if let Some(spec) = custom_spec(self.lang) {
            return custom_line(&spec, text, state);
        }
        (Vec::new(), LexState::Normal)
    }
}

type ScopeCache = HashMap<Scope, String>;

fn grammar_line(
    text: &str,
    state: LexState,
    syntax: &'static SyntaxReference,
    cache: &mut ScopeCache,
) -> (Vec<Span>, LexState) {
    let ss = syntaxes();
    let mut gs = match state {
        LexState::Grammar(g) => *g,
        _ => GrammarState {
            parse: ParseState::new(syntax),
            stack: ScopeStack::new(),
        },
    };
    let mut buf = String::with_capacity(text.len() + 1);
    buf.push_str(text);
    buf.push('\n');
    let ops = match gs.parse.parse_line(&buf, ss) {
        Ok(ops) => ops,
        Err(_) => return (Vec::new(), LexState::Grammar(Box::new(gs))),
    };

    let len = text.len();
    let total_chars = text.chars().count();
    let mut b2c = vec![0usize; len + 1];
    for (ci, (bi, ch)) in text.char_indices().enumerate() {
        let end = (bi + ch.len_utf8()).min(len);
        for slot in b2c.iter_mut().take(end).skip(bi) {
            *slot = ci;
        }
    }
    b2c[len] = total_chars;

    let mut spans: Vec<Span> = Vec::new();
    let mut last = 0usize;
    for (pos, op) in &ops {
        let pos = (*pos).min(len);
        if pos > last {
            let tok = classify(gs.stack.as_slice(), &buf[last..pos], cache);
            push_span(&mut spans, tok, b2c[last], b2c[pos]);
            last = pos;
        }
        let _ = gs.stack.apply(op);
    }
    if last < len {
        let tok = classify(gs.stack.as_slice(), &buf[last..len], cache);
        push_span(&mut spans, tok, b2c[last], total_chars);
    }
    (spans, LexState::Grammar(Box::new(gs)))
}

fn push_span(spans: &mut Vec<Span>, tok: Tok, start: usize, end: usize) {
    if tok == Tok::Plain || end <= start {
        return;
    }
    if let Some(prev) = spans.last_mut() {
        if prev.tok == tok && prev.end == start {
            prev.end = end;
            return;
        }
    }
    spans.push(Span { tok, start, end });
}

fn classify(scopes: &[Scope], text: &str, cache: &mut ScopeCache) -> Tok {
    if scopes.is_empty() {
        return Tok::Plain;
    }
    let tail = if scopes.len() > 16 {
        &scopes[scopes.len() - 16..]
    } else {
        scopes
    };
    for s in tail {
        cache.entry(*s).or_insert_with(|| s.build_string());
    }
    let mut names: [&str; 16] = [""; 16];
    for (slot, s) in names.iter_mut().zip(tail) {
        *slot = cache.get(s).map(String::as_str).unwrap_or("");
    }
    classify_names(&names[..tail.len()], text)
}

fn classify_names(scopes: &[&str], text: &str) -> Tok {
    let any = |pred: &dyn Fn(&str) -> bool| scopes.iter().any(|s| pred(s));

    if any(&|s| s.contains("comment")) {
        return Tok::Comment;
    }
    if any(&|s| {
        s.contains("meta.annotation")
            || s.contains("meta.decorator")
            || s.contains("variable.annotation")
            || s.contains("meta.diff.range")
    }) {
        return Tok::Attr;
    }
    if any(&|s| s.contains("meta.diff.header")) {
        return Tok::Comment;
    }
    if any(&|s| {
        s.contains("meta.preprocessor")
            || s.contains("meta.macro")
            || s.contains("support.macro")
            || s.contains("entity.name.macro")
    }) {
        return Tok::Macro;
    }
    if any(&|s| {
        s.contains("meta.mapping.key")
            || s.contains("meta.tag.key.")
            || s.contains("entity.name.tag.yaml")
            || s.contains("meta.definition.property")
            || s.contains("variable.object.property")
            || s.contains("variable.other.member")
            || s.contains("variable.other.property")
            || s.contains("support.type.property-name")
            || s.contains("meta.property-name")
            || s.contains("variable.other.readwrite.alias")
            || (s.contains("entity.other.attribute-name") && !s.ends_with(".css"))
    }) {
        return Tok::Prop;
    }
    if any(&|s| s.contains("string") && (!s.contains("string.unquoted") || s.contains("heredoc"))) {
        return Tok::Str;
    }
    if any(&|s| s.contains("constant.numeric") || s.contains("keyword.other.unit")) {
        return Tok::Num;
    }
    if any(&|s| s.contains("support.constant.color")) {
        return Tok::Num;
    }
    if any(&|s| s.contains("constant.language")) {
        return Tok::Keyword;
    }
    if any(&|s| s.contains("constant.character")) {
        return Tok::Str;
    }
    if any(&|s| s.contains("support.constant")) {
        return Tok::Keyword;
    }
    if any(&|s| s.contains("constant.other.color")) {
        return Tok::Num;
    }
    if any(&|s| s.starts_with("constant")) {
        return Tok::Num;
    }
    if any(&|s| {
        s.contains("entity.name.function")
            || s.contains("variable.function")
            || s.contains("support.function")
            || s.contains("entity.name.method")
    }) {
        return Tok::Func;
    }
    if any(&|s| s.contains("markup.heading") || s.contains("entity.name.section")) {
        return Tok::Heading;
    }
    if any(&|s| s.contains("markup.underline.link") || s.contains("string.other.link")) {
        return Tok::Link;
    }
    if any(&|s| s.contains("markup.inserted")) {
        return Tok::Str;
    }
    if any(&|s| s.contains("markup.deleted")) {
        return Tok::Keyword;
    }
    if any(&|s| {
        s.contains("markup.bold") || s.contains("markup.italic") || s.contains("markup.quote")
    }) {
        return Tok::Type;
    }
    if any(&|s| s.contains("entity.name.table")) {
        return Tok::Type;
    }
    if any(&|s| s.contains("entity.name.tag")) {
        return Tok::Keyword;
    }
    if any(&|s| {
        s.contains("entity.other.attribute-name")
            || s.contains("entity.other.pseudo-class")
            || s.contains("entity.name.tag.css")
    }) {
        return Tok::Type;
    }
    if any(&|s| {
        s.contains("entity.name.type")
            || s.contains("entity.name.class")
            || s.contains("entity.name.struct")
            || s.contains("entity.name.enum")
            || s.contains("entity.name.interface")
            || s.contains("entity.name.namespace")
            || s.contains("entity.name.impl")
            || s.contains("entity.other.inherited-class")
            || s.contains("support.type")
            || s.contains("support.class")
            || s.contains("support.other.module")
    }) {
        return Tok::Type;
    }
    if let Some(storage) = scopes.iter().rev().find(|s| s.contains("storage.type")) {
        let suffix = storage.split("storage.type").nth(1).unwrap_or("");
        if suffix.contains("function")
            || suffix.contains("class")
            || suffix.contains("interface")
            || suffix.contains("struct")
            || suffix.contains("enum")
            || suffix.contains("impl")
            || suffix.contains("union")
            || suffix.contains("trait")
            || suffix.contains("module")
            || suffix.contains("namespace")
            || suffix.contains("modifier")
            || suffix.contains(".type")
        {
            return Tok::Keyword;
        }
        if suffix.contains("primitive")
            || suffix.contains("builtin")
            || suffix.contains("built-in")
            || suffix.contains("void")
        {
            return Tok::Type;
        }
        if is_primitive_name(text) {
            return Tok::Type;
        }
        return Tok::Keyword;
    }
    if any(&|s| s.contains("keyword.operator")) {
        return Tok::Punct;
    }
    if any(&|s| s.contains("keyword")) {
        return Tok::Keyword;
    }
    if any(&|s| s.contains("storage")) {
        return Tok::Keyword;
    }
    if any(&|s| s.contains("entity.name")) {
        return Tok::Type;
    }
    if any(&|s| s.contains("punctuation")) {
        return Tok::Punct;
    }
    if any(&|s| s.contains("markup.raw")) {
        return Tok::Str;
    }
    Tok::Plain
}

fn is_primitive_name(text: &str) -> bool {
    matches!(
        text,
        "i8" | "i16"
            | "i32"
            | "i64"
            | "i128"
            | "isize"
            | "u8"
            | "u16"
            | "u32"
            | "u64"
            | "u128"
            | "usize"
            | "f32"
            | "f64"
            | "bool"
            | "char"
            | "str"
            | "int"
            | "float"
            | "double"
            | "long"
            | "short"
            | "byte"
            | "void"
            | "signed"
            | "unsigned"
            | "string"
            | "number"
            | "boolean"
            | "object"
            | "any"
            | "never"
            | "unknown"
            | "unit"
            | "real"
            | "integer"
            | "decimal"
            | "rune"
            | "word"
            | "bigint"
            | "symbol"
            | "text"
    )
}

struct CustomSpec {
    keywords: &'static [&'static str],
    types: &'static [&'static str],
    line_comments: &'static [&'static str],
    block_comment: Option<(&'static str, &'static str)>,
    quotes: &'static [char],
    dollar_vars: bool,
    hash_directives: bool,
    here_strings: bool,
    dash_cmdlet: bool,
    case_insensitive: bool,
    double_quote_escape: bool,
}

const POWERSHELL_KEYWORDS: &[&str] = &[
    "function",
    "param",
    "begin",
    "process",
    "end",
    "dynamicparam",
    "clean",
    "if",
    "elseif",
    "else",
    "switch",
    "foreach",
    "for",
    "while",
    "do",
    "until",
    "break",
    "continue",
    "return",
    "try",
    "catch",
    "finally",
    "throw",
    "trap",
    "class",
    "enum",
    "filter",
    "in",
    "exit",
    "new",
    "static",
    "hidden",
    "default",
    "true",
    "false",
    "null",
    "and",
    "or",
    "not",
    "xor",
    "band",
    "bor",
    "bnot",
    "bxor",
    "shl",
    "shr",
    "configuration",
    "workflow",
    "parallel",
    "sequence",
    "data",
    "using",
    "var",
];

const POWERSHELL_TYPES: &[&str] = &[
    "string",
    "int",
    "long",
    "double",
    "single",
    "bool",
    "boolean",
    "decimal",
    "byte",
    "sbyte",
    "char",
    "void",
    "object",
    "psobject",
    "array",
    "hashtable",
    "datetime",
    "timespan",
    "guid",
    "scriptblock",
    "regex",
    "xml",
    "pscustomobject",
    "ipaddress",
    "securestring",
    "uint",
    "ulong",
    "ushort",
    "float",
    "numeric",
];

const VBNET_KEYWORDS: &[&str] = &[
    "dim",
    "as",
    "sub",
    "function",
    "end",
    "if",
    "then",
    "else",
    "elseif",
    "select",
    "case",
    "for",
    "next",
    "each",
    "in",
    "while",
    "do",
    "loop",
    "until",
    "class",
    "module",
    "structure",
    "interface",
    "enum",
    "namespace",
    "imports",
    "public",
    "private",
    "protected",
    "friend",
    "shared",
    "static",
    "readonly",
    "const",
    "byval",
    "byref",
    "optional",
    "overrides",
    "overridable",
    "mustoverride",
    "notinheritable",
    "inherits",
    "implements",
    "new",
    "return",
    "try",
    "catch",
    "finally",
    "throw",
    "using",
    "with",
    "get",
    "set",
    "property",
    "event",
    "delegate",
    "handles",
    "mybase",
    "me",
    "nothing",
    "true",
    "false",
    "and",
    "or",
    "not",
    "xor",
    "mod",
    "is",
    "isnot",
    "resume",
    "goto",
    "exit",
    "continue",
    "of",
    "where",
    "async",
    "await",
    "yield",
    "cbool",
    "cint",
    "cstr",
    "cdbl",
    "clng",
    "cdate",
    "cbyte",
    "cchar",
    "csingle",
    "cdecimal",
    "cobj",
];

const VBNET_TYPES: &[&str] = &[
    "integer", "string", "boolean", "double", "single", "decimal", "long", "short", "byte", "char",
    "date", "object", "guid", "array", "variant", "uinteger", "ulong", "ushort", "sbyte",
];

const THRIFT_KEYWORDS: &[&str] = &[
    "namespace",
    "include",
    "cpp_include",
    "const",
    "typedef",
    "enum",
    "senum",
    "struct",
    "union",
    "exception",
    "service",
    "extends",
    "required",
    "optional",
    "oneway",
    "void",
    "throws",
    "async",
    "true",
    "false",
    "list",
    "set",
    "map",
];

const THRIFT_TYPES: &[&str] = &[
    "bool", "byte", "i16", "i32", "i64", "double", "string", "binary",
];

const VLANG_KEYWORDS: &[&str] = &[
    "module",
    "import",
    "pub",
    "fn",
    "struct",
    "enum",
    "interface",
    "type",
    "const",
    "mut",
    "return",
    "if",
    "else",
    "for",
    "in",
    "match",
    "select",
    "go",
    "spawn",
    "defer",
    "unsafe",
    "or",
    "as",
    "is",
    "none",
    "true",
    "false",
    "nil",
    "break",
    "continue",
    "assert",
    "shared",
    "atomic",
    "lock",
    "rlock",
    "union",
    "static",
    "typeof",
    "sizeof",
    "dump",
    "sql",
    "implements",
    "extern",
];

const VLANG_TYPES: &[&str] = &[
    "int", "string", "bool", "f32", "f64", "u8", "u16", "u32", "u64", "u128", "i8", "i16", "i32",
    "i64", "i128", "isize", "usize", "byte", "char", "voidptr", "any", "rune",
];

fn custom_spec(lang: Lang) -> Option<CustomSpec> {
    let spec = match lang {
        Lang::PowerShell => CustomSpec {
            keywords: POWERSHELL_KEYWORDS,
            types: POWERSHELL_TYPES,
            line_comments: &["#"],
            block_comment: Some(("<#", "#>")),
            quotes: &['\'', '"'],
            dollar_vars: true,
            hash_directives: false,
            here_strings: true,
            dash_cmdlet: true,
            case_insensitive: true,
            double_quote_escape: false,
        },
        Lang::VbNet => CustomSpec {
            keywords: VBNET_KEYWORDS,
            types: VBNET_TYPES,
            line_comments: &["'"],
            block_comment: None,
            quotes: &['"'],
            dollar_vars: false,
            hash_directives: true,
            here_strings: false,
            dash_cmdlet: false,
            case_insensitive: true,
            double_quote_escape: true,
        },
        Lang::Thrift => CustomSpec {
            keywords: THRIFT_KEYWORDS,
            types: THRIFT_TYPES,
            line_comments: &["//", "#"],
            block_comment: Some(("/*", "*/")),
            quotes: &['\'', '"'],
            dollar_vars: false,
            hash_directives: false,
            here_strings: false,
            dash_cmdlet: false,
            case_insensitive: false,
            double_quote_escape: false,
        },
        Lang::Vlang => CustomSpec {
            keywords: VLANG_KEYWORDS,
            types: VLANG_TYPES,
            line_comments: &["//"],
            block_comment: Some(("/*", "*/")),
            quotes: &['\'', '"', '`'],
            dollar_vars: false,
            hash_directives: false,
            here_strings: false,
            dash_cmdlet: false,
            case_insensitive: false,
            double_quote_escape: false,
        },
        _ => return None,
    };
    Some(spec)
}

fn match_at(c: &[char], i: usize, pat: &str) -> bool {
    pat.chars()
        .enumerate()
        .all(|(k, ch)| c.get(i + k) == Some(&ch))
}

fn find_seq(c: &[char], from: usize, pat: &str) -> Option<usize> {
    let p: Vec<char> = pat.chars().collect();
    if p.is_empty() || from >= c.len() {
        return None;
    }
    (from..=c.len() - p.len()).find(|&j| c[j..j + p.len()] == p[..])
}

fn custom_line(spec: &CustomSpec, text: &str, state: LexState) -> (Vec<Span>, LexState) {
    let c: Vec<char> = text.chars().collect();
    let n = c.len();
    let mut spans: Vec<Span> = Vec::new();
    let mut i = 0usize;

    match state {
        LexState::BlockComment(end) => {
            if let Some(pos) = find_seq(&c, 0, end) {
                let e = pos + end.chars().count();
                push_span(&mut spans, Tok::Comment, 0, e);
                i = e;
            } else {
                push_span(&mut spans, Tok::Comment, 0, n);
                return (spans, LexState::BlockComment(end));
            }
        }
        LexState::CustomStr(end) => {
            if let Some(pos) = find_seq(&c, 0, end) {
                let e = pos + end.chars().count();
                push_span(&mut spans, Tok::Str, 0, e);
                i = e;
            } else {
                push_span(&mut spans, Tok::Str, 0, n);
                return (spans, LexState::CustomStr(end));
            }
        }
        _ => {}
    }

    while i < n {
        let ch = c[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if let Some(lc) = spec.line_comments.iter().find(|lc| match_at(&c, i, lc)) {
            let _ = lc;
            push_span(&mut spans, Tok::Comment, i, n);
            break;
        }
        if let Some((open, close)) = spec.block_comment {
            if match_at(&c, i, open) {
                if let Some(pos) = find_seq(&c, i + open.chars().count(), close) {
                    let e = pos + close.chars().count();
                    push_span(&mut spans, Tok::Comment, i, e);
                    i = e;
                    continue;
                }
                push_span(&mut spans, Tok::Comment, i, n);
                return (spans, LexState::BlockComment(close));
            }
        }
        if spec.here_strings && ch == '@' && i + 1 < n && (c[i + 1] == '"' || c[i + 1] == '\'') {
            let close = if c[i + 1] == '"' { "\"@" } else { "'@" };
            push_span(&mut spans, Tok::Str, i, n);
            return (spans, LexState::CustomStr(close));
        }
        if spec.quotes.contains(&ch) {
            let mut j = i + 1;
            while j < n {
                if c[j] == '\\' && j + 1 < n {
                    j += 2;
                    continue;
                }
                if c[j] == ch {
                    if spec.double_quote_escape && j + 1 < n && c[j + 1] == ch {
                        j += 2;
                        continue;
                    }
                    j += 1;
                    break;
                }
                j += 1;
            }
            push_span(&mut spans, Tok::Str, i, j);
            i = j;
            continue;
        }
        if spec.dollar_vars && ch == '$' {
            let mut j = i + 1;
            if j < n && (c[j] == '{' || c[j] == '(') {
                let close = if c[j] == '{' { '}' } else { ')' };
                j += 1;
                while j < n && c[j] != close {
                    j += 1;
                }
                if j < n {
                    j += 1;
                }
            } else {
                while j < n && (c[j].is_alphanumeric() || matches!(c[j], '_' | ':' | '?')) {
                    j += 1;
                }
            }
            push_span(&mut spans, Tok::Prop, i, j);
            i = j;
            continue;
        }
        if spec.hash_directives && ch == '#' {
            push_span(&mut spans, Tok::Macro, i, n);
            break;
        }
        if ch.is_ascii_digit() {
            let mut j = i + 1;
            while j < n && (c[j].is_ascii_alphanumeric() || c[j] == '_' || c[j] == '.') {
                j += 1;
            }
            push_span(&mut spans, Tok::Num, i, j);
            i = j;
            continue;
        }
        if ch.is_alphabetic() || ch == '_' {
            let mut j = i + 1;
            while j < n && (c[j].is_alphanumeric() || c[j] == '_') {
                j += 1;
            }
            let mut cmdlet = false;
            if spec.dash_cmdlet && j + 1 < n && c[j] == '-' && c[j + 1].is_alphabetic() {
                cmdlet = true;
                j += 1;
                while j < n && (c[j].is_alphanumeric() || c[j] == '-') {
                    j += 1;
                }
            }
            let word: String = c[i..j].iter().collect();
            let key = if spec.case_insensitive {
                word.to_ascii_lowercase()
            } else {
                word
            };
            let mut tok = Tok::Plain;
            if !cmdlet && spec.keywords.contains(&key.as_str()) {
                tok = Tok::Keyword;
            } else if !cmdlet && spec.types.contains(&key.as_str()) {
                tok = Tok::Type;
            } else {
                let mut k = j;
                while k < n && c[k] == ' ' {
                    k += 1;
                }
                let call = cmdlet || (k < n && c[k] == '(');
                if call {
                    tok = Tok::Func;
                }
            }
            push_span(&mut spans, tok, i, j);
            i = j;
            continue;
        }
        push_span(&mut spans, Tok::Punct, i, i + 1);
        i += 1;
    }
    (spans, LexState::Normal)
}

/// Convenience for chat code blocks: tokenize a full snippet.
pub fn highlight_snippet(lang: Lang, code: &str) -> Vec<Vec<Span>> {
    let lines: Vec<String> = code.lines().map(|l| l.to_string()).collect();
    Highlighter::new(lang).highlight(&lines)
}
