//! Token classes for the four web languages: HTML, CSS, JavaScript and PHP.

use oxicode::highlight::{highlight_snippet, Highlighter, Tok};
use oxicode::lang::Lang;

fn tokens(lang: Lang, src: &str) -> Vec<(Tok, String)> {
    let lines: Vec<&str> = src.lines().collect();
    let spans = highlight_snippet(lang, src);
    let mut out = Vec::new();
    for (line, line_spans) in lines.iter().zip(spans) {
        let chars: Vec<char> = line.chars().collect();
        for s in line_spans {
            assert!(
                s.start <= s.end && s.end <= chars.len(),
                "span {:?} out of bounds for {:?}",
                s,
                line
            );
            let text: String = chars[s.start..s.end].iter().collect();
            out.push((s.tok, text));
        }
    }
    out
}

fn has_word(lang: Lang, src: &str, tok: Tok, word: &str) {
    let found = tokens(lang, src);
    assert!(
        found.iter().any(|(t, w)| *t == tok && w == word),
        "expected {:?} {:?} in {:?}, got {:?}",
        tok,
        word,
        lang,
        found
    );
}

fn has_token(lang: Lang, src: &str, tok: Tok, needle: &str) {
    let found = tokens(lang, src);
    assert!(
        found.iter().any(|(t, w)| *t == tok && w.contains(needle)),
        "expected {:?} containing {:?} in {:?}, got {:?}",
        tok,
        needle,
        lang,
        found
    );
}

#[test]
fn html_has_grammar_backed_tokens() {
    let src = "<!DOCTYPE html>\n<!-- note -->\n<div class=\"box\" id='x'>Hi &amp; bye</div>\n<style>\n.box { color: #ff0; margin: 10px; }\n</style>\n<script>\nconst a = 1;\n</script>\n";
    has_token(Lang::Html, src, Tok::Macro, "DOCTYPE");
    has_word(Lang::Html, src, Tok::Comment, "<!-- note -->");
    has_word(Lang::Html, src, Tok::Keyword, "div");
    has_word(Lang::Html, src, Tok::Prop, "class");
    has_word(Lang::Html, src, Tok::Prop, "id");
    has_word(Lang::Html, src, Tok::Str, "\"box\"");
    has_word(Lang::Html, src, Tok::Str, "'x'");
    has_token(Lang::Html, src, Tok::Str, "&amp;");
    // Embedded CSS inside <style>.
    has_word(Lang::Html, src, Tok::Type, ".box");
    has_word(Lang::Html, src, Tok::Prop, "color");
    has_word(Lang::Html, src, Tok::Num, "#ff0");
    has_word(Lang::Html, src, Tok::Num, "10px");
    // Embedded JS inside <script>.
    has_word(Lang::Html, src, Tok::Keyword, "const");
    has_word(Lang::Html, src, Tok::Num, "1");
}

#[test]
fn css_has_grammar_backed_tokens() {
    let src = "/* c */\nbody, .card:hover {\n  color: #fff;\n  margin: 10px 2.5rem;\n  border: 1px solid red;\n  background: url(a.png) no-repeat;\n}\n";
    has_word(Lang::Css, src, Tok::Comment, "/* c */");
    has_word(Lang::Css, src, Tok::Keyword, "body");
    has_word(Lang::Css, src, Tok::Type, ".card:hover");
    has_word(Lang::Css, src, Tok::Prop, "color");
    has_word(Lang::Css, src, Tok::Prop, "margin");
    has_word(Lang::Css, src, Tok::Num, "#fff");
    has_word(Lang::Css, src, Tok::Num, "10px");
    has_word(Lang::Css, src, Tok::Num, "2.5rem");
    has_word(Lang::Css, src, Tok::Keyword, "solid");
    has_word(Lang::Css, src, Tok::Type, "red");
    has_word(Lang::Css, src, Tok::Func, "url");
    has_word(Lang::Css, src, Tok::Keyword, "no-repeat");
}

