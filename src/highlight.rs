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
}

const RUST_KW: &[&str] = &[
    "as",
    "async",
    "await",
    "break",
    "const",
    "continue",
    "crate",
    "dyn",
    "else",
    "enum",
    "extern",
    "false",
    "fn",
    "for",
    "if",
    "impl",
    "in",
    "let",
    "loop",
    "match",
    "mod",
    "move",
    "mut",
    "pub",
    "ref",
    "return",
    "self",
    "Self",
    "static",
    "struct",
    "super",
    "trait",
    "true",
    "type",
    "unsafe",
    "use",
    "where",
    "while",
    "yield",
    "macro_rules",
];

const RUST_TY: &[&str] = &[
    "String", "Vec", "Option", "Result", "Box", "Rc", "Arc", "HashMap", "HashSet", "BTreeMap",
    "BTreeSet", "Some", "None", "Ok", "Err", "i8", "i16", "i32", "i64", "i128", "isize", "u8",
    "u16", "u32", "u64", "u128", "usize", "f32", "f64", "bool", "char", "str", "Path", "PathBuf",
];

const JS_KW: &[&str] = &[
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "from",
    "function",
    "get",
    "if",
    "import",
    "in",
    "instanceof",
    "let",
    "new",
    "null",
    "of",
    "return",
    "set",
    "static",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "undefined",
    "var",
    "void",
    "while",
    "with",
    "yield",
    "interface",
    "type",
    "enum",
    "implements",
    "declare",
    "readonly",
    "namespace",
    "abstract",
    "as",
    "satisfies",
    "keyof",
    "infer",
    "asserts",
    "never",
    "unknown",
    "any",
];

const PY_KW: &[&str] = &[
    "def", "class", "return", "if", "elif", "else", "for", "while", "import", "from", "as", "pass",
    "with", "try", "except", "finally", "raise", "lambda", "None", "True", "False", "and", "or",
    "not", "in", "is", "global", "nonlocal", "del", "yield", "async", "await", "match", "case",
    "assert", "break", "continue",
];

const PY_TY: &[&str] = &[
    "int", "float", "str", "bool", "list", "dict", "set", "tuple", "bytes", "object", "Any",
    "Optional", "List", "Dict", "Tuple", "Callable", "Iterable", "Iterator",
];

const GO_KW: &[&str] = &[
    "package",
    "import",
    "func",
    "var",
    "const",
    "type",
    "struct",
    "interface",
    "map",
    "chan",
    "go",
    "defer",
    "select",
    "case",
    "default",
    "switch",
    "if",
    "else",
    "for",
    "range",
    "break",
    "continue",
    "return",
    "nil",
    "true",
    "false",
    "fallthrough",
    "goto",
];

const GO_TY: &[&str] = &[
    "string",
    "int",
    "int8",
    "int16",
    "int32",
    "int64",
    "uint",
    "uint8",
    "uint16",
    "uint32",
    "uint64",
    "byte",
    "rune",
    "float32",
    "float64",
    "complex64",
    "complex128",
    "bool",
    "error",
    "any",
    "append",
    "len",
    "cap",
    "make",
    "new",
];

const C_KW: &[&str] = &[
    "auto",
    "break",
    "case",
    "char",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extern",
    "float",
    "for",
    "goto",
    "if",
    "inline",
    "int",
    "long",
    "register",
    "return",
    "short",
    "signed",
    "sizeof",
    "static",
    "struct",
    "switch",
    "typedef",
    "union",
    "unsigned",
    "void",
    "volatile",
    "while",
    "class",
    "namespace",
    "public",
    "private",
    "protected",
    "virtual",
    "template",
    "typename",
    "new",
    "delete",
    "this",
    "nullptr",
    "true",
    "false",
    "using",
    "throw",
    "try",
    "catch",
    "constexpr",
    "override",
    "final",
    "package",
    "import",
    "extends",
    "implements",
    "final",
    "abstract",
    "interface",
    "throws",
    "synchronized",
];

const SH_KW: &[&str] = &[
    "if", "then", "else", "fi", "for", "do", "done", "case", "esac", "function", "echo", "export",
    "cd", "set", "unset", "local", "return", "exit", "while", "in", "elif",
];

