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
        }
    }

    /// Comment tokens used by the editor's toggle-comment command.
    pub fn line_comment(self) -> &'static str {
        match self {
            Lang::Rust
            | Lang::JavaScript
            | Lang::TypeScript
            | Lang::Go
            | Lang::C
            | Lang::Cpp
            | Lang::Java => "//",
            Lang::Python | Lang::Shell | Lang::Toml | Lang::Yaml => "#",
            Lang::Html | Lang::Css | Lang::Markdown => "<!--",
            Lang::Json | Lang::Plain => "",
        }
    }
}

pub fn detect(path: &Path) -> Lang {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "rs" => Lang::Rust,
        "js" | "mjs" | "cjs" | "jsx" => Lang::JavaScript,
        "ts" | "tsx" | "mts" | "cts" => Lang::TypeScript,
        "json" | "jsonc" | "json5" => Lang::Json,
        "py" | "pyi" | "pyw" => Lang::Python,
        "go" => Lang::Go,
        "c" | "h" => Lang::C,
        "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" => Lang::Cpp,
        "java" | "kt" | "kts" | "cs" => Lang::Java,
        "sh" | "bash" | "zsh" | "fish" | "ps1" => Lang::Shell,
        "toml" => Lang::Toml,
        "yml" | "yaml" => Lang::Yaml,
        "html" | "htm" | "xml" | "svg" | "vue" | "svelte" => Lang::Html,
        "css" | "scss" | "sass" | "less" => Lang::Css,
        "md" | "markdown" | "mdx" => Lang::Markdown,
        _ => match name.as_str() {
            "cargo.toml" | "cargo.lock" => Lang::Toml,
            "dockerfile" | "makefile" | "justfile" => Lang::Shell,
            "package.json" | "tsconfig.json" => Lang::Json,
            _ => Lang::Plain,
        },
    }
}

pub fn detect_name(name: &str) -> Lang {
    detect(Path::new(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_common_languages() {
        assert_eq!(detect(Path::new("src/main.rs")), Lang::Rust);
        assert_eq!(detect(Path::new("index.tsx")), Lang::TypeScript);
        assert_eq!(detect(Path::new("Cargo.toml")), Lang::Toml);
        assert_eq!(detect(Path::new("README.md")), Lang::Markdown);
        assert_eq!(detect(Path::new("Dockerfile")), Lang::Shell);
        assert_eq!(detect(Path::new("weird.xyz")), Lang::Plain);
    }

    #[test]
    fn comment_tokens_by_language() {
        assert_eq!(Lang::Rust.line_comment(), "//");
        assert_eq!(Lang::Python.line_comment(), "#");
        assert_eq!(Lang::Json.line_comment(), "");
    }
}
