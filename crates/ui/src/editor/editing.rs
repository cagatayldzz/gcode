//! Editing commands on the open buffer, and what is asked about unsaved work.

use super::view::language_label;
use super::EditorPanel;
use crate::find_bar::{FindBar, FindClosed};
use crate::line_comments::{self, CommentMode};
use crate::occurrences::{next_occurrence, word_at};
use crate::strings::trf;
use crate::syntax::language_for;
use gpui_kit::*;
use std::{path::Path, path::PathBuf};

impl EditorPanel {
  /// Comments out or in the lines the selection touches in the open file's editor. Does nothing (and says so) unless that editor
  /// has the focus, and for a language without comments says so by returning an error.
  pub fn comment_lines(&mut self, mode: CommentMode, window: &mut Window, cx: &mut Context<Self>) -> Result<bool, String> {
    let Some(path) = self.tabs.current().filter(|_| !self.report_active).cloned() else { return Ok(false) };
    let Some(file) = self.files.get(&path) else { return Ok(false) };
    let state = file.state.clone();
    if !state.read(cx).focus_handle(cx).contains_focused(window, cx) {
      return Ok(false);
    }
    let Some(markers) = line_comments::markers(language_for(&path)) else {
      return Err(trf("editingNoLineComments", &[&(language_label(&path))]));
    };
    let selection = state.read(cx).selected_range();
    let Some(edit) = line_comments::buffer_edit(state.read(cx).text(), selection, markers, mode) else { return Ok(true) };
    state.update(cx, |state, cx| {
      state.set_selected_range(edit.range.clone(), cx);
      state.replace(edit.text.clone(), window, cx);
      state.set_selected_range(edit.range.start + (edit.selection.start - edit.range.start)..edit.selection.end, cx);
    });
    Ok(true)
  }

