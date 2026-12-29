//! Represents visible terminal cells, cursor state, and runs of cells with matching styles.

use crate::palette::{Palette, Rgb};
use std::{collections::HashMap, sync::Arc};
use unicode_width::UnicodeWidthChar as _;

/// A run of cells that share one style.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
  pub text: String,
  pub foreground: Rgb,
  /// `None` is the default background.
  pub background: Option<Rgb>,
  pub bold: bool,
  pub italic: bool,
  pub underline: bool,
  pub strikeout: bool,
}

/// How the cursor is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CursorShape {
  /// Drawn by swapping the colors of its cell, so the snapshot already shows it.
  #[default]
  Block,
  Underline,
  Beam,
}

/// Where the cursor is, in viewport cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
  pub line: usize,
  pub column: usize,
  pub shape: CursorShape,
}

/// The first row of a command on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockMark {
  pub row: usize,
  /// The exit status; `None` while the command runs.
  pub status: Option<i32>,
}

/// The visible screen, one list of spans per line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
  /// A line that did not change since the snapshot before is shared with it, not built again.
  pub lines: Vec<Arc<[Span]>>,
  pub cursor: Option<Cursor>,
  pub columns: usize,
  /// Lines scrolled back from the bottom; `0` follows the live output.
  pub scrolled: usize,
  /// Number of lines available above the live screen.
  pub history_size: usize,
  /// Explicit OSC 8 hyperlink targets by `(line, column)` viewport cell; most screens have none.
  /// The cells of one link share its target.
  pub hyperlinks: HashMap<(usize, usize), Arc<str>>,
  /// Whether each line continues on the next one because the text wrapped, not because of a newline.
  pub wrapped: Vec<bool>,
  /// Where commands start among the visible rows, from the shell integration.
  pub blocks: Vec<BlockMark>,
}

impl Snapshot {
  /// Returns the explicit or plain link under a viewport cell.
  pub fn link_at(&self, line: usize, column: usize) -> Option<String> {
    self.link_range_at(line, column).map(|(target, _, _)| target)
  }

  /// Returns the link under a viewport cell with the cell range `start..end` it covers.
  pub fn link_range_at(&self, line: usize, column: usize) -> Option<(String, usize, usize)> {
    if let Some(link) = self.hyperlinks.get(&(line, column)) {
      let mut start = column;
      while start > 0 && self.hyperlinks.get(&(line, start - 1)) == Some(link) {
        start -= 1;
      }
      let mut end = column + 1;
      while self.hyperlinks.get(&(line, end)) == Some(link) {
        end += 1;
      }
      return Some((link.to_string(), start, end));
    }
    self.lines.get(line)?;
    let mut first = line;
    while first > 0 && self.wrapped.get(first - 1) == Some(&true) {
      first -= 1;
    }
    let mut last = line;
    while self.wrapped.get(last) == Some(&true) && last + 1 < self.lines.len() {
      last += 1;
    }
    let mut text = String::new();
    let mut line_start = 0;
    let mut line_end = 0;
    let mut width = 0;
    for index in first..=last {
      if index == line {
        line_start = width;
      }
      let row = if self.wrapped.get(index) == Some(&true) {
        self.lines[index].iter().map(|span| span.text.as_str()).collect()
      } else {
        self.line_text(index)
      };
      width += row.chars().map(|c| c.width().unwrap_or(0)).sum::<usize>();
      text.push_str(&row);
      if index == line {
        line_end = width;
      }
    }
    let column = line_start + column;
    if column >= line_end {
      return None;
    }
    let mut cell = 0;
    for word in text.split_whitespace() {
      let start_byte = text[cell..].find(word)? + cell;
      let start_column: usize = text[..start_byte].chars().map(|c| c.width().unwrap_or(0)).sum();
      cell = start_byte + word.len();
      let prefix = word.find("https://").or_else(|| word.find("http://")).or_else(|| {
        let trimmed = word.trim_start_matches(['(', '[', '{', '<', '"', '\'']);
        if trimmed.starts_with('/') || trimmed.starts_with("./") || trimmed.starts_with("../") || trimmed.starts_with("~/") {
          Some(word.len() - trimmed.len())
        } else {
          None
        }
      });
      if let Some(prefix) = prefix {
        let target = word[prefix..].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '}', '>', '"', '\'']);
        let link_start = start_column + word[..prefix].chars().map(|c| c.width().unwrap_or(0)).sum::<usize>();
        let link_end = link_start + target.chars().map(|c| c.width().unwrap_or(0)).sum::<usize>();
        if column >= link_start && column < link_end {
          return Some((target.to_owned(), link_start.max(line_start) - line_start, link_end.min(line_end) - line_start));
        }
      }
    }
    None
  }

  /// The text of one line without styling, with trailing blanks removed.
  pub fn line_text(&self, line: usize) -> String {
    let text: String = self.lines.get(line).map(|spans| spans.iter().map(|span| span.text.as_str()).collect()).unwrap_or_default();
    text.trim_end().to_owned()
  }

  /// The whole screen as text.
  pub fn text(&self) -> String {
    (0..self.lines.len()).map(|line| self.line_text(line)).collect::<Vec<_>>().join("\n")
  }
}