#[test]
fn javascript_has_grammar_backed_tokens() {
    let src = "// c\nconst x = 42;\nlet s = \"hi\" + 'there';\nfunction f(a) { return `v=${a}`; }\nclass Foo extends Bar { constructor() { super(); this.y = null; } }\n/* block\n   comment */\n";
    has_word(Lang::JavaScript, src, Tok::Comment, "// c");
    has_word(Lang::JavaScript, src, Tok::Comment, "   comment */");
    has_word(Lang::JavaScript, src, Tok::Keyword, "const");
    has_word(Lang::JavaScript, src, Tok::Keyword, "let");
    has_word(Lang::JavaScript, src, Tok::Keyword, "function");
    has_word(Lang::JavaScript, src, Tok::Keyword, "return");
    has_word(Lang::JavaScript, src, Tok::Keyword, "super");
    has_word(Lang::JavaScript, src, Tok::Keyword, "this");
    has_word(Lang::JavaScript, src, Tok::Keyword, "null");
    has_word(Lang::JavaScript, src, Tok::Func, "f");
    has_word(Lang::JavaScript, src, Tok::Type, "Foo");
    has_word(Lang::JavaScript, src, Tok::Type, "Bar");
    has_word(Lang::JavaScript, src, Tok::Num, "42");
    has_word(Lang::JavaScript, src, Tok::Str, "\"hi\"");
    has_word(Lang::JavaScript, src, Tok::Str, "'there'");
    has_token(Lang::JavaScript, src, Tok::Str, "`v=${a}`");
    has_word(Lang::JavaScript, src, Tok::Prop, "y");
}

#[test]
fn php_has_grammar_backed_tokens() {
    let src = "<?php\n// comment\nfunction foo($x, $y = 1) {\n    $s = \"hi $x\";\n    return strlen($s) . 'z' . $x;\n}\n?>\n<p>html</p>\n";
    has_word(Lang::Php, src, Tok::Macro, "<?php");
    has_word(Lang::Php, src, Tok::Macro, "?>");
    has_word(Lang::Php, src, Tok::Comment, "// comment");
    has_word(Lang::Php, src, Tok::Keyword, "function");
    has_word(Lang::Php, src, Tok::Keyword, "return");
    has_word(Lang::Php, src, Tok::Func, "foo");
    has_word(Lang::Php, src, Tok::Func, "strlen");
    has_word(Lang::Php, src, Tok::Prop, "$x");
    has_word(Lang::Php, src, Tok::Prop, "$y");
    has_word(Lang::Php, src, Tok::Prop, "$s");
    has_token(Lang::Php, src, Tok::Str, "\"hi");
    has_word(Lang::Php, src, Tok::Str, "'z'");
    has_word(Lang::Php, src, Tok::Num, "1");
    has_word(Lang::Php, src, Tok::Punct, ".");
    has_word(Lang::Php, src, Tok::Keyword, "p");
}

#[test]
fn php_block_comment_and_multiline_string_keep_state() {
    let src = "<?php\n/* first\nsecond */\n$h = <<<EOT\nline\nEOT;\n?>";
    let spans = highlight_snippet(Lang::Php, src);
    assert!(spans[2].iter().any(|s| s.tok == Tok::Comment));
    assert!(spans[3].iter().any(|s| s.tok == Tok::Str));
    assert!(spans[4].iter().any(|s| s.tok == Tok::Str));
}

#[test]
fn web_languages_never_fall_back_to_plain_text() {
    for (lang, src) in [
        (Lang::Html, "<!DOCTYPE html>\n<div class=\"box\">x</div>"),
        (Lang::Css, "body { color: red; }"),
        (Lang::JavaScript, "function f() { return 1; }"),
        (Lang::Php, "<?php function f($a) { return $a; } ?>"),
    ] {
        let spans = highlight_snippet(lang, src);
        let coloured: usize = spans.iter().map(|l| l.len()).sum();
        assert!(
            coloured >= 4,
            "{:?} produced too few spans: {:?}",
            lang,
            spans
        );
        let h = Highlighter::new(lang);
        let (line_spans, _) = h.line(src.lines().next().unwrap(), Default::default());
        assert!(!line_spans.is_empty(), "{:?} line() is plain", lang);
    }
}
