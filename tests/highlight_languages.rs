use std::path::Path;

use oxicode::highlight::{highlight_snippet, Highlighter, LexState, Tok};
use oxicode::lang::{detect, detect_name, Lang};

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

fn has_tok(lang: Lang, src: &str, tok: Tok) -> bool {
    tokens(lang, src).iter().any(|(t, _)| *t == tok)
}

fn has_word(lang: Lang, src: &str, tok: Tok, word: &str) {
    let found = tokens(lang, src);
    assert!(
        found.iter().any(|(t, w)| *t == tok && w == word),
        "expected {:?} {:?} for {:?}, got {:?}",
        tok,
        word,
        lang,
        found
    );
}

fn has_prefix(lang: Lang, src: &str, tok: Tok, prefix: &str) {
    let found = tokens(lang, src);
    assert!(
        found
            .iter()
            .any(|(t, w)| *t == tok && w.starts_with(prefix)),
        "expected {:?} starting with {:?} for {:?}, got {:?}",
        tok,
        prefix,
        lang,
        found
    );
}

#[test]
fn rust_token_classes() {
    let src = "// line\n/// doc\n#[derive(Debug)]\npub struct Foo<T> { x: i32 }\nfn main() {\n    let x: u32 = 42;\n    let s = \"hi\";\n    println!(\"x\");\n    /* block\n    still */ let y = 1;\n}\n";
    has_word(Lang::Rust, src, Tok::Comment, "// line");
    has_word(Lang::Rust, src, Tok::Comment, "/// doc");
    has_word(Lang::Rust, src, Tok::Attr, "#[derive(Debug)]");
    has_word(Lang::Rust, src, Tok::Keyword, "pub");
    has_word(Lang::Rust, src, Tok::Keyword, "struct");
    has_word(Lang::Rust, src, Tok::Keyword, "let");
    has_word(Lang::Rust, src, Tok::Type, "Foo");
    has_word(Lang::Rust, src, Tok::Type, "i32");
    has_word(Lang::Rust, src, Tok::Type, "u32");
    has_word(Lang::Rust, src, Tok::Prop, "x");
    has_word(Lang::Rust, src, Tok::Func, "main");
    has_word(Lang::Rust, src, Tok::Str, "\"hi\"");
    has_word(Lang::Rust, src, Tok::Num, "42");
    has_word(Lang::Rust, src, Tok::Macro, "println!");
    has_word(Lang::Rust, src, Tok::Comment, "    still */");
    has_word(Lang::Rust, src, Tok::Punct, "(");
}

#[test]
fn python_token_classes() {
    let src = "import os\n@decorator\ndef bar(x: int) -> str:\n    s = \"\"\"multi\n    doc\"\"\"\n    return \"hi\" # comment\n    y = 3.14\n";
    has_word(Lang::Python, src, Tok::Keyword, "import");
    has_word(Lang::Python, src, Tok::Attr, "@decorator");
    has_word(Lang::Python, src, Tok::Keyword, "def");
    has_word(Lang::Python, src, Tok::Func, "bar");
    has_word(Lang::Python, src, Tok::Type, "int");
    has_word(Lang::Python, src, Tok::Type, "str");
    has_word(Lang::Python, src, Tok::Str, "\"hi\"");
    has_word(Lang::Python, src, Tok::Comment, "# comment");
    has_word(Lang::Python, src, Tok::Num, "3.14");
    let triple = tokens(Lang::Python, src);
    assert!(triple
        .iter()
        .any(|(t, w)| *t == Tok::Str && w.contains("multi")));
    assert!(triple
        .iter()
        .any(|(t, w)| *t == Tok::Str && w.contains("doc\"\"\"")));
}

#[test]
fn javascript_token_classes() {
    let src = "const x = { a: 1 }; // c\nfunction f(a) { return `hi ${a}\nmore`; }\n/* block\nend */ class Foo {}\n";
    has_word(Lang::JavaScript, src, Tok::Keyword, "const");
    has_word(Lang::JavaScript, src, Tok::Keyword, "function");
    has_word(Lang::JavaScript, src, Tok::Keyword, "class");
    has_word(Lang::JavaScript, src, Tok::Func, "f");
    has_word(Lang::JavaScript, src, Tok::Prop, "a");
    has_word(Lang::JavaScript, src, Tok::Num, "1");
    has_word(Lang::JavaScript, src, Tok::Comment, "// c");
    has_word(Lang::JavaScript, src, Tok::Type, "Foo");
    assert!(tokens(Lang::JavaScript, src)
        .iter()
        .any(|(t, w)| *t == Tok::Str && w.starts_with("`hi")));
    assert!(tokens(Lang::JavaScript, src)
        .iter()
        .any(|(t, w)| *t == Tok::Str && w.starts_with("more`")));
    has_word(Lang::JavaScript, src, Tok::Comment, "end */");
}

#[test]
fn typescript_token_classes() {
    let src = "interface Foo { bar: string }\nconst n: number = 42;\nfunction f(a: string): void { return; }\n";
    has_word(Lang::TypeScript, src, Tok::Keyword, "interface");
    has_word(Lang::TypeScript, src, Tok::Type, "Foo");
    has_word(Lang::TypeScript, src, Tok::Prop, "bar");
    has_word(Lang::TypeScript, src, Tok::Type, "string");
    has_word(Lang::TypeScript, src, Tok::Type, "number");
    has_word(Lang::TypeScript, src, Tok::Func, "f");
    has_word(Lang::TypeScript, src, Tok::Num, "42");
    has_word(Lang::TypeScript, src, Tok::Keyword, "return");
    assert!(tokens(Lang::TypeScript, src)
        .iter()
        .all(|(t, w)| !(w == "n" && *t == Tok::Num)));
}

#[test]
fn go_token_classes_and_raw_string() {
    let src =
        "package main\nfunc main() { var x int = 42; s := `raw\nstring`; fmt.Println(x) }\n// c\n";
    has_word(Lang::Go, src, Tok::Keyword, "package");
    has_word(Lang::Go, src, Tok::Keyword, "func");
    has_word(Lang::Go, src, Tok::Keyword, "var");
    has_word(Lang::Go, src, Tok::Func, "main");
    has_word(Lang::Go, src, Tok::Func, "Println");
    has_word(Lang::Go, src, Tok::Type, "int");
    has_word(Lang::Go, src, Tok::Num, "42");
    has_word(Lang::Go, src, Tok::Comment, "// c");
    assert!(tokens(Lang::Go, src)
        .iter()
        .any(|(t, w)| *t == Tok::Str && w.starts_with('`')));
    assert!(tokens(Lang::Go, src)
        .iter()
        .any(|(t, w)| *t == Tok::Str && w.starts_with("string`")));
}