  /// Toggle a block comment around the active selection, keeping the change undoable as one step.
  pub(crate) fn toggle_block_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
    let Some(path) = self.tabs.current().filter(|_| !self.report_active) else { return Ok(()) };
    let Some(file) = self.files.get(path) else { return Ok(()) };
    file.state.update(cx, |state, cx| {
      // Apply the command only when its editable document owns the focus.
      if !state.is_editable() || !state.focus_handle(cx).contains_focused(window, cx) {
        return Ok(());
      }
      let markers = line_comments::block_markers(language_for(path)).ok_or_else(|| trf("editingNoBlockComments", &[&language_label(path)]))?;
      let edit = line_comments::block_edit(state.text(), state.selected_range(), markers)?;
      let reversed = state.is_selection_reversed();
      state.set_selected_range(edit.range, cx);
      state.replace(edit.text, window, cx);
      state.set_selected_range_with_direction(edit.selection, reversed, cx);
      Ok(())
    })
  }

  /// Apply an atomic logical-line edit to the focused document and restore the active selection.
  pub(crate) fn edit_lines(&mut self, operation: crate::line_edits::Operation, window: &mut Window, cx: &mut Context<Self>) {
    let Some(path) = self.tabs.current().filter(|_| !self.report_active) else { return };
    let Some(file) = self.files.get(path) else { return };
    let crlf = file.crlf;
    file.state.update(cx, |state, cx| {
      // Skip read-only tabs and other inputs, even when invoked from the command palette.
      if !state.is_editable() || !state.focus_handle(cx).contains_focused(window, cx) {
        return;
      }
      let reversed = state.is_selection_reversed();
      let Some(edit) = crate::line_edits::edit(state.text(), state.selected_range(), operation, crlf) else { return };
      state.set_selected_range(edit.range, cx);
      state.replace(edit.text, window, cx);
      state.set_selected_range_with_direction(edit.selection, reversed, cx);
    });
  }

  /// Cut selected text with the Kit action, or remove the logical lines under collapsed carets.
  pub(crate) fn cut_text(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
    use gpui_kit::base::input::RopeExt as _;

    let Some(path) = self.tabs.current().filter(|_| !self.report_active) else { return false };
    let Some(file) = self.files.get(path) else { return false };
    let crlf = file.crlf;
    file.state.update(cx, |state, cx| {
      // Leave regular selection cuts and read-only behavior to the focused Kit editor.
      if !state.is_editable() || !state.focus_handle(cx).is_focused(window) {
        return false;
      }
      let selections = state.selections();
      if selections.iter().any(|(range, _)| !range.is_empty()) {
        return false;
      }
      // With multiple carets, let the Kit merge overlapping line selections and cut them atomically.
      if selections.len() > 1 {
        let lines = selections
          .into_iter()
          .map(|(caret, _)| {
            let row = state.text().offset_to_point(caret.start).row;
            (state.text().line_start_offset(row)..state.text().line_start_offset(row + 1), false)
          })
          .collect();
        state.set_selections(lines, cx);
        return false;
      }
      // The deletion planner handles the final unterminated line, whose removal includes the previous separator.
      let caret = state.selected_range();
      let row = state.text().offset_to_point(caret.start).row;
      let line = state.text().line_start_offset(row)..state.text().line_start_offset(row + 1);
      let Some(edit) = crate::line_edits::edit(state.text(), caret, crate::line_edits::Operation::Delete, crlf) else { return true };
      let mut contents = state.text().slice(line).to_string();
      if !contents.ends_with('\n') {
        contents.push_str(if crlf { "\r\n" } else { "\n" });
      }
      cx.write_to_clipboard(ClipboardItem::new_string(contents));
      state.set_selected_range(edit.range, cx);
      state.replace(edit.text, window, cx);
      state.set_selected_range(edit.selection, cx);
      true
    })
  }

  /// Add Next Occurrence (⌘D): the first press selects the word at the cursor; each next press adds the next place the selected text
  /// occurs, wrapping around the file. Does nothing unless the file's editor has the focus.
  pub fn select_next_occurrence(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
    let Some(path) = self.tabs.current().filter(|_| !self.report_active).cloned() else { return false };
    let Some(file) = self.files.get(&path) else { return false };
    let state = file.state.clone();
    if !state.read(cx).focus_handle(cx).contains_focused(window, cx) {
      return false;
    }
    // A shared copy of the rope: it costs nothing and leaves `cx` free for the updates below.
    let text = state.read(cx).text().clone();
    let active = state.read(cx).selected_range();
    let run = self.occurrences.take().filter(|(owner, origin, _)| *owner == path && *origin == active && origin.end <= text.len());
    let (origin, from) = match run {
      Some((_, origin, last_end)) => (origin, last_end),
      None if active.is_empty() => {
        if let Some(word) = word_at(&text, active.start) {
          state.update(cx, |state, cx| state.set_selected_range(word.clone(), cx));
          self.occurrences = Some((path, word.clone(), word.end));
        }
        return true;
      }
      None => (active.clone(), active.end),
    };
    let Some(found) = next_occurrence(&text, &text.slice(origin.clone()).to_string(), from) else { return true };
    state.update(cx, |state, cx| state.add_selection(found.clone(), cx));
    self.occurrences = Some((path, origin, found.end));
    true
  }

  /// Find (⌘F) and Replace (⌥⌘F): shows the find widget of the open file, with the selected text as the query. Does nothing unless
  /// the file's editor (or its widget) has the focus.
  pub fn open_find(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
    let Some(path) = self.tabs.current().filter(|_| !self.report_active).cloned() else { return false };
    let Some(file) = self.files.get_mut(&path) else { return false };
    let state = file.state.clone();
    if !state.read(cx).focus_handle(cx).contains_focused(window, cx) && !file.find.as_ref().is_some_and(|(bar, _)| bar.read(cx).is_visible()) {
      return false;
    }
    let bar = match &file.find {
      Some((bar, _)) => bar.clone(),
      None => {
        let bar = cx.new(|cx| FindBar::new(state.clone(), window, cx));
        let editor = state.clone();
        let closed = cx.subscribe_in(&bar, window, move |_, _, _: &FindClosed, window, cx| {
          window.focus(&editor.read(cx).focus_handle(cx), cx);
        });
        file.find = Some((bar.clone(), closed));
        bar
      }
    };
    bar.update(cx, |bar, cx| bar.open(replace, window, cx));
    cx.notify();
    true
  }

  /// The files and images that are open in this editor.
  pub fn open_paths(&self) -> Vec<PathBuf> {
    self.files.keys().chain(self.images.keys()).cloned().collect()
  }

  /// Tell callers whether the path has unsaved text in this group.
  pub fn is_dirty(&self, path: &Path) -> bool {
    self.files.get(path).is_some_and(|file| file.dirty)
  }

  /// Whether `path` or any open file below it has unsaved changes.
  pub fn is_dirty_under(&self, path: &Path) -> bool {
    self.files.iter().any(|(open, file)| file.dirty && open.starts_with(path))
  }

  /// The open files with unsaved changes.
  pub fn dirty_paths(&self) -> impl Iterator<Item = PathBuf> + '_ {
    self.files.iter().filter(|(_, file)| file.dirty).map(|(path, _)| path.clone())
  }

  /// Forgets `path` and every open file below it.
  pub fn forget_under(&mut self, path: &Path, cx: &mut Context<Self>) {
    let open: Vec<PathBuf> =
      self.files.keys().chain(self.images.keys()).chain(self.tabs.items.iter()).filter(|open| open.starts_with(path)).cloned().collect();
    for open in open {
      self.forget(&open, cx);
    }
    self.forget(path, cx);
  }
}
