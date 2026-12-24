//! Explorer file commands and their context menus.

use super::*;
use crate::components::{OPEN_WITH_LABEL, REVEAL_LABEL, TRASH_NAME};
use crate::strings::{tr, trf};
use std::{fs, process::Command};

/// Lists commands shared by the Explorer and file context menus.
#[derive(Clone, Copy, PartialEq)]
enum CommandKind {
  Preview,
  Side,
  EditInSplit,
  OpenWith,
  Reveal,
  Timeline,
  LocalHistory,
  Cut,
  Copy,
  Paste,
  CopyPath,
  CopyRelativePath,
  Rename,
  Delete,
  RemoveFolder,
  OpenFolder,
}

/// Captures the selected root and path so a delayed menu action can revalidate its destination.
#[derive(Action, Clone, PartialEq)]
#[action(namespace = app, no_json)]
pub(super) struct FileCommand {
  kind: CommandKind,
  root: PathBuf,
  path: PathBuf,
  directory: bool,
}

/// Records the copied or cut path and marker that tie it to the system clipboard.
#[derive(Clone)]
struct FileClipboard {
  path: PathBuf,
  marker: String,
  cut: bool,
}

/// Retains file-manipulation tasks and the optional side preview for the workspace.
#[derive(Default)]
pub(super) struct FileActions {
  clipboard: Option<FileClipboard>,
  side: Option<Entity<EditorPanel>>,
  side_observer: Option<Subscription>,
  mutation: Option<Task<()>>,
  timeline: Option<Task<()>>,
  system_open: Option<Task<()>>,
}

impl FileActions {
  /// Release the side panel and work owned by its contents.
  pub(super) fn clear_side(&mut self) {
    self.side = None;
    self.side_observer = None;
    self.timeline = None;
  }

  /// Return the side panel only while it has tabs to display.
  pub(super) fn visible_side(&self, cx: &App) -> Option<Entity<EditorPanel>> {
    self.side.clone().filter(|editor| editor.read(cx).has_tabs())
  }

  /// Check whether keyboard focus belongs to the read-only side panel.
  pub(super) fn focused_side(&self, window: &Window, cx: &App) -> Option<Entity<EditorPanel>> {
    self.visible_side(cx).filter(|editor| editor.read(cx).focus_handle(cx).contains_focused(window, cx))
  }

  /// Verify that the system clipboard still refers to the recorded file operation.
  fn clipboard_file(&self, cx: &App) -> Option<&FileClipboard> {
    let file = self.clipboard.as_ref()?;
    (cx.read_from_clipboard()?.metadata() == Some(&file.marker)).then_some(file)
  }
}

impl Workspace {
  /// Build a menu for a specific entry or for the root when invoked on empty space.
  pub(super) fn explorer_menu(
    &self,
    target: Option<&explorer::Row>,
    cx: &Context<Self>,
  ) -> impl Fn(crate::menu::Menu, &mut Window, &mut App) -> crate::menu::Menu + use<> {
    // A file of an added folder has that folder as its root.
    let root = target.and_then(|row| self.root_of(&row.path)).or_else(|| self.projects.active.clone());
    let heading = target.filter(|row| row.root).map(|row| self.projects.active.as_ref() != Some(&row.path));
    let target = target.map(|row| (row.path.clone(), row.is_dir));
    let focus = self.focus_handle.clone();
    let workspace = cx.entity().downgrade();
    move |menu, _, cx| {
      let Some(root) = &root else { return menu };
      let (path, directory) = target.as_ref().map_or((root, true), |(path, directory)| (path, *directory));
      let can_paste = workspace.upgrade().is_some_and(|workspace| workspace.read(cx).file_actions.clipboard_file(cx).is_some());
      let menu = menu.action_context(focus.clone());
      if let Some(added) = heading {
        return folder_menu(menu, root, added, can_paste);
      }
      let menu = file_menu(menu, root, path, directory, can_paste);
      // The empty space and the Explorer's title offer another folder.
      if target.is_none() {
        menu.separator().item(PopupMenuItem::new(tr(super::folders::ADD_FOLDER_LABEL)).action(Box::new(crate::AddFolderToWindow)))
      } else {
        menu
      }
    }
  }