#[test]
fn c_family_token_classes() {
    let c = "#include <stdio.h>\nint main(void) {\n  char *s = \"hi\";\n  /* multi\n     line */\n  return 0; // done\n}\n";
    has_prefix(Lang::C, c, Tok::Macro, "#include");
    has_word(Lang::C, c, Tok::Type, "int");
    has_word(Lang::C, c, Tok::Func, "main");
    has_word(Lang::C, c, Tok::Type, "char");
    has_word(Lang::C, c, Tok::Str, "\"hi\"");
    has_word(Lang::C, c, Tok::Num, "0");
    has_word(Lang::C, c, Tok::Keyword, "return");
    has_word(Lang::C, c, Tok::Comment, "/* multi");
    has_word(Lang::C, c, Tok::Comment, "     line */");
    has_word(Lang::C, c, Tok::Comment, "// done");

    let cpp = "class Foo {\npublic:\n  int name() const { return 0; }\n};\n";
    has_word(Lang::Cpp, cpp, Tok::Keyword, "class");
    has_word(Lang::Cpp, cpp, Tok::Keyword, "public");
    has_word(Lang::Cpp, cpp, Tok::Type, "Foo");
    has_word(Lang::Cpp, cpp, Tok::Func, "name");

    let cs = "public class Foo {\n  public int Bar(string s) { return 42; }\n}\n";
    has_word(Lang::CSharp, cs, Tok::Keyword, "class");
    has_word(Lang::CSharp, cs, Tok::Keyword, "public");
    has_word(Lang::CSharp, cs, Tok::Type, "int");
    has_word(Lang::CSharp, cs, Tok::Type, "string");
    has_word(Lang::CSharp, cs, Tok::Func, "Bar");
    has_word(Lang::CSharp, cs, Tok::Num, "42");

    let objc = "#import <Foundation/Foundation.h>\n@interface Foo : NSObject\n@end\nint main() { NSString *s = @\"hi\"; return 0; }\n";
    has_prefix(Lang::ObjectiveC, objc, Tok::Macro, "#import");
    has_word(Lang::ObjectiveC, objc, Tok::Keyword, "@interface");
    has_word(Lang::ObjectiveC, objc, Tok::Keyword, "@end");
    has_word(Lang::ObjectiveC, objc, Tok::Type, "NSString");
    has_word(Lang::ObjectiveC, objc, Tok::Str, "@\"hi\"");
    has_word(Lang::ObjectiveC, objc, Tok::Num, "0");
}

#[test]
fn jvm_and_dotnet_token_classes() {
    let java = "@Override\npublic class Foo { private int x = 1; public void run() { System.out.println(\"hi\"); } }\n";
    has_word(Lang::Java, java, Tok::Attr, "@Override");
    has_word(Lang::Java, java, Tok::Keyword, "public");
    has_word(Lang::Java, java, Tok::Keyword, "class");
    has_word(Lang::Java, java, Tok::Type, "Foo");
    has_word(Lang::Java, java, Tok::Type, "int");
    has_word(Lang::Java, java, Tok::Type, "System");
    has_word(Lang::Java, java, Tok::Func, "println");
    has_word(Lang::Java, java, Tok::Str, "\"hi\"");
    has_word(Lang::Java, java, Tok::Num, "1");

    let kotlin = "fun main() {\n  val x: Int = 42\n  println(\"hi\")\n}\n";
    has_word(Lang::Kotlin, kotlin, Tok::Keyword, "fun");
    has_word(Lang::Kotlin, kotlin, Tok::Keyword, "val");
    has_word(Lang::Kotlin, kotlin, Tok::Func, "main");
    has_word(Lang::Kotlin, kotlin, Tok::Func, "println");
    has_word(Lang::Kotlin, kotlin, Tok::Type, "Int");
    has_word(Lang::Kotlin, kotlin, Tok::Num, "42");
    has_word(Lang::Kotlin, kotlin, Tok::Str, "\"hi\"");

    let scala = "object Main {\n  def main(args: Array[String]): Unit = println(\"hi\")\n}\n";
    has_word(Lang::Scala, scala, Tok::Keyword, "object");
    has_word(Lang::Scala, scala, Tok::Keyword, "def");
    has_word(Lang::Scala, scala, Tok::Func, "main");
    has_word(Lang::Scala, scala, Tok::Type, "String");
    has_word(Lang::Scala, scala, Tok::Type, "Unit");
    has_word(Lang::Scala, scala, Tok::Str, "\"hi\"");

    let groovy = "class Foo {\n  def bar() { return 1 }\n}\n";
    assert!(has_tok(Lang::Groovy, groovy, Tok::Keyword));
    assert!(has_tok(Lang::Groovy, groovy, Tok::Num));

    let vb = "' c\nPublic Class Foo\n  Dim x As Integer = 42\n  Public Function Bar(ByVal s As String) As String\n    Return \"hi\"\n  End Function\nEnd Class\n#Region \"x\"\n";
    has_word(Lang::VbNet, vb, Tok::Comment, "' c");
    has_word(Lang::VbNet, vb, Tok::Keyword, "Public");
    has_word(Lang::VbNet, vb, Tok::Keyword, "Dim");
    has_word(Lang::VbNet, vb, Tok::Type, "Integer");
    has_word(Lang::VbNet, vb, Tok::Type, "String");
    has_word(Lang::VbNet, vb, Tok::Func, "Bar");
    has_word(Lang::VbNet, vb, Tok::Str, "\"hi\"");
    has_word(Lang::VbNet, vb, Tok::Num, "42");
    has_word(Lang::VbNet, vb, Tok::Macro, "#Region \"x\"");
}

#[test]
fn scripting_language_token_classes() {
    let ruby = "class Foo\n  def bar(x)\n    puts \"hi\" # c\n  end\nend\n";
    has_word(Lang::Ruby, ruby, Tok::Keyword, "class");
    has_word(Lang::Ruby, ruby, Tok::Keyword, "def");
    has_word(Lang::Ruby, ruby, Tok::Type, "Foo");
    has_word(Lang::Ruby, ruby, Tok::Func, "bar");
    has_word(Lang::Ruby, ruby, Tok::Func, "puts");
    has_word(Lang::Ruby, ruby, Tok::Str, "\"hi\"");
    has_word(Lang::Ruby, ruby, Tok::Comment, "# c");

    let php = "<?php\n// c\nfunction foo($x) { return \"hi\" . $x; }\n";
    has_word(Lang::Php, php, Tok::Comment, "// c");
    has_word(Lang::Php, php, Tok::Keyword, "function");
    has_word(Lang::Php, php, Tok::Func, "foo");
    has_word(Lang::Php, php, Tok::Str, "\"hi\"");

    let lua = "local function f(x)\n  -- comment\n  return \"hi\" .. x\nend\n";
    has_word(Lang::Lua, lua, Tok::Keyword, "local");
    has_word(Lang::Lua, lua, Tok::Keyword, "function");
    has_word(Lang::Lua, lua, Tok::Func, "f");
    has_word(Lang::Lua, lua, Tok::Comment, "-- comment");
    has_word(Lang::Lua, lua, Tok::Str, "\"hi\"");

    let powershell = "# c\nfunction Get-Foo($name) {\n  $x = [string]\"hi\"\n  Write-Host $x -Name $name\n}\n<# block\ncomment #>\n";
    has_word(Lang::PowerShell, powershell, Tok::Comment, "# c");
    has_word(Lang::PowerShell, powershell, Tok::Keyword, "function");
    has_word(Lang::PowerShell, powershell, Tok::Func, "Get-Foo");
    has_word(Lang::PowerShell, powershell, Tok::Func, "Write-Host");
    has_word(Lang::PowerShell, powershell, Tok::Prop, "$x");
    has_word(Lang::PowerShell, powershell, Tok::Prop, "$name");
    has_word(Lang::PowerShell, powershell, Tok::Type, "string");
    has_word(Lang::PowerShell, powershell, Tok::Str, "\"hi\"");
    has_word(Lang::PowerShell, powershell, Tok::Comment, "<# block");
    has_word(Lang::PowerShell, powershell, Tok::Comment, "comment #>");

    let vlang = "module main\nfn main() {\n  x := 42\n  println(\"hi $x\") // c\n}\n";
    has_word(Lang::Vlang, vlang, Tok::Keyword, "module");
    has_word(Lang::Vlang, vlang, Tok::Keyword, "fn");
    has_word(Lang::Vlang, vlang, Tok::Func, "main");
    has_word(Lang::Vlang, vlang, Tok::Func, "println");
    has_word(Lang::Vlang, vlang, Tok::Num, "42");
    has_word(Lang::Vlang, vlang, Tok::Str, "\"hi $x\"");
    has_word(Lang::Vlang, vlang, Tok::Comment, "// c");
}