const TOML_KW: &[&str] = &["true", "false"];
const JSON_KW: &[&str] = &["true", "false", "null"];

fn keywords(lang: Lang) -> (&'static [&'static str], &'static [&'static str]) {
    match lang {
        Lang::Rust => (RUST_KW, RUST_TY),
        Lang::JavaScript | Lang::TypeScript => (JS_KW, &[]),
        Lang::Python => (PY_KW, PY_TY),
        Lang::Go => (GO_KW, GO_TY),
        Lang::C | Lang::Cpp | Lang::Java => (C_KW, &[]),
        Lang::Shell => (SH_KW, &[]),
        Lang::Toml | Lang::Yaml => (TOML_KW, &[]),
        Lang::Json => (JSON_KW, &[]),
        _ => (&[], &[]),
    }
}

fn line_comment(lang: Lang) -> Option<&'static str> {
    match lang {
        Lang::Rust
        | Lang::JavaScript
        | Lang::TypeScript
        | Lang::Go
        | Lang::C
        | Lang::Cpp
        | Lang::Java => Some("//"),
        Lang::Python | Lang::Shell | Lang::Toml | Lang::Yaml => Some("#"),
        Lang::Css => None,
        _ => None,
    }
}

fn block_comment(lang: Lang) -> Option<(&'static str, &'static str)> {
    match lang {
        Lang::Rust
        | Lang::JavaScript
        | Lang::TypeScript
        | Lang::Go
        | Lang::C
        | Lang::Cpp
        | Lang::Java
        | Lang::Css => Some(("/*", "*/")),
        Lang::Html => Some(("<!--", "-->")),
        _ => None,
    }
}

fn starts_at(c: &[char], i: usize, pat: &str) -> bool {
    let p: Vec<char> = pat.chars().collect();
    if i + p.len() > c.len() {
        return false;
    }
    p.iter().enumerate().all(|(k, ch)| c[i + k] == *ch)
}

