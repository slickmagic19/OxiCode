//! Fold-region computation for the editor.
//!
//! Bracket languages fold between matched `{` and `}` lines, plus multi-line
//! `/* */` block comments and `///` doc-comment groups. Languages that lay out
//! code with indentation (Python and friends) fold the block that follows a
//! more-indented run. Regions are `(start, end)` line pairs: folding `start`
//! hides lines `start + 1 ..= end`.

use crate::editor::Buffer;
use crate::lang::Lang;

/// Leading whitespace of a line, counted as one column per character (so a
/// tab counts as one level, matching how the editor stores indentation).
pub fn indent_of(line: &str) -> usize {
    line.chars().take_while(|c| *c == ' ' || *c == '\t').count()
}

/// Languages whose blocks are delimited by braces.
pub fn uses_braces(lang: Lang) -> bool {
    matches!(
        lang,
        Lang::Rust
            | Lang::JavaScript
            | Lang::TypeScript
            | Lang::Jsx
            | Lang::Tsx
            | Lang::Json
            | Lang::Go
            | Lang::C
            | Lang::Cpp
            | Lang::Java
            | Lang::Css
            | Lang::CSharp
            | Lang::ObjectiveC
            | Lang::Kotlin
            | Lang::Scala
            | Lang::Groovy
            | Lang::Php
            | Lang::Dart
            | Lang::Swift
            | Lang::Zig
            | Lang::Solidity
            | Lang::Protobuf
            | Lang::GraphQL
            | Lang::Vue
            | Lang::Svelte
            | Lang::Astro
            | Lang::Scss
            | Lang::Less
            | Lang::Jsonnet
            | Lang::Qml
            | Lang::Wgsl
            | Lang::Glsl
            | Lang::D
            | Lang::Hcl
            | Lang::Nix
            | Lang::Puppet
            | Lang::Vlang
            | Lang::Crystal
            | Lang::PowerShell
    )
}

/// Fold regions for a language: brace/comment regions for brace languages,
/// indentation blocks otherwise (with an indentation fallback for brace files
/// that happen to hold no complete block).
pub fn fold_ranges_for(lang: Lang, lines: &[String]) -> Vec<(usize, usize)> {
    if uses_braces(lang) {
        let mut regions = brace_regions(lines);
        regions.extend(doc_regions(lines));
        let regions = normalize(regions);
        if !regions.is_empty() {
            return regions;
        }
    }
    normalize(indent_regions(lines))
}

/// Fold regions for a buffer, using its detected language.
pub fn fold_ranges(buffer: &Buffer) -> Vec<(usize, usize)> {
    fold_ranges_for(buffer.lang, &buffer.lines)
}

/// Sorted, one entry per opener, keeping the widest region for each start.
fn normalize(mut regions: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    regions.retain(|(s, e)| e > s);
    regions.sort_unstable();
    let mut out: Vec<(usize, usize)> = Vec::with_capacity(regions.len());
    for (start, end) in regions {
        if let Some(last) = out.last_mut() {
            if last.0 == start {
                if end > last.1 {
                    last.1 = end;
                }
                continue;
            }
        }
        out.push((start, end));
    }
    out
}

