//! Verifies that the upstream grammars and their highlights load through the editor highlighter.

#[path = "../src/syntax.rs"]
mod syntax;

use gpui_kit::{
  base::input::Rope,
  component::highlighter::{HighlightTheme, SyntaxHighlighter},
};

/// Exercise every upstream grammar with a small example, including parsers for templates and embedded languages.
#[test]
fn upstream_parsers_load_and_parse_representative_source() {
  syntax::register_highlights();
  let theme = HighlightTheme::default_dark();
  let mut failures = Vec::new();
  for (language, source) in [
    ("agda", "module A where\nanswer : Set\nanswer = Set\n"),
    ("bash", "echo \"hello\"\n"),
    ("c", "int main(void) { return 0; }"),
    ("cpp", "namespace demo { int answer() { return 42; } }"),
    ("csharp", "class Demo { public int Answer() => 42; }"),
    ("css", ".demo { color: red; }"),
    ("ejs", "<p><%= name %></p>"),
    ("erb", "<p><%= name %></p>"),
    ("go", "package main\nfunc main() {}\n"),
    ("haskell", "module Demo where\nanswer = 42\n"),
    ("html", "<p>Hello</p>"),
    ("java", "class Demo { int answer() { return 42; } }"),
    ("javascript", "const answer = 42;"),
    ("jsdoc", "/**\n * @param {string} name The name.\n */"),
    ("json", "{\"answer\":42}"),
    ("julia", "function answer()\n    return 42\nend\n"),
    ("ocaml", "let answer = 42"),
    ("ocaml_interface", "val answer : int"),
    ("php", "<?php echo 42;"),
    ("python", "def answer():\n    return 42\n"),
    ("regex", "[a-z]+"),
    ("ruby", "def answer\n  42\nend\n"),
    ("rust", "fn answer() -> u8 { 42 }"),
    ("scala", "object Demo { val answer = 42 }"),
    ("typescript", "const answer: number = 42;"),
    ("verilog", "module demo; endmodule\n"),
    ("kotlin", "val answer: Int = 42"),
    ("swift", "let answer: Int = 42"),
    ("tsx", "const view = <p>Hello</p>;"),
  ] {
    let mut highlighter = SyntaxHighlighter::new(language);
    assert!(highlighter.update(None, &Rope::from(source), None), "{language} did not finish parsing");
    // Report failures together so a broken query cannot hide another grammar failure.
    let Some(tree) = highlighter.tree() else {
      failures.push(format!("{language} did not load a grammar and query"));
      continue;
    };
    if tree.root_node().has_error() {
      failures.push(format!("{language}: {}", tree.root_node().to_sexp()));
    }
    // Verilog has an upstream parser with no published highlighting query.
    if language != "verilog" && highlighter.styles(&(0..source.len()), &*theme).is_empty() {
      failures.push(format!("{language} did not highlight"));
    }
  }
  assert!(failures.is_empty(), "{}", failures.join("\n"));
}
