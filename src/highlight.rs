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
    trim_trailing_whitespace(&mut spans, text);
    (spans, LexState::Grammar(Box::new(gs)))
}

fn trim_trailing_whitespace(spans: &mut Vec<Span>, text: &str) {
    if spans.is_empty() {
        return;
    }
    let chars: Vec<char> = text.chars().collect();
    let mut merged: Vec<Span> = Vec::with_capacity(spans.len());
    for mut s in spans.drain(..) {
        while s.end > s.start
            && chars
                .get(s.end - 1)
                .map(|c| c.is_whitespace())
                .unwrap_or(false)
        {
            s.end -= 1;
        }
        if s.end <= s.start {
            continue;
        }
        if let Some(prev) = merged.last_mut() {
            if prev.tok == s.tok && prev.end == s.start {
                prev.end = s.end;
                continue;
            }
        }
        merged.push(s);
    }
    *spans = merged;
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
    // PHP embedded in HTML inherits the surrounding tag/attribute scopes
    // (for example a double-quoted attribute value around `<?php ... ?>`);
    // classify against the innermost PHP region only.
    let scopes = match scopes.iter().rposition(|s| {
        *s == "source.php" || (s.starts_with("meta.embedded.") && s.ends_with(".php"))
    }) {
        Some(i) => &scopes[i..],
        None => scopes,
    };
    let any = |pred: &dyn Fn(&str) -> bool| scopes.iter().any(|s| pred(s));

    if any(&|s| s.contains("comment.block.documentation.python")) {
        return Tok::Str;
    }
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
            || s.contains("doctype")
            || s.contains("punctuation.section.embedded")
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
            || s.contains("variable.other.sass")
            || s.contains("variable.declaration.sass")
            || s.contains("support.type.property-name")
            || s.contains("meta.property-name")
            || s.contains("variable.other.readwrite.alias")
            || s.contains("variable.other.php")
            || s.contains("variable.parameter.php")
            || s.contains("meta.property.object")
            || (s.contains("entity.other.attribute-name") && !s.ends_with(".css"))
    }) {
        return Tok::Prop;
    }
    if any(&|s| {
        (s.starts_with("string") || s.starts_with("meta.string"))
            && (!s.contains("string.unquoted")
                || s.contains("heredoc")
                || s.contains("string.unquoted.block"))
    }) {
        return Tok::Str;
    }
    if scopes.iter().any(|s| s.ends_with(".php")) {
        // The PHP grammar scopes language constructs (array, echo, isset,
        // include, ...) as functions and a few modern keywords as constants
        // or function calls; they are keywords to the reader.
        let construct = scopes
            .iter()
            .any(|s| s.contains("support.function.construct") || s.contains("constant.class.php"));
        let named = scopes
            .iter()
            .any(|s| s.starts_with("variable.other") || s.starts_with("variable.parameter"));
        if construct || (!named && PHP_SOFT_KEYWORDS.contains(&text.trim())) {
            return Tok::Keyword;
        }
    }
    if any(&|s| s.contains("constant.numeric") || s.contains("keyword.other.unit")) {
        return Tok::Num;
    }
    if any(&|s| s.contains("support.constant.color")) {
        return Tok::Type;
    }
    if any(&|s| {
        s.contains("constant.language")
            || s.contains("constant.other.keywords")
            || s.contains("variable.language")
    }) {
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
    if any(&|s| {
        s.contains("markup.heading")
            || s.contains("entity.name.section")
            || s.contains("entity.section")
    }) {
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
        let word = text.trim();
        if !word.is_empty() && word.chars().all(|c| c.is_alphabetic() || c == '_') {
            return Tok::Keyword;
        }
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

/// PHP keywords the bundled grammar does not scope as keywords.
const PHP_SOFT_KEYWORDS: &[&str] = &["match", "fn", "enum", "readonly"];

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
    if p.is_empty() || from >= c.len() || p.len() > c.len() {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn find(spans: &[Span], tok: Tok) -> Option<&Span> {
        spans.iter().find(|s| s.tok == tok)
    }

    fn words(h: &Highlighter, text: &str) -> Vec<(Tok, String)> {
        let (spans, _) = h.line(text, LexState::Normal);
        let chars: Vec<char> = text.chars().collect();
        spans
            .into_iter()
            .map(|s| (s.tok, chars[s.start..s.end].iter().collect()))
            .collect()
    }

    #[test]
    fn toml_dangling_ident_does_not_panic() {
        let h = Highlighter::new(Lang::Toml);
        let (spans, _) = h.line("version", LexState::Normal);
        assert!(spans.iter().all(|s| s.start <= s.end && s.end <= 7));
        let (spans, _) = h.line("name = \"oxicode\"", LexState::Normal);
        assert!(find(&spans, Tok::Prop).is_some());
        assert!(find(&spans, Tok::Str).is_some());
    }

    #[test]
    fn every_language_survives_hostile_lines() {
        let languages = [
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
            Lang::Ruby,
            Lang::Perl,
            Lang::Kotlin,
            Lang::PowerShell,
        ];
        let lines = [
            "",
            " ",
            "#",
            "#!",
            "r#\"",
            "r##\"x",
            "\"unterminated",
            "'",
            "/*",
            "*/",
            "```",
            "version",
            "name = ",
            "=",
            "a.b.",
            "::",
            "<",
            "?",
            "@",
            "0x",
            "emoji 🙂",
            "\t\t",
            "fn main() {",
            "let x = r#\"text",
            "key = \"\"\"",
            "\\\\",
            "\"\"\"",
        ];
        let legacy_states = [
            LexState::Normal,
            LexState::BlockComment("*/"),
            LexState::Str('"'),
            LexState::RawStr(1),
            LexState::RawStr(2),
            LexState::Triple('"'),
            LexState::Template,
            LexState::Fence,
        ];
        for lang in languages {
            let h = Highlighter::new(lang);
            for state in &legacy_states {
                for a in lines {
                    let (spans, _) = h.line(a, state.clone());
                    let n = a.chars().count();
                    for s in spans {
                        assert!(s.start <= s.end, "{lang:?} {a:?}");
                        assert!(s.end <= n, "{lang:?} {a:?}");
                    }
                }
            }
            for a in lines {
                for b in lines {
                    let text = format!("{a}{b}");
                    let (spans, _) = h.line(&text, LexState::Normal);
                    let n = text.chars().count();
                    for s in spans {
                        assert!(s.start <= s.end, "{lang:?} {text:?}");
                        assert!(s.end <= n, "{lang:?} {text:?}");
                    }
                    let lines_vec = vec![a.to_string(), b.to_string()];
                    for (line, spans) in lines_vec.iter().zip(h.highlight(&lines_vec)) {
                        let n = line.chars().count();
                        for s in spans {
                            assert!(s.start <= s.end, "{lang:?} {line:?}");
                            assert!(s.end <= n, "{lang:?} {line:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn rust_keywords_strings_comments() {
        let h = Highlighter::new(Lang::Rust);
        let (spans, _) = h.line("let x: i32 = \"hi\"; // note", LexState::Normal);
        assert!(find(&spans, Tok::Keyword).is_some());
        assert!(find(&spans, Tok::Type).is_some());
        assert!(find(&spans, Tok::Str).is_some());
        assert!(find(&spans, Tok::Comment).is_some());
    }

    #[test]
    fn rust_block_comment_carries_state() {
        let h = Highlighter::new(Lang::Rust);
        let (s1, st) = h.line("/* start", LexState::Normal);
        assert_ne!(st, LexState::Normal);
        assert_eq!(s1[0].tok, Tok::Comment);
        let (s2, _) = h.line("still here */ let y = 1;", st);
        assert_eq!(s2[0].tok, Tok::Comment);
        assert!(s2.iter().any(|s| s.tok == Tok::Keyword));
        assert!(s2.iter().any(|s| s.tok == Tok::Num));
    }

    #[test]
    fn rust_raw_string_spans_lines() {
        let h = Highlighter::new(Lang::Rust);
        let (_, st) = h.line("let s = r#\"hello", LexState::Normal);
        assert_ne!(st, LexState::Normal);
        let (spans, _) = h.line("world\"#;", st);
        assert_eq!(spans[0].tok, Tok::Str);
    }

    #[test]
    fn js_template_literal_state() {
        let h = Highlighter::new(Lang::JavaScript);
        let (_, st) = h.line("const a = `one", LexState::Normal);
        assert_ne!(st, LexState::Normal);
        let (spans, _) = h.line("two`;", st);
        assert_eq!(spans[0].tok, Tok::Str);
    }

    #[test]
    fn python_triple_quote() {
        let h = Highlighter::new(Lang::Python);
        let (_, st) = h.line("doc = \"\"\"hello", LexState::Normal);
        assert_ne!(st, LexState::Normal);
        let (spans, _) = h.line("world\"\"\"", st);
        assert!(!spans.is_empty());
        assert!(spans.iter().all(|s| s.tok == Tok::Str));
    }

    #[test]
    fn python_requires_actual_triple_quotes() {
        let h = Highlighter::new(Lang::Python);
        let (spans, st) = h.line("doc = \"\"", LexState::Normal);
        assert!(spans.iter().any(|s| s.tok == Tok::Str));
        let (next, _) = h.line("x = 1", st);
        assert!(!next.iter().any(|s| s.tok == Tok::Str));
    }

    #[test]
    fn markdown_headings_and_fences() {
        let h = Highlighter::new(Lang::Markdown);
        let (s1, _) = h.line("# Title", LexState::Normal);
        assert_eq!(s1[0].tok, Tok::Heading);
        let lines = vec![
            "```rust".to_string(),
            "let x = 1;".to_string(),
            "```".to_string(),
            "```unknown".to_string(),
            "plain body".to_string(),
            "```".to_string(),
        ];
        let spans = h.highlight(&lines);
        assert!(spans[1].iter().any(|s| s.tok == Tok::Keyword));
        assert!(spans[1].iter().any(|s| s.tok == Tok::Num));
        assert!(spans[4].iter().any(|s| s.tok == Tok::Str));
    }

    #[test]
    fn function_calls_are_distinct() {
        let h = Highlighter::new(Lang::Rust);
        let (spans, _) = h.line("fn main() { println!(\"hi\"); }", LexState::Normal);
        assert!(spans.iter().any(|s| s.tok == Tok::Func && s.start == 3));
        assert!(spans.iter().any(|s| s.tok == Tok::Macro));
    }

    #[test]
    fn spans_never_exceed_line() {
        let h = Highlighter::new(Lang::TypeScript);
        let lines = vec![
            "const s = `multi".to_string(),
            "line ${x}`; // done".to_string(),
            "/* block".to_string(),
            "end */ function f(a) { return a; }".to_string(),
        ];
        let spans = h.highlight(&lines);
        for (line, spans) in lines.iter().zip(spans) {
            let n = line.chars().count();
            for s in spans {
                assert!(s.end <= n, "span {:?} beyond {n} in {line:?}", s);
                assert!(s.start <= s.end);
            }
        }
    }

    #[test]
    fn typescript_types_and_numbers() {
        let h = Highlighter::new(Lang::TypeScript);
        let (spans, _) = h.line("const n: number = 42;", LexState::Normal);
        assert!(spans.iter().any(|s| s.tok == Tok::Num));
        assert!(spans.iter().any(|s| s.tok == Tok::Keyword));
        assert!(spans.iter().any(|s| s.tok == Tok::Type));
    }

    #[test]
    fn yaml_block_scalar_is_string() {
        let h = Highlighter::new(Lang::Yaml);
        let lines = vec![
            "raw: |".to_string(),
            "  text here".to_string(),
            "next: 1".to_string(),
        ];
        let spans = h.highlight(&lines);
        assert!(spans[1].iter().any(|s| s.tok == Tok::Str));
        assert!(spans[0].iter().any(|s| s.tok == Tok::Prop));
        assert!(spans[2].iter().any(|s| s.tok == Tok::Prop));
    }

    #[test]
    fn ini_section_is_a_heading() {
        let h = Highlighter::new(Lang::Ini);
        let found = words(&h, "[section]");
        assert!(found
            .iter()
            .any(|(t, w)| *t == Tok::Heading && w.contains("section")));
    }

    #[test]
    fn scss_variables_are_props() {
        let h = Highlighter::new(Lang::Scss);
        let found = words(&h, ".a { color: $x; }");
        assert!(found
            .iter()
            .any(|(t, w)| *t == Tok::Prop && w.contains("$x")));
        assert!(found.iter().any(|(t, w)| *t == Tok::Prop && w == "color"));
    }

    #[test]
    fn trailing_whitespace_is_not_colored() {
        let h = Highlighter::new(Lang::Java);
        let found = words(&h, "@Override ");
        assert!(found
            .iter()
            .any(|(t, w)| *t == Tok::Attr && w == "@Override"));
        let hd = Highlighter::new(Lang::Dockerfile);
        let lines = vec!["FROM alpine".to_string(), "RUN cargo build".to_string()];
        let spans = hd.highlight(&lines);
        let chars: Vec<char> = lines[1].chars().collect();
        assert!(spans[1]
            .iter()
            .any(|s| s.tok == Tok::Keyword
                && chars[s.start..s.end].iter().collect::<String>() == "RUN"));
    }

    #[test]
    fn python_docstrings_are_strings() {
        let h = Highlighter::new(Lang::Python);
        let (spans, _) = h.line("\"\"\"docstring\"\"\"", LexState::Normal);
        assert!(spans.iter().any(|s| s.tok == Tok::Str));
        assert!(!spans.iter().any(|s| s.tok == Tok::Comment));
    }

    #[test]
    fn css_named_colors_are_types() {
        let h = Highlighter::new(Lang::Css);
        let found = words(&h, "a { color: red; }");
        assert!(found.iter().any(|(t, w)| *t == Tok::Type && w == "red"));
        assert!(found.iter().any(|(t, w)| *t == Tok::Prop && w == "color"));
    }

    #[test]
    fn elixir_keyword_atoms_are_keywords() {
        let h = Highlighter::new(Lang::Elixir);
        let found = words(&h, "def f(x), do: x + 1");
        assert!(found.iter().any(|(t, w)| *t == Tok::Keyword && w == "do:"));
        assert!(found.iter().any(|(t, w)| *t == Tok::Num && w == "1"));
    }

    #[test]
    fn legacy_lex_state_values_are_accepted() {
        let h = Highlighter::new(Lang::Rust);
        let (spans, _) = h.line("fn a() {}", LexState::BlockComment("*/"));
        assert!(spans.iter().any(|s| s.tok == Tok::Keyword));
        let (spans, _) = h.line("", LexState::Str('"'));
        assert!(spans.is_empty());
    }

    #[test]
    fn web_language_scopes_resolve_in_bundled_syntax_set() {
        for lang in [Lang::Html, Lang::Css, Lang::JavaScript, Lang::Php] {
            let scope = syntax_scope(lang).expect("web language has a scope");
            let found = Scope::new(scope)
                .ok()
                .and_then(|s| syntaxes().find_syntax_by_scope(s));
            assert!(
                found.is_some(),
                "{:?}: scope {scope} is not in the set",
                lang
            );
            assert!(Highlighter::new(lang).syntax.is_some());
        }
    }

    #[test]
    fn php_variables_builtins_and_tags_are_classified() {
        let h = Highlighter::new(Lang::Php);
        let found = words(&h, "<?php echo strlen($s) . 'z' . $x; ?>");
        assert!(found.iter().any(|(t, w)| *t == Tok::Macro && w == "<?php"));
        assert!(found.iter().any(|(t, w)| *t == Tok::Macro && w == "?>"));
        assert!(found.iter().any(|(t, w)| *t == Tok::Func && w == "strlen"));
        assert!(found.iter().any(|(t, w)| *t == Tok::Prop && w == "$s"));
        assert!(found.iter().any(|(t, w)| *t == Tok::Prop && w == "$x"));
        assert!(found.iter().any(|(t, w)| *t == Tok::Punct && w == "."));
        assert!(found.iter().any(|(t, w)| *t == Tok::Str && w == "'z'"));
    }

    #[test]
    fn javascript_language_keywords_and_members_are_classified() {
        let h = Highlighter::new(Lang::JavaScript);
        let found = words(&h, "class C extends B { m() { super(); this.y = 1; } }");
        assert!(found
            .iter()
            .any(|(t, w)| *t == Tok::Keyword && w == "super"));
        assert!(found.iter().any(|(t, w)| *t == Tok::Keyword && w == "this"));
        assert!(found.iter().any(|(t, w)| *t == Tok::Prop && w == "y"));
        assert!(found.iter().any(|(t, w)| *t == Tok::Type && w == "C"));
    }

    #[test]
    fn html_doctype_has_its_own_token() {
        let h = Highlighter::new(Lang::Html);
        let found = words(&h, "<!DOCTYPE html>");
        assert!(found
            .iter()
            .any(|(t, w)| *t == Tok::Macro && w.contains("DOCTYPE")));
    }

    fn php_tokens(lines: &[&str]) -> Vec<(Tok, String)> {
        let h = Highlighter::new(Lang::Php);
        let owned: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
        let mut out = Vec::new();
        for (line, spans) in owned.iter().zip(h.highlight(&owned)) {
            let chars: Vec<char> = line.chars().collect();
            for s in spans {
                out.push((s.tok, chars[s.start..s.end].iter().collect::<String>()));
            }
        }
        out
    }

    fn has(found: &[(Tok, String)], tok: Tok, word: &str) -> bool {
        found.iter().any(|(t, w)| *t == tok && w == word)
    }

    #[test]
    fn php_sidebar_snippet_gets_distinct_token_classes() {
        let found = php_tokens(&[
            "<?php",
            "/**",
            " * Register sidebars",
            " */",
            "function register_ai_child_starter_theme_sidebars() {",
            "    $sidebars = array(",
            "        'My Custom Sidebar',",
            "        'Footer Content',",
            "    );",
            "    foreach ( $sidebars as $sidebar ) {",
            "        $id = strtolower( str_replace( ' ', '-', $sidebar ) );",
            "        register_sidebar( array(",
            "            'id'   => sanitize_title( $id ),",
            "            'name' => $sidebar,",
            "        ) );",
            "    }",
            "}",
            "add_action( 'widgets_init', 'register_ai_child_starter_theme_sidebars', 11 );",
            "$label = $prefix . $sidebar;",
            "?>",
        ]);
        assert!(has(&found, Tok::Macro, "<?php"));
        assert!(has(&found, Tok::Macro, "?>"));
        assert!(found
            .iter()
            .any(|(t, w)| *t == Tok::Comment && w.contains("Register sidebars")));
        for kw in ["function", "array", "foreach", "as"] {
            assert!(has(&found, Tok::Keyword, kw), "keyword {kw} in {found:?}");
        }
        for func in [
            "register_ai_child_starter_theme_sidebars",
            "strtolower",
            "str_replace",
            "register_sidebar",
            "sanitize_title",
            "add_action",
        ] {
            assert!(has(&found, Tok::Func, func), "func {func} in {found:?}");
        }
        for var in ["$sidebars", "$sidebar", "$id"] {
            assert!(has(&found, Tok::Prop, var), "variable {var} in {found:?}");
        }
        for text in [
            "'My Custom Sidebar'",
            "' '",
            "'-'",
            "'widgets_init'",
            "'register_ai_child_starter_theme_sidebars'",
        ] {
            assert!(has(&found, Tok::Str, text), "string {text} in {found:?}");
        }
        assert!(has(&found, Tok::Num, "11"));
        for op in ["=", "=>", "."] {
            assert!(has(&found, Tok::Punct, op), "operator {op} in {found:?}");
        }
    }

    #[test]
    fn php_word_operators_and_constructs_are_keywords() {
        let found = php_tokens(&[
            "<?php",
            "if ($x instanceof Bar and !empty($items) or $y xor $z) { echo 'hi'; }",
            "include_once 'a.php';",
            "array_walk($a, fn($v) => $v);",
            "$m = match ($x) { 1 => 'a' };",
            "enum Suit: string { case Hearts = 'H'; }",
            "readonly class Point {}",
            "$c = Foo::class;",
            "$match = 1;",
        ]);
        for kw in [
            "if",
            "instanceof",
            "and",
            "or",
            "xor",
            "empty",
            "echo",
            "include_once",
            "fn",
            "match",
            "enum",
            "readonly",
            "class",
        ] {
            assert!(has(&found, Tok::Keyword, kw), "keyword {kw} in {found:?}");
        }
        assert!(!has(&found, Tok::Func, "match"));
        assert!(!has(&found, Tok::Num, "class"));
        assert!(has(&found, Tok::Prop, "$match"));
        assert!(has(&found, Tok::Func, "array_walk"));
    }

    #[test]
    fn php_inside_html_attributes_keeps_php_classes() {
        let found = php_tokens(&[
            "<div class=\"<?php echo esc_attr( $key ); ?>\">x</div>",
            "<a href=\"<?= get_permalink($post) ?>\">link</a>",
        ]);
        for kw in ["echo", "div"] {
            assert!(has(&found, Tok::Keyword, kw), "keyword {kw} in {found:?}");
        }
        for func in ["esc_attr", "get_permalink"] {
            assert!(has(&found, Tok::Func, func), "func {func} in {found:?}");
        }
        for var in ["$key", "$post"] {
            assert!(has(&found, Tok::Prop, var), "variable {var} in {found:?}");
        }
        for tag in ["<?php", "<?=", "?>"] {
            assert!(has(&found, Tok::Macro, tag), "tag {tag} in {found:?}");
        }
        assert!(has(&found, Tok::Str, "\""));
        assert!(has(&found, Tok::Prop, "class"));
    }
}
