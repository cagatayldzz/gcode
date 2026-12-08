//! Adapts JSX folding ranges while retaining the Kit's editor and gutter.

use super::*;
use gpui_kit::{
  base::{input::EditorScrollbarContext, ScrollbarHandle},
  component::scroll::{Scrollbar, ScrollbarMode},
};

/// Reapply JSX closing lines when the Kit publishes fresh fold candidates after parsing.
pub(super) fn observe_jsx(state: &Entity<EditorState>, path: PathBuf, cx: &mut Context<EditorPanel>) -> Subscription {
  let mut version = None;
  cx.observe(state, move |panel, state, cx| {
    let next = state.read(cx).display_map().version();
    // Scroll, caret and paint notifications leave the fold projection unchanged.
    if version.replace(next) == Some(next) {
      return;
    }
    if let Some(file) = panel.files.get(&path).filter(|file| file.state == state) {
      preserve_jsx_closers(&state, &file.jsx_closers, cx);
    }
  })
}

/// Shorten only folds that currently hide their own JSX closing tag.
pub(super) fn preserve_jsx_closers(state: &Entity<EditorState>, closers: &[FoldRange], cx: &mut App) {
  if closers.is_empty() {
    return;
  }
  let editor = state.read(cx);
  let candidates = editor.fold_candidates();
  let mut updated = None;
  let mut reopen = Vec::new();
  // Match both ends to preserve other syntax folds that share the same opening line.
  for closer in closers {
    let Ok(index) = candidates.binary_search_by_key(&closer.start_line, |fold| fold.start_line) else { continue };
    if candidates[index].end_line == closer.end_line + 1 {
      updated.get_or_insert_with(|| candidates.to_vec())[index] = *closer;
      // The Kit snapshots the candidate when a line is folded, so refresh an already folded range too.
      if editor.display_map().is_folded_at(closer.start_line) {
        reopen.push(closer.start_line);
      }
    }
  }
  if let Some(candidates) = updated {
    state.update(cx, |editor, cx| {
      editor.apply_highlighter_fold_candidates(candidates, cx);
      for line in reopen {
        editor.set_folded(line, false, cx);
        editor.set_folded(line, true, cx);
      }
    });
  }
}

/// Present the Kit's scrollbar with the scrollable height of the visible fold projection.
pub(super) fn scrollbar(editor: &WeakEntity<EditorState>, context: EditorScrollbarContext, cx: &App) -> AnyElement {
  let axis = context.axis();
  let placement = context.placement();
  let viewport = context.scroll_viewport_size().height;
  let limit = editor.upgrade().and_then(|editor| {
    let state = editor.read(cx);
    crate::minimap::folded_scroll_limit(state, viewport, state.line_height()?)
  });
  let handle = FoldedScrollbar { context, limit };
  Scrollbar::new(&handle).axis(axis).placement(placement).mode(ScrollbarMode::Always).into_any_element()
}

/// Retain the native editor scroll handle and override its vertical extent when folded.
#[derive(Clone)]
struct FoldedScrollbar {
  context: EditorScrollbarContext,
  limit: Option<Pixels>,
}

// Delegate horizontal scrolling and track geometry to the original editor scrollbar.
impl ScrollbarHandle for FoldedScrollbar {
  /// Return the Kit's current scrollbar track bounds.
  fn viewport_bounds(&self) -> Bounds<Pixels> {
    self.context.viewport_bounds()
  }

  /// Size the vertical thumb from the visible rows plus the editor's end padding.
  fn content_size(&self) -> Size<Pixels> {
    let mut size = self.context.content_size();
    if let Some(limit) = self.limit {
      size.height = self.viewport_bounds().size.height + limit;
    }
    size
  }

  /// Read the editor's current offset through its native scroll handle.
  fn offset(&self) -> Point<Pixels> {
    self.context.offset()
  }

  /// Send a scrollbar gesture to the native handle, bounded by the folded document.
  fn set_offset(&self, mut offset: Point<Pixels>) {
    if let Some(limit) = self.limit {
      offset.y = offset.y.clamp(-limit, Pixels::ZERO);
    }
    self.context.set_offset(offset);
  }
}
