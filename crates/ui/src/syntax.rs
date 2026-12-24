//! Configures syntax highlighting for editor buffers and Git diffs.

use gpui_kit::{
  component::highlighter::{LanguageConfig, LanguageRegistry, SyntaxColors, ThemeStyle},
  rgb, Hsla,
};
use std::path::Path;
use ws_index::highlight::Language;

/// The syntax highlighting language for a file, by its extension.
pub(crate) fn language_for(path: &Path) -> &'static str {
  if let Some(language) = path.file_name().and_then(|name| name.to_str()).and_then(Language::for_file_name) {
    return language.name();
  }
  // Files known by their whole name, with no extension that tells the language.
  match path.file_name().and_then(|name| name.to_str()).unwrap_or_default() {
    "Cargo.lock" => return "toml",
    "Gemfile" | "Rakefile" => return "ruby",
    "bun.lock" | ".babelrc" | ".eslintrc" | ".prettierrc" | ".swcrc" | ".stylelintrc" => return "json",
    ".zshrc" | ".zshenv" | ".zprofile" | ".bashrc" | ".bash_profile" | ".bash_aliases" | ".profile" => return "bash",
    _ => {}
  }
  match path.extension().and_then(|extension| extension.to_str()).unwrap_or_default().to_ascii_lowercase().as_str() {
    "rs" => "rust",
    "rhai" => "rhai",
    "toml" => "toml",
    "json" | "jsonc" | "json5" | "webmanifest" | "code-workspace" | "storekit" => "json",
    "md" | "markdown" | "mdx" => "markdown",
    "ts" | "mts" | "cts" => "typescript",
    "tsx" => "tsx",
    "vue" => "vue",
    "js" | "jsx" | "mjs" | "cjs" => "javascript",
    "html" | "htm" | "xhtml" | "plist" => "html",
    "xml" | "svg" => "xml",
    "css" | "scss" => "css",
    "py" | "pyi" => "python",
    "sh" | "zsh" | "bash" | "ksh" => "bash",
    "yml" | "yaml" => "yaml",
    "swift" => "swift",
    "kt" | "kts" => "kotlin",
    "go" => "go",
    "c" | "h" => "c",
    // Use the registry names of the bundled grammars for both editor buffers and diffs.
    "agda" | "lagda" => "agda",
    "cc" | "cpp" | "cxx" | "c++" | "hh" | "hpp" | "hxx" | "h++" => "cpp",
    "cs" => "csharp",
    "ejs" => "ejs",
    "erb" | "rhtml" => "erb",
    "hs" => "haskell",
    "java" => "java",
    "jsdoc" => "jsdoc",
    "jl" => "julia",
    "ml" => "ocaml",
    "mli" => "ocaml_interface",
    "php" | "phtml" => "php",
    "regex" => "regex",
    "rb" | "rake" | "gemspec" => "ruby",
    "scala" | "sc" => "scala",
    "sql" => "sql",
    "v" | "vh" | "sv" | "svh" => "verilog",
    "wgsl" => "wgsl",
    _ => "text",
  }
}