  /// Tell callers whether a previous filesystem change is still running.
  pub(super) fn file_mutation_pending(&self) -> bool {
    self.file_actions.mutation.is_some()
  }

  /// Run a path action after verifying that the path belongs to the active project.
  pub(super) fn run_file_location(&mut self, action: &FileLocation, window: &mut Window, cx: &mut Context<Self>) {
    let FileLocation(command, path) = action;
    let Some(root) = self.root_of(path) else { return };
    match command {
      FileLocationCommand::CopyPath | FileLocationCommand::CopyRelativePath => {
        let copied = if *command == FileLocationCommand::CopyPath { path.as_path() } else { path.strip_prefix(&root).unwrap_or(path) };
        cx.write_to_clipboard(ClipboardItem::new_string(copied.to_string_lossy().into_owned()));
      }
      FileLocationCommand::RevealInFinder => self.open_in_system(path.clone(), true, window, cx),
      FileLocationCommand::RevealInExplorer => {
        self.sidebar_tab = SidebarTab::Explorer;
        self.show_explorer_entry(&root, path.clone(), ScrollStrategy::Center, cx);
        cx.notify();
      }
    }
  }

  /// Dispatch a file-menu command after checking its captured project.
  pub(super) fn run_file_command(&mut self, command: &FileCommand, window: &mut Window, cx: &mut Context<Self>) {
    use CommandKind::*;
    let FileCommand { kind, root, path, directory } = command;
    if !self.window_roots().contains(root) || !path.starts_with(root) {
      return;
    }
    match kind {
      Preview => self.open_file_as(path.clone(), true, window, cx),
      Side => self.open_side_preview(path.clone(), window, cx),
      EditInSplit => self.edit_in_split(path.clone(), window, cx),
      OpenWith => self.open_in_system(path.clone(), false, window, cx),
      Reveal => self.run_file_location(&FileLocation(FileLocationCommand::RevealInFinder, path.clone()), window, cx),
      Timeline => self.open_file_timeline(path.clone(), window, cx),
      LocalHistory => self.open_local_history(path.clone(), window, cx),
      RemoveFolder => self.remove_folder(root, window, cx),
      OpenFolder => self.open_folder_as_project(root.clone(), window, cx),
      Cut | Copy => {
        let marker = format!("file-{}-{:?}", std::process::id(), Instant::now());
        cx.write_to_clipboard(ClipboardItem::new_string_with_metadata(path.to_string_lossy().into_owned(), marker.clone()));
        self.file_actions.clipboard = Some(FileClipboard { path: path.clone(), marker, cut: *kind == Cut });
      }
      CopyPath | CopyRelativePath => {
        let command = if *kind == CopyPath { FileLocationCommand::CopyPath } else { FileLocationCommand::CopyRelativePath };
        self.run_file_location(&FileLocation(command, path.clone()), window, cx);
      }
      Paste => {
        let Some(source) = self.file_actions.clipboard_file(cx).cloned() else {
          window.push_notification(Notification::info(tr("fileActionsCutOrCopyAnItemIn")), cx);
          return;
        };
        let folder = if *directory { path.as_path() } else { path.parent().unwrap_or(root) };
        let Some(name) = source.path.file_name() else { return };
        let target = folder.join(name);
        let edit = if source.cut {
          FileEdit::Move { target, clipboard: Some(source.marker) }
        } else {
          FileEdit::Copy { target, duplicate: source.path.parent() == Some(folder) }
        };
        self.edit_file(source.path, edit, window, cx);
      }
      Rename => {
        let Some(name) = path.file_name() else { return };
        let (root, path) = (root.clone(), path.clone());
        let initial = name.to_string_lossy().into_owned();
        self.ask_name(
          tr("commonRename"),
          tr("commonName"),
          tr("fileActionsPressEnterToRenameIt"),
          &initial,
          window,
          cx,
          move |this, name, window, cx| {
            if !this.window_roots().contains(&root) {
              return Err(tr("fileActionsTheActiveProjectChangedOpenRename").into());
            }
            let name = name.trim();
            if name.is_empty() || name.contains('/') || name == "." || name == ".." {
              return Err(tr("fileActionsEnterASingleName").into());
            }
            let target = path.with_file_name(name);
            if target != path {
              this.edit_file(path.clone(), FileEdit::Move { target, clipboard: None }, window, cx);
            }
            Ok(())
          },
        );
      }
      Delete => {
        let mut targets: Vec<PathBuf> = if self.explorer_selection.contains(path) {
          self.explorer_selection.iter().filter(|entry| entry.starts_with(root)).cloned().collect()
        } else {
          vec![path.clone()]
        };
        // A selected folder already takes the entries inside it along.
        let all = targets.clone();
        targets.retain(|entry| !all.iter().any(|other| other != entry && entry.starts_with(other)));
        // A heading is taken out of the window, never deleted from here.
        let roots = self.window_roots();
        targets.retain(|entry| !roots.contains(entry));
        targets.sort();
        if targets.is_empty() {
          return;
        }
        let workspace = cx.entity().downgrade();
        let root = root.clone();
        let (title, description) = match targets.as_slice() {
          [only] => (
            trf("commonDeleteQuestion", &[&display_path(only)]),
            trf("fileActionsTheWillBeMovedToThe", &[&(if only.is_dir() { tr("commonFolderLower") } else { tr("commonFileLower") }), &tr(TRASH_NAME)]),
          ),
          many => (trf("fileActionsDeleteItems", &[&many.len()]), trf("fileActionsTheItemsWillBeMovedTo", &[&tr(TRASH_NAME)])),
        };
        let title = SharedString::from(title);
        window.open_alert_dialog(cx, move |alert, _, _| {
          let (workspace, root, targets) = (workspace.clone(), root.clone(), targets.clone());
          alert
            .centered_modal()
            .title(title.clone())
            .description(description.clone())
            .confirm()
            .ok_text(tr("commonDelete"))
            .ok_variant(ButtonVariant::Danger)
            .on_ok(move |_, window, cx| {
              let _ = workspace.update(cx, |this, cx| {
                if this.window_roots().contains(&root) {
                  this.delete_entries(targets.clone(), window, cx);
                }
              });
              true
            })
        });
      }
    }
  }

