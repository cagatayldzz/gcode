//! Plans edits to logical lines without copying unaffected parts of the editor buffer.

use gpui_kit::base::input::{Rope, RopeExt as _};
use std::ops::Range;

/// The direction relative to the selected block.
#[derive(Clone, Copy)]
pub(crate) enum Direction {
  Up,
  Down,
}

/// An editing action to perform on the touched lines.
#[derive(Clone, Copy)]
pub(crate) enum Operation {
  Move(Direction),
  Duplicate(Direction),
  Delete,
}

/// One contiguous replacement and the selection after applying it.
pub(crate) struct Edit {
  pub range: Range<usize>,
  pub text: String,
  pub selection: Range<usize>,
}

/// Return the end of the line content before its LF or CRLF separator.
fn content_end(text: &Rope, row: usize) -> usize {
  let end = text.line_end_offset(row);
  end - usize::from(text.slice_line(row).chars().last() == Some('\r') && row + 1 < text.lines_len())
}

/// Translate the original byte selection to the relocated block, including its new line ending when selected.
fn relocated(selection: Range<usize>, block: &Range<usize>, start: usize, ending_len: usize) -> Range<usize> {
  let end = if selection.end > block.end { block.len() + ending_len } else { selection.end - block.start };
  start + selection.start - block.start..start + end
}

/// Build one edit for the active caret or selection, preserving logical lines and file terminators.
pub(crate) fn edit(text: &Rope, selection: Range<usize>, operation: Operation, crlf: bool) -> Option<Edit> {
  let first = text.offset_to_point(selection.start).row;
  let end = text.offset_to_point(selection.end);
  // A selection ending at column zero touches only the lines before that endpoint.
  let last = end.row - usize::from(!selection.is_empty() && end.column == 0);
  let block = text.line_start_offset(first)..content_end(text, last);
  let next = text.line_start_offset(last + 1);
  let ending = text.slice(block.end..next);
  match operation {
    Operation::Move(Direction::Up) => {
      let previous = first.checked_sub(1)?;
      let start = text.line_start_offset(previous);
      let previous_end = content_end(text, previous);
      let separator = text.slice(previous_end..block.start);
      Some(Edit {
        range: start..block.end,
        text: format!("{}{}{}", text.slice(block.clone()), separator, text.slice(start..previous_end)),
        selection: relocated(selection, &block, start, separator.len()),
      })
    }
    Operation::Move(Direction::Down) => {
      if last + 1 >= text.lines_len() {
        return None;
      }
      let below_end = content_end(text, last + 1);
      let destination = block.start + (below_end - next) + ending.len();
      Some(Edit {
        range: block.start..below_end,
        text: format!("{}{}{}", text.slice(next..below_end), ending, text.slice(block.clone())),
        selection: relocated(selection, &block, destination, text.line_start_offset(last + 2) - below_end),
      })
    }
    Operation::Duplicate(direction) => {
      // Prefer the selected block's own separator and use the document convention at EOF.
      let separator = if next != block.end {
        ending.to_string()
      } else if crlf {
        "\r\n".into()
      } else {
        "\n".into()
      };
      let body = text.slice(block.clone());
      let (at, start, replacement, ending_len) = match direction {
        Direction::Up => (block.start, block.start, format!("{body}{separator}"), separator.len()),
        Direction::Down => (block.end, block.end + separator.len(), format!("{separator}{body}"), ending.len()),
      };
      Some(Edit { range: at..at, text: replacement, selection: relocated(selection, &block, start, ending_len) })
    }
    Operation::Delete => {
      // At EOF, remove the preceding separator so the deletion does not leave a spurious empty line.
      let (range, target) = if last + 1 < text.lines_len() {
        (block.start..next, Some((block.start, last + 1)))
      } else if let Some(previous) = first.checked_sub(1) {
        (content_end(text, previous)..block.end, Some((text.line_start_offset(previous), previous)))
      } else {
        (block, None)
      };
      if range.is_empty() {
        return None;
      }
      // Keep the caret's column when possible, without landing within a UTF-8 character.
      let column = selection.start - text.line_start_offset(first);
      let caret = target.map_or(0, |(start, row)| {
        let original = text.line_start_offset(row);
        let offset = (original + column).min(content_end(text, row));
        start + text.offset_to_point(offset).column
      });
      Some(Edit { range, text: String::new(), selection: caret..caret })
    }
  }
}