#[test]
fn shell_token_classes_and_heredoc() {
    let sh = "#!/bin/bash\n# c\nname=\"world\"\necho \"hi $name\"\ncat <<EOF\nbody\nEOF\n";
    has_word(Lang::Shell, sh, Tok::Comment, "#!/bin/bash");
    has_word(Lang::Shell, sh, Tok::Comment, "# c");
    has_word(Lang::Shell, sh, Tok::Str, "\"world\"");
    has_word(Lang::Shell, sh, Tok::Func, "echo");
    assert!(tokens(Lang::Shell, sh)
        .iter()
        .any(|(t, w)| *t == Tok::Str && w.contains("hi $name")));
    assert!(tokens(Lang::Shell, sh)
        .iter()
        .any(|(t, w)| *t == Tok::Str && w == "body"));
}

#[test]
fn data_language_token_classes() {
    let toml = "[package]\nname = \"oxicode\" # c\nedition = 2021\n";
    has_word(Lang::Toml, toml, Tok::Type, "package");
    has_word(Lang::Toml, toml, Tok::Prop, "name");
    has_word(Lang::Toml, toml, Tok::Str, "\"oxicode\"");
    has_word(Lang::Toml, toml, Tok::Num, "2021");
    has_word(Lang::Toml, toml, Tok::Comment, "# c");

    let yaml = "name: value\nlist:\n  - item\n  - 42\nkey: \"quoted\" # c\n";
    has_word(Lang::Yaml, yaml, Tok::Prop, "name");
    has_word(Lang::Yaml, yaml, Tok::Prop, "key");
    has_word(Lang::Yaml, yaml, Tok::Num, "42");
    has_word(Lang::Yaml, yaml, Tok::Str, "\"quoted\"");
    has_word(Lang::Yaml, yaml, Tok::Comment, "# c");

    let json = "{\"key\": \"value\", \"n\": 42, \"b\": true}\n";
    has_word(Lang::Json, json, Tok::Prop, "\"key\"");
    has_word(Lang::Json, json, Tok::Str, "\"value\"");
    has_word(Lang::Json, json, Tok::Num, "42");
    has_word(Lang::Json, json, Tok::Keyword, "true");
    has_word(Lang::Json, json, Tok::Punct, "{");

    let ini = "[section]\nkey = value ; c\n# c2\n";
    has_word(Lang::Ini, ini, Tok::Keyword, "key");
    has_word(Lang::Ini, ini, Tok::Str, "value");
    has_word(Lang::Ini, ini, Tok::Comment, "; c");
    has_word(Lang::Ini, ini, Tok::Comment, "# c2");

    let xml = "<?xml version=\"1.0\"?>\n<root attr=\"x\">\n  <child>text</child>\n</root>\n";
    has_word(Lang::Xml, xml, Tok::Keyword, "root");
    has_word(Lang::Xml, xml, Tok::Keyword, "child");
    has_word(Lang::Xml, xml, Tok::Prop, "attr");
    has_word(Lang::Xml, xml, Tok::Str, "\"x\"");
}

#[test]
fn web_language_token_classes() {
    let html = "<div class=\"x\">Hello</div>\n<!-- c -->\n<script>const a = 1;</script>\n<style>.a { color: red; }</style>\n";
    has_word(Lang::Html, html, Tok::Keyword, "div");
    has_word(Lang::Html, html, Tok::Prop, "class");
    has_word(Lang::Html, html, Tok::Str, "\"x\"");
    has_word(Lang::Html, html, Tok::Comment, "<!-- c -->");
    has_word(Lang::Html, html, Tok::Keyword, "const");
    has_word(Lang::Html, html, Tok::Num, "1");
    has_word(Lang::Html, html, Tok::Prop, "color");

    let css = "body { color: #fff; margin: 10px; } /* c */\n";
    has_word(Lang::Css, css, Tok::Keyword, "body");
    has_word(Lang::Css, css, Tok::Prop, "color");
    has_word(Lang::Css, css, Tok::Num, "#fff");
    has_word(Lang::Css, css, Tok::Num, "10px");
    has_word(Lang::Css, css, Tok::Comment, "/* c */");

    let tsx = "interface Props { name: string }\nconst App = (p: Props) => <div className=\"x\">{p.name}</div>;\n";
    has_word(Lang::Tsx, tsx, Tok::Keyword, "interface");
    has_word(Lang::Tsx, tsx, Tok::Type, "Props");
    has_word(Lang::Tsx, tsx, Tok::Prop, "className");
    has_word(Lang::Tsx, tsx, Tok::Keyword, "div");
    has_word(Lang::Tsx, tsx, Tok::Str, "\"x\"");

    let jsx = "function App() {\n  return <div className=\"x\">Hello</div>;\n}\n";
    has_word(Lang::Jsx, jsx, Tok::Keyword, "function");
    has_word(Lang::Jsx, jsx, Tok::Func, "App");
    has_word(Lang::Jsx, jsx, Tok::Prop, "className");
    has_word(Lang::Jsx, jsx, Tok::Keyword, "return");

    let vue = "<template>\n  <div class=\"x\">{{ msg }}</div>\n</template>\n<script>\nexport default { data() { return { msg: \"hi\" } } }\n</script>\n";
    has_word(Lang::Vue, vue, Tok::Keyword, "template");
    has_word(Lang::Vue, vue, Tok::Keyword, "div");
    has_word(Lang::Vue, vue, Tok::Prop, "class");
    has_word(Lang::Vue, vue, Tok::Keyword, "export");
    has_word(Lang::Vue, vue, Tok::Keyword, "return");
    has_word(Lang::Vue, vue, Tok::Str, "\"hi\"");

    let svelte = "<script>\n  let count = 0;\n</script>\n<h1>{count}</h1>\n";
    has_word(Lang::Svelte, svelte, Tok::Keyword, "let");
    has_word(Lang::Svelte, svelte, Tok::Num, "0");
    has_word(Lang::Svelte, svelte, Tok::Keyword, "h1");
}

#[test]
fn markdown_token_classes_and_fences() {
    let md = "# Heading\nSome **bold** [link](http://x.com)\n```rust\nfn main() {}\n```\n```unknown\njust text\n```\n";
    has_word(Lang::Markdown, md, Tok::Heading, "# Heading");
    has_word(Lang::Markdown, md, Tok::Type, "**bold**");
    has_word(Lang::Markdown, md, Tok::Link, "http://x.com");
    has_word(Lang::Markdown, md, Tok::Keyword, "fn");
    has_word(Lang::Markdown, md, Tok::Func, "main");
    has_word(Lang::Markdown, md, Tok::Punct, "()");
    has_word(Lang::Markdown, md, Tok::Str, "just text");
}

