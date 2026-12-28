//! Prepares save requests and detects when a working file changed since it was opened.

use super::*;
use crate::strings::tr;

/// Reports whether a write succeeded or needs a disk-conflict decision.
pub(crate) enum SaveOutcome {
  Saved(FileVersion),
  Conflict(Option<FileVersion>),
}

/// Captures the text and expected disk version before a save leaves the interface thread.
pub(crate) struct SaveRequest {
  pub state: EntityId,
  pub text: SharedString,
  expected: Option<FileVersion>,
  endings: ws_storage::LineEndings,
  /// Where the version this save replaces is kept.
  history: Option<ws_storage::LocalHistory>,
}

impl SaveRequest {
  /// Write only if the observed disk version still matches the save request.
  pub fn write(&self, path: &Path) -> io::Result<SaveOutcome> {
    let current = FileVersion::read(path)?;
    if current != self.expected {
      return Ok(SaveOutcome::Conflict(current));
    }
    let text = self.endings.encode(&self.text);
    // History is a convenience: a save never fails because a copy could not be kept.
    if let Some(Err(error)) = self.history.as_ref().map(|history| history.record(path)) {
      ws_activity::error("history", || error.to_string());
    }
    if !ws_storage::write_if_current(path, text.as_bytes(), current.as_ref())? {
      return Ok(SaveOutcome::Conflict(FileVersion::read(path)?));
    }
    let version = match current {
      Some(version) => version.with_contents(text.as_bytes()),
      None => FileVersion::from_contents(path, text.as_bytes()),
    };
    Ok(SaveOutcome::Saved(version))
  }
}

impl EditorPanel {
  /// Snapshot a dirty editor buffer for a background write.
  pub(crate) fn prepare_save(
    &mut self,
    path: &Path,
    approval: Option<&Option<FileVersion>>,
    cx: &mut Context<Self>,
  ) -> io::Result<Option<SaveRequest>> {
    self.tabs.keep_open(path);
    cx.notify();
    let Some(file) = self.files.get(path) else { return Ok(None) };
    if self.replacement_files.contains(path) {
      return Err(io::Error::other(tr("saveWaitProject")));
    }
    Ok(Some(SaveRequest {
      state: file.state.entity_id(),
      text: file.state.read(cx).value(),
      expected: approval.unwrap_or(&file.disk).clone(),
      endings: self.editor_preferences(path).line_endings,
      history: self.history.clone(),
    }))
  }

  /// Apply the result while accounting for edits made after the request started.
  pub(crate) fn finish_save(&mut self, path: &Path, request: SaveRequest, version: FileVersion, cx: &mut Context<Self>) {
    let Some(file) = self.files.get_mut(path).filter(|file| file.state.entity_id() == request.state) else { return };
    file.disk = Some(version);
    file.crlf = request.endings.crlf(request.text.contains("\r\n"));
    file.dirty = file.state.read(cx).value() != request.text;
    self.remove_recovery_for(path, cx);
    cx.notify();
  }

  /// The history that saving adds to, for the Local History dialog.
  pub(crate) fn local_history(&self) -> Option<ws_storage::LocalHistory> {
    self.history.clone()
  }

  /// Put an earlier version into the open buffer. It is an edit like any other: nothing reaches the disk until a save.
  pub(crate) fn restore_text(&mut self, path: &Path, text: String, window: &mut Window, cx: &mut Context<Self>) -> bool {
    if self.read_only || self.replacement_files.contains(path) {
      return false;
    }
    let Some(file) = self.files.get(path) else { return false };
    file.state.update(cx, |state, cx| state.replace_all(text, window, cx));
    true
  }

  /// The text of an editor of this group that has unsaved changes to the file at `target`, however it was opened.
  pub(crate) fn unsaved_text(&self, target: &Path, cx: &App) -> Option<String> {
    // Only changed buffers are resolved, so that asking stays cheap with many files open.
    let changed = self.files.iter().filter(|(_, file)| file.dirty);
    let mut at_target = changed.filter(|(path, _)| path.canonicalize().map_or(path.as_path() == target, |path| path == target));
    at_target.next().map(|(_, file)| file.state.read(cx).value().to_string())
  }

  /// Return the text currently owned by the editor for the requested path.
  pub(crate) fn buffer_text(&self, path: &Path, cx: &App) -> Option<String> {
    self.files.get(path).map(|file| file.state.read(cx).value().to_string())
  }

  /// Replace a conflicted buffer with the reviewed contents from disk.
  pub(crate) fn reload_from_disk(
    &mut self,
    path: &Path,
    version: Option<&FileVersion>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> io::Result<bool> {
    if self.replacement_files.contains(path) {
      return Err(io::Error::other(tr("saveWaitProject")));
    }
    if let Some(version) = version {
      let (text, current) = read_editor_text(path)?;
      if &current != version {
        return Ok(false);
      }
      self.install_text(path, text, Some(current), window, cx);
      if let Some(file) = self.files.get_mut(path) {
        file.painted = true;
      }
    } else {
      if FileVersion::read(path)?.is_some() {
        return Ok(false);
      }
      self.forget(path, cx);
    }
    self.remove_recovery_for(path, cx);
    cx.notify();
    Ok(true)
  }

  /// Write the current text to a separate destination.
  pub(crate) fn save_copy(&mut self, path: &Path, destination: &Path, cx: &mut Context<Self>) -> io::Result<bool> {
    let Some(text) = self.buffer_text(path, cx) else { return Ok(false) };
    if destination != path && self.is_dirty(destination) {
      return Err(io::Error::new(io::ErrorKind::AlreadyExists, tr("saveAnotherEditor")));
    }
    if self.replacement_files.contains(path) || self.replacement_files.contains(destination) {
      return Err(io::Error::other(tr("saveWaitProject")));
    }
    let text = self.editor_preferences(destination).line_endings.encode(&text);
    ws_storage::write_new(destination, text.as_bytes())?;
    self.forget(path, cx);
    self.remove_recovery_for(path, cx);
    Ok(true)
  }
}
