//! Verifies that the upstream grammars and their highlights load through the editor highlighter.

#[allow(dead_code)]
#[path = "../src/line_styles.rs"]
mod line_styles;

#[path = "../src/syntax.rs"]
mod syntax;

use gpui_kit::{
  base::input::Rope,
  component::highlighter::{HighlightTheme, SyntaxHighlighter},
};
use std::{collections::BTreeMap, path::Path, sync::Arc};
use ws_index::highlight::{Highlights, Language};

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
    ("sql", include_str!("syntax-samples/sample.sql")),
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

/// A short Rhai script with a comment, functions, bindings and strings.
const RHAI_SAMPLE: &str = "// Keep the list of devices in the state.\nfn init() { #{ devices: [], error: \"\" } }\nfn view(state) {\n  let rows = [];\n  let runtime = \"iOS\";\n  rows.push(\"iOS Simulator unavailable\");\n  rows.push(`${runtime} 18`);\n  rows\n}\n";

/// Rhai files receive syntax colors rather than falling back to plain text.
#[test]
fn rhai_extension_source_highlights_keywords_comments_and_strings() {
  syntax::register_highlights();
  let source = RHAI_SAMPLE;
  assert_eq!(syntax::language_for(Path::new("main.rhai")), "rhai");
  let mut highlighter = SyntaxHighlighter::new("rhai");
  assert!(highlighter.update(None, &Rope::from(source), None));
  assert!(highlighter.tree().is_some());
  let theme = HighlightTheme::default_dark();
  let styles = highlighter.styles(&(0..source.len()), &*theme);
  for text in ["// Keep", "fn init", "let rows", "\"iOS Simulator unavailable\"", "`${runtime}"] {
    let start = source.find(text).unwrap();
    assert!(styles.iter().any(|(range, style)| range.start <= start && start < range.end && style.color.is_some()), "no color for {text:?}");
  }
}

/// A byte range and foreground RGB value on one line of a reference document.
type ColorSpan = (usize, usize, u32);