#[test]
fn systems_language_token_classes() {
    let haskell = "module Main where\nmain :: IO ()\nmain = putStrLn \"hi\" -- c\n";
    has_word(Lang::Haskell, haskell, Tok::Keyword, "module");
    has_word(Lang::Haskell, haskell, Tok::Keyword, "where");
    has_word(Lang::Haskell, haskell, Tok::Type, "Main");
    has_word(Lang::Haskell, haskell, Tok::Func, "main");
    has_word(Lang::Haskell, haskell, Tok::Str, "\"hi\"");
    has_word(Lang::Haskell, haskell, Tok::Comment, "-- c");

    let dart = "void main() {\n  var x = 42;\n  print(\"hi\"); // c\n}\n";
    has_word(Lang::Dart, dart, Tok::Type, "void");
    has_word(Lang::Dart, dart, Tok::Func, "print");
    has_word(Lang::Dart, dart, Tok::Num, "42");
    has_word(Lang::Dart, dart, Tok::Str, "\"hi\"");
    has_word(Lang::Dart, dart, Tok::Comment, "// c");

    let swift = "struct Foo {\n  let x: Int = 1\n  func bar() -> String { return \"hi\" }\n}\n";
    has_word(Lang::Swift, swift, Tok::Keyword, "struct");
    has_word(Lang::Swift, swift, Tok::Keyword, "let");
    has_word(Lang::Swift, swift, Tok::Type, "Int");
    has_word(Lang::Swift, swift, Tok::Type, "String");
    has_word(Lang::Swift, swift, Tok::Str, "\"hi\"");
    has_word(Lang::Swift, swift, Tok::Num, "1");

    let elixir = "defmodule Foo do\n  def bar(x), do: x + 1 # c\nend\n";
    has_word(Lang::Elixir, elixir, Tok::Keyword, "defmodule");
    has_word(Lang::Elixir, elixir, Tok::Type, "Foo");
    has_word(Lang::Elixir, elixir, Tok::Func, "bar");
    has_word(Lang::Elixir, elixir, Tok::Comment, "# c");
    has_word(Lang::Elixir, elixir, Tok::Num, "1");

    let erlang = "-module(foo).\n-export([bar/0]).\nbar() -> \"hi\". % c\n";
    has_prefix(Lang::Erlang, erlang, Tok::Macro, "-module");
    has_word(Lang::Erlang, erlang, Tok::Func, "bar");
    has_word(Lang::Erlang, erlang, Tok::Str, "\"hi\"");
    has_word(Lang::Erlang, erlang, Tok::Comment, "% c");

    let clojure = "(defn foo [x]\n  ;; c\n  (+ x 1))\n";
    has_word(Lang::Clojure, clojure, Tok::Keyword, "defn");
    has_word(Lang::Clojure, clojure, Tok::Func, "foo");
    has_word(Lang::Clojure, clojure, Tok::Comment, ";; c");
    has_word(Lang::Clojure, clojure, Tok::Num, "1");

    let churn = "(defun foo (x)\n  ;; c\n  (+ x 1))\n";
    assert!(has_tok(Lang::Lisp, churn, Tok::Keyword));
    assert!(has_tok(Lang::Lisp, churn, Tok::Comment));

    let zig = "pub fn main() void {\n  var x: i32 = 42;\n  _ = x;\n}\n";
    has_word(Lang::Zig, zig, Tok::Keyword, "pub");
    has_word(Lang::Zig, zig, Tok::Keyword, "fn");
    has_word(Lang::Zig, zig, Tok::Func, "main");
    has_word(Lang::Zig, zig, Tok::Type, "i32");
    has_word(Lang::Zig, zig, Tok::Num, "42");

    let nim = "proc main() =\n  # c\n  let x = 42\n  echo \"hi\"\n";
    has_word(Lang::Nim, nim, Tok::Keyword, "proc");
    has_word(Lang::Nim, nim, Tok::Func, "main");
    has_word(Lang::Nim, nim, Tok::Comment, "# c");
    has_word(Lang::Nim, nim, Tok::Num, "42");
    has_word(Lang::Nim, nim, Tok::Str, "\"hi\"");

    let solidity = "pragma solidity ^0.8.0;\ncontract Foo {\n  uint256 public x = 1; // c\n}\n";
    has_word(Lang::Solidity, solidity, Tok::Keyword, "contract");
    has_word(Lang::Solidity, solidity, Tok::Type, "Foo");
    has_word(Lang::Solidity, solidity, Tok::Num, "0.8.0");
    has_word(Lang::Solidity, solidity, Tok::Comment, "// c");

    let julia = "function foo(x::Int)\n  # c\n  return x + 1\nend\n";
    has_word(Lang::Julia, julia, Tok::Keyword, "function");
    has_word(Lang::Julia, julia, Tok::Func, "foo");
    has_word(Lang::Julia, julia, Tok::Type, "Int");
    has_word(Lang::Julia, julia, Tok::Comment, "# c");
    has_word(Lang::Julia, julia, Tok::Num, "1");

    let r = "f <- function(x) {\n  # c\n  x + 1\n}\n";
    has_word(Lang::R, r, Tok::Keyword, "function");
    has_word(Lang::R, r, Tok::Comment, "# c");
    has_word(Lang::R, r, Tok::Num, "1");
}

#[test]
fn embedded_and_config_token_classes() {
    let latex = "\\documentclass{article}\n\\begin{document}\nHello $x^2$ % c\n\\end{document}\n";
    has_word(Lang::Latex, latex, Tok::Keyword, "\\documentclass");
    has_word(Lang::Latex, latex, Tok::Func, "\\begin");
    has_word(Lang::Latex, latex, Tok::Comment, "% c");

    let graphql = "type Query {\n  user(id: ID!): User # c\n}\n";
    has_word(Lang::GraphQL, graphql, Tok::Keyword, "type");
    has_word(Lang::GraphQL, graphql, Tok::Type, "Query");
    has_word(Lang::GraphQL, graphql, Tok::Comment, "# c");

    let proto = "syntax = \"proto3\";\nmessage Foo {\n  string name = 1; // c\n}\n";
    has_word(Lang::Protobuf, proto, Tok::Keyword, "syntax");
    has_word(Lang::Protobuf, proto, Tok::Str, "\"proto3\"");
    has_word(Lang::Protobuf, proto, Tok::Keyword, "message");
    has_word(Lang::Protobuf, proto, Tok::Type, "Foo");
    has_word(Lang::Protobuf, proto, Tok::Type, "string");
    has_word(Lang::Protobuf, proto, Tok::Num, "1");
    has_word(Lang::Protobuf, proto, Tok::Comment, "// c");

    let thrift = "namespace java com.example\nstruct User {\n  1: required string name\n  2: optional i32 age = 0 // c\n}\n";
    has_word(Lang::Thrift, thrift, Tok::Keyword, "namespace");
    has_word(Lang::Thrift, thrift, Tok::Keyword, "struct");
    has_word(Lang::Thrift, thrift, Tok::Keyword, "required");
    has_word(Lang::Thrift, thrift, Tok::Type, "string");
    has_word(Lang::Thrift, thrift, Tok::Type, "i32");
    has_word(Lang::Thrift, thrift, Tok::Num, "1");
    has_word(Lang::Thrift, thrift, Tok::Comment, "// c");

    let diff = "--- a/file.rs\n+++ b/file.rs\n@@ -1,2 +1,3 @@\n-old\n+new\n context\n";
    has_word(Lang::Diff, diff, Tok::Comment, "--- a/file.rs");
    has_word(Lang::Diff, diff, Tok::Attr, "@@ -1,2 +1,3 @@");
    has_word(Lang::Diff, diff, Tok::Keyword, "-old");
    has_word(Lang::Diff, diff, Tok::Str, "+new");

    let make = "all: build\n\tcargo build # c\nVAR := value\n";
    has_word(Lang::Makefile, make, Tok::Func, "all");
    has_word(Lang::Makefile, make, Tok::Comment, "# c");
    has_word(Lang::Makefile, make, Tok::Punct, ":=");

    let cmake = "cmake_minimum_required(VERSION 3.10)\nproject(foo)\nset(SRC main.cpp) # c\n";
    has_word(Lang::CMake, cmake, Tok::Func, "cmake_minimum_required");
    has_word(Lang::CMake, cmake, Tok::Func, "project");
    has_word(Lang::CMake, cmake, Tok::Comment, "# c");

    let docker = "FROM rust:1.85 AS build\nRUN cargo build --release\n# c\nENV FOO=bar\n";
    has_word(Lang::Dockerfile, docker, Tok::Keyword, "FROM");
    has_prefix(Lang::Dockerfile, docker, Tok::Keyword, "RUN");
    has_word(Lang::Dockerfile, docker, Tok::Comment, "# c");

    let hcl = "resource \"aws_instance\" \"web\" {\n  ami = \"abc\" # c\n}\n";
    has_word(Lang::Hcl, hcl, Tok::Keyword, "resource");
    has_word(Lang::Hcl, hcl, Tok::Str, "\"aws_instance\"");
    has_word(Lang::Hcl, hcl, Tok::Comment, "# c");

    let nix = "{ pkgs ? import <nixpkgs> {} }:\nlet x = 1; in\npkgs.hello # c\n";
    has_word(Lang::Nix, nix, Tok::Keyword, "let");
    has_word(Lang::Nix, nix, Tok::Func, "import");
    has_word(Lang::Nix, nix, Tok::Num, "1");
    has_word(Lang::Nix, nix, Tok::Comment, "# c");
}

