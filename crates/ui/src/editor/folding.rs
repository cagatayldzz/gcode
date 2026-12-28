//! Adapts JSX folding ranges while retaining the Kit's editor and gutter.

use super::*;
use gpui_kit::{
  base::{input::EditorScrollbarContext, ScrollbarHandle},
  component::scroll::{Scrollbar, ScrollbarMode},
};
use std::cell::Cell;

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

/// Mirror the Kit's end padding with the displayed row count while a fold hides rows.
fn folded_scroll_limit(editor: &EditorState, viewport: Pixels, line_height: Pixels) -> Option<Pixels> {
  let map = editor.display_map();
  if map.folded_ranges().is_empty() {
    return None;
  }
  let bottom_padding = (viewport / 2.).max(line_height * 3.);
  Some((line_height * map.display_row_count() + bottom_padding - viewport).max(Pixels::ZERO))
}

/// Apply a newly shortened layout limit once, after the editor has painted its new fold projection.
fn reconcile_fold_limit(editor: &Entity<EditorState>, limit: Pixels, window: &mut Window, cx: &mut App) {
  let limit = -f64::from(f32::from(limit));
  if editor.read(cx).scroll_y_f64() < limit {
    let editor = editor.clone();
    window.defer(cx, move |_, cx| {
      let state = editor.read(cx);
      if state
        .line_height()
        .and_then(|height| folded_scroll_limit(state, state.input_bounds().size.height, height))
        .is_some_and(|current| -f64::from(f32::from(current)) == limit)
        && state.scroll_y_f64() < limit
      {
        editor.update(cx, |editor, cx| editor.set_scroll_y_f64(limit, cx));
      }
    });
  }
}

/// Consume a wheel packet that would overshoot a folded document before the Kit moves the viewport.
fn bound_folded_wheel(editor: &Entity<EditorState>, event: &ScrollEvent, cx: &mut App) {
  let state = editor.read(cx);
  let bounds = state.input_bounds();
  let Some(line_height) = state.line_height().filter(|_| bounds.contains(&event.position)) else { return };
  let Some(limit) = folded_scroll_limit(state, bounds.size.height, line_height) else { return };
  let delta = event.delta.pixel_delta(line_height);
  let current = state.scroll_y_f64();
  let limit_y = -f64::from(f32::from(limit));
  // Pass through horizontal and upward gestures, including the first upward packet at the bottom.
  if delta.y >= Pixels::ZERO || current + f64::from(f32::from(delta.y)) >= limit_y {
    return;
  }
  let offset = point(state.scroll_offset().x + delta.x, -limit);
  if (current - limit_y).abs() > f64::EPSILON || delta.x != Pixels::ZERO {
    editor.update(cx, |editor, cx| editor.set_scroll_offset(offset, cx));
  }
  cx.stop_propagation();
}

/// Keep scrolling inside a folded document. It is laid over the editor and painted after it, so that it reads the fold
/// projection of the frame being drawn; it takes no pointer input of its own.
pub(super) fn scroll_bounds(editor: &Entity<EditorState>, applied: Rc<Cell<Option<Pixels>>>) -> impl IntoElement {
  let editor = editor.clone();
  canvas(
    |_, _, _| {},
    move |_, _, window, cx| {
      let state = editor.read(cx);
      let limit = state.line_height().and_then(|height| folded_scroll_limit(state, state.input_bounds().size.height, height));
      // A layout change is corrected once, not on every frame.
      if let Some(limit) = limit.filter(|_| applied.replace(limit) != limit) {
        reconcile_fold_limit(&editor, limit, window, cx);
      } else if limit.is_none() {
        applied.set(None);
      }
      let wheel_editor = editor.clone();
      window.on_mouse_event(move |event: &ScrollEvent, phase, _, cx| {
        if phase == DispatchPhase::Capture {
          bound_folded_wheel(&wheel_editor, event, cx);
        }
      });
    },
  )
  .absolute()
  .size_full()
}

/// Present the Kit's scrollbar with the scrollable height of the visible fold projection.
pub(super) fn scrollbar(editor: &WeakEntity<EditorState>, context: EditorScrollbarContext, cx: &App) -> AnyElement {
  let axis = context.axis();
  let placement = context.placement();
  let viewport = context.scroll_viewport_size().height;
  let limit = editor.upgrade().and_then(|editor| {
    let state = editor.read(cx);
    folded_scroll_limit(state, viewport, state.line_height()?)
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
