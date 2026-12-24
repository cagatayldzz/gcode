//! Coordinates disk saves, overwrite review, and recovery state for the editor panes in a window.

use super::*;
use crate::strings::{tr, trf};
use crate::{
  editor::{read_editor_text, SaveOutcome},
  SaveFile,
};
use gpui_kit::component::{
  dialog::DialogFooter,
  diff::{Diff, DiffFile, DiffState},
};
use ws_storage::FileVersion;

/// Wait for a pause in typing before publishing the current text for external tools.
const AUTOSAVE_DELAY: std::time::Duration = std::time::Duration::from_millis(500);

impl Workspace {
  /// Route Save to the editor group that owns the focused document.
  pub fn save_file(&mut self, _: &SaveFile, window: &mut Window, cx: &mut Context<Self>) {
    if self.file_actions.focused_side(window, cx).is_some() {
      return;
    }
    if let Some(path) = self.focused_editor(window, cx).read(cx).active_file().map(Path::to_path_buf) {
      if self.editor_for_path(&path, cx).read(cx).can_format(&path)
        && self.editor_for_path(&path, cx).read(cx).editor_preferences(&path).format_on_save
      {
        self.run_formatter(path, false, true, window, cx);
      } else {
        self.save_editor_file(path, None, false, window, cx);
      }
    }
  }

  /// Route the formatting command to the active editor and its language session.
  pub(super) fn format_document(&mut self, _: &crate::FormatDocument, window: &mut Window, cx: &mut Context<Self>) {
    if self.file_actions.focused_side(window, cx).is_none() {
      if let Some(path) = self.focused_editor(window, cx).read(cx).active_file().map(Path::to_path_buf) {
        self.run_formatter(path, false, false, window, cx);
      }
    }
  }

  /// Format the active selection when the language server supports range formatting.
  pub(super) fn format_selection(&mut self, _: &crate::FormatSelection, window: &mut Window, cx: &mut Context<Self>) {
    if self.file_actions.focused_side(window, cx).is_none() {
      if let Some(path) = self.focused_editor(window, cx).read(cx).active_file().map(Path::to_path_buf) {
        self.run_formatter(path, true, false, window, cx);
      }
    }
  }

  /// Keep the formatting task tied to the buffer that requested it.
  fn run_formatter(&mut self, path: PathBuf, selection_only: bool, save_after: bool, window: &mut Window, cx: &mut Context<Self>) {
    if self.editor_formats.contains_key(&path) || self.editor_saves.contains_key(&path) {
      return;
    }
    let work = match self.editor_for_path(&path, cx).read(cx).request_format(&path, selection_only, cx) {
      Ok(work) => work,
      Err(message) => {
        window.push_notification(crate::failure(message), cx);
        if save_after {
          self.save_editor_file(path, None, false, window, cx);
        }
        return;
      }
    };
    self.editor_formats.insert(
      path.clone(),
      cx.spawn_in(window, async move |this, cx| {
        let result = work.await;
        let _ = this.update_in(cx, |this, window, cx| {
          this.editor_formats.remove(&path);
          match result {
            Ok(result) => {
              if !this.editor_for_path(&path, cx).update(cx, |editor, cx| editor.apply_format(&path, result, window, cx)) {
                window.push_notification(crate::failure(tr("editorSaveTheFileChangedWhileFormattingTry")), cx);
                return;
              }
            }
            Err(error) => {
              window.push_notification(crate::failure(trf("editorSaveCouldNotFormatTheDocumentError", &[&error])), cx);
            }
          }
          if save_after {
            this.save_editor_file(path, None, false, window, cx);
          }
        });
      }),
    );
  }

  /// Reset the file's timer on each edit and save once other work on the buffer finishes.
  pub(super) fn schedule_autosave(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    // Only edits made with Auto Save enabled should schedule a disk write.
    if !self.settings.read(cx).preferences.auto_save {
      return;
    }
    self.editor_autosaves.insert(
      path.clone(),
      cx.spawn_in(window, async move |this, cx| loop {
        cx.background_executor().timer(AUTOSAVE_DELAY).await;
        let waiting = this.update_in(cx, |this, window, cx| {
          // Leave an explicit save or formatter in control until it releases the buffer.
          if this.editor_saves.contains_key(&path) || this.editor_formats.contains_key(&path) {
            return true;
          }
          this.editor_autosaves.remove(&path);
          if this.editor_for_path(&path, cx).read(cx).is_dirty(&path) {
            this.save_editor_file(path.clone(), None, true, window, cx);
          }
          false
        });
        if !waiting.unwrap_or(false) {
          break;
        }
      }),
    );
  }