  /// Confirm the operation and send the selected items to the system Trash.
  fn delete_entries(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
    if let [only] = paths.as_slice() {
      self.edit_file(only.clone(), FileEdit::Delete, window, cx);
      return;
    }
    if self.file_mutation_pending() || self.replacement_task.is_some() {
      window.push_notification(Notification::info(tr("fileActionsWaitForTheCurrentFileOperation")), cx);
      return;
    }
    if paths.iter().any(|path| {
      self.editor_panels().any(|panel| panel.read(cx).is_dirty_under(path)) || self.editor_saves.keys().any(|open| open.starts_with(path))
    }) {
      window.push_notification(crate::failure(tr("fileActionsSaveTheFilesBeforeDeletingThem")), cx);
      return;
    }
    for panel in self.editor_panels() {
      panel.update(cx, |editor, cx| editor.lock_replacement_files(paths.clone(), cx));
    }
    let root = self.projects.active.clone();
    let work = cx.background_executor().spawn({
      let paths = paths.clone();
      async move {
        let mut deleted = Vec::new();
        for path in paths {
          match FileEdit::Delete.apply(&path) {
            Ok(_) => deleted.push(path),
            Err(error) => return (deleted, Some(error)),
          }
        }
        (deleted, None)
      }
    });
    self.file_actions.mutation = Some(cx.spawn_in(window, async move |this, cx| {
      let (deleted, error) = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.file_actions.mutation = None;
        for panel in this.editor_panels() {
          panel.update(cx, |editor, cx| editor.lock_replacement_files([], cx));
        }
        for path in &deleted {
          for panel in this.editor_panels() {
            panel.update(cx, |editor, cx| editor.forget_under(path, cx));
          }
          if let Some(side) = &this.file_actions.side {
            side.update(cx, |editor, cx| editor.forget_under(path, cx));
          }
        }
        if this.projects.active == root {
          this.explorer_selection.clear();
          this.selection_anchor = None;
          if this.selected_entry.as_ref().is_some_and(|selected| deleted.iter().any(|path| selected.starts_with(path))) {
            this.selected_entry = None;
          }
          this.refresh_after_change(cx);
        }
        if let Some(error) = error {
          window.push_notification(crate::failure(trf("fileActionsFileOperationFailedError", &[&error])), cx);
        }
        cx.notify();
      });
    }));
  }

  /// Apply a filesystem edit and update the Explorer and editor state afterward.
  fn edit_file(&mut self, path: PathBuf, edit: FileEdit, window: &mut Window, cx: &mut Context<Self>) {
    if self.file_mutation_pending() || self.replacement_task.is_some() {
      window.push_notification(Notification::info(tr("fileActionsWaitForTheCurrentFileOperation")), cx);
      return;
    }
    let moves_source = !matches!(edit, FileEdit::Copy { .. });
    if moves_source {
      if self.editor_panels().any(|panel| panel.read(cx).is_dirty_under(&path)) || self.editor_saves.keys().any(|open| open.starts_with(&path)) {
        window.push_notification(crate::failure(tr("fileActionsSaveTheFileBeforeMovingOr")), cx);
        return;
      }
      for panel in self.editor_panels() {
        panel.update(cx, |editor, cx| editor.lock_replacement_files([path.clone()], cx));
      }
    }
    let root = self.projects.active.clone();
    let work = cx.background_executor().spawn({
      let path = path.clone();
      async move { edit.apply(&path) }
    });
    self.file_actions.mutation = Some(cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.file_actions.mutation = None;
        if moves_source {
          for panel in this.editor_panels() {
            panel.update(cx, |editor, cx| editor.lock_replacement_files([], cx));
          }
        }
        match result {
          Ok((target, marker)) => {
            if let Some(marker) = marker {
              if this.file_actions.clipboard.as_ref().is_some_and(|file| file.marker == marker) {
                this.file_actions.clipboard = None;
              }
            }
            if moves_source {
              for panel in this.editor_panels() {
                panel.update(cx, |editor, cx| editor.forget_under(&path, cx));
              }
              if let Some(side) = &this.file_actions.side {
                side.update(cx, |editor, cx| editor.forget_under(&path, cx));
              }
              for view in this.retained.views_mut() {
                if view.selected_entry.as_ref().is_some_and(|selected| selected.starts_with(&path)) {
                  view.selected_entry = None;
                }
              }
            }
            if this.projects.active == root {
              if this.selected_entry.as_ref() == Some(&path) || target.is_some() {
                this.selected_entry = target;
              }
              this.refresh_after_change(cx);
            } else if moves_source && this.selected_entry.as_ref() == Some(&path) {
              this.selected_entry = None;
              this.refresh_after_change(cx);
            }
            cx.notify();
          }
          Err(error) => window.push_notification(crate::failure(trf("fileActionsFileOperationFailedError", &[&error])), cx),
        }
      });
    }));
  }

  /// Open a read-only copy of the file beside the editor groups.
  fn open_side_preview(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    self.split_open = false;
    let panel = self.file_actions.side.get_or_insert_with(|| {
      let editor = cx.new(|cx| EditorPanel::side_preview(window, cx));
      self.file_actions.side_observer = Some(cx.observe(&editor, |_, _, cx| cx.notify()));
      editor
    });
    match panel.update(cx, |editor, cx| editor.open_file(path.clone(), window, cx)) {
      Ok(()) => {
        self.selected_entry = Some(path);
        let focus = panel.read(cx).focus_handle(cx);
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        cx.notify();
      }
      Err(error) => window.push_notification(crate::failure(error), cx),
    }
  }

  /// Hand the path to the system's file-opening service.
  fn open_in_system(&mut self, path: PathBuf, reveal: bool, window: &mut Window, cx: &mut Context<Self>) {
    if self.file_actions.system_open.is_some() {
      return;
    }
    // Windows and Linux have no `open` program; the toolkit asks the file manager or the default application itself.
    if !cfg!(target_os = "macos") {
      if reveal {
        cx.reveal_path(&path);
      } else {
        cx.open_with_system(&path);
      }
      return;
    }
    let picker = (!reveal).then(|| {
      cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(tr("fileActionsChooseApplication").into()),
      })
    });
    self.file_actions.system_open = Some(cx.spawn_in(window, async move |this, cx| {
      let result = async {
        let mut command = Command::new("/usr/bin/open");
        if let Some(picker) = picker {
          let paths = picker.await.map_err(|error| error.to_string())?.map_err(|error| error.to_string())?;
          let Some(application) = paths.and_then(|paths| paths.into_iter().next()) else { return Ok(()) };
          if application.extension().and_then(|extension| extension.to_str()).is_none_or(|extension| !extension.eq_ignore_ascii_case("app")) {
            return Err(tr("fileActionsChooseAMacosApplicationApp").to_owned());
          }
          command.arg("-a").arg(application);
        } else {
          command.arg("-R");
        }
        command.arg(path);
        cx.background_executor()
          .spawn(async move {
            let output = command.output().map_err(|error| error.to_string())?;
            if !output.status.success() {
              return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
            }
            Ok(())
          })
          .await
      }
      .await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.file_actions.system_open = None;
        if let Err(error) = result {
          window.push_notification(crate::failure(trf("fileActionsCouldNotOpenTheFileError", &[&error])), cx);
        }
      });
    }));
  }

  /// List the versions of a file that saving replaced; one can be read and put back into the editor.
  fn open_local_history(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    let Some(history) = self.editor_panel.read(cx).local_history() else { return };
    let versions = match history.versions(&path) {
      Ok(versions) => Rc::new(versions),
      Err(error) => return window.push_notification(crate::failure(trf("fileActionsCouldNotReadTheLocalHistory", &[&error])), cx),
    };
    let title = SharedString::from(trf("fileActionsLocalHistory", &[&(display_path(&path))]));
    let workspace = cx.entity().downgrade();
    window.open_dialog(cx, move |dialog, _, cx| {
      let muted = cx.theme().muted_foreground;
      let rows = versions.iter().map(|version| {
        let when = time_ago(std::time::UNIX_EPOCH + Duration::from_millis(version.saved_at as u64));
        let (workspace, history, path, saved_at) = (workspace.clone(), history.clone(), path.clone(), version.saved_at);
        h_flex().justify_between().gap_3().child(Label::new(trf("fileActionsReplacedWhenBytes", &[&when, &version.size]))).child(
          Button::new(SharedString::from(format!("version-{saved_at}"))).small().label(tr("commonPreview")).on_click(move |_, window, cx| {
            window.close_dialog(cx);
            let (history, path) = (history.clone(), path.clone());
            let _ = workspace.update(cx, |this, cx| this.preview_version(history, path, saved_at, window, cx));
          }),
        )
      });
      dialog.text_size(crate::theme::FONT_SIZE).text_size(crate::theme::FONT_SIZE).centered_modal().title(title.clone()).p_5().child(
        v_flex()
          .id("local-history")
          .max_h(rems(24.))
          .overflow_y_scrollbar()
          .gap_2()
          .children(rows)
          .when(versions.is_empty(), |list| list.child(Label::new(tr("fileActionsNoEarlierVersionsYetEachSave")).text_color(muted))),
      )
    });
  }

  /// Show the start of one version and offer to restore it.
  fn preview_version(&mut self, history: ws_storage::LocalHistory, path: PathBuf, saved_at: u128, window: &mut Window, cx: &mut Context<Self>) {
    /// How many lines the preview shows; restoring always uses the whole version.
    const PREVIEW_LINES: usize = 200;
    let text = match history.read(&path, saved_at).map(String::from_utf8) {
      Ok(Ok(text)) => text,
      Ok(Err(_)) => return window.push_notification(crate::failure(tr("fileActionsThatVersionIsNotText")), cx),
      Err(error) => return window.push_notification(crate::failure(trf("fileActionsCouldNotReadThatVersionError", &[&error])), cx),
    };
    let shown: Rc<Vec<SharedString>> = Rc::new(text.lines().take(PREVIEW_LINES).map(|line| line.to_owned().into()).collect());
    let more = text.lines().count().saturating_sub(PREVIEW_LINES);
    let workspace = cx.entity().downgrade();
    window.open_dialog(cx, move |dialog, window, cx| {
      let (muted, font) = (cx.theme().muted_foreground, cx.theme().mono_font_family.clone());
      let (workspace, path, text) = (workspace.clone(), path.clone(), text.clone());
      let restore = Button::new("restore-version").primary().label(tr("fileActionsRestoreIntoEditor")).on_click(move |_, window, cx| {
        window.close_dialog(cx);
        let _ = workspace.update(cx, |this, cx| {
          this.open_file(path.clone(), window, cx);
          let restored = this.editor_for_path(&path, cx).update(cx, |editor, cx| editor.restore_text(&path, text.clone(), window, cx));
          if !restored {
            window.push_notification(crate::failure(tr("fileActionsThisFileCannotBeEditedRight")), cx);
          }
        });
      });
      dialog
        .text_size(crate::theme::FONT_SIZE)
        .text_size(crate::theme::FONT_SIZE)
        .centered_modal()
        .title(tr("fileActionsVersionPreview"))
        .width(window.rem_size() * 48.)
        .p_5()
        .child(
          v_flex()
            .gap_3()
            .child(
              v_flex()
                .id("version-preview")
                .max_h(rems(24.))
                .overflow_y_scrollbar()
                .font_family(font)
                .text_size(FONT_SIZE_SM)
                .children(shown.iter().map(|line| div().child(line.clone()))),
            )
            .when(more > 0, |column| column.child(Label::new(trf("fileActionsMoreMoreLines", &[&more])).text_color(muted)))
            .child(h_flex().justify_end().child(restore)),
        )
    });
  }

  /// Load the Git history of the selected path.
  fn open_file_timeline(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    let title = SharedString::from(trf("fileActionsTimeline", &[&(display_path(&path))]));
    let work = cx.background_executor().spawn(async move { ws_git::file_history(&path, 100) });
    self.file_actions.timeline = Some(cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.file_actions.timeline = None;
        match result {
          Ok(commits) => {
            // The dialog id is not needed, so the arm ends in a unit value like the failure arm.
            window.open_dialog(cx, move |dialog, _, _| {
              dialog.centered_modal().title(title.clone()).p_5().child(
                v_flex()
                  .id("file-timeline")
                  .max_h(rems(24.))
                  .overflow_y_scrollbar()
                  .gap_2()
                  .when(commits.is_empty(), |list| list.child(Label::new(tr("fileActionsNoCommitsForThisPath"))))
                  .children(commits.iter().map(|commit| {
                    v_flex()
                      .id(SharedString::from(commit.id.clone()))
                      .gap_0p5()
                      .child(Label::new(commit.summary.clone()).font_weight(FontWeight::MEDIUM))
                      .child(Label::new(format!("{} · {} · {}", commit.short, commit.author, ago_long(commit.time))).text_size(FONT_SIZE_SM))
                  })),
              )
            });
          }
          Err(error) => window.push_notification(crate::failure(trf("fileActionsCouldNotLoadTheFileTimeline", &[&error])), cx),
        }
      });
    }));
  }
}