/// Compare both editor palettes against VS Code TextMate captures for the representative documents.
#[test]
fn github_themes_match_the_reference_colors() {
  syntax::register_highlights();

  // StoreKit configurations share the JSON grammar and palette exercised below.
  assert_eq!(syntax::language_for(Path::new("Products.storekit")), "json");

  // The limit is zero when the fixture matches fully. Other limits document the remaining
  // parser differences and prevent a future change from increasing the number of mismatches.
  let cases = [
    ("sample.css", include_str!("syntax-samples/sample.css"), 40),
    ("sample.html", include_str!("syntax-samples/sample.html"), 15),
    ("sample.js", include_str!("syntax-samples/sample.js"), 48),
    ("sample.mjs", include_str!("syntax-samples/sample.mjs"), 7),
    ("sample.ts", include_str!("syntax-samples/sample.ts"), 1),
    ("sample.tsx", include_str!("syntax-samples/sample.tsx"), 0),
    ("sample.json", include_str!("syntax-samples/sample.json"), 4),
    ("bun.lock", include_str!("syntax-samples/bun.lock"), 0),
    ("sample.yaml", include_str!("syntax-samples/sample.yaml"), 4),
    ("sample.yml", include_str!("syntax-samples/sample.yml"), 0),
    ("sample.sh", include_str!("syntax-samples/sample.sh"), 12),
    ("sample.svg", include_str!("syntax-samples/sample.svg"), 0),
    ("sample.md", include_str!("syntax-samples/sample.md"), 61),
    ("sample.toml", include_str!("syntax-samples/sample.toml"), 0),
    ("sample.tpl", include_str!("syntax-samples/sample.tpl"), 0),
    ("sample.txt", include_str!("syntax-samples/sample.txt"), 0),
    ("sample.log", include_str!("syntax-samples/sample.log"), 0),
    // SQL uses the app's comment shade in the reference. Parsed identifiers, booleans, decimal points,
    // and some keywords differ from TextMate, as does the app's light-theme function shade.
    ("sample.sql", include_str!("syntax-samples/sample.sql"), 57),
  ];

  // Both render paths use the production language selection and syntax palette.
  for (dark, mode, foreground, snapshot) in [
    (true, "dark", 0xe6edf3, include_str!("syntax-samples/github-dark.colors.json")),
    (false, "light", 0x1f2328, include_str!("syntax-samples/github-light.colors.json")),
  ] {
    let foreground = gpui_kit::rgb(foreground).into();
    let mut theme = if dark { HighlightTheme::default_dark() } else { HighlightTheme::default_light() };
    syntax::apply_palette(&mut Arc::make_mut(&mut theme).style.syntax, foreground, dark);

    let reference: BTreeMap<String, Vec<Vec<ColorSpan>>> = serde_json::from_str(snapshot).unwrap();
    assert_eq!(reference.len(), cases.len());
    for (name, source, allowed) in cases {
      let language = syntax::language_for(Path::new(name));
      let range = 0..source.len();
      let styles = if let Some(line_mode) = Language::from_name(language) {
        line_styles::line_styles(line_mode, &Highlights::compute(line_mode, source), &range, &*theme)
      } else {
        let mut highlighter = SyntaxHighlighter::new(language);
        assert!(highlighter.update(None, &Rope::from(source), None), "{name} did not finish parsing");
        if language != "text" {
          assert!(highlighter.tree().is_some(), "{name} did not load its grammar and highlight query");
        }
        highlighter.styles(&range, &*theme)
      };
      let mut actual = vec![foreground; source.len()];
      for (range, style) in styles {
        if let Some(color) = style.color {
          actual[range].fill(color);
        }
      }

      // Unstyled characters use the theme foreground. The reference stores byte offsets per line.
      let expected = &reference[name];
      assert_eq!(expected.len(), source.lines().count(), "{name} changed after its reference was captured");
      let mut position = 0;
      let mut mismatches = Vec::new();
      for (index, (line, spans)) in source.lines().zip(expected).enumerate() {
        let mut expected = vec![foreground; line.len()];
        for &(start, end, color) in spans {
          expected[start..end].fill(gpui_kit::rgb(color).into());
        }
        for (offset, character) in line.char_indices() {
          if !character.is_whitespace() && actual[position + offset] != expected[offset] {
            mismatches.push(format!("{}:{} {character:?}", index + 1, offset + 1));
          }
        }
        position += line.len() + 1;
      }
      assert!(
        mismatches.len() <= allowed,
        "{name} ({mode}): {} color differences, expected at most {allowed}. {}",
        mismatches.len(),
        mismatches.join(", ")
      );
    }
  }
}

/// Carbon replaces the colors its themes name and leaves the rest of the palette as it was.
#[test]
fn carbon_recolors_keywords_functions_strings_and_comments() {
  for (dark, keyword) in [(true, 0xd19dff), (false, 0x8e4ec6)] {
    let mut theme = if dark { HighlightTheme::default_dark() } else { HighlightTheme::default_light() };
    let style = &mut Arc::make_mut(&mut theme).style.syntax;
    syntax::apply_palette(style, gpui_kit::rgb(0).into(), dark);
    let github = format!("{:?}", (&style.keyword, &style.type_));
    let file: serde_json::Value = serde_json::from_str(include_str!("../themes/carbon.json")).unwrap();
    let named = &file[if dark { "dark" } else { "light" }]["syntax"];
    let tokens = ["keyword", "function", "string", "comment"].map(|token| u32::from_str_radix(&named[token].as_str().unwrap()[1..], 16).unwrap());
    syntax::apply_tokens(style, tokens);
    let carbon = format!("{:?}", (&style.keyword, &style.type_));
    assert_ne!(github, carbon);
    assert!(carbon.contains(&format!("{:?}", gpui_kit::Hsla::from(gpui_kit::rgb(keyword)))), "{carbon}");
    assert_eq!(style.comment_doc, style.comment);
  }
}
