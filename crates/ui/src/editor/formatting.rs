//! Requests whole-document formatting and applies the resulting text through the editor state.

use super::*;
use crate::strings::tr;
use gpui_kit::base::input::RopeExt as _;
use lsp_types::TextEdit;
use serde_json::json;

/// Pairs the server's formatting answer with the document identity used to request it.
pub(crate) struct FormatResult {
  state: EntityId,
  source: SharedString,
  formatted: String,
  /// The language session that answered; `None` when a formatter program did.
  session: Option<Arc<ws_language::Session>>,
}

impl EditorPanel {
  /// Request formatting for the current document. The project's own formatter (Biome or Prettier) goes first, then the language
  /// session, then the defaults (`rustfmt`, `gofmt`, Biome through Bun). A selection can only be formatted by the session.
  pub(crate) fn request_format(&self, path: &Path, selection_only: bool, cx: &App) -> Result<Task<Result<FormatResult, String>>, String> {
    let file = self.files.get(path).ok_or(tr("Open a text file to format it."))?;
    let session =
      self.session_for(path).filter(|session| if selection_only { session.supports_range_formatting() } else { session.supports_formatting() });
    let program = if selection_only { None } else { ws_language::find_formatter(path, self.trusted_language_root.as_deref()) };
    // A formatter the project configured beats the language server's; the other programs only stand in for a missing session.
    let program = program.filter(|program| program.project || session.is_none());
    if let Some(program) = program {
      let (source, state) = (file.state.read(cx).value(), file.state.entity_id());
      return Ok(cx.background_executor().spawn(async move {
        let formatted = program.format(&source)?;
        Ok(FormatResult { state, source, formatted, session: None })
      }));
    }
    let session = session.ok_or(if selection_only {
      tr("No formatter is available. Enable a project language server that supports range formatting.")
    } else {
      tr("No formatter is available for this file. Install rustfmt or gofmt, or Bun for JavaScript and TypeScript, or enable a language server that formats.")
    })?;
    let editor = file.state.read(cx);
    let source = editor.value();
    let state = file.state.entity_id();
    let preferences = file.indentation.apply(self.editor_preferences(path));
    session.sync(path, &source);
    let mut params = json!({
      "textDocument": { "uri": ws_language::file_uri(path) },
      "options": { "tabSize": preferences.tab_size, "insertSpaces": !preferences.hard_tabs }
    });
    // Use the same UTF-16 range conversion as completion and Quick Fix.
    let method = if selection_only {
      let range = editor.selected_range();
      if range.is_empty() {
        return Err(tr("Select the code to format first.").into());
      }
      let start = super::definitions::wire_position(editor.text(), range.start);
      let end = super::definitions::wire_position(editor.text(), range.end);
      params["range"] = json!({ "start": start, "end": end });
      "textDocument/rangeFormatting"
    } else {
      "textDocument/formatting"
    };
    let reply = session.request(method, params);
    Ok(cx.background_executor().spawn(async move {
      let result = reply.await.map_err(|_| tr("The formatter stopped or did not answer in time."))??;
      let edits: Option<Vec<TextEdit>> = serde_json::from_value(result).map_err(|error| error.to_string())?;
      let formatted = ws_language::apply_text_edits(&source, edits.as_deref().unwrap_or_default())?;
      Ok(FormatResult { state, source, formatted, session: Some(session) })
    }))
  }

  /// Check the original buffer before applying the returned formatter edits.
  pub(crate) fn apply_format(&mut self, path: &Path, result: FormatResult, window: &mut Window, cx: &mut Context<Self>) -> bool {
    let Some(file) = self.files.get(path).filter(|file| file.state.entity_id() == result.state && !self.replacement_files.contains(path)) else {
      return false;
    };
    // A session's answer is void once the session was replaced; a program's answer only needs the same text.
    let session_changed =
      result.session.as_ref().is_some_and(|answered| !self.session_for(path).is_some_and(|session| Arc::ptr_eq(&session, answered)));
    if file.state.read(cx).value() != result.source || session_changed {
      return false;
    }
    replace_document(&file.state, &result.source, result.formatted, window, cx);
    true
  }
}

/// Replace the buffer through the editor so its normal edit tracking still runs.
pub(super) fn replace_document(state: &Entity<EditorState>, source: &str, replacement: String, window: &mut Window, cx: &mut App) {
  if replacement == source {
    return;
  }
  state.update(cx, |state, cx| {
    let mut cursor = state.cursor_position();
    state.replace_all(replacement, window, cx);
    cursor.line = cursor.line.min(state.text().lines_len().saturating_sub(1) as u32);
    state.set_cursor_position(cursor, window, cx);
  });
}