  /// Validate and snapshot a buffer before dispatching its disk write.
  fn save_editor_file(
    &mut self,
    path: PathBuf,
    approval: Option<&Option<FileVersion>>,
    automatic: bool,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if self.editor_saves.contains_key(&path) {
      return;
    }
    // This write includes every edit queued up to this point.
    self.editor_autosaves.remove(&path);
    let request = match self.editor_for_path(&path, cx).update(cx, |editor, cx| editor.prepare_save(&path, approval, cx)) {
      Ok(Some(request)) => request,
      Ok(None) => return,
      Err(error) => {
        window.push_notification(crate::failure(trf("editorSaveCouldNotSaveError", &[&error])), cx);
        return;
      }
    };
    let target = path.clone();
    let work = cx.background_executor().spawn(async move {
      let result = request.write(&target);
      (request, result)
    });
    self.editor_saves.insert(
      path.clone(),
      cx.spawn_in(window, async move |this, cx| {
        let (request, result) = work.await;
        let _ = this.update_in(cx, |this, window, cx| {
          this.editor_saves.remove(&path);
          match result {
            Ok(SaveOutcome::Saved(version)) => {
              this.editor_for_path(&path, cx).update(cx, |editor, cx| editor.finish_save(&path, request, version, cx));
              // Autosaving should not reorder the user's recent-file history.
              if !automatic {
                crate::recent::record_file(&this.profile.id, &path, cx);
              }
              this.refresh_in_background(cx);
            }
            // Keep background conflicts nonmodal so they do not interrupt typing or terminal work.
            Ok(SaveOutcome::Conflict(version)) if !automatic && this.editor_for_path(&path, cx).read(cx).active_file() == Some(path.as_path()) => {
              this.show_disk_conflict(path, version, None, window, cx);
            }
            Ok(SaveOutcome::Conflict(_)) => {
              window.push_notification(crate::failure(trf("editorSaveChangedOnDiskOpenTheFile", &[&(display_path(&path))])), cx)
            }
            Err(error) => window.push_notification(crate::failure(trf("editorSaveCouldNotSaveError2", &[&(display_path(&path)), &error])), cx),
          }
        });
      }),
    );
  }

  /// Offer recovery choices after a save discovers different contents on disk.
  fn show_disk_conflict(
    &self,
    path: PathBuf,
    version: Option<FileVersion>,
    diff: Option<Entity<DiffState>>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let workspace = cx.entity().downgrade();
    let missing = version.is_none();
    let title = if missing { tr("editorSaveFileWasDeletedFromDisk") } else { tr("editorSaveFileChangedOnDisk") };
    let description: SharedString = trf("editorSaveYourEditorStillHasYourText", &[&(display_path(&path))]).into();
    window.open_alert_dialog(cx, move |alert, window, _| {
      let cancel = Button::new("cancel").label(tr("commonCancel")).on_click(|_, window, cx| window.close_dialog(cx));
      let compare = Button::new("compare").label(tr("editorSaveCompareChanges")).on_click({
        let (workspace, path, version) = (workspace.clone(), path.clone(), version.clone());
        move |_, window, cx| {
          window.close_dialog(cx);
          let _ = workspace.update(cx, |this, cx| this.compare_disk_conflict(path.clone(), version.clone(), window, cx));
        }
      });
      let reload =
        Button::new("reload").label(if missing { tr("editorSaveDiscardEdits") } else { tr("editorSaveReloadAndDiscardEdits") }).on_click({
          let (workspace, path, version) = (workspace.clone(), path.clone(), version.clone());
          move |_, window, cx| {
            window.close_dialog(cx);
            let _ = workspace.update(cx, |this, cx| this.reload_conflict(path.clone(), version.as_ref(), window, cx));
          }
        });
      let save_as = Button::new("save-as").label(tr("editorSaveSaveAs")).on_click({
        let (workspace, path) = (workspace.clone(), path.clone());
        move |_, window, cx| {
          window.close_dialog(cx);
          let _ = workspace.update(cx, |this, cx| this.save_conflict_copy(path.clone(), window, cx));
        }
      });
      let overwrite =
        Button::new("overwrite").danger().label(if missing { tr("editorSaveRecreateFile") } else { tr("editorSaveOverwrite") }).on_click({
          let (workspace, path, version) = (workspace.clone(), path.clone(), version.clone());
          move |_, window, cx| {
            window.close_dialog(cx);
            let _ = workspace.update(cx, |this, cx| this.save_editor_file(path.clone(), Some(&version), false, window, cx));
          }
        });
      // Set the Kit's preferred width so it can clamp the dialog to the viewport.
      let width = rems(if diff.is_some() { 50. } else { 40. }).to_pixels(window.rem_size());
      // Wrap whole buttons inside the footer when the window cannot fit a single row.
      let footer = DialogFooter::new()
        .w_full()
        .min_w_0()
        .flex_wrap()
        .child(cancel.flex_none())
        .when(diff.is_none(), |footer| footer.child(compare.flex_none()))
        .child(reload.flex_none())
        .child(save_as.flex_none())
        .child(overwrite.flex_none());
      alert
        .text_size(crate::theme::FONT_SIZE)
        .centered_modal()
        .title(title)
        .description(description.clone())
        .confirm()
        .width(width)
        .children(diff.as_ref().map(|state| Diff::new(state).h(rems(22.)).w_full()))
        .footer(footer)
    });
  }