/// The end of a session's history with its screen, as a paired phone is sent it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StyledTail {
  /// Oldest first; blank cells and rows at the end are left out.
  pub rows: Vec<Vec<Span>>,
  /// Row (in `rows`) and column of the cursor; `None` while the program hides it.
  pub cursor: Option<(usize, usize)>,
  pub columns: usize,
  /// The height of the screen.
  pub lines: usize,
  /// How many rows of history there are in all.
  pub history_size: usize,
}

/// A cell reduced to what rendering needs.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Glyph {
  pub character: char,
  pub foreground: Rgb,
  pub background: Option<Rgb>,
  pub bold: bool,
  pub italic: bool,
  pub underline: bool,
  pub strikeout: bool,
}

impl Glyph {
  /// Supply the default cell used for empty terminal space.
  pub fn blank() -> Self {
    Self { character: ' ', foreground: Rgb::default(), background: None, bold: false, italic: false, underline: false, strikeout: false }
  }

  /// Swaps foreground and background, as for inverse video and the cursor.
  pub fn invert(&mut self, palette: &Palette) {
    let background = self.background.unwrap_or(palette.background);
    self.background = Some(self.foreground);
    self.foreground = background;
  }

  /// Compare the attributes that determine whether adjacent cells can share a draw run.
  fn same_style(&self, other: &Glyph) -> bool {
    self.foreground == other.foreground
      && self.background == other.background
      && self.bold == other.bold
      && self.italic == other.italic
      && self.underline == other.underline
      && self.strikeout == other.strikeout
  }
}

/// The rows of the last snapshot with the spans made from them, so that a row that did not change is not built again. It holds one
/// screen, so it cannot grow past the size of the terminal.
#[derive(Default)]
pub(crate) struct RowCache {
  glyphs: Vec<Glyph>,
  columns: usize,
  spans: Vec<Arc<[Span]>>,
  /// The buffer the next screen is copied into, kept so that a redraw does not allocate it.
  spare: Vec<Glyph>,
}

impl RowCache {
  /// An empty screen of `cells` blanks to copy the next one into, in the buffer that is no longer compared against.
  pub fn scratch(&mut self, cells: usize, blank: &Glyph) -> Vec<Glyph> {
    let mut glyphs = std::mem::take(&mut self.spare);
    glyphs.clear();
    glyphs.resize(cells, blank.clone());
    glyphs
  }

  /// The spans of every row of `glyphs`, a screen `columns` wide. Comparing the cells covers whatever can change a row: output,
  /// scrolling, the cursor and the palette.
  pub fn spans(&mut self, glyphs: Vec<Glyph>, columns: usize) -> Vec<Arc<[Span]>> {
    let same_width = self.columns == columns;
    let lines: Vec<Arc<[Span]>> = glyphs
      .chunks(columns.max(1))
      .enumerate()
      .map(|(row, cells)| {
        let before = self.glyphs.get(row * columns..(row + 1) * columns).filter(|_| same_width);
        match self.spans.get(row).filter(|_| before == Some(cells)) {
          Some(unchanged) => unchanged.clone(),
          None => spans(cells).into(),
        }
      })
      .collect();
    self.spare = std::mem::replace(&mut self.glyphs, glyphs);
    self.columns = columns;
    self.spans.clone_from(&lines);
    lines
  }
}

/// Groups a row of glyphs into spans of equal style.
pub(crate) fn spans<'a>(row: impl IntoIterator<Item = &'a Glyph>) -> Vec<Span> {
  let mut spans: Vec<Span> = Vec::new();
  let mut previous: Option<&Glyph> = None;
  for glyph in row {
    if glyph.character == '\u{200b}' {
      continue;
    }
    match (spans.last_mut(), previous) {
      (Some(span), Some(last)) if last.same_style(glyph) => span.text.push(glyph.character),
      _ => spans.push(Span {
        text: glyph.character.to_string(),
        foreground: glyph.foreground,
        background: glyph.background,
        bold: glyph.bold,
        italic: glyph.italic,
        underline: glyph.underline,
        strikeout: glyph.strikeout,
      }),
    }
    previous = Some(glyph);
  }
  spans
}
