//! Command blocks in the terminal grid. The shell integration puts a hyperlink on every cell of a prompt and its command
//! line, numbered like the command. Cells keep it through scrolling and reflow, so the rows where each command starts can be
//! found exactly, without guessing from the text. Printed output cannot forge the mark: it carries the session's key.

use alacritty_terminal::{
  grid::Dimensions,
  index::{Column, Line},
  term::Term,
};

/// Where one command and its output are in the grid. Lines count from the top of the screen; history lines are negative.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandBlock {
  /// The number of the command, as in [`crate::CommandRecord::number`].
  pub number: u64,
  /// The first row of the prompt and command line.
  pub line: i32,
  /// The first row of the output.
  pub output: i32,
  /// The row after the last whole row of the block.
  pub end: i32,
  /// How many cells of the row `end` still belong to the output, when it did not end with a newline.
  pub end_column: usize,
}

/// The mark of this session on one cell, if it has one.
fn cell_number<T>(term: &Term<T>, line: i32, column: usize, nonce: &str) -> Option<u64> {
  let link = term.grid()[Line(line)][Column(column)].hyperlink()?;
  link.uri().strip_prefix("si:")?.strip_prefix(nonce)?.strip_prefix(':')?.parse().ok()
}

/// The command whose prompt starts or continues on a row, and the column it starts in: after output that did not end with a
/// newline, the prompt shares the row with it.
pub(crate) fn row_number<T>(term: &Term<T>, line: i32, nonce: &str) -> Option<(u64, usize)> {
  if nonce.is_empty() {
    return None;
  }
  if let Some(number) = cell_number(term, line, 0, nonce) {
    return Some((number, 0));
  }
  let (number, column) = (1..term.columns()).find_map(|column| cell_number(term, line, column, nonce).map(|number| (number, column)))?;
  // zsh pads an unfinished line with marked spaces and then starts the prompt on the next row, which is the real start.
  let padding = line + 1 < term.screen_lines() as i32 && cell_number(term, line + 1, 0, nonce) == Some(number);
  (!padding).then_some((number, column))
}

/// The blocks still in the buffer, oldest first. A prompt at which nothing ran yet is a block with no output.
pub(crate) fn blocks<T>(term: &Term<T>, nonce: &str) -> Vec<CommandBlock> {
  let top = -(term.grid().history_size() as i32);
  let bottom = term.screen_lines() as i32;
  let mut blocks: Vec<CommandBlock> = Vec::new();
  for line in top..bottom {
    let Some((number, column)) = row_number(term, line, nonce) else { continue };
    match blocks.last_mut() {
      // Further rows of the same command line, when they follow each other.
      Some(block) if block.number == number => {
        if block.output == line {
          block.output = line + 1;
        }
      }
      // A larger number ends the block before it. A smaller one is a redrawn or foreign row and is ignored.
      Some(block) if block.number < number => {
        block.end = line;
        block.end_column = column;
        blocks.push(CommandBlock { number, line, output: line + 1, end: bottom, end_column: 0 });
      }
      None => blocks.push(CommandBlock { number, line, output: line + 1, end: bottom, end_column: 0 }),
      Some(_) => {}
    }
  }
  blocks
}