/// Install the remaining upstream grammars and queries for both editor buffers and Git diffs.
pub(crate) fn register_highlights() {
  let registry = LanguageRegistry::singleton();
  // Rhai shares JavaScript's comments, expressions, and interpolated strings; reuse the bundled parser for those constructs.
  if let Some(mut javascript) = registry.language("javascript") {
    javascript.highlights =
      format!("((identifier) @keyword (#match? @keyword \"^(fn|private|loop|until|export|import|throw)$\"))\n{}", javascript.highlights).into();
    javascript.locals = "".into();
    registry.register("rhai", &javascript);
  }
  // These grammars are outside the Kit feature set. Load the queries shipped by their maintainers.
  for (name, grammar, highlights, locals) in [
    ("agda", tree_sitter_agda::LANGUAGE, tree_sitter_agda::HIGHLIGHTS_QUERY, ""),
    ("julia", tree_sitter_julia::LANGUAGE, include_str!("syntax/julia.scm"), ""),
    ("ocaml", tree_sitter_ocaml::LANGUAGE_OCAML, tree_sitter_ocaml::HIGHLIGHTS_QUERY, tree_sitter_ocaml::LOCALS_QUERY),
    ("ocaml_interface", tree_sitter_ocaml::LANGUAGE_OCAML_INTERFACE, tree_sitter_ocaml::HIGHLIGHTS_QUERY, tree_sitter_ocaml::LOCALS_QUERY),
    ("regex", tree_sitter_regex::LANGUAGE, tree_sitter_regex::HIGHLIGHTS_QUERY, ""),
    // The upstream Verilog release supplies a parser but no highlight query.
    ("verilog", tree_sitter_verilog::LANGUAGE, "", ""),
    ("xml", tree_sitter_xml::LANGUAGE_XML, include_str!("syntax/xml.scm"), ""),
  ] {
    registry.register(name, &LanguageConfig::new(name, grammar.into(), Vec::new(), highlights, "", locals));
  }

  // Keep the upstream SQL query in sync with the parser and map its captures to the existing theme roles.
  // Classify literals separately so the generic string capture cannot mask numbers or keyword children.
  let sql = tree_sitter_sequel::HIGHLIGHTS_QUERY
    .replace("(literal) @string", include_str!("syntax/sql.scm"))
    .replace("@type.builtin", "@keyword")
    .replace("@type.qualifier", "@keyword")
    .replace("@keyword.operator", "@keyword")
    .replace("@operator", "@keyword")
    .replace("@attribute", "@keyword")
    .replace("@storageclass", "@keyword")
    .replace("@conditional", "@keyword")
    .replace("@float", "@number");
  registry.register("sql", &LanguageConfig::new("sql", tree_sitter_sequel::LANGUAGE.into(), Vec::new(), &sql, "", ""));

  // Haskell's upstream injections recognize markup and code inside quasiquotes.
  registry.register(
    "haskell",
    &LanguageConfig::new(
      "haskell",
      tree_sitter_haskell::LANGUAGE.into(),
      ["css", "html", "haskell", "javascript", "json", "typescript"].into_iter().map(Into::into).collect(),
      tree_sitter_haskell::HIGHLIGHTS_QUERY,
      tree_sitter_haskell::INJECTIONS_QUERY,
      tree_sitter_haskell::LOCALS_QUERY,
    ),
  );

  // The template grammar is shared with EJS. Use the upstream ERB query to inject Ruby.
  if let Some(mut erb) = registry.language("erb") {
    erb.injection_languages = vec!["html".into(), "ruby".into()];
    erb.injections = tree_sitter_embedded_template::INJECTIONS_ERB_QUERY.into();
    registry.register("erb", &erb);
  }

  // Register the pattern grammar once, then keep the Kit's other JavaScript-family injections.
  registry.register(
    "ecmascript_regex",
    &LanguageConfig::new("ecmascript_regex", tree_sitter_regex::LANGUAGE.into(), Vec::new(), include_str!("syntax/tsx-regex.scm"), "", ""),
  );
  let typescript = registry.language("typescript");
  for (name, query) in [
    ("javascript", concat!(include_str!("syntax/tsx.scm"), include_str!("syntax/javascript.scm"))),
    ("typescript", include_str!("syntax/typescript.scm")),
    ("tsx", concat!(include_str!("syntax/tsx.scm"), include_str!("syntax/typescript.scm"))),
  ] {
    if let (Some(mut language), Some(typescript)) = (registry.language(name), &typescript) {
      language.highlights = query.into();
      // The queries classify declarations directly, so an overlapping local capture would hide their color.
      language.locals = "".into();
      language.injections = typescript
        .injections
        .replace(
          "((regex) @injection.content\n  (#set! injection.language \"regex\"))",
          "((regex pattern: (regex_pattern) @injection.content)\n  (#set! injection.language \"ecmascript_regex\"))",
        )
        .into();
      language.injection_languages = typescript.injection_languages.clone();
      language.injection_languages.push("ecmascript_regex".into());
      registry.register(name, &language);
    }
  }

  // Keep the Kit parsers and injections while substituting queries with GitHub color roles.
  for (name, query) in [
    ("bash", include_str!("syntax/bash.scm")),
    ("css", include_str!("syntax/css.scm")),
    ("html", include_str!("syntax/html.scm")),
    ("json", include_str!("syntax/json.scm")),
    ("markdown", include_str!("syntax/markdown.scm")),
    ("markdown_inline", include_str!("syntax/markdown-inline.scm")),
    ("toml", include_str!("syntax/toml.scm")),
    ("yaml", include_str!("syntax/yaml.scm")),
  ] {
    if let Some(mut language) = registry.language(name) {
      language.highlights = query.into();
      registry.register(name, &language);
    }
  }

  // Kit supplies these grammars with empty queries. Use the queries published by the grammar crates.
  if let Some(mut csharp) = registry.language("csharp") {
    csharp.highlights = tree_sitter_c_sharp::HIGHLIGHTS_QUERY.into();
    registry.register("csharp", &csharp);
  }

  if let Some(mut swift) = registry.language("swift") {
    swift.highlights = tree_sitter_swift::HIGHLIGHTS_QUERY.into();
    registry.register("swift", &swift);
  }
}

/// Convert an RGB palette entry to the color representation used by syntax styles.
fn hex(value: u32) -> Hsla {
  rgb(value).into()
}

/// Look up the color assigned to a syntax role.
fn syntax_color(color: Hsla) -> Option<ThemeStyle> {
  syntax_json(serde_json::json!({ "color": color }))
}

/// Build the Kit syntax theme from application-defined semantic colors.
fn syntax_json(value: serde_json::Value) -> Option<ThemeStyle> {
  serde_json::from_value(value).ok()
}