/// Build the actions available for the target kind and clipboard state.
fn file_menu(menu: crate::menu::Menu, root: &Path, path: &Path, directory: bool, can_paste: bool) -> crate::menu::Menu {
  use CommandKind::*;
  let item = |label, kind| PopupMenuItem::new(label).action(Box::new(FileCommand { kind, root: root.into(), path: path.into(), directory }));
  if directory {
    return menu
      .item(item(tr(REVEAL_LABEL), Reveal))
      .separator()
      .item(item(tr("commonCut"), Cut))
      .item(item(tr("commonCopy"), Copy))
      .item(item(tr("commonPaste"), Paste).disabled(!can_paste))
      .separator()
      .item(item(tr("commonCopyPath2"), CopyPath))
      .item(item(tr("commonCopyRelativePath2"), CopyRelativePath))
      .separator()
      .item(item(tr("commonRenameEllipsis"), Rename))
      .item(item(tr("commonDeleteEllipsis"), Delete));
  }
  menu
    .item(item(tr("fileActionsOpenPreview"), Preview))
    .item(item(tr("fileActionsOpenToTheSide"), Side))
    .item(item(tr("fileActionsEditInSplit"), EditInSplit))
    .item(item(tr(OPEN_WITH_LABEL), OpenWith))
    .item(item(tr(REVEAL_LABEL), Reveal))
    .separator()
    .item(item(tr("fileActionsOpenTimeline"), Timeline))
    .item(item(tr("fileActionsLocalHistory2"), LocalHistory))
    .separator()
    .item(item(tr("commonCut"), Cut))
    .item(item(tr("commonCopy"), Copy))
    .item(item(tr("commonPaste"), Paste).disabled(!can_paste))
    .separator()
    .item(item(tr("commonCopyPath2"), CopyPath))
    .item(item(tr("commonCopyRelativePath2"), CopyRelativePath))
    .separator()
    .item(item(tr("commonRenameEllipsis"), Rename))
    .item(item(tr("commonDeleteEllipsis"), Delete))
}

