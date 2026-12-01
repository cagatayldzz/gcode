//! Checks Tree-sitter capture roles after the application registers its syntax queries.

#[path = "../src/syntax.rs"]
mod syntax;

use gpui_kit::{
  base::input::{HighlightStyleResolver as _, Rope},
  component::highlighter::{HighlightTheme, SyntaxHighlighter},
};

#[test]
fn swift_uses_semantic_colors_in_both_themes() {
  syntax::register_highlights();
  let source = "// A greeting.\nstruct User {\n  let name: String\n  func greet() -> String { \"Hello \\(name)\" }\n}\n";
  let mut highlighter = SyntaxHighlighter::new("swift");
  assert!(highlighter.update(None, &Rope::from(source), None));

  for theme in [HighlightTheme::default_light(), HighlightTheme::default_dark()] {
    let styles = highlighter.styles(&(0..source.len()), &*theme);
    for (token, role) in [("// A greeting.", "comment"), ("struct", "keyword"), ("greet()", "function"), ("String", "type"), ("Hello ", "string")] {
      let offset = source.find(token).unwrap();
      let expected = theme.style(role).and_then(|style| style.color).unwrap();
      let actual = styles.iter().find(|(range, _)| range.contains(&offset)).and_then(|(_, style)| style.color);
      assert_eq!(actual, Some(expected), "{token} should use the {role} color");
    }
  }
}

#[test]
fn kotlin_uses_semantic_colors_in_both_themes() {
  syntax::register_highlights();
  let source =
    "// Says hi.\n@Composable\nfun greet(name: String?): Boolean {\n  if (name == null) return false\n  return true\n}\nclass User(val id: Int)\n";
  let mut highlighter = SyntaxHighlighter::new("kotlin");
  assert!(highlighter.update(None, &Rope::from(source), None));

  for theme in [HighlightTheme::default_light(), HighlightTheme::default_dark()] {
    let styles = highlighter.styles(&(0..source.len()), &*theme);
    for (token, role) in
      [("// Says hi.", "comment"), ("fun", "keyword"), ("greet", "function"), ("String", "type"), ("class", "keyword"), ("User", "type")]
    {
      let offset = source.find(token).unwrap();
      let expected = theme.style(role).and_then(|style| style.color).unwrap();
      let actual = styles.iter().find(|(range, _)| range.contains(&offset)).and_then(|(_, style)| style.color);
      assert_eq!(actual, Some(expected), "{token} should use the {role} color");
    }
  }
}

#[test]
fn tsx_colors_jsx_tags_attributes_and_typescript() {
  syntax::register_highlights();
  let source = "import React from \"react\";\ninterface Props { label: string }\nexport function Button({ label }: Props) {\n  const n = 1;\n  return <div className=\"a\"><Icon size={n} />{label}</div>;\n}\n";
  let mut highlighter = SyntaxHighlighter::new("tsx");
  assert!(highlighter.update(None, &Rope::from(source), None));

  for theme in [HighlightTheme::default_light(), HighlightTheme::default_dark()] {
    let styles = highlighter.styles(&(0..source.len()), &*theme);
    for (token, role) in [
      ("import", "keyword"),
      ("\"react\"", "string"),
      ("interface", "keyword"),
      ("string", "type"),
      ("function", "keyword"),
      ("div className", "tag"),
      ("className", "attribute"),
      ("Icon", "type"),
      ("1;", "number"),
    ] {
      let offset = source.find(token).unwrap();
      let expected = theme.style(role).and_then(|style| style.color).unwrap_or_else(|| panic!("the theme has no {role} color"));
      let actual = styles.iter().find(|(range, _)| range.contains(&offset)).and_then(|(_, style)| style.color);
      assert_eq!(actual, Some(expected), "{token} should use the {role} color");
    }
  }
}

fn color_of(source: &str, language: &str, token: &str) -> Option<gpui_kit::Hsla> {
  syntax::register_highlights();
  let mut highlighter = SyntaxHighlighter::new(language);
  assert!(highlighter.update(None, &Rope::from(source), None));
  let theme = test_theme();
  let styles = highlighter.styles(&(0..source.len()), &*theme);
  let offset = source.find(token).unwrap();
  styles.iter().find(|(range, _)| range.contains(&offset)).and_then(|(_, style)| style.color)
}

#[test]
fn vue_colors_template_tags_typescript_javascript_and_css() {
  let component = "<script setup lang=\"ts\">\nimport { ref } from 'vue'\nconst label: string = 'Hello'\n</script>\n<template><button :title=\"label\">{{ label }}</button></template>\n<style scoped>.button { color: red; }</style>";
  for (token, role) in [("button :title", "tag"), (":title", "attribute"), ("import", "keyword"), ("string", "type")] {
    assert_eq!(color_of(component, "vue", token), role_color(role), "{token}");
  }
  let declaration = ".button { color: red; }";
  let expected = color_of(declaration, "css", "color");
  assert!(expected.is_some());
  assert_eq!(color_of(component, "vue", "color"), expected);
  assert_eq!(color_of("<script>const count = 0;</script>", "vue", "const"), role_color("keyword"));
  assert_eq!(color_of("<script setup lang=\"ts\">\nconst label: string = 'Hello'\n", "vue", "string"), role_color("type"));
}

fn role_color(role: &str) -> Option<gpui_kit::Hsla> {
  test_theme().style(role).and_then(|style| style.color)
}