/// Shared syntax roles used by the editor and minimap across languages.
fn github_syntax(syntax: &mut SyntaxColors, foreground: Hsla, dark: bool) {
  let text = syntax_color(foreground);
  let blue = syntax_color(hex(if dark { 0x79c0ff } else { 0x0550ae }));
  let string = syntax_color(hex(if dark { 0xa5d6ff } else { 0x0a3069 }));
  syntax.property = blue;
  syntax.attribute = blue;
  syntax.operator = blue;
  syntax.text_literal = blue;
  syntax.text_code_span = blue;
  syntax.link_uri = string;
  syntax.link_text = text;
  syntax.string_escape = string;
  syntax.string_regex = string;
  syntax.string_special = string;
  syntax.string_special_symbol = string;
  syntax.preproc = syntax.keyword;
  // Markdown headings are bold and use the GitHub literal blue. List markers use the entity color.
  let heading = hex(if dark { 0x79c0ff } else { 0x0550ae });
  syntax.title = syntax_json(serde_json::json!({ "color": heading, "font_weight": 700 }));
  syntax.punctuation_list_marker = syntax.constructor;
  syntax.variant = syntax_color(hex(if dark { 0xf2cc60 } else { 0x9a6700 }));
  syntax.emphasis = syntax_json(serde_json::json!({ "color": foreground, "font_style": "italic" }));
  syntax.emphasis_strong = syntax_json(serde_json::json!({ "color": foreground, "font_weight": 700 }));
  for role in [
    &mut syntax.type_,
    &mut syntax.variable,
    &mut syntax.variable_special,
    &mut syntax.embedded,
    &mut syntax.enum_,
    &mut syntax.primary,
    &mut syntax.punctuation,
    &mut syntax.punctuation_bracket,
    &mut syntax.punctuation_delimiter,
  ] {
    *role = text;
  }
}

/// The code colors of the Carbon themes, over [`apply_palette`]: GitHub Dark and GitHub Light, which Synara highlights code with.
pub(crate) fn apply_carbon(syntax: &mut SyntaxColors, dark: bool) {
  let (keyword, function, string, literal, comment, tag) = if dark {
    (0xf97583, 0xb392f0, 0x9ecbff, 0x79b8ff, 0x6a737d, 0x85e89d)
  } else {
    (0xd73a49, 0x6f42c1, 0x032f62, 0x005cc5, 0x6a737d, 0x22863a)
  };
  syntax.keyword = syntax_color(hex(keyword));
  syntax.preproc = syntax.keyword;
  syntax.operator = syntax.keyword;
  // Declared names share one color: functions, types, classes and markup attributes.
  syntax.function = syntax_color(hex(function));
  syntax.type_ = syntax.function;
  syntax.constructor = syntax.function;
  syntax.attribute = syntax.function;
  syntax.string = syntax_color(hex(string));
  syntax.string_escape = syntax.string;
  syntax.string_regex = syntax.string;
  syntax.string_special = syntax.string;
  syntax.string_special_symbol = syntax.string;
  syntax.link_uri = syntax.string;
  let literal = syntax_color(hex(literal));
  syntax.boolean = literal;
  syntax.constant = literal;
  syntax.number = literal;
  syntax.property = literal;
  syntax.tag = syntax_color(hex(tag));
  syntax.comment = syntax_color(hex(comment));
  syntax.comment_doc = syntax.comment;
}

/// Applies the editor palette to the Kit's syntax roles.
pub(crate) fn apply_palette(syntax: &mut SyntaxColors, foreground: Hsla, dark: bool) {
  let (label, string, literal, keyword, type_name, function, tag) = if dark {
    (hex(0x7ee787), hex(0xa5d6ff), hex(0x79c0ff), hex(0xff7b72), hex(0xffa657), hex(0xd2a8ff), hex(0x7ee787))
  } else {
    (hex(0x0550ae), hex(0x0a3069), hex(0x0550ae), hex(0xcf222e), hex(0x953800), hex(0x8250df), hex(0x116329))
  };
  // Preserve the label palette for grammars that capture labels separately.
  syntax.label = syntax_color(label);
  // The name of a class that is built or listed, and the names of the line-based files (see `minimap::outline`).
  syntax.constructor = syntax_color(type_name);
  syntax.comment = syntax_color(hex(if dark { 0x8b949e } else { 0x6e7781 }));
  syntax.comment_doc = syntax.comment;
  // Log errors use the theme's strong error foreground.
  syntax.tag_doctype = syntax_color(hex(if dark { 0xffa198 } else { 0x82071e }));
  syntax.string = syntax_color(string);
  syntax.keyword = syntax_color(keyword);
  syntax.function = syntax_color(function);
  syntax.tag = syntax_color(tag);
  let literal = syntax_color(literal);
  syntax.boolean = literal;
  syntax.constant = literal;
  syntax.number = literal;
  github_syntax(syntax, foreground, dark);
}
