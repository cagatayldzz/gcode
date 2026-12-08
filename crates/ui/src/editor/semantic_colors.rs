//! Applies language-server symbol colors through the editor's text decoration layer.

use super::*;
use gpui_kit::base::input::{TextDecoration, TextDecorationCollection};
use ws_language::{SemanticToken, SymbolRole};

/// Owns the symbol colors and the document snapshot they describe.
pub(super) struct SemanticColors {
  decorations: TextDecorationCollection,
  text: Rope,
  tokens: Vec<SemanticToken>,
}

impl SemanticColors {
  /// Install one reusable decoration collection in the editor.
  pub(super) fn new(state: &Entity<EditorState>, cx: &mut App) -> Self {
    state.update(cx, |state, cx| Self {
      decorations: state.create_decorations_collection(Vec::new(), cx),
      text: state.text().clone(),
      tokens: Vec::new(),
    })
  }

  /// Replace the last semantic snapshot with results for the current buffer.
  pub(super) fn set(&mut self, state: &Entity<EditorState>, tokens: Vec<SemanticToken>, cx: &mut App) {
    self.text = state.read(cx).text().clone();
    self.tokens = tokens;
    self.apply(cx);
  }

  /// Reapply palette colors only if the snapshot still matches the editor.
  pub(super) fn theme_changed(&self, text: &Rope, cx: &mut App) {
    if self.tokens.is_empty() {
      return;
    }
    if text == &self.text {
      self.apply(cx);
    } else {
      // The Kit tracks ranges through edits, but their old byte offsets should not be reapplied.
      self.decorations.clear(cx);
    }
  }

  /// Retire the overlay when a server disconnects or project approval is revoked.
  pub(super) fn clear(&mut self, cx: &mut App) {
    self.tokens.clear();
    self.text = Rope::new();
    self.decorations.clear(cx);
  }

  /// Resolve the semantic roles through the same light or dark palette as syntax highlighting.
  fn apply(&self, cx: &mut App) {
    let theme = &cx.theme().highlight_theme.style.syntax;
    let decorations = self
      .tokens
      .iter()
      .filter_map(|token| {
        let name = match token.role {
          SymbolRole::Function => "function",
          SymbolRole::Constant => "constant",
          SymbolRole::Property => "property",
          SymbolRole::Entity => "constructor",
        };
        theme.style(name).map(|style| TextDecoration::new(token.range.clone(), style))
      })
      .collect();
    self.decorations.set(decorations, cx);
  }
}
