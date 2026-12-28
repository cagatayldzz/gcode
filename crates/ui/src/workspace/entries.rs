//! Explorer entries and opening files.

use super::*;
use crate::strings::{tr, trf};

impl Workspace {
  /// The one button of the Explorer for a new entry: a dialog with a choice between a file and a folder, and the name field. The place is
  /// the same as for [`Self::new_entry`].
  pub(super) fn new_entry_choice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    let parent = self
      .selected_entry
      .as_deref()
      .map(|entry| if entry.is_dir() { entry } else { entry.parent().unwrap_or(entry) })
      .filter(|folder| self.root_of(folder).is_some())
      .map_or_else(|| root.clone(), Path::to_path_buf);
    let place = parent.file_name().map_or_else(|| "project".into(), |name| name.to_string_lossy().into_owned());
    // What the choice says now: shared by the dialog's buttons and by Enter.
    let folder = Rc::new(Cell::new(false));
    let chosen = folder.clone();
    // Two large options side by side: the chosen one is filled with the accent color, the other is an outline.
    let extra = move |_: &mut Window, cx: &mut App| -> Option<AnyElement> {
      let option = |id: &'static str, label: &'static str, icon: &'static str, is_folder: bool| {
        let chosen_now = chosen.get() == is_folder;
        let cell = chosen.clone();
        Button::new(id)
          .flex_1()
          .h_9()
          .icon(Icon::empty().path(icon).size_4())
          .label(label)
          .when(chosen_now, |button| button.custom(crate::components::selected_style(cx)).bg(cx.theme().primary))
          .when(!chosen_now, |button| button.outline())
          .on_click(move |_, window, _| {
            cell.set(is_folder);
            // The dialog is drawn again so that the chosen option is lit.
            window.refresh();
          })
      };
      Some(
        h_flex()
          .gap_2()
          .child(option("new-entry-file", tr("commonFile"), "icons/file.svg", false))
          .child(option("new-entry-folder", tr("commonFolder"), "icons/folder.svg", true))
          .into_any_element(),
      )
    };
    self.ask_name_with(
      trf("entriesNewInPlace", &[&place]),
      tr("commonName"),
      tr("entriesChooseFileOr"),
      "",
      extra,
      window,
      cx,
      move |this, name, window, cx| {
        let is_dir = folder.get();
        let path = explorer::create(&parent, name, is_dir)?;
        this.entry_created(path, is_dir, window, cx);
        Ok(())
      },
    );
  }

  /// Opens a dialog with one text field. Enter or the confirm button hands the text to `submit`; when that succeeds the dialog closes,
  /// and when it fails the message shows as a notification and the dialog stays.
  pub(super) fn ask_name(
    &mut self,
    title: impl Into<SharedString>,
    placeholder: &'static str,
    hint: &'static str,
    initial: &str,
    window: &mut Window,
    cx: &mut Context<Self>,
    submit: impl Fn(&mut Self, &str, &mut Window, &mut Context<Self>) -> Result<(), String> + 'static,
  ) {
    self.ask_name_with(title, placeholder, hint, initial, |_, _| None, window, cx, submit);
  }

  /// [`Self::ask_name`] with extra content under the hint, drawn again on every render of the dialog (a list the user ticks, for one).
  pub(super) fn ask_name_with(
    &mut self,
    title: impl Into<SharedString>,
    placeholder: &'static str,
    hint: &'static str,
    initial: &str,
    extra: impl Fn(&mut Window, &mut App) -> Option<AnyElement> + 'static,
    window: &mut Window,
    cx: &mut Context<Self>,
    submit: impl Fn(&mut Self, &str, &mut Window, &mut Context<Self>) -> Result<(), String> + 'static,
  ) {
    let initial = initial.to_owned();
    let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(initial));
    // Enter and the confirm button share one path, so both close or report a failure the same way.
    let confirm = Rc::new(move |this: &mut Self, name: String, window: &mut Window, cx: &mut Context<Self>| match submit(this, &name, window, cx) {
      Ok(()) => window.close_dialog(cx),
      Err(message) => window.push_notification(crate::failure(message), cx),
    });
    let enter = confirm.clone();
    self._dialog_subscription = Some(cx.subscribe_in(&input, window, move |this, input, event: &InputEvent, window, cx| {
      if let InputEvent::PressEnter { .. } = event {
        enter(this, input.read(cx).value().to_string(), window, cx);
      }
    }));
    let workspace = cx.entity();
    let title = title.into();
    let field = input.clone();
    let muted = cx.theme().muted_foreground;
    let extra = Rc::new(extra);
    window.open_dialog(cx, move |dialog, window, cx| {
      // The dialog is rebuilt on every render, so each button handler gets its own handles.
      let (workspace, name, confirm) = (workspace.clone(), field.clone(), confirm.clone());
      dialog
        .centered_modal()
        .title(title.clone())
        .p_5()
        .child(
          v_flex()
            .gap_2()
            .child(crate::components::soft_input(&field, cx))
            .child(Label::new(hint).text_size(FONT_SIZE_SM).text_color(muted))
            .children(extra(window, cx)),
        )
        .footer(
          h_flex()
            .gap_2()
            .justify_end()
            .child(Button::new("ask-name-cancel").outline().label(tr("commonCancel")).on_click(|_, window, cx| window.close_dialog(cx)))
            .child(Button::new("ask-name-confirm").primary().label(tr("renderPanelsConfirm")).on_click(move |_, window, cx| {
              let name = name.read(cx).value().to_string();
              workspace.update(cx, |this, cx| confirm(this, name, window, cx));
            })),
        )
    });
    let focus = input.read(cx).focus_handle(cx);
    window.defer(cx, move |window, cx| focus.focus(window, cx));
  }

  /// Shows a new file or folder in the tree, and opens a new file.
  pub(super) fn entry_created(&mut self, path: PathBuf, is_dir: bool, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(root) = self.root_of(&path) {
      for folder in path.ancestors().skip(1).take_while(|folder| *folder != root && folder.starts_with(&root)) {
        self.expanded.insert(folder.to_path_buf());
      }
    }
    // The new entry is in the tree at once; the Git status follows in the background.
    if let Some(root) = self.projects.active.clone() {
      self.rows = explorer::window_rows(&root, self.added_folders(), &self.expanded);
    }
    self.refresh_with_explorer_reveal(None, cx);
    if is_dir {
      cx.notify();
    } else {
      self.open_file(path, window, cx);
    }
  }

  /// Folds every folder of the tree.
  pub(super) fn collapse_folders(&mut self, cx: &mut Context<Self>) {
    self.expanded.clear();
    self.reload_rows(cx);
    cx.notify();
  }

  /// Change expansion by folder path and rebuild the visible Explorer rows.
  pub(super) fn toggle_folder(&mut self, path: PathBuf, cx: &mut Context<Self>) {
    if !self.expanded.remove(&path) {
      self.expanded.insert(path);
    }
    self.reload_rows(cx);
    cx.notify();
  }

  /// Opens a file from the Explorer in the editor.
  pub(super) fn open_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    self.leave_settings();
    // A file is read in the Files tab, not over the changes.
    if self.sidebar_tab == SidebarTab::Git {
      self.sidebar_tab = SidebarTab::Explorer;
    }
    self.open_file_as(path, false, window, cx);
  }

  /// Shift selects the rows between the anchor and `path`; Command adds or removes `path`.
  pub(super) fn select_entries(&mut self, path: PathBuf, range: bool, cx: &mut Context<Self>) {
    let position = |target: &Path| self.rows.iter().position(|row| row.path == target);
    let anchor = self.selection_anchor.clone().or_else(|| self.selected_entry.clone());
    if range {
      if let (Some(from), Some(to)) = (anchor.as_deref().and_then(position), position(&path)) {
        let (from, to) = (from.min(to), from.max(to));
        self.explorer_selection = self.rows[from..=to].iter().map(|row| row.path.clone()).collect();
        self.selection_anchor = anchor;
        self.selected_entry = Some(path);
        cx.notify();
        return;
      }
    }
    if self.explorer_selection.is_empty() {
      self.explorer_selection.extend(self.selected_entry.clone());
    }
    if !self.explorer_selection.remove(&path) {
      self.explorer_selection.insert(path.clone());
    }
    self.selection_anchor = Some(path.clone());
    self.selected_entry = Some(path);
    cx.notify();
  }

  /// Opens a file; `preview` shows it in the preview tab, which the next preview replaces.
  pub(super) fn open_file_as(&mut self, path: PathBuf, preview: bool, window: &mut Window, cx: &mut Context<Self>) {
    let root = self.projects.active.clone();
    let editor = self.target_editor(&path, window, cx);
    editor.update(cx, |editor, cx| editor.set_root(root, cx));
    let result = editor.update(
      cx,
      |editor, cx| {
        if preview {
          editor.open_preview(path.clone(), window, cx)
        } else {
          editor.open_file(path.clone(), window, cx)
        }
      },
    );
    match result {
      Ok(()) => {
        self.explorer_selection.clear();
        self.selected_entry = Some(path);
        self.selected_change = None;
        if self.split_open {
          editor.update(cx, |editor, cx| editor.focus_document(window, cx));
        }
      }
      Err(message) => window.push_notification(crate::failure(message), cx),
    }
    cx.notify();
  }

  /// Resolve a diff path against the working tree before opening the file.
  pub(super) fn open_changed_file(&mut self, action: &OpenChangedFile, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    let Some(path) = Self::changed_file_path(&root, action.0.as_str()) else {
      window.push_notification(crate::failure(tr("commonLocateFileFailed")), cx);
      return;
    };
    self.reveal_file(root, path, window, cx);
  }

  /// Opens a conflicted file from the merge dialog and puts the cursor on its first conflict.
  pub(super) fn open_conflicted_file(&mut self, relative: &str, window: &mut Window, cx: &mut Context<Self>) {
    self.open_changed_file(&OpenChangedFile(relative.into()), window, cx);
    if let Some(path) = self.projects.active.as_deref().and_then(|root| Self::changed_file_path(root, relative)) {
      self.editor_for_path(&path, cx).update(cx, |editor, cx| editor.reveal_first_conflict(&path, window, cx));
    }
  }

  /// The working tree path of a repository file, spelled like the Explorer spells it.
  pub(super) fn changed_file_path(root: &Path, relative: &str) -> Option<PathBuf> {
    let path = ws_git::workdir_file(root, Path::new(relative))?;
    // Git may resolve the project directory through a symlink. Keep Explorer's path spelling.
    Some(if path.starts_with(root) {
      path
    } else {
      root.canonicalize().ok().and_then(|canonical| path.strip_prefix(canonical).ok()).map(|relative| root.join(relative)).unwrap_or(path)
    })
  }

  /// Opens a file in the editor and shows it in the Explorer: its folders open and the tree scrolls to it.
  pub(super) fn reveal_file(&mut self, root: PathBuf, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    self.sidebar_tab = SidebarTab::Explorer;
    self.close_project_search(cx);
    self.open_file(path.clone(), window, cx);
    if self.selected_entry.as_ref() == Some(&path) {
      self.show_explorer_entry(&root, path, ScrollStrategy::Center, cx);
    }
  }

  /// Expand parents and reveal the requested file in the Explorer.
  pub(super) fn show_explorer_entry(&mut self, root: &Path, path: PathBuf, strategy: ScrollStrategy, cx: &mut Context<Self>) {
    // A file of an added folder is revealed under that folder's heading.
    let root = match self.root_of(&path) {
      Some(folder) if self.projects.active.as_deref() == Some(root) => folder,
      _ if path.starts_with(root) => root.to_path_buf(),
      _ => return,
    };
    // Opening a closed heading takes it out of the set; opening a folder puts it in.
    let reopened = !self.added_folders().is_empty() && self.expanded.remove(&root);
    let expanded = self.expanded.len();
    self.expanded.extend(path.ancestors().skip(1).take_while(|parent| *parent != root).map(Path::to_path_buf));
    self.explorer_selection.clear();
    self.selected_entry = Some(path.clone());
    if reopened || self.expanded.len() != expanded {
      self.refresh_with_explorer_reveal(Some((path, strategy)), cx);
    } else {
      self.scroll_to_explorer_entry(&path, strategy);
    }
  }

  /// Apply the requested scroll strategy to a visible Explorer row.
  pub(super) fn scroll_to_explorer_entry(&self, path: &Path, strategy: ScrollStrategy) {
    if let Some(index) = self.rows.iter().position(|row| row.path == path) {
      if strategy == ScrollStrategy::Center {
        self.explorer_scroll.scroll_to_item_strict(index, strategy);
      } else {
        self.explorer_scroll.scroll_to_item(index, strategy);
      }
    }
  }
}
