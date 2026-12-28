//! Ownership and focus for the optional second editable group.

use super::*;
use crate::strings::tr;

impl Workspace {
  /// Enumerate the editable groups, including a retained split that is currently hidden.
  pub(super) fn editor_panels(&self) -> impl Iterator<Item = Entity<EditorPanel>> + use<> {
    std::iter::once(self.editor_panel.clone()).chain(self.split_editor.clone())
  }

  /// Share the active project's Git status with the Explorer and both editor groups.
  pub(super) fn set_git_summary(&mut self, git: Option<Summary>, cx: &mut Context<Self>) {
    let mut files: HashMap<PathBuf, ws_git::ChangeKind> = match (&self.projects.active, &git) {
      (Some(root), Some(git)) => git.changes.iter().map(|change| (root.join(&change.path), change.kind)).collect(),
      _ => HashMap::new(),
    };
    files.extend(self.folder_states.iter().flat_map(|folder| folder.files.iter().cloned()));
    self.git = git;
    // A branch or fetch update can leave the changed files identical. Keep tab rendering idle in that case.
    if *self.file_status != files {
      self.file_status = Rc::new(files);
      for panel in self.editor_panels() {
        panel.update(cx, |editor, cx| editor.set_file_status(self.file_status.clone(), cx));
      }
    }
  }

  /// Resolve keyboard and menu actions to the editable group that last had document focus.
  pub(super) fn focused_editor(&self, window: &Window, cx: &App) -> Entity<EditorPanel> {
    self
      .split_editor
      .as_ref()
      .filter(|editor| {
        self.split_open
          && (editor.read(cx).focus_handle(cx).contains_focused(window, cx)
            || (self.split_focused && !self.editor_panel.read(cx).focus_handle(cx).contains_focused(window, cx)))
      })
      .cloned()
      .unwrap_or_else(|| self.editor_panel.clone())
  }

  /// Find the group that already owns the buffer for a path.
  pub(super) fn editor_for_path(&self, path: &Path, cx: &App) -> Entity<EditorPanel> {
    self.split_editor.as_ref().filter(|editor| editor.read(cx).contains_buffer(path)).cloned().unwrap_or_else(|| self.editor_panel.clone())
  }

  /// Choose a destination while preserving the group that owns protected or recovered text.
  pub(super) fn target_editor(&mut self, path: &Path, window: &Window, cx: &mut Context<Self>) -> Entity<EditorPanel> {
    let owner = self.editor_for_path(path, cx);
    if owner != self.editor_panel {
      self.split_open = true;
      return owner;
    }
    let focused = self.focused_editor(window, cx);
    if focused != self.editor_panel && !self.editor_panel.read(cx).protects_buffer(path) && !self.editor_panel.read(cx).recovery_is_loading() {
      if self.editor_panel.read(cx).contains_buffer(path) {
        self.editor_panel.update(cx, |editor, cx| editor.forget(path, cx));
      }
      focused
    } else {
      owner
    }
  }

  /// Open the definition's file, reveal its range, and focus the destination editor.
  pub(super) fn open_definition(&mut self, target: &OpenLocation, window: &mut Window, cx: &mut Context<Self>) {
    let path = &target.path;
    let target_editor = self.target_editor(path, window, cx);
    target_editor.update(cx, |editor, _| editor.allow_large(path));
    self.open_file(path.clone(), window, cx);
    target_editor.update(cx, |editor, cx| editor.reveal_range(path, target.start, target.end, window, cx));
    target_editor.update(cx, |editor, cx| editor.focus_document(window, cx));
  }

  /// Widens the first editable group while two are shown, so the second one narrows; a second use brings them back.
  pub(super) fn toggle_split_expand(&mut self, _: &crate::ToggleSplitExpand, _: &mut Window, cx: &mut Context<Self>) {
    if self.split_open {
      self.split_expanded = !self.split_expanded;
      cx.notify();
    }
  }

  /// Gives the whole area to the second group while two are shown, so the first one's column closes; a second use brings it back.
  pub(super) fn toggle_split_maximize(&mut self, _: &crate::ToggleSplitMaximize, _: &mut Window, cx: &mut Context<Self>) {
    if self.split_open && self.split_editor.is_some() {
      self.split_maximized = !self.split_maximized;
      // The two states exclude each other: one group has the whole area at a time.
      self.first_maximized = false;
      cx.notify();
    }
  }

  /// Gives the whole area to the first group while two are shown, so the second one is put away; a second use brings it back.
  pub(super) fn toggle_first_maximize(&mut self, _: &crate::ToggleFirstMaximize, _: &mut Window, cx: &mut Context<Self>) {
    if self.split_open && self.split_editor.is_some() {
      self.first_maximized = !self.first_maximized;
      self.split_maximized = false;
      cx.notify();
    }
  }

