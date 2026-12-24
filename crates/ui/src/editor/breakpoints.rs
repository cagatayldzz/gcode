//! Setting breakpoints in an editor group: from the gutter, from the keyboard, and keeping them on their lines through edits.

use super::EditorPanel;
use crate::debug_marks::{update_marks, DebugMarks};
use gpui_kit::base::input::{GutterColumn, InputHitArea, RopeExt as _};
use gpui_kit::component::input::EditorState;
use gpui_kit::*;
use std::path::Path;
use ws_debugger::Language;

impl EditorPanel {
  /// Toggles the breakpoint of the line whose number, or breakpoint column, was clicked.
  pub(super) fn toggle_breakpoint_at(&mut self, path: &Path, position: Point<Pixels>, cx: &mut Context<Self>) {
    if Language::of(path).is_none() {
      return;
    }
    let Some(hit) = self.files.get(path).and_then(|file| file.state.read(cx).hit_test(position)) else { return };
    let InputHitArea::Gutter { column: Some(GutterColumn::LineNumbers | GutterColumn::Icons), .. } = hit.area else { return };
    if let Some(line) = hit.row {
      update_marks(cx, |marks| {
        marks.breakpoints.toggle(path, line as u32);
      });
    }
  }

  /// Toggles the breakpoint of the cursor's line. False when the shown file cannot be debugged.
  pub(crate) fn toggle_breakpoint_at_cursor(&mut self, cx: &mut Context<Self>) -> bool {
    let Some(path) = self.active_file().filter(|path| Language::of(path).is_some()).map(Path::to_path_buf) else { return false };
    let Some(file) = self.files.get(&path) else { return false };
    let line = file.state.read(cx).cursor_position().line;
    update_marks(cx, |marks| {
      marks.breakpoints.toggle(&path, line);
    });
    true
  }
}

/// The number of lines of an editor's text.
pub(super) fn line_count(state: &Entity<EditorState>, cx: &App) -> u32 {
  state.read(cx).text().lines_len() as u32
}

/// Moves the breakpoints of a file after an edit; `before` is the number of lines before it and becomes the number after it.
pub(super) fn follow_edit(path: &Path, state: &Entity<EditorState>, before: &mut u32, cx: &mut App) {
  let after = line_count(state, cx);
  let previous = std::mem::replace(before, after);
  if previous != after && cx.try_global::<DebugMarks>().is_some_and(|marks| marks.breakpoints.lines(path).next().is_some()) {
    let cursor = state.read(cx).cursor_position().line;
    update_marks(cx, |marks| marks.breakpoints.follow_edit(path, cursor, previous, after));
  }
}
