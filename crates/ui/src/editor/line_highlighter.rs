//! The highlighter for line-based files.

use super::*;

/// The highlighter for line-based files. It slices the runs computed when the file was read; only an edit computes them
/// again, from the new text.
pub(super) struct LineHighlighter {
  pub(super) language: Language,
  pub(super) highlights: Arc<Highlights>,
}

impl InputHighlighter for LineHighlighter {
  fn language(&self) -> SharedString {
    self.language.name().into()
  }

  /// Recompute cached syntax runs when a line-based document changes.
  fn update(&mut self, edit: Option<InputEdit>, text: &Rope, _: bool, _: &mut Window, _: &mut Context<EditorState>) {
    // The first call hands over the text the runs were made for.
    if edit.is_some() || self.highlights.text_len() != text.len() {
      self.highlights = Arc::new(Highlights::compute(self.language, &text.to_string()));
    }
  }

  /// Slice the cached role runs to the byte range requested by the renderer.
  fn styles(&self, range: &Range<usize>, resolver: &dyn HighlightStyleResolver) -> Vec<(Range<usize>, HighlightStyle)> {
    line_styles(self.language, &self.highlights, range, resolver)
  }

  fn fold_ranges(&self, _: &Rope) -> Vec<FoldRange> {
    Vec::new()
  }
}
