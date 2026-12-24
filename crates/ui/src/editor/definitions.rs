//! Connects the editor’s definition, completion and hover providers to the approved language server.

use super::*;
use crate::strings::tr;
use anyhow::Result;
use gpui_kit::base::input::{CodeActionProvider, CompletionProvider, DefinitionProvider, HoverProvider, Position, RopeExt as _};
use lsp_types::{
  CodeAction, CodeActionOrCommand, CompletionContext, CompletionResponse, CompletionTextEdit, DocumentChanges, Hover, HoverContents, LocationLink,
  MarkupContent, MarkupKind, OneOf, Range, TextEdit, Uri,
};
use serde_json::{json, Value};
use std::str::FromStr as _;
use ws_language::Location;

/// Minimum time a hover request stays pending, in addition to the editor's pointer debounce.
const HOVER_PRESENTATION_DELAY: Duration = Duration::from_millis(500);

/// The pending locations returned by a language server reference request.
pub(crate) type ReferenceRequest = Task<std::result::Result<Vec<Location>, String>>;

/// A place the editor should show, sent when a definition lies in another file.
pub(crate) struct OpenLocation {
  pub path: PathBuf,
  pub start: Position,
  pub end: Position,
}

impl EventEmitter<OpenLocation> for EditorPanel {}

/// Sent once, when ⌘-click or hover asks for a language server that is not there: the project is not approved yet, or has no server.
pub(crate) enum LanguageHint {
  /// The user has not approved language servers for this project.
  NotApproved,
  /// The project is approved, but no server was found for the file's language.
  NoServer,
}

impl EventEmitter<LanguageHint> for EditorPanel {}

/// Asks the language server of the file's project where a name is defined.
struct LanguageProvider {
  pub panel: WeakEntity<EditorPanel>,
  pub path: PathBuf,
}

impl LanguageProvider {
  /// Tells the user, once, why there is no definition to go to.
  fn hint(&self, window: &mut Window, cx: &mut App) {
    let panel = self.panel.clone();
    let path = self.path.clone();
    window.defer(cx, move |_, cx| {
      let _ = panel.update(cx, |panel, cx| {
        if panel.language_hint_given {
          return;
        }
        let hint = if panel.trusted_root().is_none() {
          LanguageHint::NotApproved
        } else if matches!(panel.servers.get(&path), Some(None)) {
          LanguageHint::NoServer
        } else {
          // The server is starting or the file is not synced yet: nothing to say.
          return;
        };
        panel.language_hint_given = true;
        cx.emit(hint);
      });
    });
  }

  /// Capture the current editor and server document state for a language request.
  fn query(
    &self,
    method: &str,
    text: &Rope,
    offset: usize,
    context: Option<Value>,
    cx: &App,
  ) -> Option<futures::channel::oneshot::Receiver<std::result::Result<Value, String>>> {
    let session = self.panel.read_with(cx, |panel, _| panel.session_for(&self.path)).ok().flatten()?;
    session.sync(&self.path, &text.to_string());
    let position = wire_position(text, offset);
    let mut params = json!({ "textDocument": { "uri": ws_language::file_uri(&self.path) }, "position": position });
    if let Some(context) = context {
      params["context"] = context;
    }
    Some(session.request(method, params))
  }
}

impl DefinitionProvider for LanguageProvider {
  /// Ask the language server for definitions at the current position.
  fn definitions(&self, text: &Rope, offset: usize, window: &mut Window, cx: &mut App) -> Task<Result<Vec<LocationLink>>> {
    let Some(answer) = self.query("textDocument/definition", text, offset, None, cx) else {
      self.hint(window, cx);
      return Task::ready(Ok(Vec::new()));
    };
    let text = text.clone();
    let path = self.path.clone();
    cx.background_executor().spawn(async move {
      let results = ws_language::parse_locations(&answer.await.ok().and_then(std::result::Result::ok).unwrap_or_default());
      Ok(
        results
          .iter()
          .filter_map(|result| {
            let mut link = link(result)?;
            link.origin_selection_range = link.origin_selection_range.map(|range| editor_range(&text, range));
            if result.path == path {
              link.target_selection_range = editor_range(&text, link.target_selection_range);
              link.target_range = link.target_selection_range;
            }
            Some(link)
          })
          .collect(),
      )
    })
  }
}