/// The kit's dark theme with the one role the app defines and the kit does not: the gold of a table's pipes.
fn test_theme() -> std::sync::Arc<HighlightTheme> {
  let mut theme = (*HighlightTheme::default_dark()).clone();
  theme.style.syntax.variant = serde_json::from_value(serde_json::json!({ "color": "#f2cc60" })).ok();
  std::sync::Arc::new(theme)
}

#[test]
fn toml_tables_are_names() {
  let source = "[package]\nname = \"x\"\n";
  assert_eq!(color_of(source, "toml", "package"), role_color("function"));
  assert_eq!(color_of(source, "toml", "\"x\""), role_color("string"));
}

#[test]
fn yaml_and_json_keys_use_the_label_role() {
  assert_eq!(color_of("name: sample\n", "yaml", "name"), role_color("label"));
  assert_eq!(color_of("{\"name\": 1}", "json", "\"name\""), role_color("label"));
}

#[test]
fn shell_commands_are_constants_and_operators_keywords() {
  let source = "ls -la | cat\necho hi\n";
  assert_eq!(color_of(source, "bash", "echo"), role_color("constant"));
  assert_eq!(color_of(source, "bash", "|"), role_color("keyword"));
}

#[test]
fn markdown_marks_use_the_roles_github_colors_come_from() {
  let source =
    "# Title\n\n> quoted\n\n- item\n\nA [link](https://example.com) and `code` and **strong**.\n\n| a | b |\n| - | - |\n| 1 | 2 |\n\n---\n";
  for role in ["title", "tag", "string", "variant", "link_uri"] {
    assert!(role_color(role).is_some(), "{role} has a color in the theme, so the comparisons below are real");
  }
  assert_eq!(color_of(source, "markdown", "Title"), role_color("title"));
  assert_eq!(color_of(source, "markdown", "# "), role_color("title"));
  assert_eq!(color_of(source, "markdown", "> "), role_color("tag"));
  assert_eq!(color_of(source, "markdown", "quoted"), role_color("tag"));
  assert_eq!(color_of(source, "markdown", "- item"), role_color("punctuation.list_marker"));
  assert_eq!(color_of(source, "markdown", "[link"), role_color("string"));
  assert_eq!(color_of(source, "markdown", "https://example.com)"), role_color("link_uri"));
  assert_eq!(color_of(source, "markdown", "`code"), role_color("string"));
  assert_eq!(color_of(source, "markdown", "code` and"), role_color("text.code.span"));
  assert_eq!(color_of(source, "markdown", "**strong"), role_color("string"));
  assert_eq!(color_of(source, "markdown", "| a"), role_color("variant"));
  assert_eq!(color_of(source, "markdown", "---"), role_color("title"));
}

#[test]
fn go_calls_and_fields_are_properties_and_declared_names_are_plain() {
  let source = "package main\nconst Limit = 1\ntype User struct { Name string }\nfunc find() { fmt.Println(user.Name) }\n";
  assert_eq!(color_of(source, "go", "Println"), role_color("property"));
  assert_eq!(color_of(source, "go", "Name)"), role_color("property"));
  assert_eq!(color_of(source, "go", "Name string"), role_color("property"));
  assert_eq!(color_of(source, "go", "Limit"), role_color("variable"));
  assert_eq!(color_of(source, "go", "find"), role_color("variable"));
}

#[test]
fn wgsl_colors_shader_attributes_types_and_functions() {
  let source = "// Shader\n@fragment fn shade() -> @location(0) vec4<f32> {\n  let amount = abs(0.5);\n  return vec4<f32>(amount);\n}\n";
  for (token, role) in
    [("// Shader", "comment"), ("@fragment", "attribute"), ("fn", "keyword"), ("shade", "function"), ("vec4", "type"), ("0.5", "number")]
  {
    assert!(role_color(role).is_some());
    assert_eq!(color_of(source, "wgsl", token), role_color(role), "{token}");
  }
}

#[test]
fn c_colors_header_directives_types_and_declarations() {
  let source = "#ifndef HEADER_H\n#define HEADER_H\n#include <stdint.h>\n/* API */\nuint32_t render(void);\n#endif\n";
  for (token, role) in [("#ifndef", "keyword"), ("<stdint.h>", "string"), ("/* API */", "comment"), ("uint32_t", "type"), ("render", "function")] {
    assert!(role_color(role).is_some());
    assert_eq!(color_of(source, "c", token), role_color(role), "{token}");
  }
}

#[test]
fn rhai_scripts_are_colored_like_javascript() {
  syntax::register_highlights();
  let source = "// Counts.\nfn count(items) {\n  let total = 10;\n  for item in items { total += 1; }\n  \"done\"\n}\n";
  let mut highlighter = SyntaxHighlighter::new("rhai");
  assert!(highlighter.update(None, &Rope::from(source), None));

  for theme in [HighlightTheme::default_light(), HighlightTheme::default_dark()] {
    let styles = highlighter.styles(&(0..source.len()), &*theme);
    for (token, role) in [("// Counts.", "comment"), ("let", "keyword"), ("for", "keyword"), ("\"done\"", "string"), ("10;", "number")] {
      let offset = source.find(token).unwrap();
      let expected = theme.style(role).and_then(|style| style.color).unwrap();
      let actual = styles.iter().find(|(range, _)| range.contains(&offset)).and_then(|(_, style)| style.color);
      assert_eq!(actual, Some(expected), "{token} should use the {role} color");
    }
  }
}
