//! Bounded samples of buffer lines for the minimap.

use gpui_kit::{
  base::input::{HighlightStyleResolver, Rope, RopeExt as _},
  component::highlighter::{HighlightTheme, SyntaxHighlighter},
  HighlightStyle, Hsla, SharedString,
};
use std::{ops::Range, sync::Arc};
use ws_index::highlight::{Highlights, Language, Role};

/// Bound the number of lines shaped for a minimap frame.
pub(super) const MAX_SAMPLES: usize = 640;
const MAX_COLUMNS: usize = 100;

/// A reduced line sample with the offsets needed for minimap drawing.
pub(super) struct Line {
  pub row: usize,
  pub text: SharedString,
  pub colors: Vec<(usize, Option<Hsla>)>,
}

/// Read the prefix drawn by the minimap, including its indentation.
pub(super) fn line_text(text: &Rope, row: usize, column: usize) -> SharedString {
  let mut line = String::new();
  for character in text.slice_line(row).slice(column..).chars().take(MAX_COLUMNS) {
    match character {
      '\r' | '\n' => break,
      '\t' => line.push(' '),
      _ => line.push(character),
    }
  }
  SharedString::from(line.trim_end().to_owned())
}

/// Choose a bounded set of source lines to draw at the minimap scale.
pub(super) fn sample(text: &Rope, language: &str, theme: &HighlightTheme) -> Arc<[Line]> {
  // The line-based languages are classified once for the whole text; the others go through the syntax highlighter.
  let line_language = Language::from_name(language);
  let line_highlights = line_language.map(|language| (language, Highlights::compute(language, &text.to_string())));
  let highlighter = line_language.is_none().then(|| {
    let mut highlighter = SyntaxHighlighter::new(language);
    highlighter.update(None, text, None);
    highlighter
  });
  let count = text.lines_len();
  let samples = count.min(MAX_SAMPLES);
  (0..samples)
    .map(|index| {
      let row = index * count / samples;
      let line = line_text(text, row, 0);
      let start = text.line_start_offset(row);
      let colors = if line.is_empty() {
        Vec::new()
      } else {
        let range = start..start + line.len();
        let styles = match (&highlighter, &line_highlights) {
          (Some(highlighter), _) => highlighter.styles(&range, theme),
          (None, Some((language, highlights))) => line_styles(*language, highlights, &range, theme),
          (None, None) => Vec::new(),
        };
        styles.into_iter().map(|(range, style)| (range.len(), style.color)).collect()
      };
      Line { row, text: line, colors }
    })
    .collect()
}

/// The runs of `highlights` inside `range` with the theme's style for each role. They cover `range` completely, as the editor
/// requires. Nothing is read from the text: the classification was done once, before the file was shown.
pub(crate) fn line_styles(
  language: Language,
  highlights: &Highlights,
  range: &Range<usize>,
  resolver: &dyn HighlightStyleResolver,
) -> Vec<(Range<usize>, HighlightStyle)> {
  let comment = resolver.style("comment").unwrap_or_default();
  let name = orange_style(resolver);
  let keyword = resolver.style("keyword").unwrap_or_default();
  let string = resolver.style("string").unwrap_or_default();
  let entity = resolver.style("function").unwrap_or_default();
  let constant = resolver.style("constant").unwrap_or_default();
  let error = resolver.style("tag.doctype").unwrap_or_default();
  let variable = resolver.style("variable").or_else(|| resolver.style("property")).unwrap_or_default();
  highlights
    .slice(range)
    .into_iter()
    .map(|(run, role)| {
      let style = match role {
        Some(Role::Comment) => comment,
        _ if language == Language::Gitignore => HighlightStyle::default(),
        None => HighlightStyle::default(),
        Some(Role::Name) => name,
        Some(Role::Keyword | Role::Instruction) => keyword,
        Some(Role::Value) => string,
        Some(Role::Entity) => entity,
        Some(Role::Constant) => constant,
        Some(Role::Error) => error,
        Some(Role::Variable) => variable,
        Some(Role::Link) => string,
        Some(Role::CommentLink) => comment,
      };
      (run, style)
    })
    .collect()
}

/// The style of the theme's role that looks the most orange, so that names stand out in any theme (gold in the dark one, brown
/// in the light one).
fn orange_style(resolver: &dyn HighlightStyleResolver) -> HighlightStyle {
  const ORANGE: f32 = 38.;
  ["constructor", "constant", "attribute", "number", "type", "string"]
    .into_iter()
    .filter_map(|role| resolver.style(role))
    .filter_map(|style| style.color.map(|color| (style, (color.h * 360. - ORANGE).abs())))
    .min_by(|(_, left), (_, right)| left.total_cmp(right))
    .map(|(style, _)| style)
    .unwrap_or_default()
}
