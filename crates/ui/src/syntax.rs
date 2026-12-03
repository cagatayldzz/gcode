//! Registers upstream Tree-sitter resources that GPUI Kit does not load by itself.

use gpui_kit::component::highlighter::{LanguageConfig, LanguageRegistry};

/// Install the remaining upstream grammars and queries for both editor buffers and Git diffs.
pub(crate) fn register_highlights() {
  let registry = LanguageRegistry::singleton();
  // These grammars are outside the Kit feature set. Load the queries shipped by their maintainers.
  for (name, grammar, highlights, locals) in [
    ("agda", tree_sitter_agda::LANGUAGE, tree_sitter_agda::HIGHLIGHTS_QUERY, ""),
    ("julia", tree_sitter_julia::LANGUAGE, include_str!("syntax/julia.scm"), ""),
    ("ocaml", tree_sitter_ocaml::LANGUAGE_OCAML, tree_sitter_ocaml::HIGHLIGHTS_QUERY, tree_sitter_ocaml::LOCALS_QUERY),
    ("ocaml_interface", tree_sitter_ocaml::LANGUAGE_OCAML_INTERFACE, tree_sitter_ocaml::HIGHLIGHTS_QUERY, tree_sitter_ocaml::LOCALS_QUERY),
    ("regex", tree_sitter_regex::LANGUAGE, tree_sitter_regex::HIGHLIGHTS_QUERY, ""),
    // The upstream Verilog release supplies a parser but no highlight query.
    ("verilog", tree_sitter_verilog::LANGUAGE, "", ""),
  ] {
    registry.register(name, &LanguageConfig::new(name, grammar.into(), Vec::new(), highlights, "", locals));
  }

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

  // Load upstream JSX captures on top of the Kit's JavaScript and TypeScript queries.
  let typescript = registry.language("typescript");
  for name in ["javascript", "tsx"] {
    if let Some(mut language) = registry.language(name) {
      if name == "tsx" {
        if let Some(typescript) = &typescript {
          language.highlights = typescript.highlights.clone();
          language.injections = typescript.injections.clone();
          language.injection_languages = typescript.injection_languages.clone();
        }
      }
      language.highlights = format!("{}\n{}", language.highlights, tree_sitter_javascript::JSX_HIGHLIGHT_QUERY).into();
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