/// The menu of a folder's heading in a window with several folders. `added` is false for the project's own folder, which stays.
fn folder_menu(menu: crate::menu::Menu, root: &Path, added: bool, can_paste: bool) -> crate::menu::Menu {
  use CommandKind::*;
  // An added folder is its own root; the menu of the project's heading is built with the project's folder as well.
  let item = |label, kind| PopupMenuItem::new(label).action(Box::new(FileCommand { kind, root: root.into(), path: root.into(), directory: true }));
  let menu = menu
    .item(item(tr(REVEAL_LABEL), Reveal))
    .item(item(tr("commonCopyPath2"), CopyPath))
    .item(item(tr("commonPaste"), Paste).disabled(!can_paste))
    .separator();
  let menu = if added {
    menu.item(item(tr("fileActionsOpenAsProject"), OpenFolder)).item(item(tr("fileActionsRemoveFolderFromWindow"), RemoveFolder))
  } else {
    menu
  };
  menu.item(PopupMenuItem::new(tr(super::folders::ADD_FOLDER_LABEL)).action(Box::new(crate::AddFolderToWindow)))
}

/// Tracks the filesystem operation and paths that the Explorer may need to refresh.
enum FileEdit {
  Move { target: PathBuf, clipboard: Option<String> },
  Copy { target: PathBuf, duplicate: bool },
  Delete,
}