fn find_from(c: &[char], from: usize, pat: &str) -> Option<usize> {
    let p: Vec<char> = pat.chars().collect();
    if p.is_empty() {
        return None;
    }
    let mut i = from;
    while i + p.len() <= c.len() {
        if p.iter().enumerate().all(|(k, ch)| c[i + k] == *ch) {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn is_ident_start(ch: char) -> bool {
    ch.is_alphabetic() || ch == '_'
}

fn is_ident(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

pub struct Highlighter {
    pub lang: Lang,
}

impl Highlighter {
    pub fn new(lang: Lang) -> Self {
        Self { lang }
    }

    pub fn highlight(&self, lines: &[String]) -> Vec<Vec<Span>> {
        let mut state = LexState::Normal;
        let mut out = Vec::with_capacity(lines.len());
        for line in lines {
            let (spans, next) = self.line(line, state.clone());
            out.push(spans);
            state = next;
        }
        out
    }

    /// Highlight one line continuing from `state`; returns spans and the state
    /// at the end of the line.
    pub fn line(&self, text: &str, state: LexState) -> (Vec<Span>, LexState) {
        let c: Vec<char> = text.chars().collect();
        if self.lang == Lang::Markdown {
            return markdown_line(&c, state);
        }
        let mut state = state;
        let mut out: Vec<Span> = Vec::new();
        let mut i = 0usize;
        let len = c.len();

        loop {
            match state {
                LexState::Normal => break,
                LexState::BlockComment(end) => match find_from(&c, i, end) {
                    Some(p) => {
                        out.push(Span {
                            tok: Tok::Comment,
                            start: i,
                            end: p + end.chars().count(),
                        });
                        i = p + end.chars().count();
                        state = LexState::Normal;
                    }
                    None => {
                        out.push(Span {
                            tok: Tok::Comment,
                            start: i,
                            end: len,
                        });
                        return (out, LexState::BlockComment(end));
                    }
                },
                LexState::Str(q) => {
                    let mut j = i;
                    let mut closed = false;
                    while j < len {
                        if c[j] == '\\' {
                            j += 2;
                            continue;
                        }
                        if c[j] == q {
                            j += 1;
                            closed = true;
                            break;
                        }
                        j += 1;
                    }
                    let end = j.min(len);
                    out.push(Span {
                        tok: Tok::Str,
                        start: i,
                        end,
                    });
                    i = end;
                    if closed {
                        state = LexState::Normal;
                    } else {
                        return (out, LexState::Str(q));
                    }
                }
                LexState::Triple(q) => {
                    let pat: String = [q, q, q].iter().collect();
                    match find_from(&c, i, &pat) {
                        Some(p) => {
                            let end = p + 3;
                            out.push(Span {
                                tok: Tok::Str,
                                start: i,
                                end,
                            });
                            i = end;
                            state = LexState::Normal;
                        }
                        None => {
                            out.push(Span {
                                tok: Tok::Str,
                                start: i,
                                end: len,
                            });
                            return (out, LexState::Triple(q));
                        }
                    }
                }
                LexState::Template => {
                    let mut j = i;
                    let mut closed = false;
                    while j < len {
                        if c[j] == '\\' {
                            j += 2;
                            continue;
                        }
                        if c[j] == '`' {
                            j += 1;
                            closed = true;
                            break;
                        }
                        j += 1;
                    }
                    let end = j.min(len);
                    out.push(Span {
                        tok: Tok::Str,
                        start: i,
                        end,
                    });
                    i = end;
                    if closed {
                        state = LexState::Normal;
                    } else {
                        return (out, LexState::Template);
                    }
                }
                LexState::RawStr(hashes) => {
                    let pat = format!("\"{}", "#".repeat(hashes));
                    match find_from(&c, i, &pat) {
                        Some(p) => {
                            let end = p + pat.chars().count();
                            out.push(Span {
                                tok: Tok::Str,
                                start: i,
                                end,
                            });
                            i = end;
                            state = LexState::Normal;
                        }
                        None => {
                            out.push(Span {
                                tok: Tok::Str,
                                start: i,
                                end: len,
                            });
                            return (out, LexState::RawStr(hashes));
                        }
                    }
                }
                LexState::Fence => {
                    // Markdown fence body: ends only on a closing fence line.
                    if text.trim_start().starts_with("```") {
                        state = LexState::Normal;
                        // fall through to normal handling so the fence styles.
                    } else {
                        out.push(Span {
                            tok: Tok::Str,
                            start: 0,
                            end: len,
                        });
                        return (out, LexState::Fence);
                    }
                }
            }
        }

        if self.lang == Lang::Html {
            return html_line(&c, state);
        }
        if self.lang == Lang::Css {
            return css_line(&c, state);
        }

        let (kw, ty) = keywords(self.lang);
        let lc = line_comment(self.lang);
        let bc = block_comment(self.lang);

        while i < len {
            let ch = c[i];
            if ch.is_whitespace() {
                i += 1;
                continue;
            }
            if let Some(prefix) = lc {
                if starts_at(&c, i, prefix) {
                    out.push(Span {
                        tok: Tok::Comment,
                        start: i,
                        end: len,
                    });
                    return (out, state);
                }
            }
            if let Some((start, end)) = bc {
                if starts_at(&c, i, start) {
                    match find_from(&c, i + start.chars().count(), end) {
                        Some(p) => {
                            let e = p + end.chars().count();
                            out.push(Span {
                                tok: Tok::Comment,
                                start: i,
                                end: e,
                            });
                            i = e;
                            continue;
                        }
                        None => {
                            out.push(Span {
                                tok: Tok::Comment,
                                start: i,
                                end: len,
                            });
                            return (out, LexState::BlockComment(end));
                        }
                    }
                }
            }
            // Python triple-quoted strings
            if self.lang == Lang::Python && (starts_at(&c, i, "\"\"\"") || starts_at(&c, i, "'''"))
            {
                let q = ch;
                let pat: String = [q, q, q].iter().collect();
                match find_from(&c, i + 3, &pat) {
                    Some(p) => {
                        let end = p + 3;
                        out.push(Span {
                            tok: Tok::Str,
                            start: i,
                            end,
                        });
                        i = end;
                        continue;
                    }
                    None => {
                        out.push(Span {
                            tok: Tok::Str,
                            start: i,
                            end: len,
                        });
                        return (out, LexState::Triple(q));
                    }
                }
            }
            // Strings
            if ch == '"' || ch == '\'' {
                // Rust raw / byte strings
                if self.lang == Lang::Rust && ch == '"' && i > 0 && c[i - 1] == 'r' {
                    // handled at ident scan, defensive
                }
                let mut j = i + 1;
                let mut closed = false;
                while j < len {
                    if c[j] == '\\' {
                        j += 2;
                        continue;
                    }
                    if c[j] == ch {
                        j += 1;
                        closed = true;
                        break;
                    }
                    j += 1;
                }
                let end = j.min(len);
                out.push(Span {
                    tok: Tok::Str,
                    start: i,
                    end,
                });
                i = end;
                if !closed {
                    return (out, LexState::Str(ch));
                }
                continue;
            }
            if ch == '`' && matches!(self.lang, Lang::JavaScript | Lang::TypeScript) {
                let mut j = i + 1;
                let mut closed = false;
                while j < len {
                    if c[j] == '\\' {
                        j += 2;
                        continue;
                    }
                    if c[j] == '`' {
                        j += 1;
                        closed = true;
                        break;
                    }
                    j += 1;
                }
                let end = j.min(len);
                out.push(Span {
                    tok: Tok::Str,
                    start: i,
                    end,
                });
                i = end;
                if !closed {
                    return (out, LexState::Template);
                }
                continue;
            }
            // Rust attributes / preprocessor directives
            if ch == '#' && i + 1 < len && (c[i + 1] == '[' || c[i + 1] == '!') {
                let close = find_from(&c, i, "]").unwrap_or(len);
                let end = (close + 1).min(len);
                out.push(Span {
                    tok: Tok::Attr,
                    start: i,
                    end,
                });
                i = end;
                continue;
            }
            if ch == '#' && self.lang == Lang::Rust {
                let close = find_from(&c, i, "]").unwrap_or(len);
                let end = (close + 1).min(len);
                out.push(Span {
                    tok: Tok::Attr,
                    start: i,
                    end,
                });
                i = end;
                continue;
            }
            if ch == '#' && matches!(self.lang, Lang::C | Lang::Cpp) {
                out.push(Span {
                    tok: Tok::Macro,
                    start: i,
                    end: len,
                });
                return (out, state);
            }
            if ch == '@' && matches!(self.lang, Lang::Python | Lang::Java | Lang::TypeScript) {
                let mut j = i + 1;
                while j < len && (is_ident(c[j]) || c[j] == '.') {
                    j += 1;
                }
                out.push(Span {
                    tok: Tok::Attr,
                    start: i,
                    end: j,
                });
                i = j;
                continue;
            }
            // Rust lifetimes / char literals start with '
            if ch == '\'' && self.lang == Lang::Rust {
                // lifetime like 'static
                let mut j = i + 1;
                while j < len && is_ident(c[j]) {
                    j += 1;
                }
                if j < len && c[j] == '\'' && j == i + 2 {
                    out.push(Span {
                        tok: Tok::Str,
                        start: i,
                        end: j + 1,
                    });
                    i = j + 1;
                    continue;
                }
                if j > i + 1 {
                    out.push(Span {
                        tok: Tok::Type,
                        start: i,
                        end: j,
                    });
                    i = j;
                    continue;
                }
            }
            // Numbers
            if ch.is_ascii_digit() {
                let mut j = i;
                while j < len && (c[j].is_ascii_alphanumeric() || c[j] == '_' || c[j] == '.') {
                    // don't swallow a trailing dot before whitespace/punct e.g. `1.foo`
                    if c[j] == '.' && j + 1 < len && !c[j + 1].is_ascii_digit() {
                        break;
                    }
                    j += 1;
                }
                out.push(Span {
                    tok: Tok::Num,
                    start: i,
                    end: j,
                });
                i = j;
                continue;
            }
            // Identifiers
            if is_ident_start(ch) {
                // Rust raw strings r"..." / r#"..."# / br#"..."#
                if self.lang == Lang::Rust {
                    let mut j = i;
                    if c[j] == 'b' || c[j] == 'r' {
                        j += 1;
                    }
                    if c[i] == 'r' || (c[i] == 'b' && j < len && c[j] == 'r') {
                        let mut hashes = 0;
                        let mut k = j;
                        while k < len && c[k] == '#' {
                            hashes += 1;
                            k += 1;
                        }
                        if k < len && c[k] == '"' {
                            let pat = format!("\"{}", "#".repeat(hashes));
                            if let Some(p) = find_from(&c, k + 1, &pat) {
                                let end = (p + pat.chars().count()).min(len);
                                out.push(Span {
                                    tok: Tok::Str,
                                    start: i,
                                    end,
                                });
                                i = end;
                                continue;
                            }
                            out.push(Span {
                                tok: Tok::Str,
                                start: i,
                                end: len,
                            });
                            return (out, LexState::RawStr(hashes));
                        }
                    }
                }
                let mut j = i;
                while j < len && is_ident(c[j]) {
                    j += 1;
                }
                let word: String = c[i..j].iter().collect();
                let mut k = j;
                while k < len && c[k] == ' ' {
                    k += 1;
                }
                let followed_by_paren = k < len && c[k] == '(';
                let followed_by_bang = k < len && c[k] == '!';
                let preceded_dot = i > 0 && c[i - 1] == '.';
                let tok = if kw.contains(&word.as_str()) {
                    Tok::Keyword
                } else if ty.contains(&word.as_str()) {
                    Tok::Type
                } else if self.lang == Lang::Toml && j < len && c[j] == '=' && i == 0 {
                    Tok::Prop
                } else if followed_by_bang && word.len() > 1 {
                    Tok::Macro
                } else if followed_by_paren {
                    Tok::Func
                } else if preceded_dot {
                    Tok::Prop
                } else if word
                    .chars()
                    .all(|x| x.is_ascii_uppercase() || x.is_ascii_digit() || x == '_')
                    && word.len() > 1
                {
                    Tok::Type
                } else {
                    Tok::Plain
                };
                if tok != Tok::Plain {
                    out.push(Span {
                        tok,
                        start: i,
                        end: j,
                    });
                }
                i = j;
                continue;
            }
            // Operators / punctuation
            if "(){}[];,.:=+-*/%&|^!<>?@".contains(ch) {
                out.push(Span {
                    tok: Tok::Punct,
                    start: i,
                    end: i + 1,
                });
                i += 1;
                continue;
            }
            i += 1;
        }

        if self.lang == Lang::Toml {
            toml_reclassify(&c, &mut out);
        }
        (out, state)
    }
}

fn html_line(c: &[char], state: LexState) -> (Vec<Span>, LexState) {
    let len = c.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    if let LexState::BlockComment(end_pat) = state {
        match find_from(c, 0, end_pat) {
            Some(p) => {
                let end = p + end_pat.chars().count();
                out.push(Span {
                    tok: Tok::Comment,
                    start: 0,
                    end,
                });
                i = end;
            }
            None => {
                out.push(Span {
                    tok: Tok::Comment,
                    start: 0,
                    end: len,
                });
                return (out, LexState::BlockComment(end_pat));
            }
        }
    }
    while i < len {
        if starts_at(c, i, "<!--") {
            match find_from(c, i + 4, "-->") {
                Some(p) => {
                    let end = p + 3;
                    out.push(Span {
                        tok: Tok::Comment,
                        start: i,
                        end,
                    });
                    i = end;
                    continue;
                }
                None => {
                    out.push(Span {
                        tok: Tok::Comment,
                        start: i,
                        end: len,
                    });
                    return (out, LexState::BlockComment("-->"));
                }
            }
        }
        if c[i] == '<' {
            let mut j = i + 1;
            if j < len && c[j] == '/' {
                j += 1;
            }
            let name_start = j;
            while j < len && (is_ident(c[j]) || c[j] == '-' || c[j] == ':') {
                j += 1;
            }
            if j > name_start {
                out.push(Span {
                    tok: Tok::Keyword,
                    start: name_start,
                    end: j,
                });
            }
            let mut in_quote: Option<char> = None;
            let mut attr_start: Option<usize> = None;
            while j < len {
                let ch = c[j];
                if let Some(q) = in_quote {
                    if ch == q {
                        in_quote = None;
                    }
                    j += 1;
                    continue;
                }
                if ch == '"' || ch == '\'' {
                    in_quote = Some(ch);
                    let close = find_from(c, j + 1, &ch.to_string())
                        .map(|p| p + 1)
                        .unwrap_or(len);
                    out.push(Span {
                        tok: Tok::Str,
                        start: j,
                        end: close,
                    });
                    j += 1;
                    continue;
                }
                if ch == '>' {
                    if let Some(a) = attr_start {
                        out.push(Span {
                            tok: Tok::Prop,
                            start: a,
                            end: j,
                        });
                        attr_start = None;
                    }
                    j += 1;
                    break;
                }
                if is_ident_start(ch) {
                    if let Some(a) = attr_start.take() {
                        out.push(Span {
                            tok: Tok::Prop,
                            start: a,
                            end: j,
                        });
                    }
                    attr_start = Some(j);
                    while j < len && (is_ident(c[j]) || c[j] == '-' || c[j] == ':') {
                        j += 1;
                    }
                    continue;
                }
                j += 1;
            }
            if let Some(a) = attr_start {
                out.push(Span {
                    tok: Tok::Prop,
                    start: a,
                    end: j.min(len),
                });
            }
            i = j;
            continue;
        }
        i += 1;
    }
    (out, LexState::Normal)
}

fn css_line(c: &[char], state: LexState) -> (Vec<Span>, LexState) {
    let len = c.len();
    let text: String = c.iter().collect();
    let selector_line = text.contains('{');
    let mut out = Vec::new();
    let mut i = 0usize;
    if let LexState::BlockComment(end_pat) = state {
        match find_from(c, 0, end_pat) {
            Some(p) => {
                let end = p + end_pat.chars().count();
                out.push(Span {
                    tok: Tok::Comment,
                    start: 0,
                    end,
                });
                i = end;
            }
            None => {
                out.push(Span {
                    tok: Tok::Comment,
                    start: 0,
                    end: len,
                });
                return (out, LexState::BlockComment(end_pat));
            }
        }
    }
    while i < len {
        let ch = c[i];
        if starts_at(c, i, "/*") {
            match find_from(c, i + 2, "*/") {
                Some(p) => {
                    let end = p + 2;
                    out.push(Span {
                        tok: Tok::Comment,
                        start: i,
                        end,
                    });
                    i = end;
                    continue;
                }
                None => {
                    out.push(Span {
                        tok: Tok::Comment,
                        start: i,
                        end: len,
                    });
                    return (out, LexState::BlockComment("*/"));
                }
            }
        }
        if ch == '"' || ch == '\'' {
            let q = ch;
            let mut j = i + 1;
            while j < len && c[j] != q {
                if c[j] == '\\' {
                    j += 1;
                }
                j += 1;
            }
            let end = (j + 1).min(len);
            out.push(Span {
                tok: Tok::Str,
                start: i,
                end,
            });
            i = end;
            continue;
        }
        if ch == '#' && i + 1 < len && c[i + 1].is_ascii_hexdigit() {
            let mut j = i + 1;
            while j < len && c[j].is_ascii_hexdigit() {
                j += 1;
            }
            if j - i >= 4 {
                out.push(Span {
                    tok: Tok::Num,
                    start: i,
                    end: j,
                });
            }
            i = j;
            continue;
        }
        if ch.is_ascii_digit() {
            let mut j = i;
            while j < len && (c[j].is_ascii_alphanumeric() || c[j] == '.' || c[j] == '%') {
                j += 1;
            }
            out.push(Span {
                tok: Tok::Num,
                start: i,
                end: j,
            });
            i = j;
            continue;
        }
        if ch == '@' {
            let mut j = i + 1;
            while j < len && is_ident(c[j]) {
                j += 1;
            }
            out.push(Span {
                tok: Tok::Keyword,
                start: i,
                end: j,
            });
            i = j;
            continue;
        }
        if is_ident_start(ch) || ch == '-' {
            let mut j = i;
            while j < len && (is_ident(c[j]) || c[j] == '-') {
                j += 1;
            }
            let word: String = c[i..j].iter().collect();
            let mut k = j;
            while k < len && c[k] == ' ' {
                k += 1;
            }
            let before_colon = k < len && c[k] == ':';
            let tok = if before_colon {
                Tok::Prop
            } else if selector_line && !out.iter().any(|s| s.tok == Tok::Prop) {
                Tok::Type
            } else if matches!(word.as_str(), "important" | "auto" | "none") {
                Tok::Keyword
            } else {
                Tok::Plain
            };
            if tok != Tok::Plain {
                out.push(Span {
                    tok,
                    start: i,
                    end: j,
                });
            }
            i = j;
            continue;
        }
        i += 1;
    }
    (out, LexState::Normal)
}

fn toml_reclassify(c: &[char], out: &mut Vec<Span>) {
    let text: String = c.iter().collect();
    let trimmed = text.trim_start();
    if let Some(rest) = trimmed.strip_prefix('[') {
        let _ = rest;
        let start = c.len() - trimmed.chars().count();
        out.push(Span {
            tok: Tok::Heading,
            start,
            end: c.len(),
        });
        return;
    }
    if let Some(byte) = text.find('=') {
        let start = c.len() - trimmed.chars().count();
        let end = text[..byte].trim_end().chars().count();
        let had = out.iter().any(|s| s.start == start && s.end <= end);
        if !had && end > start {
            out.push(Span {
                tok: Tok::Prop,
                start,
                end,
            });
        }
    }
}

fn markdown_line(c: &[char], state: LexState) -> (Vec<Span>, LexState) {
    let text: String = c.iter().collect();
    let len = c.len();
    let mut out = Vec::new();
    if state == LexState::Fence {
        if text.trim_start().starts_with("```") {
            out.push(Span {
                tok: Tok::Comment,
                start: 0,
                end: len,
            });
            return (out, LexState::Normal);
        }
        out.push(Span {
            tok: Tok::Str,
            start: 0,
            end: len,
        });
        return (out, LexState::Fence);
    }
    let trimmed = text.trim_start();
    let indent = len - trimmed.chars().count();
    if trimmed.starts_with("```") {
        out.push(Span {
            tok: Tok::Comment,
            start: 0,
            end: len,
        });
        return (out, LexState::Fence);
    }
    if trimmed.starts_with('#') {
        out.push(Span {
            tok: Tok::Heading,
            start: 0,
            end: len,
        });
        return (out, LexState::Normal);
    }
    if trimmed.starts_with('>') {
        out.push(Span {
            tok: Tok::Comment,
            start: 0,
            end: len,
        });
        return (out, LexState::Normal);
    }
    if let Some(byte) = trimmed.find("](") {
        // link [label](url)
        if trimmed.starts_with('[') {
            let pos = trimmed[..byte].chars().count();
            out.push(Span {
                tok: Tok::Link,
                start: indent,
                end: (indent + pos + 2).min(len),
            });
        }
    }
    if trimmed.starts_with("- ") || trimmed.starts_with("* ") || trimmed.starts_with("+ ") {
        out.push(Span {
            tok: Tok::Punct,
            start: indent,
            end: indent + 1,
        });
    }
    let chars: Vec<char> = c.to_vec();
    let mut i = 0;
    while i < len {
        if chars[i] == '`' {
            let mut j = i + 1;
            while j < len && chars[j] != '`' {
                j += 1;
            }
            if j < len {
                out.push(Span {
                    tok: Tok::Str,
                    start: i,
                    end: j + 1,
                });
                i = j + 1;
                continue;
            }
        }
        if chars[i] == '*' && i + 1 < len && chars[i + 1] == '*' {
            let mut j = i + 2;
            while j + 1 < len && !(chars[j] == '*' && chars[j + 1] == '*') {
                j += 1;
            }
            if j + 1 < len {
                out.push(Span {
                    tok: Tok::Macro,
                    start: i,
                    end: j + 2,
                });
                i = j + 2;
                continue;
            }
        }
        i += 1;
    }
    (out, LexState::Normal)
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

    #[test]
    fn toml_dangling_ident_does_not_panic() {
        let h = Highlighter::new(Lang::Toml);
        let (spans, st) = h.line("version", LexState::Normal);
        assert_eq!(st, LexState::Normal);
        assert!(spans.is_empty());
        let (spans, _) = h.line("name = \"oxicode\"", LexState::Normal);
        assert!(find(&spans, Tok::Prop).is_some());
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
            "		",
            "fn main() {",
            "let x = r#\"text",
            "key = \"\"\"",
            "\\\\",
            "\"\"\"",
        ];
        for lang in languages {
            let h = Highlighter::new(lang);
            for state in [
                LexState::Normal,
                LexState::BlockComment("*/"),
                LexState::Str('"'),
                LexState::RawStr(1),
                LexState::RawStr(2),
                LexState::Triple('"'),
                LexState::Template,
                LexState::Fence,
            ] {
                for a in lines {
                    for b in lines {
                        let text = format!("{a}{b}");
                        let (spans, _) = h.line(&text, state.clone());
                        for s in spans {
                            assert!(s.start <= s.end, "{lang:?} {text:?}");
                            assert!(s.end <= text.chars().count(), "{lang:?} {text:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn rust_keywords_strings_comments() {
        let h = Highlighter::new(Lang::Rust);
        let (spans, st) = h.line("let x: i32 = \"hi\"; // note", LexState::Normal);
        assert_eq!(st, LexState::Normal);
        assert!(find(&spans, Tok::Keyword).is_some());
        assert!(find(&spans, Tok::Type).is_some());
        assert!(find(&spans, Tok::Str).is_some());
        assert!(find(&spans, Tok::Comment).is_some());
    }

    #[test]
    fn rust_block_comment_carries_state() {
        let h = Highlighter::new(Lang::Rust);
        let (s1, st) = h.line("/* start", LexState::Normal);
        assert_eq!(st, LexState::BlockComment("*/"));
        assert_eq!(s1[0].tok, Tok::Comment);
        let (s2, st2) = h.line("still here */ let y = 1;", st);
        assert_eq!(st2, LexState::Normal);
        assert_eq!(s2[0].tok, Tok::Comment);
        assert!(s2.iter().any(|s| s.tok == Tok::Keyword));
    }

    #[test]
    fn rust_raw_string_spans_lines() {
        let h = Highlighter::new(Lang::Rust);
        let (_, st) = h.line("let s = r#\"hello", LexState::Normal);
        assert_eq!(st, LexState::RawStr(1));
        let (spans, st2) = h.line("world\"#;", st);
        assert_eq!(st2, LexState::Normal);
        assert_eq!(spans[0].tok, Tok::Str);
    }

    #[test]
    fn js_template_literal_state() {
        let h = Highlighter::new(Lang::JavaScript);
        let (_, st) = h.line("const a = `one", LexState::Normal);
        assert_eq!(st, LexState::Template);
        let (spans, st2) = h.line("two`;", st);
        assert_eq!(st2, LexState::Normal);
        assert_eq!(spans[0].tok, Tok::Str);
    }

    #[test]
    fn python_triple_quote() {
        let h = Highlighter::new(Lang::Python);
        let (_, st) = h.line("doc = \"\"\"hello", LexState::Normal);
        assert_eq!(st, LexState::Triple('"'));
        let (spans, st2) = h.line("world\"\"\"", st);
        assert_eq!(st2, LexState::Normal);
        assert!(spans.iter().all(|s| s.tok == Tok::Str));
    }

    #[test]
    fn python_requires_actual_triple_quotes() {
        let h = Highlighter::new(Lang::Python);
        let (_, st) = h.line("doc = \"\"", LexState::Normal);
        assert_eq!(st, LexState::Normal);
    }

    #[test]
    fn markdown_headings_and_fences() {
        let h = Highlighter::new(Lang::Markdown);
        let (s1, _) = h.line("# Title", LexState::Normal);
        assert_eq!(s1[0].tok, Tok::Heading);
        let (_, st) = h.line("```rust", LexState::Normal);
        assert_eq!(st, LexState::Fence);
        let (s2, st2) = h.line("let x = 1;", st);
        assert_eq!(st2, LexState::Fence);
        assert_eq!(s2[0].tok, Tok::Str);
        let (_, st3) = h.line("```", st2);
        assert_eq!(st3, LexState::Normal);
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
    }
}