#[test]
fn hardware_and_legacy_token_classes() {
    let fortran =
        "program hello\n  integer :: x\n  x = 42 ! c\n  print *, \"hi\"\nend program hello\n";
    has_word(Lang::Fortran, fortran, Tok::Keyword, "program");
    has_word(Lang::Fortran, fortran, Tok::Type, "integer");
    has_word(Lang::Fortran, fortran, Tok::Num, "42");
    has_word(Lang::Fortran, fortran, Tok::Comment, "! c");
    has_word(Lang::Fortran, fortran, Tok::Str, "\"hi\"");

    let cobol = "IDENTIFICATION DIVISION.\nPROGRAM-ID. HELLO.\nDISPLAY \"HI\".\n* comment\n";
    has_word(Lang::Cobol, cobol, Tok::Keyword, "IDENTIFICATION DIVISION");
    has_word(Lang::Cobol, cobol, Tok::Keyword, "DISPLAY");
    has_word(Lang::Cobol, cobol, Tok::Str, "\"HI\"");
    has_word(Lang::Cobol, cobol, Tok::Comment, "* comment");

    let pascal =
        "program Hello;\nvar x: integer;\nbegin\n  x := 42; // c\n  writeln('hi');\nend.\n";
    has_word(Lang::Pascal, pascal, Tok::Keyword, "program");
    has_word(Lang::Pascal, pascal, Tok::Keyword, "begin");
    has_word(Lang::Pascal, pascal, Tok::Num, "42");
    has_word(Lang::Pascal, pascal, Tok::Comment, "// c");
    has_word(Lang::Pascal, pascal, Tok::Str, "'hi'");

    let asm = "section .text\nglobal _start\n_start:\n  mov eax, 1 ; c\n  ret\n";
    has_word(Lang::Assembly, asm, Tok::Keyword, "eax");
    has_word(Lang::Assembly, asm, Tok::Num, "1");
    has_word(Lang::Assembly, asm, Tok::Comment, "; c");
    has_word(Lang::Assembly, asm, Tok::Type, "_start");

    let verilog = "module foo(input wire clk);\nassign x = 1; // c\nendmodule\n";
    has_word(Lang::Verilog, verilog, Tok::Keyword, "module");
    has_word(Lang::Verilog, verilog, Tok::Keyword, "endmodule");
    has_word(Lang::Verilog, verilog, Tok::Num, "1");
    has_word(Lang::Verilog, verilog, Tok::Comment, "// c");

    let vhdl = "entity foo is\n  port (clk : in std_logic);\nend entity;\n-- c\n";
    has_word(Lang::Vhdl, vhdl, Tok::Keyword, "entity");
    has_word(Lang::Vhdl, vhdl, Tok::Keyword, "port");
    has_word(Lang::Vhdl, vhdl, Tok::Comment, "-- c");
}

#[test]
fn multiline_state_carrying() {
    let spans = highlight_snippet(Lang::Rust, "/* block\nstill */ let y = 1;");
    assert!(spans[0].iter().any(|s| s.tok == Tok::Comment));
    assert!(spans[1].iter().any(|s| s.tok == Tok::Comment));
    assert!(spans[1].iter().any(|s| s.tok == Tok::Keyword));
    assert!(spans[1].iter().any(|s| s.tok == Tok::Num));

    let rust_raw = "let s = r#\"first\nsecond\"#;\nlet n = 1;";
    let spans = highlight_snippet(Lang::Rust, rust_raw);
    assert!(spans[0].iter().any(|s| s.tok == Tok::Str));
    assert!(spans[1].iter().any(|s| s.tok == Tok::Str));
    assert!(!spans[1].iter().any(|s| s.tok == Tok::Keyword));
    assert!(spans[2].iter().any(|s| s.tok == Tok::Keyword));

    let html = "<!-- hidden\nstill hidden --><div>x</div>";
    let spans = highlight_snippet(Lang::Html, html);
    assert!(spans[1].iter().any(|s| s.tok == Tok::Comment));
    assert!(spans[1].iter().any(|s| s.tok == Tok::Keyword));

    let css = "/* hidden\nstill hidden */ a { color: red; }";
    let spans = highlight_snippet(Lang::Css, css);
    assert!(spans[1].iter().any(|s| s.tok == Tok::Comment));
    assert!(spans[1].iter().any(|s| s.tok == Tok::Prop));

    let ps = "$s = @\"\nline one\nline two\n\"@\n$x = 1";
    let spans = highlight_snippet(Lang::PowerShell, ps);
    assert!(spans[1].iter().any(|s| s.tok == Tok::Str));
    assert!(spans[2].iter().any(|s| s.tok == Tok::Str));
    assert!(spans[3].iter().any(|s| s.tok == Tok::Str));
    assert!(spans[4].iter().any(|s| s.tok == Tok::Num));
}

#[test]
fn highlighter_line_continuation_matches_highlight() {
    let h = Highlighter::new(Lang::Rust);
    let (first, state) = h.line("/* start", LexState::Normal);
    assert!(first.iter().any(|s| s.tok == Tok::Comment));
    assert_ne!(state, LexState::Normal);
    let (second, state) = h.line("end */ let x = 1;", state);
    assert!(second.iter().any(|s| s.tok == Tok::Comment));
    assert!(second.iter().any(|s| s.tok == Tok::Keyword));
    let (third, _) = h.line("let z = 2;", state);
    assert!(third.iter().any(|s| s.tok == Tok::Keyword));
    assert!(!third.iter().any(|s| s.tok == Tok::Comment));

    let lines = vec![
        "/* start".to_string(),
        "end */ let x = 1;".to_string(),
        "let z = 2;".to_string(),
    ];
    let all = h.highlight(&lines);
    assert_eq!(all.len(), 3);
    assert_eq!(all[0], first);
    assert_eq!(all[1], second);
    assert_eq!(all[2], third);
}

#[test]
fn plain_fallback_never_tokens() {
    for src in [
        "fn main() { let x = 1; }",
        "SELECT * FROM t;",
        "# Heading",
        "plain words",
    ] {
        assert!(highlight_snippet(Lang::Plain, src)
            .iter()
            .all(|l| l.is_empty()));
        let lines: Vec<String> = src.lines().map(str::to_string).collect();
        assert!(Highlighter::new(Lang::Plain)
            .highlight(&lines)
            .iter()
            .all(|l| l.is_empty()));
    }
    let (spans, state) = Highlighter::new(Lang::Plain).line("let x = 1;", LexState::Normal);
    assert!(spans.is_empty());
    assert_eq!(state, LexState::Normal);
}