impl CompletionProvider for LanguageProvider {
  /// Collect completion items for the server document at the current cursor.
  fn completions(
    &self,
    text: &Rope,
    offset: usize,
    mut trigger: CompletionContext,
    _: &mut Window,
    cx: &mut App,
  ) -> Task<Result<CompletionResponse>> {
    // Kit passes the typed query as the trigger. The server expects an invoked request for ordinary typing.
    if !matches!(trigger.trigger_character.as_deref(), Some("." | "<")) {
      trigger.trigger_kind = lsp_types::CompletionTriggerKind::INVOKED;
      trigger.trigger_character = None;
    }
    let Some(answer) = self.query("textDocument/completion", text, offset, serde_json::to_value(trigger).ok(), cx) else {
      return Task::ready(Ok(CompletionResponse::Array(Vec::new())));
    };
    let text = text.clone();
    cx.background_executor().spawn(async move {
      let reply: Value = answer.await.ok().and_then(std::result::Result::ok).unwrap_or_default();
      let mut completions = serde_json::from_value(reply).unwrap_or_else(|_| CompletionResponse::Array(Vec::new()));
      let items = match &mut completions {
        CompletionResponse::Array(items) => items,
        CompletionResponse::List(list) => &mut list.items,
      };
      // The Kit applies one plain-text edit per completion. Avoid presenting an item whose other edits would be lost.
      items.retain(|item| {
        item.additional_text_edits.as_ref().is_none_or(Vec::is_empty)
          && item.insert_text_format != Some(lsp_types::InsertTextFormat::SNIPPET)
          && item.command.is_none()
      });
      let prefix_bytes: usize = text
        .chars_at(offset)
        .reversed()
        .take_while(|character| character.is_alphanumeric() || matches!(character, '_' | '$'))
        .map(char::len_utf8)
        .sum();
      let fallback = Range::new(text.offset_to_position(offset - prefix_bytes), text.offset_to_position(offset));
      for item in items {
        if let Some(edit) = &mut item.text_edit {
          match edit {
            CompletionTextEdit::Edit(edit) => edit.range = editor_range(&text, edit.range),
            CompletionTextEdit::InsertAndReplace(edit) => {
              edit.insert = editor_range(&text, edit.insert);
              edit.replace = editor_range(&text, edit.replace);
            }
          }
        } else if let Some(new_text) = item.insert_text.take() {
          item.text_edit = Some(CompletionTextEdit::Edit(lsp_types::TextEdit { range: fallback, new_text }));
        }
      }
      Ok(completions)
    })
  }

  /// Decide which typed input should trigger a completion request.
  fn is_completion_trigger(&self, _: usize, new_text: &str, cx: &mut App) -> bool {
    new_text
      .chars()
      .next()
      .is_some_and(|character| new_text.chars().count() == 1 && (character.is_alphanumeric() || matches!(character, '.' | '_' | '$' | '<' | ' ')))
      && self.panel.read_with(cx, |panel, _| panel.session_for(&self.path).is_some()).unwrap_or(false)
  }
}

impl HoverProvider for LanguageProvider {
  /// Request language-server information for the text under the pointer.
  fn hover(&self, text: &Rope, offset: usize, _: &mut Window, cx: &mut App) -> Task<Result<Option<Hover>>> {
    let Some(answer) = self.query("textDocument/hover", text, offset, None, cx) else { return Task::ready(Ok(None)) };
    let text = text.clone();
    let executor = cx.background_executor();
    let delay = executor.timer(HOVER_PRESENTATION_DELAY);
    executor.spawn(async move {
      // Let the server answer during the delay. The editor can cancel the task when the pointer moves away.
      delay.await;
      let mut hover: Option<Hover> = serde_json::from_value(answer.await.ok().and_then(std::result::Result::ok).unwrap_or_default()).ok().flatten();
      if let Some(hover) = &mut hover {
        hover.range = hover.range.map(|range| editor_range(&text, range));
        // Let the Kit's paragraph spacing separate the signature and documentation.
        if let HoverContents::Markup(MarkupContent { kind: MarkupKind::Markdown, value }) = &mut hover.contents {
          *value = format_hover_signature(value);
        }
      }
      Ok(hover)
    })
  }
}