impl FileEdit {
  /// Apply the requested change to the filesystem off the interface thread.
  fn apply(self, source: &Path) -> std::io::Result<(Option<PathBuf>, Option<String>)> {
    let metadata = fs::symlink_metadata(source)?;
    if !(metadata.is_file() || metadata.is_symlink() || metadata.is_dir()) {
      return Err(std::io::Error::other(tr("fileActionsSelectAFileOrAFolder")));
    }
    if let Self::Move { target, .. } = &self {
      if metadata.is_dir() && target.starts_with(source) {
        return Err(std::io::Error::other(tr("fileActionsAFolderCannotBeMovedInto")));
      }
    }
    match self {
      Self::Move { target, clipboard } => {
        explorer::move_file(source, &target)?;
        Ok((Some(target), clipboard))
      }
      Self::Copy { target, duplicate } => {
        let target = explorer::copy_file(source, &target, &metadata, duplicate)?;
        Ok((Some(target), None))
      }
      Self::Delete => {
        trash_file(source)?;
        Ok((None, None))
      }
    }
  }
}

/// Moves a file or folder to the Trash of macOS.
#[cfg(target_os = "macos")]
fn trash_file(source: &Path) -> std::io::Result<()> {
  use objc2_foundation::{NSFileManager, NSURL};
  let url = NSURL::from_file_path(source).ok_or_else(|| std::io::Error::other(tr("fileActionsCouldNotRepresentTheFileAs")))?;
  NSFileManager::defaultManager()
    .trashItemAtURL_resultingItemURL_error(&url, None)
    .map_err(|error| std::io::Error::other(error.localizedDescription().to_string()))
}

/// Moves a file or folder to the Recycle Bin of Windows or the trash of the Linux desktop; a link goes there, not what it names.
#[cfg(not(target_os = "macos"))]
fn trash_file(source: &Path) -> std::io::Result<()> {
  trash::delete(source).map_err(|error| std::io::Error::other(error.to_string()))
}