#[test]
fn spans_stay_inside_unicode_lines() {
    let src = "let s = \"héllo 世界\"; // ✓ comment — ok\nfn café() { let x = 1; }\n";
    let lines: Vec<String> = src.lines().map(str::to_string).collect();
    let spans = Highlighter::new(Lang::Rust).highlight(&lines);
    for (line, line_spans) in lines.iter().zip(spans) {
        let n = line.chars().count();
        let mut prev_end = 0;
        for s in line_spans {
            assert!(s.start <= s.end, "inverted span {:?}", s);
            assert!(s.end <= n, "span {:?} past {} chars in {:?}", s, n, line);
            assert!(s.start >= prev_end, "overlap at {:?} in {:?}", s, line);
            prev_end = s.end;
        }
    }
    let toks = tokens(Lang::Rust, src);
    assert!(toks
        .iter()
        .any(|(t, w)| *t == Tok::Str && w.contains("héllo")));
}

#[test]
fn large_buffer_highlights_every_line() {
    let mut lines = Vec::new();
    for i in 0..3000 {
        lines.push(format!(
            "fn f{i}(x: u32) -> u32 {{ let s = \"v{i}\"; /* c */ x + {i} }}"
        ));
    }
    let spans = Highlighter::new(Lang::Rust).highlight(&lines);
    assert_eq!(spans.len(), lines.len());
    assert!(spans.iter().all(|l| !l.is_empty()));
    assert!(spans[2999].iter().any(|s| s.tok == Tok::Func));
}

#[test]
fn detection_matrix_extensions() {
    use Lang::*;
    let cases: &[(&str, Lang)] = &[
        ("main.rs", Rust),
        ("app.js", JavaScript),
        ("app.mjs", JavaScript),
        ("app.cjs", JavaScript),
        ("app.jsx", Jsx),
        ("app.ts", TypeScript),
        ("app.mts", TypeScript),
        ("app.cts", TypeScript),
        ("app.tsx", Tsx),
        ("data.json", Json),
        ("data.jsonc", Json),
        ("data.json5", Json),
        ("notebook.ipynb", Json),
        ("script.py", Python),
        ("script.pyi", Python),
        ("script.pyw", Python),
        ("main.go", Go),
        ("main.c", C),
        ("main.h", C),
        ("main.cc", Cpp),
        ("main.cpp", Cpp),
        ("main.cxx", Cpp),
        ("main.hpp", Cpp),
        ("main.hh", Cpp),
        ("main.hxx", Cpp),
        ("main.inl", Cpp),
        ("Main.cs", CSharp),
        ("Main.csx", CSharp),
        ("View.mm", ObjectiveC),
        ("Main.java", Java),
        ("Main.kt", Kotlin),
        ("build.kts", Kotlin),
        ("Main.scala", Scala),
        ("build.sbt", Scala),
        ("build.gradle", Groovy),
        ("script.groovy", Groovy),
        ("run.sh", Shell),
        ("run.bash", Shell),
        ("run.zsh", Shell),
        ("run.ksh", Shell),
        ("run.fish", Fish),
        ("Cargo.toml", Toml),
        ("config.toml", Toml),
        ("config.yml", Yaml),
        ("config.yaml", Yaml),
        ("index.html", Html),
        ("index.htm", Html),
        ("index.xhtml", Html),
        ("style.css", Css),
        ("style.scss", Scss),
        ("style.sass", Sass),
        ("style.less", Less),
        ("style.styl", Stylus),
        ("README.md", Markdown),
        ("README.markdown", Markdown),
        ("README.mdx", Markdown),
        ("README.mdown", Markdown),
        ("notes.rst", Rst),
        ("paper.tex", Latex),
        ("paper.ltx", Latex),
        ("refs.bib", Latex),
        ("settings.ini", Ini),
        ("settings.cfg", Ini),
        ("app.conf", Ini),
        ("app.rb", Ruby),
        ("lib/util.pl", Perl),
        ("Mod.pm", Perl),
        ("doc.pod", Perl),
        ("query.sql", Sql),
        ("schema.ddl", Sql),
        ("script.ps1", PowerShell),
        ("module.psm1", PowerShell),
        ("data.psd1", PowerShell),
        ("build.bat", Batch),
        ("build.cmd", Batch),
        ("Dockerfile", Dockerfile),
        ("Makefile", Makefile),
        ("rules.mk", Makefile),
        ("CMakeLists.txt", CMake),
        ("toolchain.cmake", CMake),
        ("Main.hs", Haskell),
        ("Main.ml", OCaml),
        ("Main.mli", OCaml),
        ("app.erl", Erlang),
        ("app.ex", Elixir),
        ("app.exs", Elixir),
        ("core.clj", Clojure),
        ("app.cljs", Clojure),
        ("init.lisp", Lisp),
        ("init.el", Lisp),
        ("init.scm", Scheme),
        ("init.rkt", Racket),
        ("main.dart", Dart),
        ("main.swift", Swift),
        ("Program.fs", FSharp),
        ("Program.fsx", FSharp),
        ("Program.vb", VbNet),
        ("main.jl", Julia),
        ("analysis.r", R),
        ("main.zig", Zig),
        ("main.nim", Nim),
        ("main.cr", Crystal),
        ("main.sol", Solidity),
        ("main.f90", Fortran),
        ("main.f", FortranFixed),
        ("main.f77", FortranFixed),
        ("main.cbl", Cobol),
        ("main.cob", Cobol),
        ("main.pas", Pascal),
        ("main.dpr", Delphi),
        ("boot.asm", Assembly),
        ("boot.s", Assembly),
        ("top.v", Verilog),
        ("top.sv", SystemVerilog),
        ("top.vhd", Vhdl),
        ("msg.proto", Protobuf),
        ("schema.graphql", GraphQL),
        ("api.thrift", Thrift),
        ("main.tf", Hcl),
        ("vars.tfvars", Hcl),
        ("config.hcl", Hcl),
        ("flake.nix", Nix),
        ("App.vue", Vue),
        ("App.svelte", Svelte),
        ("Page.astro", Astro),
        ("view.hbs", Handlebars),
        ("page.j2", Jinja),
        ("page.jinja", Jinja),
        ("page.twig", Twig),
        ("patch.diff", Diff),
        ("fix.patch", Diff),
        ("data.csv", Csv),
        ("data.tsv", Csv),
        ("local.env", DotEnv),
        ("view.erb", Erb),
        ("main.adb", Ada),
        ("script.awk", Awk),
        ("app.coffee", CoffeeScript),
        ("app.d", D),
        ("Main.elm", Elm),
        ("player.gd", GDScript),
        ("shader.frag", Glsl),
        ("shader.vert", Glsl),
        ("query.jq", Jq),
        ("config.jsonnet", Jsonnet),
        ("main.odin", Odin),
        ("site.pp", Puppet),
        ("Main.purs", PureScript),
        ("ui.qml", Qml),
        ("doc.typ", Typst),
        ("plugin.vim", VimScript),
        ("shader.wgsl", Wgsl),
        ("keys.properties", Properties),
        ("notes.org", Org),
        ("doc.adoc", AsciiDoc),
        ("unknown.zzz", Plain),
        ("no_extension", Plain),
    ];
    let mut extensions: Vec<&str> = Vec::new();
    for (name, expected) in cases {
        assert_eq!(detect_name(name), *expected, "detecting {name}");
        let p = Path::new(name);
        assert_eq!(detect(p), *expected, "detecting path {name}");
        if let Some(ext) = p.extension() {
            extensions.push(ext.to_str().unwrap());
        }
    }
    extensions.sort_unstable();
    extensions.dedup();
    assert!(
        extensions.len() >= 100,
        "only {} distinct extensions covered",
        extensions.len()
    );
}