/// Remove the divider immediately after a leading signature to keep short hovers compact.
fn format_hover_signature(markdown: &str) -> String {
  let source = markdown.trim_start_matches(['\r', '\n']);
  let Some((opening, body)) = source.split_once('\n') else { return markdown.to_owned() };
  let marker = opening.chars().next().filter(|character| matches!(character, '`' | '~'));
  let Some(marker) = marker else { return markdown.to_owned() };
  let fence_len = opening.bytes().take_while(|byte| *byte == marker as u8).count();
  if fence_len < 3 || opening[fence_len..].trim().is_empty() || opening[fence_len..].contains(marker) {
    return markdown.to_owned();
  }

  // A matching or longer fence closes the signature. Shorter fences can be part of its code.
  let mut signature_end = opening.len() + 1;
  for line in body.split_inclusive('\n') {
    signature_end += line.len();
    let candidate = line.trim_end().trim_start_matches(' ');
    if line.len() - line.trim_start_matches(' ').len() < 4 && candidate.len() >= fence_len && candidate.chars().all(|character| character == marker) {
      // Strip only the section divider before the documentation; any rules within the prose stay intact.
      let documentation = source[signature_end..].trim_start_matches(['\r', '\n']);
      let Some((divider, documentation)) = documentation.split_once('\n') else { return markdown.to_owned() };
      if divider.starts_with(['\t']) || divider.starts_with("    ") || !matches!(divider.trim(), "---" | "***" | "___") {
        return markdown.to_owned();
      }
      let signature = source[..signature_end].trim_end_matches(['\r', '\n']);
      let documentation = documentation.trim_start_matches(['\r', '\n']);
      return format!("{signature}\n\n{documentation}");
    }
  }
  markdown.to_owned()
}

impl CodeActionProvider for LanguageProvider {
  fn id(&self) -> SharedString {
    "project-language-server".into()
  }

  /// Request the fixes offered for the selected document range.
  fn code_actions(&self, state: Entity<EditorState>, range: std::ops::Range<usize>, _: &mut Window, cx: &mut App) -> Task<Result<Vec<CodeAction>>> {
    let Some(session) = self.panel.read_with(cx, |panel, _| panel.session_for(&self.path)).ok().flatten() else {
      return Task::ready(Ok(Vec::new()));
    };
    let editor = state.read(cx);
    let source = editor.value();
    let text = editor.text();
    let mut selection = Range::new(wire_position(text, range.start), wire_position(text, range.end));
    let diagnostics = self
      .panel
      .read_with(cx, |panel, _| {
        panel
          .problems
          .get(&self.path)
          .into_iter()
          .flatten()
          .filter_map(|problem| {
            let start = text.position_to_offset(&Position::new(problem.line, problem.column));
            let end = text.position_to_offset(&Position::new(problem.end_line, problem.end_column));
            if start > range.end || end < range.start {
              return None;
            }
            let range = Range::new(wire_position(text, start), wire_position(text, end));
            if selection.start == selection.end {
              selection = range;
            }
            let code = problem.code.as_ref().map(|code| code.parse::<i32>().map_or_else(|_| json!(code), |code| json!(code)));
            Some(json!({
              "range": range, "code": code, "message": problem.message, "source": problem.source,
              "severity": if problem.severity == ws_language::Severity::Error { 1 } else { 2 },
            }))
          })
          .collect::<Vec<_>>()
      })
      .unwrap_or_default();
    session.sync(&self.path, &source);
    let uri = ws_language::file_uri(&self.path);
    let answer = session.request(
      "textDocument/codeAction",
      json!({
        "textDocument": { "uri": uri }, "range": selection,
        "context": { "diagnostics": diagnostics }
      }),
    );
    cx.background_executor().spawn(async move {
      let mut actions = Vec::new();
      let response: Vec<CodeActionOrCommand> =
        serde_json::from_value(answer.await.ok().and_then(std::result::Result::ok).unwrap_or_default()).unwrap_or_default();
      for item in response {
        let CodeActionOrCommand::CodeAction(mut action) = item else { continue };
        // Offer fixes and refactors that can be applied as an atomic edit to the current document.
        if action.disabled.is_none() && action.command.is_none() && action_edits(&action, &uri).is_some() {
          action.data = Some(json!(text_hash(&source)));
          actions.push(action);
        }
      }
      Ok(actions)
    })
  }