  /// Show or hide the second editable group and hand focus to the visible destination.
  pub(super) fn toggle_editor_split(&mut self, _: &crate::ToggleEditorSplit, window: &mut Window, cx: &mut Context<Self>) {
    self.split_open = !self.split_open;
    // Closing the split also ends the widened state.
    self.split_expanded = false;
    self.split_maximized = false;
    self.first_maximized = false;
    self.split_focused = self.split_open;
    if self.split_open {
      self.reveal_editor_groups(window, cx);
      self.ensure_split_editor(window, cx).update(cx, |editor, cx| editor.focus_document(window, cx));
    } else {
      self.editor_panel.update(cx, |editor, cx| editor.focus_document(window, cx));
    }
    cx.notify();
  }

  /// Return from full-area panels to the Explorer and its editable groups.
  fn reveal_editor_groups(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.sidebar_tab = SidebarTab::Explorer;
    self.leave_settings();
    self.app_settings = None;
    // Only terminals that fill the area are in the way of the editor groups.
    if self.shown_terminal_place() == TerminalPlace::Full {
      self.hide_terminal(window, cx);
    }
  }

  /// Create the split on first use and initialize it from the main group's project and recovery state.
  fn ensure_split_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<EditorPanel> {
    if let Some(editor) = &self.split_editor {
      return editor.clone();
    }
    let editor = cx.new(|cx| EditorPanel::new(window, cx));
    let root = self.projects.active.clone();
    let trusted = self.editor_panel.read(cx).trusted_root();
    editor.update(cx, |editor, cx| {
      editor.share_recovery(&self.editor_panel, window, cx);
      editor.set_tab_preferences(self.settings.clone());
      // The second group keeps its strip while it is empty, so its line is level with the first group's row.
      editor.set_empty_strip(true);
      editor.set_root(root.clone(), cx);
      editor.set_file_status(self.file_status.clone(), cx);
      for project in &self.projects.projects {
        editor.set_editor_preferences(project.path.clone(), project.editor, cx);
      }
      if let Some(root) = root.clone() {
        editor.set_config_overrides(root, self.project_config.editor, cx);
      }
      if let (Some(root), Some(trusted)) = (root, trusted) {
        editor.enable_language_servers(root, trusted, window, cx);
      }
    });
    self.split_subscriptions = vec![
      cx.on_focus_in(&editor.read(cx).focus_handle(cx), window, |this, _, cx| {
        this.split_focused = true;
        cx.notify();
      }),
      cx.observe(&editor, |_, _, cx| cx.notify()),
      cx.subscribe_in(&editor, window, |this, editor, shown: &ActiveTab, window, cx| {
        if let ActiveTab::File(path) = shown {
          editor.update(cx, |editor, cx| editor.sync_shown_file(path, window, cx));
          if let Some(root) = this.projects.active.clone().filter(|_| this.root_of(path).is_some()) {
            this.show_explorer_entry(&root, path.clone(), ScrollStrategy::Nearest, cx);
          }
        }
      }),
      cx.subscribe_in(&editor, window, |this, _, edit: &BufferEdited, window, cx| {
        this.schedule_autosave(edit.0.clone(), window, cx);
      }),
      cx.subscribe_in(&editor, window, |this, _, step: &BreadcrumbClicked, _, cx| this.show_breadcrumb_step(step.0.clone(), cx)),
      // A notice of this group leads to the same Settings page as one of the main group.
      cx.subscribe_in(&editor, window, |this, _, _: &crate::editor::LanguageSettingsRequested, window, cx| {
        this.open_settings_page("Language servers", window, cx);
      }),
      cx.subscribe_in(&editor, window, |this, _, target: &OpenLocation, window, cx| {
        this.open_definition(target, window, cx);
      }),
    ];
    self.split_editor = Some(editor.clone());
    editor
  }

  /// Move a file into the secondary group only when the main group can safely release it.
  pub(super) fn edit_in_split(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    if self.editor_panel.read(cx).recovery_is_loading() {
      window.push_notification(Notification::info(tr("editorSplitWaitEditor")), cx);
      return;
    }
    if self.editor_panel.read(cx).protects_buffer(&path) {
      self.reveal_editor_groups(window, cx);
      self.open_file_as(path, false, window, cx);
      self.editor_panel.update(cx, |editor, cx| editor.focus_document(window, cx));
      window.push_notification(Notification::info(tr("editorSplitFileAlready")), cx);
      return;
    }
    let editor = self.ensure_split_editor(window, cx);
    if self.editor_panel.read(cx).contains_buffer(&path) {
      self.editor_panel.update(cx, |editor, cx| editor.forget(&path, cx));
    }
    self.split_open = true;
    self.split_focused = true;
    self.reveal_editor_groups(window, cx);
    match editor.update(cx, |editor, cx| editor.open_file(path.clone(), window, cx)) {
      Ok(()) => {
        self.selected_entry = Some(path);
        self.selected_change = None;
        editor.update(cx, |editor, cx| editor.focus_document(window, cx));
      }
      Err(message) => window.push_notification(crate::failure(message), cx),
    }
    cx.notify();
  }
}