#[test]
fn detection_matrix_special_filenames() {
    use Lang::*;
    let cases: &[(&str, Lang)] = &[
        ("Dockerfile", Dockerfile),
        ("dockerfile", Dockerfile),
        ("Dockerfile.dev", Dockerfile),
        ("Containerfile", Dockerfile),
        ("Makefile", Makefile),
        ("makefile", Makefile),
        ("GNUmakefile", Makefile),
        ("Makefile.am", Makefile),
        ("CMakeLists.txt", CMake),
        ("Cargo.toml", Toml),
        ("Cargo.lock", Toml),
        ("Pipfile", Toml),
        ("poetry.lock", Toml),
        (".gitignore", GitIgnore),
        (".dockerignore", GitIgnore),
        (".gitattributes", GitAttributes),
        (".gitconfig", GitConfig),
        (".gitmodules", GitConfig),
        (".env", DotEnv),
        (".env.local", DotEnv),
        (".env.example", DotEnv),
        (".envrc", DotEnv),
        ("package.json", Json),
        ("tsconfig.json", Json),
        ("package-lock.json", Json),
        (".babelrc", Json),
        (".eslintrc", Json),
        (".prettierrc", Json),
        ("app.d.ts", TypeScript),
        ("types.d.mts", TypeScript),
        ("view.blade.php", Blade),
        ("index.html.erb", Html),
        ("Gemfile", Ruby),
        ("Rakefile", Ruby),
        ("Vagrantfile", Ruby),
        ("Jenkinsfile", Groovy),
        ("go.mod", Go),
        ("go.work", Go),
        (".bashrc", Shell),
        (".zshrc", Shell),
        (".profile", Shell),
        (".vimrc", VimScript),
        ("_vimrc", VimScript),
        (".editorconfig", Ini),
        (".pylintrc", Ini),
        ("nginx.conf", Nginx),
        ("Procfile", Shell),
        (".environment", Plain),
        (".env.production", DotEnv),
        ("CMakeLists.txt.in", Plain),
        ("custom.cmake.in", CMake),
        ("app.blade.php", Blade),
        ("script.ps1", PowerShell),
        ("_start", Plain),
        ("LICENSE", Plain),
        ("README", Plain),
    ];
    for (name, expected) in cases {
        assert_eq!(detect_name(name), *expected, "detecting {name}");
    }
}