  /// Apply a selected fix only if its document state still matches the request.
  fn perform_code_action(&self, state: Entity<EditorState>, action: CodeAction, _: bool, window: &mut Window, cx: &mut App) -> Task<Result<()>> {
    // The completion menu invokes this while its editor entity is already being updated.
    let panel = self.panel.clone();
    let path = self.path.clone();
    window.defer(cx, move |window, cx| {
      let source = state.read(cx).value();
      let current = panel
        .read_with(cx, |panel, _| {
          panel.session_for(&path).is_some()
            && panel.files.get(&path).is_some_and(|file| file.state == state)
            && !panel.replacement_files.contains(&path)
        })
        .unwrap_or(false);
      let result = if current && action.data.as_ref().and_then(Value::as_u64) == Some(text_hash(&source)) {
        match action_edits(&action, &ws_language::file_uri(&path)) {
          Some(edits) => ws_language::apply_text_edits(&source, &edits),
          None => Err(tr("This quick fix requires changes outside the current file.").into()),
        }
      } else {
        Err(tr("The document or language session changed. Open Quick Fix again.").into())
      };
      match result {
        Ok(replacement) => super::formatting::replace_document(&state, &source, replacement, window, cx),
        Err(message) => window.push_notification(crate::failure(message), cx),
      }
    });
    Task::ready(Ok(()))
  }
}

/// Extract the text edits that can be applied to the current document.
fn action_edits(action: &CodeAction, target: &str) -> Option<Vec<TextEdit>> {
  let edit = action.edit.as_ref()?;
  match (&edit.changes, &edit.document_changes) {
    (Some(files), None) if files.len() == 1 => {
      let (uri, changes) = files.iter().next()?;
      (uri.as_str() == target && !changes.is_empty()).then(|| changes.clone())
    }
    (None, Some(DocumentChanges::Edits(files))) if files.len() == 1 && files[0].text_document.uri.as_str() == target => files[0]
      .edits
      .iter()
      .map(|edit| match edit {
        OneOf::Left(edit) => Some(edit.clone()),
        OneOf::Right(_) => None,
      })
      .collect(),
    _ => None,
  }
}

/// Fingerprint request text so stale language responses can be detected.
fn text_hash(text: &str) -> u64 {
  std::hash::BuildHasher::hash_one(&std::hash::BuildHasherDefault::<std::hash::DefaultHasher>::default(), text)
}

/// Convert an editor position into the language server's coordinate representation.
pub(super) fn wire_position(text: &Rope, offset: usize) -> Position {
  let point = text.offset_to_point(offset);
  Position::new(point.row as u32, text.slice_line(point.row).byte_to_utf16_idx(point.column) as u32)
}

/// Convert a language-server position to an editor position.
pub(super) fn editor_position(text: &Rope, position: Position) -> Position {
  let row = (position.line as usize).min(text.lines_len().saturating_sub(1));
  let line = text.slice_line(row);
  let byte = line.utf16_to_byte_idx((position.character as usize).min(line.byte_to_utf16_idx(line.len())));
  Position::new(row as u32, line.byte_to_char_idx(byte) as u32)
}

/// Convert a language-server range to the bounds used by the editor.
fn editor_range(text: &Rope, range: Range) -> Range {
  Range::new(editor_position(text, range.start), editor_position(text, range.end))
}

