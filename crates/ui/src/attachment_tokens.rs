//! Keeps a message box and its attachments in step after every change of the box. Apart from the rest of the attachment views, so
//! that the allocations of this work, which runs on every keystroke, can be counted by a test.

use crate::attachment_marks::{drop_unmarked, marks, Kind, Mark};
use crate::project_marks;
use gpui_kit::component::input::{InlineToken, InputContent, TextareaState};
use gpui_kit::{App, Entity, SharedString, Window};
use std::{borrow::Cow, ops::Range, path::PathBuf};

/// Takes away the attachments whose mark was deleted from the box and renumbers the other marks, leaving the cursor where it is.
/// Called after every change of the box, before the tokens are made.
pub fn drop_deleted(input: &Entity<TextareaState>, attachments: &mut Vec<PathBuf>, marked: &mut Vec<PathBuf>, window: &mut Window, cx: &mut App) {
  // Nothing is attached to take away, so the text is not read at all.
  if attachments.is_empty() {
    marked.clear();
    return;
  }
  input.update(cx, |input, cx| {
    let Some(text) = drop_unmarked(&input.value(), attachments, marked) else { return };
    // Writing the same text again would only move the cursor and forget what can be undone.
    if text != input.value().as_ref() {
      // Renumbering never makes a mark longer, so the old place is still inside the text or at its end.
      let mut cursor = input.cursor().min(text.len());
      while !text.is_char_boundary(cursor) {
        cursor -= 1;
      }
      input.set_value(text, window, cx);
      input.set_selected_range(cursor..cursor, cx);
    }
    cx.notify();
  });
}

/// Turns the marks of the text that name an attachment or a project into tokens of the box. Called after every change of the box, as the tokens
/// follow from the text.
pub fn sync_tokens(input: &Entity<TextareaState>, attachments: &[PathBuf], cx: &mut App) {
  // Most notifications change no token, such as a move of the cursor, so that is found out without building any.
  if are_current(input.read(cx), attachments) {
    return;
  }
  input.update(cx, |input, cx| {
    let text = input.value();
    let content = content_of(&text, attachments);
    // Refused while a selection ends inside a new mark; the next change of the box tries again.
    let _ = input.set_tokens(content, cx);
  });
}

/// The marks of the text that name an attachment, each with what it names. A number typed by hand that names nothing, or something
/// else, stays plain text.
fn named<'a>(text: &'a str, attachments: &'a [PathBuf]) -> impl Iterator<Item = (Mark, &'a PathBuf)> {
  marks(text).filter_map(move |mark| {
    let path = attachments.get(mark.number - 1).filter(|path| Kind::drawn(path) == mark.kind)?;
    Some((mark, path))
  })
}

/// One token the text asks for: where it is, what it names and, for a project, the name it shows instead of its words.
struct Wanted<'a> {
  range: Range<usize>,
  id: Cow<'a, str>,
  project: Option<String>,
}

/// Every token the text asks for, in order. It is merged as it is read, without a list: this runs on every change of the box.
fn wanted<'a>(text: &'a str, attachments: &'a [PathBuf]) -> impl Iterator<Item = Wanted<'a>> {
  let mut attached = named(text, attachments).map(|(mark, path)| Wanted { range: mark.range, id: path.to_string_lossy(), project: None }).peekable();
  // A project needs no attachment: its mark carries the folder and shows only the name.
  let mut projects = project_marks::find(text)
    .map(|found| Wanted { range: found.range, id: Cow::Owned(found.path.display().to_string()), project: Some(found.name) })
    .peekable();
  std::iter::from_fn(move || match (attached.peek(), projects.peek()) {
    (Some(file), Some(project)) if project.range.start < file.range.start => projects.next(),
    (Some(_), _) => attached.next(),
    (None, _) => projects.next(),
  })
}

/// Whether the box has exactly the tokens its text asks for, so that this includes having none left to clear.
fn are_current(input: &TextareaState, attachments: &[PathBuf]) -> bool {
  let tokens = input.tokens();
  // Borrows the text where the box keeps it in one piece, which a message of ordinary length is.
  let text = Cow::<str>::from(input.text().slice(..));
  let mut spans = tokens.iter();
  wanted(&text, attachments).all(|wanted| {
    spans.next().is_some_and(|span| {
      let token = span.token();
      let words = &text[wanted.range.clone()];
      let labelled = match &wanted.project {
        Some(name) => token.label().strip_prefix('[').and_then(|label| label.strip_suffix(']')) == Some(name),
        None => token.label() == words,
      };
      span.range() == wanted.range && token.id().as_ref() == wanted.id && token.text() == words && labelled
    })
  }) && spans.next().is_none()
}

/// The text with the tokens of its marks.
fn content_of(text: &SharedString, attachments: &[PathBuf]) -> InputContent {
  // Where the marks are that the box cannot make a token of, such as one with a combining character right after it.
  let mut refused = Vec::new();
  // A refusal uses up the content, so it is built again without that mark. This spares a copy of it for every mark.
  'build: loop {
    let mut content = InputContent::new(text.clone());
    for Wanted { range, id, project } in wanted(text, attachments) {
      if refused.contains(&range.start) {
        continue;
      }
      let start = range.start;
      let mut token = InlineToken::new(id.into_owned(), text[range.clone()].to_string());
      if let Some(name) = project {
        token = token.with_label(format!("[{name}]"));
      }
      match content.with_token(range, token) {
        Ok(with) => content = with,
        Err(_) => {
          refused.push(start);
          continue 'build;
        }
      }
    }
    return content;
  }
}
