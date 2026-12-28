//! The editing commands of the window, passed on to the focused editor.

use super::{SidebarTab, Workspace};
use crate::line_comments::CommentMode;
use crate::line_edits::{Direction as LineDirection, Operation as LineOperation};
use crate::strings::tr;
use crate::{
  AddLineComment, ClosePane, CloseTab, CutEditorText, DeleteLine, DuplicateLineDown, DuplicateLineUp, FindInFile, MoveLineDown, MoveLineUp,
  RemoveLineComment, ReplaceInFile, RestartPane, SelectNextOccurrence, ToggleBlockComment, ToggleLineComment,
};
use gpui_kit::{
  component::{notification::Notification, WindowExt as _},
  *,
};

impl Workspace {
  /// Close Pane (menus only): closes the terminal pane that has the keyboard.
  pub fn close_focused_pane(&mut self, _: &ClosePane, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(terminal) = self.focused_terminal(window, cx) {
      self.close_pane(terminal, window, cx);
    }
  }

  /// Restart Session (terminal menu): starts the shell that has the keyboard again.
  pub fn restart_focused_pane(&mut self, _: &RestartPane, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(terminal) = self.focused_terminal(window, cx) {
      self.restart_pane(terminal, window, cx);
    }
  }

  /// ⌘W: minimizes the window where no editor is on screen (Git and the full-area pages such as the Inbox), or closes editor
  /// tabs from the active tab to the remaining tabs.
  /// A focused terminal is closed only on purpose, from its menu or its close button.
  pub fn close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
    // Git replaces the editor area, so use the window close button's behavior and keep the session alive.
    if self.sidebar_tab == SidebarTab::Git {
      window.minimize_window();
      return;
    }
    if self.terminal_focused(window, cx) {
      return;
    }
    if let Some(side) = self.file_actions.focused_side(window, cx) {
      side.update(cx, |editor, cx| editor.close_by_shortcut(window, cx));
      self.focus_handle.focus(window, cx);
      return;
    }
    // A page over the whole area (Inbox, Automations, a conversation, settings) hides the editor tabs, so closing one would
    // change something the user cannot see. This comes after the side editor, which can be on screen next to a conversation.
    if self.full_area_open() || self.app_settings.is_some() {
      window.minimize_window();
      return;
    }
    let editor = self.focused_editor(window, cx);
    if editor.update(cx, |editor, cx| editor.close_by_shortcut(window, cx)) {
      // The closed tab held the focus; without a focused element in the window the next ⌘W would reach nothing.
      editor.update(cx, |editor, cx| editor.focus_document(window, cx));
    }
  }

  /// Add Line Comment (⌘K ⌘C): comments out the selected lines of the file in the editor.
  pub fn add_line_comment(&mut self, _: &AddLineComment, window: &mut Window, cx: &mut Context<Self>) {
    self.comment_lines(CommentMode::Add, window, cx);
  }

  /// Remove Line Comment (⌘K ⌘U): comments in the selected lines.
  pub fn remove_line_comment(&mut self, _: &RemoveLineComment, window: &mut Window, cx: &mut Context<Self>) {
    self.comment_lines(CommentMode::Remove, window, cx);
  }

  /// Toggle Line Comment (⌘/): comments the selected lines out, or in when they all are comments already.
  pub fn toggle_line_comment(&mut self, _: &ToggleLineComment, window: &mut Window, cx: &mut Context<Self>) {
    self.comment_lines(CommentMode::Toggle, window, cx);
  }

  /// Toggle the selected block in the focused editor and surface unsupported language modes.
  pub fn toggle_block_comment(&mut self, _: &ToggleBlockComment, window: &mut Window, cx: &mut Context<Self>) {
    if let Err(message) = self.focused_editor(window, cx).update(cx, |editor, cx| editor.toggle_block_comment(window, cx)) {
      window.push_notification(Notification::info(message), cx);
    }
  }

  /// Move the selected lines up by one logical line.
  pub fn move_line_up(&mut self, _: &MoveLineUp, window: &mut Window, cx: &mut Context<Self>) {
    self.focused_editor(window, cx).update(cx, |editor, cx| editor.edit_lines(LineOperation::Move(LineDirection::Up), window, cx));
  }

  /// Move the selected lines down by one logical line.
  pub fn move_line_down(&mut self, _: &MoveLineDown, window: &mut Window, cx: &mut Context<Self>) {
    self.focused_editor(window, cx).update(cx, |editor, cx| editor.edit_lines(LineOperation::Move(LineDirection::Down), window, cx));
  }

  /// Duplicate the selected lines above their original position.
  pub fn duplicate_line_up(&mut self, _: &DuplicateLineUp, window: &mut Window, cx: &mut Context<Self>) {
    self.focused_editor(window, cx).update(cx, |editor, cx| editor.edit_lines(LineOperation::Duplicate(LineDirection::Up), window, cx));
  }

  /// Duplicate the selected lines below their original position.
  pub fn duplicate_line_down(&mut self, _: &DuplicateLineDown, window: &mut Window, cx: &mut Context<Self>) {
    self.focused_editor(window, cx).update(cx, |editor, cx| editor.edit_lines(LineOperation::Duplicate(LineDirection::Down), window, cx));
  }

  /// Delete the selected logical lines.
  pub fn delete_line(&mut self, _: &DeleteLine, window: &mut Window, cx: &mut Context<Self>) {
    self.focused_editor(window, cx).update(cx, |editor, cx| editor.edit_lines(LineOperation::Delete, window, cx));
  }

  /// Cut text from the focused source editor.
  pub fn cut_editor_text(&mut self, _: &CutEditorText, window: &mut Window, cx: &mut Context<Self>) {
    if !self.focused_editor(window, cx).update(cx, |editor, cx| editor.cut_text(window, cx)) {
      window.dispatch_action(Box::new(gpui_kit::base::input::Cut), cx);
    }
  }

  /// Add Next Occurrence (⌘D in the editor): see `EditorPanel::select_next_occurrence`.
  pub fn select_next_occurrence(&mut self, _: &SelectNextOccurrence, window: &mut Window, cx: &mut Context<Self>) {
    self.focused_editor(window, cx).update(cx, |editor, cx| editor.select_next_occurrence(window, cx));
  }

  /// Find (⌘F in the editor): see `EditorPanel::open_find`.
  pub fn find_in_file(&mut self, _: &FindInFile, window: &mut Window, cx: &mut Context<Self>) {
    self.focused_editor(window, cx).update(cx, |editor, cx| editor.open_find(false, window, cx));
  }

  /// Replace (⌥⌘F in the editor): the find widget with the replace row open.
  pub fn replace_in_file(&mut self, _: &ReplaceInFile, window: &mut Window, cx: &mut Context<Self>) {
    self.focused_editor(window, cx).update(cx, |editor, cx| editor.open_find(true, window, cx));
  }

  /// Apply the requested comment operation to the currently focused editor group.
  pub(super) fn comment_lines(&mut self, mode: CommentMode, window: &mut Window, cx: &mut Context<Self>) {
    if let Err(message) = self.focused_editor(window, cx).update(cx, |editor, cx| editor.comment_lines(mode, window, cx)) {
      window.push_notification(Notification::info(message), cx);
    }
  }

  /// Wait for recovery writes before allowing the application or a profile window to close.
  pub(crate) fn flush_editor_recovery(&self, cx: &mut Context<Self>) -> std::io::Result<()> {
    if !self.editor_saves.is_empty() || !self.editor_formats.is_empty() {
      return Err(std::io::Error::other(tr("editorCommandsWaitCurrent")));
    }
    for editor in self.editor_panels() {
      editor.update(cx, |editor, cx| editor.flush_recovery(cx))?;
    }
    Ok(())
  }
}