  /// Show the buffer and disk contents before the user chooses how to proceed.
  fn compare_disk_conflict(&mut self, path: PathBuf, approved: Option<FileVersion>, window: &mut Window, cx: &mut Context<Self>) {
    let Some(local) = self.editor_for_path(&path, cx).read(cx).buffer_text(&path, cx) else { return };
    let input = path.clone();
    let work = cx.background_executor().spawn(async move {
      let (disk, current) = match read_editor_text(&input) {
        Ok((disk, version)) => (disk, Some(version)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && FileVersion::read(&input)?.is_none() => (String::new(), None),
        Err(error) => return Err(error),
      };
      let patch = similar::TextDiff::configure()
        .timeout(std::time::Duration::from_millis(200))
        .diff_lines(&disk, &local)
        .unified_diff()
        .header(tr("editorSaveOnDisk"), tr("editorSaveInEditor"))
        .to_string();
      let files = DiffFile::parse(&patch).map_err(std::io::Error::other)?;
      Ok::<_, std::io::Error>((current, files))
    });
    self.save_dialog_task = Some(cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        let (version, diff) = match result {
          Ok((version, files)) => (version, Some(cx.new(|cx| DiffState::new(files, cx)))),
          Err(error) => {
            window.push_notification(crate::failure(trf("editorSaveCouldNotCompareChangesError", &[&error])), cx);
            (approved, None)
          }
        };
        this.show_disk_conflict(path, version, diff, window, cx);
      });
    }));
  }

  /// Replace the editor contents with the disk version chosen in the conflict view.
  fn reload_conflict(&mut self, path: PathBuf, version: Option<&FileVersion>, window: &mut Window, cx: &mut Context<Self>) {
    match self.editor_for_path(&path, cx).update(cx, |editor, cx| editor.reload_from_disk(&path, version, window, cx)) {
      Ok(true) => {}
      Ok(false) => match FileVersion::read(&path) {
        Ok(current) => self.show_disk_conflict(path, current, None, window, cx),
        Err(error) => window.push_notification(crate::failure(trf("editorSaveCouldNotCheckTheDiskFile", &[&error])), cx),
      },
      Err(error) => window.push_notification(crate::failure(trf("editorSaveCouldNotReloadFromDiskError", &[&error])), cx),
    };
  }

  /// Offer a separate destination for preserving the editor contents.
  fn save_conflict_copy(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    let Some(folder) = path.parent() else { return };
    let selected = cx.prompt_for_new_path(folder, path.file_name().and_then(|name| name.to_str()));
    self.save_dialog_task = Some(cx.spawn_in(window, async move |this, cx| {
      let selected = selected.await;
      let _ = this.update_in(cx, |this, window, cx| match selected {
        Ok(Ok(Some(destination))) if this.editor_saves.contains_key(&destination) => {
          window.push_notification(crate::failure(tr("editorSaveWaitForTheCurrentSaveTo")), cx);
        }
        Ok(Ok(Some(destination))) => match this.editor_for_path(&path, cx).update(cx, |editor, cx| editor.save_copy(&path, &destination, cx)) {
          Ok(true) => {
            this.open_file_as(destination.clone(), false, window, cx);
            crate::recent::record_file(&this.profile.id, &destination, cx);
            this.refresh_in_background(cx);
          }
          Ok(false) => {}
          Err(error) => window.push_notification(crate::failure(trf("editorSaveCouldNotSaveACopyError", &[&error])), cx),
        },
        Ok(Ok(None)) => {}
        Ok(Err(error)) => window.push_notification(crate::failure(trf("editorSaveCouldNotOpenTheSaveAs", &[&error])), cx),
        Err(_) => {}
      });
    }));
  }
}