/// Convert a plain LSP location into the link shape consumed by the editor.
fn link(location: &Location) -> Option<LocationLink> {
  let range = |start: (u32, u32), end: (u32, u32)| Range {
    start: Position { line: start.0, character: start.1 },
    end: Position { line: end.0, character: end.1 },
  };
  let target = range((location.line, location.column), (location.end_line, location.end_column));
  Some(LocationLink {
    origin_selection_range: location.origin.map(|(line, column, end_line, end_column)| range((line, column), (end_line, end_column))),
    target_uri: Uri::from_str(&ws_language::file_uri(&location.path)).ok()?,
    target_range: target,
    target_selection_range: target,
  })
}

impl EditorPanel {
  /// Makes ⌘-click work in the editor of `path`: the provider asks the language server, and a definition in another file is
  /// sent out as `OpenLocation` for the workspace to open (the same file is handled by the editor itself).
  pub(super) fn enable_language_features(&self, path: &Path, state: &Entity<EditorState>, cx: &mut Context<Self>) {
    if self.read_only || ws_language::language_id(path).is_none() {
      return;
    }
    let panel = cx.weak_entity();
    let owner = path.to_path_buf();
    state.update(cx, |state, cx| {
      let lsp = state.lsp_mut();
      let provider = Rc::new(LanguageProvider { panel: panel.clone(), path: owner.clone() });
      lsp.definition_provider = Some(provider.clone());
      lsp.completion_provider = Some(provider.clone());
      lsp.hover_provider = Some(provider.clone());
      lsp.code_action_providers.push(provider);
      lsp.show_document = Some(Rc::new(move |params, window, cx| {
        let Some(target) = ws_language::file_path(params.uri.as_str()).filter(|target| *target != owner) else { return false };
        let selection = params.selection.unwrap_or_default();
        let panel = panel.clone();
        // The editor is being updated right now: the rest waits until it is done.
        window.defer(cx, move |_, cx| {
          let _ = panel.update(cx, |_, cx| cx.emit(OpenLocation { path: target, start: selection.start, end: selection.end }));
        });
        true
      }));
      state.refresh(cx);
    });
  }

  /// Allows a file over the usual size limit to open, because a definition led there.
  pub fn allow_large(&mut self, path: &Path) {
    self.large_ok.insert(path.to_path_buf());
  }

  /// Selects a range of a file's text and shows it.
  pub fn reveal_range(&mut self, path: &Path, start: Position, end: Position, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(file) = self.files.get(path) {
      file.state.update(cx, |state, cx| {
        let (start, end) = (editor_position(state.text(), start), editor_position(state.text(), end));
        let (from, to) = (state.text().position_to_offset(&start), state.text().position_to_offset(&end));
        state.set_cursor_position(start, window, cx);
        state.set_selected_range(from..to, cx);
      });
    }
  }
}

impl EditorPanel {
  /// Ask the current symbol's language server for references and preserve the source path for the owner.
  pub(crate) fn request_references(&self, cx: &App) -> std::result::Result<(PathBuf, ReferenceRequest), String> {
    let path = self.active_file().ok_or(tr("Open a source file to find references."))?;
    let file = self.files.get(path).ok_or(tr("Open a text file to find references."))?;
    let session = self.session_for(path).ok_or(tr("Enable a language server for this project to find references."))?;
    let state = file.state.read(cx);
    session.sync(path, &state.value());
    let answer = session.request(
      "textDocument/references",
      json!({
        "textDocument": { "uri": ws_language::file_uri(path) },
        "position": wire_position(state.text(), state.cursor()),
        "context": { "includeDeclaration": true },
      }),
    );
    let task = cx.background_executor().spawn(async move {
      let response = answer.await.map_err(|_| tr("The language server stopped or did not answer."))??;
      let mut locations = ws_language::parse_locations(&response);
      locations.sort_by(|a, b| (&a.path, a.line, a.column).cmp(&(&b.path, b.line, b.column)));
      locations.dedup_by(|a, b| a.path == b.path && a.line == b.line && a.column == b.column);
      Ok(locations)
    });
    Ok((path.to_path_buf(), task))
  }
}