#[test]
fn ambiguous_extensions_sniff_content() {
    let dir = std::env::temp_dir().join(format!("oxicode-lang-sniff-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();

    let objc = dir.join("view.m");
    std::fs::write(
        &objc,
        "#import <Foundation/Foundation.h>\n@interface Foo : NSObject\n@end\n",
    )
    .unwrap();
    assert_eq!(detect(&objc), Lang::ObjectiveC);

    let matlab = dir.join("plot.m");
    std::fs::write(
        &matlab,
        "function y = plot_it(x)\n% a comment\n  y = x .^ 2;\nend\n",
    )
    .unwrap();
    assert_eq!(detect(&matlab), Lang::Matlab);

    let verilog = dir.join("top.v");
    std::fs::write(
        &verilog,
        "module top(input clk);\n  always @(posedge clk) reg x;\nendmodule\n",
    )
    .unwrap();
    assert_eq!(detect(&verilog), Lang::Verilog);

    let vlang = dir.join("main.v");
    std::fs::write(
        &vlang,
        "module main\nfn main() {\n  mut x := 1\n  println(x)\n}\n",
    )
    .unwrap();
    assert_eq!(detect(&vlang), Lang::Vlang);

    assert_eq!(detect_name("mystery.m"), Lang::ObjectiveC);
    assert_eq!(detect_name("mystery.v"), Lang::Verilog);

    assert_eq!(detect_name("x.c++"), Lang::Cpp);
    assert_eq!(detect_name("x.c#"), Lang::CSharp);
    assert_eq!(detect_name("x.sh"), Lang::Shell);
    assert_eq!(detect_name("x.yml"), Lang::Yaml);
    assert_eq!(detect_name("x.rust"), Lang::Rust);
    assert_eq!(detect_name("x.python"), Lang::Python);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn every_language_variant_has_highlighting_for_its_samples() {
    let samples: &[(Lang, &str)] = &[
        (Lang::Rust, "fn main() { let x = 1; }"),
        (Lang::JavaScript, "const x = 1; // c"),
        (Lang::TypeScript, "const x: number = 1;"),
        (Lang::Json, "{\"a\": 1}"),
        (Lang::Python, "def f(x): return x"),
        (Lang::Go, "package main\nfunc main() {}"),
        (Lang::C, "int main(void) { return 0; }"),
        (Lang::Cpp, "class A { public: int x; };"),
        (Lang::Java, "class A { int x = 1; }"),
        (Lang::Shell, "echo \"hi\" # c"),
        (Lang::Toml, "key = \"value\""),
        (Lang::Yaml, "key: value"),
        (Lang::Html, "<div class=\"a\">x</div>"),
        (Lang::Css, "a { color: red; }"),
        (Lang::Markdown, "# Title\n\ntext"),
        (Lang::Jsx, "const A = () => <div>x</div>;"),
        (Lang::Tsx, "const A = () => <div>x</div>;"),
        (Lang::CSharp, "class A { int x = 1; }"),
        (Lang::ObjectiveC, "int main() { return 0; }"),
        (Lang::Kotlin, "fun main() {}"),
        (Lang::Scala, "object Main {}"),
        (Lang::Groovy, "def x = 1"),
        (Lang::Ruby, "def f; 1; end"),
        (Lang::Php, "<?php echo \"hi\"; ?>"),
        (Lang::Perl, "my $x = 1; # c"),
        (Lang::Lua, "local x = 1 -- c"),
        (Lang::Xml, "<a b=\"c\"/>"),
        (Lang::Svg, "<svg></svg>"),
        (Lang::Rst, "Title\n=====\n\ntext"),
        (Lang::Latex, "\\section{Title} % c"),
        (Lang::Ini, "[a]\nkey = value"),
        (Lang::Sql, "SELECT 1; -- c"),
        (Lang::PowerShell, "$x = 1 # c"),
        (Lang::Batch, "@echo off\nREM c\necho hi"),
        (Lang::Dockerfile, "FROM alpine\nRUN echo hi"),
        (Lang::Makefile, "all:\n\techo hi"),
        (Lang::CMake, "project(foo) # c"),
        (Lang::Haskell, "main = putStrLn \"hi\""),
        (Lang::OCaml, "let x = 1 (* c *)"),
        (Lang::Erlang, "-module(a).\nf() -> ok. % c"),
        (Lang::Elixir, "def f, do: 1 # c"),
        (Lang::Clojure, "(def x 1) ; c"),
        (Lang::Lisp, "(defun f () 1) ; c"),
        (Lang::Scheme, "(define x 1) ; c"),
        (Lang::Racket, "(define x 1) ; c"),
        (Lang::Dart, "void main() { print(1); }"),
        (Lang::Swift, "let x: Int = 1"),
        (Lang::FSharp, "let x = 1 // c"),
        (Lang::VbNet, "Dim x As Integer = 1 ' c"),
        (Lang::Julia, "x = 1 # c"),
        (Lang::R, "x <- 1 # c"),
        (Lang::Matlab, "x = 1; % c"),
        (Lang::Zig, "const x: i32 = 1;"),
        (Lang::Nim, "let x = 1 # c"),
        (Lang::Crystal, "x = 1 # c"),
        (Lang::Vlang, "fn main() { println(\"hi\") }"),
        (Lang::Solidity, "contract A { uint x = 1; }"),
        (Lang::Fortran, "x = 1 ! c"),
        (Lang::FortranFixed, "      X = 1\nC c"),
        (Lang::Cobol, "DISPLAY \"HI\"."),
        (Lang::Pascal, "program a; begin end. // c"),
        (Lang::Delphi, "program a; begin end. // c"),
        (Lang::Assembly, "mov eax, 1 ; c"),
        (Lang::Verilog, "module a; endmodule // c"),
        (Lang::SystemVerilog, "module a; logic x; endmodule // c"),
        (Lang::Vhdl, "entity a is end entity; -- c"),
        (Lang::Protobuf, "message A { string x = 1; }"),
        (Lang::GraphQL, "type A { x: String } # c"),
        (Lang::Thrift, "struct A { 1: i32 x } // c"),
        (Lang::Hcl, "resource \"a\" \"b\" { x = 1 } # c"),
        (Lang::Nix, "let x = 1; in x # c"),
        (Lang::Vue, "<template><div>x</div></template>"),
        (Lang::Svelte, "<script>let x = 1;</script>"),
        (Lang::Astro, "---\nconst x = 1;\n---\n<h1>hi</h1>"),
        (Lang::Handlebars, "<div>{{name}}</div>"),
        (Lang::Jinja, "{% if x %}<div>{{ x }}</div>{% endif %}"),
        (Lang::Twig, "{% if x %}<div>{{ x }}</div>{% endif %}"),
        (Lang::Blade, "<div>{{ $x }}</div>"),
        (Lang::Razor, "<div>@Model.Name</div>"),
        (Lang::Diff, "--- a\n+++ b\n-old\n+new"),
        (Lang::GitIgnore, "# c\n*.log\ntarget/"),
        (Lang::GitConfig, "[user]\n\tname = x # c"),
        (Lang::GitAttributes, "*.rs text eol=lf # c"),
        (Lang::Csv, "a,b,c\n1,2,3"),
        (Lang::DotEnv, "KEY=value # c"),
        (Lang::Scss, "$x: 1px; .a { color: red; } // c"),
        (Lang::Sass, "$x: 1px\n.a\n  color: red // c"),
        (Lang::Less, "@x: 1px; .a { color: red; } // c"),
        (Lang::Fish, "set x 1 # c\necho $x"),
        (Lang::Erb, "<div><%= x %></div>"),
        (Lang::Ada, "procedure A is begin null; end A; -- c"),
        (Lang::Awk, "BEGIN { print \"hi\" } # c"),
        (Lang::CoffeeScript, "x = 1 # c"),
        (Lang::D, "void main() { int x = 1; } // c"),
        (Lang::Elm, "main = text \"hi\" -- c"),
        (Lang::GDScript, "func _ready():\n  var x = 1 # c"),
        (Lang::Glsl, "void main() { float x = 1.0; } // c"),
        (Lang::Jq, ".foo | length # c"),
        (Lang::Jsonnet, "{ x: 1 } // c"),
        (Lang::Odin, "main :: proc() { x := 1 } // c"),
        (
            Lang::Puppet,
            "class foo { file { '/x': ensure => present } } # c",
        ),
        (Lang::PureScript, "main = log \"hi\" -- c"),
        (Lang::Qml, "Item { width: 100 } // c"),
        (Lang::Stylus, "body\n  color red // c"),
        (Lang::Typst, "= Heading\n#let x = 1"),
        (Lang::VimScript, "let x = 1 \" c"),
        (Lang::Wgsl, "fn main() -> f32 { return 1.0; } // c"),
        (Lang::Nginx, "server { listen 80; # c }"),
        (Lang::Crontab, "* * * * * echo hi # c"),
        (Lang::Properties, "key=value # c"),
        (Lang::Org, "* Heading\ntext # c"),
        (Lang::AsciiDoc, "= Heading\ntext // c"),
    ];
    for (lang, src) in samples {
        let toks = tokens(*lang, src);
        assert!(
            !toks.is_empty(),
            "language {:?} produced no tokens for {:?}",
            lang,
            src
        );
        let chars_per_line: Vec<usize> = src.lines().map(|l| l.chars().count()).collect();
        let spans = highlight_snippet(*lang, src);
        assert_eq!(spans.len(), chars_per_line.len());
        for (line, line_spans) in spans.iter().enumerate() {
            for s in line_spans {
                assert!(
                    s.end <= chars_per_line[line],
                    "language {:?} span {:?} past line {} ({:?})",
                    lang,
                    s,
                    line,
                    src
                );
            }
        }
    }
}

#[test]
fn line_comment_table_is_filled_for_all_mainstream_languages() {
    use Lang::*;
    assert_eq!(Rust.line_comment(), "//");
    assert_eq!(Python.line_comment(), "#");
    assert_eq!(Sql.line_comment(), "--");
    assert_eq!(Lua.line_comment(), "--");
    assert_eq!(Haskell.line_comment(), "--");
    assert_eq!(VbNet.line_comment(), "'");
    assert_eq!(Batch.line_comment(), "REM ");
    assert_eq!(Latex.line_comment(), "%");
    assert_eq!(Clojure.line_comment(), ";");
    assert_eq!(Html.line_comment(), "<!--");
    assert_eq!(Css.line_comment(), "/*");
    assert_eq!(Json.line_comment(), "");
    assert_eq!(Plain.line_comment(), "");
    for (lang, _) in [
        (Rust, ""),
        (CSharp, ""),
        (Kotlin, ""),
        (Swift, ""),
        (Dart, ""),
        (Zig, ""),
        (Go, ""),
        (Zig, ""),
        (Yaml, ""),
        (Toml, ""),
        (Dockerfile, ""),
    ] {
        assert!(!lang.label().is_empty());
    }
}

#[test]
fn labels_stay_unique() {
    use std::collections::HashSet;
    let langs = [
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
    let mut labels = HashSet::new();
    for l in langs {
        assert!(labels.insert(l.label()), "duplicate label {:?}", l.label());
        assert!(!l.label().is_empty());
    }
    assert!(labels.len() >= 110);
}

#[test]
fn wave2_qa_regressions_are_fixed() {
    let yaml = "raw: |\n  text here\nnext: 1\nfolded: >\n  more text\n";
    assert!(tokens(Lang::Yaml, yaml)
        .iter()
        .any(|(t, w)| *t == Tok::Str && w.contains("text here")));
    assert!(tokens(Lang::Yaml, yaml)
        .iter()
        .any(|(t, w)| *t == Tok::Str && w.contains("more text")));

    let ini = "[section]\nkey=value\n; comment\n";
    assert!(tokens(Lang::Ini, ini)
        .iter()
        .any(|(t, w)| *t == Tok::Heading && w.contains("section")));
    has_word(Lang::Ini, ini, Tok::Keyword, "key");

    let scss = "// c\n$x: 1px;\n.a { color: $x; }\n";
    has_word(Lang::Scss, scss, Tok::Comment, "// c");
    has_word(Lang::Scss, scss, Tok::Prop, "color");
    assert!(tokens(Lang::Scss, scss)
        .iter()
        .any(|(t, w)| *t == Tok::Prop && w.contains("$x")));

    // Cosmetic nits.
    let py = "def f():\n    \"\"\"doc\n    string\"\"\"\n    pass\n";
    assert!(tokens(Lang::Python, py)
        .iter()
        .any(|(t, w)| *t == Tok::Str && w.contains("doc")));
    assert!(!tokens(Lang::Python, py)
        .iter()
        .any(|(t, w)| *t == Tok::Comment && w.contains("doc")));
    assert!(tokens(Lang::Css, "a { color: red; }\n")
        .iter()
        .any(|(t, w)| *t == Tok::Type && w == "red"));
    assert!(tokens(Lang::Elixir, "def f(x), do: x + 1\n")
        .iter()
        .any(|(t, w)| *t == Tok::Keyword && w == "do:"));
    assert!(tokens(Lang::Java, "@Override\npublic void run() {}\n")
        .iter()
        .any(|(t, w)| *t == Tok::Attr && w == "@Override"));
    let dock = "FROM alpine\nRUN cargo build\n";
    assert!(tokens(Lang::Dockerfile, dock)
        .iter()
        .any(|(t, w)| *t == Tok::Keyword && w == "RUN"));
}