/// `{` ... `}` regions and multi-line `/* ... */` comments. Braces inside
/// string literals, char literals, line comments and block comments are
/// ignored; template literals span lines.
pub fn brace_regions(lines: &[String]) -> Vec<(usize, usize)> {
    let mut regions: Vec<(usize, usize)> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    let mut block = 0usize;
    let mut block_start = 0usize;
    let mut template = false;
    for (ln, line) in lines.iter().enumerate() {
        let chars: Vec<char> = line.chars().collect();
        let mut i = 0usize;
        let mut quote: Option<char> = None;
        while i < chars.len() {
            let c = chars[i];
            if block > 0 {
                if c == '/' && chars.get(i + 1) == Some(&'*') {
                    block += 1;
                    i += 2;
                    continue;
                }
                if c == '*' && chars.get(i + 1) == Some(&'/') {
                    block -= 1;
                    if block == 0 && ln > block_start {
                        regions.push((block_start, ln));
                    }
                    i += 2;
                    continue;
                }
                i += 1;
                continue;
            }
            if template {
                if c == '\\' {
                    i += 2;
                    continue;
                }
                if c == '`' {
                    template = false;
                }
                i += 1;
                continue;
            }
            if let Some(q) = quote {
                if c == '\\' {
                    i += 2;
                    continue;
                }
                if c == q {
                    quote = None;
                }
                i += 1;
                continue;
            }
            match c {
                '/' if chars.get(i + 1) == Some(&'/') => break,
                '/' if chars.get(i + 1) == Some(&'*') => {
                    block = 1;
                    block_start = ln;
                    i += 2;
                    continue;
                }
                '"' => quote = Some('"'),
                '`' => template = true,
                '\'' => {
                    // A quote that closes on this line is a char literal or a
                    // single-quoted string. Without a close it is a Rust
                    // lifetime or an apostrophe and hides nothing.
                    let mut j = i + 1;
                    let mut close = None;
                    while j < chars.len() {
                        if chars[j] == '\\' {
                            j += 2;
                            continue;
                        }
                        if chars[j] == '\'' {
                            close = Some(j);
                            break;
                        }
                        j += 1;
                    }
                    if let Some(j) = close {
                        i = j + 1;
                        continue;
                    }
                }
                '{' => stack.push(ln),
                '}' => {
                    if let Some(open) = stack.pop() {
                        if ln > open {
                            regions.push((open, ln));
                        }
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }
    regions
}

/// Consecutive `///` doc-comment lines form one collapsible group.
pub fn doc_regions(lines: &[String]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut run: Option<(usize, usize)> = None;
    for (ln, line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        let is_doc = trimmed.starts_with("///") && !trimmed.starts_with("////");
        match run {
            Some((start, _)) if is_doc => run = Some((start, ln)),
            Some((start, end)) => {
                if end > start {
                    out.push((start, end));
                }
                run = if is_doc { Some((ln, ln)) } else { None };
            }
            None => {
                if is_doc {
                    run = Some((ln, ln));
                }
            }
        }
    }
    if let Some((start, end)) = run {
        if end > start {
            out.push((start, end));
        }
    }
    out
}

/// Indentation-based fold ranges: a line opens a fold when the next non-blank
/// line is indented further, and the fold runs to the last line of that block.
pub fn indent_regions(lines: &[String]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let n = lines.len();
    if n < 2 {
        return out;
    }
    let indent: Vec<usize> = lines.iter().map(|l| indent_of(l)).collect();
    let blank = |i: usize| lines[i].trim().is_empty();
    for start in 0..n - 1 {
        if blank(start) {
            continue;
        }
        let mut next = start + 1;
        while next < n && blank(next) {
            next += 1;
        }
        if next >= n || indent[next] <= indent[start] {
            continue;
        }
        let mut end = next;
        let mut probe = next;
        while probe < n {
            if !blank(probe) && indent[probe] <= indent[start] {
                break;
            }
            if !blank(probe) {
                end = probe;
            }
            probe += 1;
        }
        if end > start {
            out.push((start, end));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<String> {
        text.split('\n').map(|s| s.to_string()).collect()
    }

    #[test]
    fn rust_braces_fold_their_body() {
        let src = "\
fn outer() {
    if x {
        work();
    }
    done();
}";
        let regions = fold_ranges_for(Lang::Rust, &lines(src));
        assert_eq!(regions, vec![(0, 5), (1, 3)]);
    }

    #[test]
    fn python_blocks_fold_by_indentation() {
        let src = "\
def outer():
    if x:
        work()
    done()

after()";
        let regions = fold_ranges_for(Lang::Python, &lines(src));
        assert_eq!(regions, vec![(0, 3), (1, 2)]);
    }

    #[test]
    fn tabs_and_spaces_count_as_indentation_levels() {
        assert_eq!(indent_of("    let x = 1;"), 4);
        assert_eq!(indent_of("\t\tx"), 2);
        assert_eq!(indent_of("\t    x"), 5);
        assert_eq!(indent_of("code"), 0);
        assert_eq!(indent_of("   "), 3);
    }

    #[test]
    fn nested_same_start_keeps_the_widest_region() {
        let src = "\
fn a() { if b() {
    x();
} }";
        let regions = fold_ranges_for(Lang::Rust, &lines(src));
        assert!(regions.contains(&(0, 2)), "{regions:?}");
    }

    #[test]
    fn braces_in_strings_and_comments_are_ignored() {
        let src = "\
fn main() {
    let s = \"}\";
    let c = '}';
    // }
    /* } */
    let t = `} ${x}`;
    call();
}";
        let regions = brace_regions(&lines(src));
        assert_eq!(regions, vec![(0, 7)]);
    }

    #[test]
    fn block_comments_and_doc_groups_fold() {
        let src = "\
/// First line.
/// Second line.
/// Third line.
fn f() {
    /*
     * note
     */
    body();
}";
        let regions = fold_ranges_for(Lang::Rust, &lines(src));
        assert!(regions.contains(&(0, 2)), "doc group: {regions:?}");
        assert!(regions.contains(&(3, 8)), "brace block: {regions:?}");
        assert!(regions.contains(&(4, 6)), "block comment: {regions:?}");
    }

    #[test]
    fn single_line_constructs_make_no_region() {
        let src = "\
fn f() { body(); }
let x = [1, 2];
/// one doc line";
        let regions = fold_ranges_for(Lang::Rust, &lines(src));
        assert!(regions.is_empty(), "{regions:?}");
    }

    #[test]
    fn a_brace_file_without_complete_blocks_falls_back_to_indentation() {
        let src = "\
macro_rules! m {
    (x) => { x };
after";
        let regions = fold_ranges_for(Lang::Rust, &lines(src));
        assert_eq!(regions, vec![(0, 1)]);
    }

    #[test]
    fn plain_text_uses_indentation() {
        let src = "\
- item
  - nested
  - nested two
- next";
        let regions = fold_ranges_for(Lang::Plain, &lines(src));
        assert_eq!(regions, vec![(0, 2)]);
    }

    #[test]
    fn unmatched_closing_brace_is_harmless() {
        let src = "}\nfn f() {\n    body();\n}";
        let regions = fold_ranges_for(Lang::Rust, &lines(src));
        assert_eq!(regions, vec![(1, 3)]);
    }
}
