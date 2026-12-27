//! Keeps a message box and its attachments in step after every change of the box. Apart from the rest of the attachment views, so
//! that the allocations of this work, which runs on every keystroke, can be counted by a test.

use crate::attachment_marks::{drop_unmarked, marks, Kind, Mark};
use gpui_kit::component::input::{InlineToken, InputContent, TextareaState};
use gpui_kit::{App, Entity, SharedString, Window};
use std::{borrow::Cow, path::PathBuf};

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

/// Turns the marks of the text that name an attachment into tokens of the box. Called after every change of the box, as the tokens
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

/// Whether the box has exactly the tokens its text asks for, so that this includes having none left to clear.
fn are_current(input: &TextareaState, attachments: &[PathBuf]) -> bool {
  let tokens = input.tokens();
  // Without attachments there is no mark to look for.
  if attachments.is_empty() {
    return tokens.is_empty();
  }
  // Borrows the text where the box keeps it in one piece, which a message of ordinary length is.
  let text = Cow::<str>::from(input.text().slice(..));
  let mut spans = tokens.iter();
  named(&text, attachments).all(|(mark, path)| {
    spans.next().is_some_and(|span| {
      let token = span.token();
      let words = &text[mark.range.clone()];
      span.range() == mark.range && path.to_str() == Some(token.id().as_ref()) && token.text() == words && token.label() == words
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
    for (mark, path) in named(text, attachments) {
      if refused.contains(&mark.range.start) {
        continue;
      }
      let start = mark.range.start;
      let token = InlineToken::new(path.display().to_string(), text[mark.range.clone()].to_string());
      match content.with_token(mark.range, token) {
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
