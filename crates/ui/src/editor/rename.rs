//! Renaming a symbol through the language server: the server's workspace edit is read, previewed on the current text of every file it
//! touches, and written only when the user applies it and no file changed in the meantime.

use super::*;
use crate::strings::{tr, trf};
use serde_json::json;
use std::collections::HashMap;
use ws_language::Preview;

impl EditorPanel {
  /// Asks the active file's language server for the declarations named like `query` anywhere in the project. Only files inside the
  /// trusted project folder are kept.
  pub(crate) fn request_workspace_symbols(&self, query: &str, cx: &App) -> Result<Task<Result<Vec<ws_language::WorkspaceSymbol>, String>>, String> {
    let path = self.active_file().ok_or(tr("Open a source file to search the project's symbols."))?.to_path_buf();
    let session = self.session_for(&path).ok_or(tr("Enable a language server for this project to search symbols."))?;
    let root = self.trusted_language_root.clone().ok_or(tr("Trust this project's language servers to search symbols."))?;
    let answer = session.request("workspace/symbol", json!({ "query": query }));
    Ok(cx.background_executor().spawn(async move {
      let reply = answer.await.map_err(|_| tr("The language server stopped or did not answer in time."))??;
      Ok(ws_language::parse_workspace_symbols(&reply, &root))
    }))
  }
}

/// A rename ready to preview: what each file would look like.
pub(crate) struct RenamePlan {
  pub previews: Vec<Preview>,
}

impl EditorPanel {
  /// Asks the symbol under the cursor's server to rename it. The answer is checked against the project folder and turned into a
  /// preview off the interface thread; nothing is changed yet.
  pub(crate) fn request_rename(&self, new_name: &str, cx: &App) -> Result<Task<Result<RenamePlan, String>>, String> {
    let path = self.active_file().ok_or(tr("Open a source file to rename a symbol."))?.to_path_buf();
    let file = self.files.get(&path).ok_or(tr("Open a text file to rename a symbol."))?;
    let session = self.session_for(&path).ok_or(tr("Enable a language server for this project to rename symbols."))?;
    let root = self.trusted_language_root.clone().ok_or(tr("Trust this project's language servers to rename symbols."))?;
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
    // The text of the open files is what the server was told about; the others are read from disk when the preview is made.
    let open: HashMap<PathBuf, String> = self.files.iter().map(|(path, file)| (path.clone(), file.state.read(cx).value().to_string())).collect();
    Ok(cx.background_executor().spawn(async move {
      let reply = answer.await.map_err(|_| tr("The language server stopped or did not answer in time."))??;
      if reply.is_null() {
        return Err(tr("The language server cannot rename here. Put the cursor on a symbol.").to_string());
      }
      let edits = ws_language::parse_workspace_edit(&reply, &root)?;
      let previews = ws_language::preview(&edits, |path| open.get(path).cloned().or_else(|| std::fs::read_to_string(path).ok()))?;
      Ok(RenamePlan { previews })
    }))
  }

  /// Writes a previewed rename. Every file must still have the text the preview was made from, or nothing is written: a rename
  /// that half-applies leaves a project that does not build. The files that are not open are written first, all or none; the open
  /// ones change only after that succeeded, so a failure on disk leaves every buffer as it was.
  pub(crate) fn apply_rename(&mut self, plan: &RenamePlan, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
    let current = |path: &Path| match self.files.get(path) {
      Some(file) => Some(file.state.read(cx).value().to_string()),
      None => std::fs::read_to_string(path).ok(),
    };
    if let Some(path) = ws_language::stale_file(&plan.previews, current) {
      return Err(trf("{} changed after the preview. Rename again.", &[&path.display()]));
    }
    let (open, closed): (Vec<&Preview>, Vec<&Preview>) = plan.previews.iter().partition(|preview| self.files.contains_key(&preview.path));
    // The step that can fail goes first. It restores what it already wrote when one file fails, and says which files it could not
    // restore, so no failure is hidden.
    ws_language::write_files(&closed, &ws_language::StdDisk)?;
    for preview in open {
      if let Some(file) = self.files.get(&preview.path) {
        // An open file is changed through the editor, so undo and dirty tracking work as for any edit.
        super::formatting::replace_document(&file.state.clone(), &preview.before, preview.after.clone(), window, cx);
      }
    }
    Ok(())
  }
}
