//! Renaming a symbol through the language server: the server's workspace edit is read, previewed on the current text of every file it
//! touches, and written only when the user applies it and no file changed in the meantime.

use super::*;
use crate::strings::tr;
use gpui_kit::base::input::Rope;
use serde_json::json;
use std::collections::HashMap;
use ws_language::Preview;

impl EditorPanel {
  /// Asks the active file's language server for the declarations named like `query` anywhere in the project. Only files inside the
  /// trusted project folder are kept.
  pub(crate) fn request_workspace_symbols(&self, query: &str, cx: &App) -> Result<Task<Result<Vec<ws_language::WorkspaceSymbol>, String>>, String> {
    let path = self.active_file().ok_or(tr("renameOpenSourceFile"))?.to_path_buf();
    let session = self.session_for(&path).ok_or(tr("renameEnableLanguage"))?;
    let root = self.trusted_language_root.clone().ok_or(tr("renameTrustProjects"))?;
    let answer = session.request("workspace/symbol", json!({ "query": query }));
    Ok(cx.background_executor().spawn(async move {
      let reply = answer.await.map_err(|_| tr("renameLanguageServer"))??;
      Ok(ws_language::parse_workspace_symbols(&reply, &root))
    }))
  }
}

impl EditorPanel {
  /// The first of these files, by their real paths, that has unsaved changes here, however it was opened.
  pub(crate) fn unsaved_among(&self, targets: &[PathBuf]) -> Option<PathBuf> {
    // Only changed buffers are resolved, so that asking stays cheap with many files open.
    self.files.iter().filter(|(_, file)| file.dirty).find_map(|(path, _)| {
      let real = path.canonicalize().unwrap_or_else(|_| path.clone());
      targets.contains(&real).then_some(real)
    })
  }

  /// Whether a changed buffer is of a file below `folder`, which is given resolved.
  pub(crate) fn unsaved_within(&self, folder: &std::path::Path) -> bool {
    self.files.iter().filter(|(_, file)| file.dirty).any(|(path, _)| path.canonicalize().unwrap_or_else(|_| path.clone()).starts_with(folder))
  }
}

/// A rename ready to preview: what each file would look like.
pub(crate) struct RenamePlan {
  pub previews: Vec<Preview>,
}

/// The open buffers as they were when a rename was asked for. A rope shares its pieces, so taking one copies no text.
pub(crate) type BufferSnapshots = HashMap<PathBuf, Rope>;

/// Whether a buffer still holds exactly `text`, compared piece by piece so that no copy of the buffer is made.
fn holds(buffer: &Rope, text: &str) -> bool {
  let mut rest = text.as_bytes();
  buffer.len() == text.len()
    && Rope::chunks(buffer).all(|chunk| {
      let same = rest.starts_with(chunk.as_bytes());
      rest = &rest[chunk.len().min(rest.len())..];
      same
    })
}

impl EditorPanel {
  /// The open buffers of this group, for a rename to preview against.
  pub(crate) fn buffer_snapshots(&self, cx: &App) -> Vec<(PathBuf, Rope)> {
    self.files.iter().map(|(path, file)| (path.clone(), file.state.read(cx).text().clone())).collect()
  }

  /// Whether the buffer of `path` still has `text`; `None` when this group has no buffer for it.
  pub(crate) fn buffer_holds(&self, path: &Path, text: &str, cx: &App) -> Option<bool> {
    self.files.get(path).map(|file| holds(file.state.read(cx).text(), text))
  }

  /// Asks the symbol under the cursor's server to rename it. The answer is checked against the project folder and turned into a
  /// preview off the interface thread; nothing is changed yet. `open` is what every editor group has open: only the files the
  /// server names are turned into strings.
  pub(crate) fn request_rename(&self, new_name: &str, open: BufferSnapshots, cx: &App) -> Result<Task<Result<RenamePlan, String>>, String> {
    let path = self.active_file().ok_or(tr("renameOpenSourceFileRename"))?.to_path_buf();
    let file = self.files.get(&path).ok_or(tr("renameOpenTextFile"))?;
    let session = self.session_for(&path).ok_or(tr("renameEnableLanguageServer"))?;
    let root = self.trusted_language_root.clone().ok_or(tr("renameTrustProjectsLanguage"))?;
    let state = file.state.read(cx);
    session.sync(&path, &state.value());
    let answer = session.request(
      "textDocument/rename",
      json!({
        "textDocument": { "uri": ws_language::file_uri(&path) },
        "position": super::definitions::wire_position(state.text(), state.cursor()),
        "newName": new_name,
      }),
    );
    Ok(cx.background_executor().spawn(async move {
      let reply = answer.await.map_err(|_| tr("renameLanguageServer"))??;
      if reply.is_null() {
        return Err(tr("renameLanguageServerFailed").to_string());
      }
      let edits = ws_language::parse_workspace_edit(&reply, &root)?;
      // The text of the open files is what the server was told about; the others are read from disk.
      let previews = ws_language::preview(&edits, |path| open.get(path).map(Rope::to_string).or_else(|| std::fs::read_to_string(path).ok()))?;
      Ok(RenamePlan { previews })
    }))
  }

  /// Puts the renamed text of one file into its buffer, as an edit like any other so that undo and dirty tracking work.
  pub(crate) fn install_rename(&mut self, preview: &Preview, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(file) = self.files.get(&preview.path) {
      super::formatting::replace_document(&file.state.clone(), &preview.before, preview.after.clone(), window, cx);
    }
  }
}
