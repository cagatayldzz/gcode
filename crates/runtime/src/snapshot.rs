//! The screen and history of a terminal written as the escape sequences that draw them again, so that a client that attaches
//! later starts from what is there. Also finds where output can be cut without splitting a sequence.

use alacritty_terminal::{
  grid::Dimensions,
  index::{Column, Line},
  term::{
    cell::{Cell, Flags},
    Term, TermMode,
  },
  vte::ansi::Color,
};
use std::fmt::Write as _;

/// The attributes that change how a cell is drawn, with the sequence parameter of each.
const ATTRIBUTES: [(Flags, u8); 8] = [
  (Flags::BOLD, 1),
  (Flags::DIM, 2),
  (Flags::ITALIC, 3),
  (Flags::UNDERLINE, 4),
  (Flags::INVERSE, 7),
  (Flags::HIDDEN, 8),
  (Flags::STRIKEOUT, 9),
  (Flags::DOUBLE_UNDERLINE, 21),
];

/// The terminal modes a program may have set, with the private mode number of each.
const MODES: [(TermMode, u16); 8] = [
  (TermMode::APP_CURSOR, 1),
  (TermMode::MOUSE_REPORT_CLICK, 1000),
  (TermMode::MOUSE_DRAG, 1002),
  (TermMode::MOUSE_MOTION, 1003),
  (TermMode::FOCUS_IN_OUT, 1004),
  (TermMode::SGR_MOUSE, 1006),
  (TermMode::ALTERNATE_SCROLL, 1007),
  (TermMode::BRACKETED_PASTE, 2004),
];

/// The parameters that set one color; `base` is 30 for the text and 40 for the background.
fn color_parameters(color: Color, base: u8, out: &mut String) {
  match color {
    Color::Named(named) => {
      // The default colors need no parameter, since every sequence starts from a reset; dim variants carry the dim flag.
      let index = named as usize;
      if index < 8 {
        let _ = write!(out, ";{}", base as usize + index);
      } else if index < 16 {
        let _ = write!(out, ";{}", base as usize + 60 + index - 8);
      }
    }
    Color::Indexed(index) => {
      let _ = write!(out, ";{};5;{index}", base + 8);
    }
    Color::Spec(rgb) => {
      let _ = write!(out, ";{};2;{};{};{}", base + 8, rgb.r, rgb.g, rgb.b);
    }
  }
}

/// The sequence that gives the following text the look of `cell`.
fn look(cell: &Cell) -> String {
  let mut sequence = String::from("\x1b[0");
  for (flag, parameter) in ATTRIBUTES {
    if cell.flags.contains(flag) {
      let _ = write!(sequence, ";{parameter}");
    }
  }
  color_parameters(cell.fg, 30, &mut sequence);
  color_parameters(cell.bg, 40, &mut sequence);
  sequence.push('m');
  sequence
}

/// Whether a cell shows nothing, so that a row can end before it.
fn is_blank(cell: &Cell) -> bool {
  *cell == Cell::default()
}

/// Draws the terminal into a fresh one of the same size. In the alternate screen only that screen is written: the emulator does
/// not give access to the screen behind it.
pub fn snapshot<T>(term: &Term<T>) -> Vec<u8> {
  let mode = *term.mode();
  let mut out = String::new();
  if mode.contains(TermMode::ALT_SCREEN) {
    out.push_str("\x1b[?1049h\x1b[H");
  }
  let top = -(term.grid().history_size() as i32);
  let bottom = term.screen_lines() as i32;
  let columns = term.columns();
  let mut current = String::new();
  for line in top..bottom {
    let row = &term.grid()[Line(line)];
    let wrapped = row[Column(columns - 1)].flags.contains(Flags::WRAPLINE);
    // A wrapped row is written in full, so that the next one follows by wrapping in the same way.
    let end = if wrapped { columns } else { (0..columns).rev().find(|&column| !is_blank(&row[Column(column)])).map_or(0, |column| column + 1) };
    for column in 0..end {
      let cell = &row[Column(column)];
      if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
        continue;
      }
      let wanted = look(cell);
      if wanted != current {
        out.push_str(&wanted);
        current = wanted;
      }
      // A tab is kept in the cell it was typed at; drawn again it would move the cursor.
      out.push(if cell.c == '\t' { ' ' } else { cell.c });
      out.extend(cell.zerowidth().into_iter().flatten());
    }
    if !wrapped && line + 1 < bottom {
      // Reset first, so that scrolling does not fill the new row with the last background.
      out.push_str("\x1b[0m\r\n");
      current.clear();
    }
  }
  for (flag, number) in MODES {
    if mode.contains(flag) {
      let _ = write!(out, "\x1b[?{number}h");
    }
  }
  if mode.contains(TermMode::APP_KEYPAD) {
    out.push_str("\x1b=");
  }
  let cursor = &term.grid().cursor;
  let _ = write!(out, "\x1b[{};{}H", cursor.point.line.0 + 1, cursor.point.column.0 + 1);
  // The pen the program was drawing with, for what it prints next.
  out.push_str(&look(&cursor.template));
  if !mode.contains(TermMode::SHOW_CURSOR) {
    out.push_str("\x1b[?25l");
  }
  out.into_bytes()
}

/// How many bytes at the end of `output` belong to a sequence or character that is not finished. A snapshot taken now does not
/// show their effect, so a client that attaches needs them before the output that follows.
pub fn unfinished(output: &[u8]) -> usize {
  /// Where the scan is inside the grammar of terminal output.
  #[derive(Clone, Copy, PartialEq)]
  enum State {
    Ground,
    Escape,
    Intermediate,
    Csi,
    String,
    StringEscape,
    Utf8(u8),
  }
  let mut state = State::Ground;
  let mut start = 0;
  for (at, &byte) in output.iter().enumerate() {
    if state == State::Ground {
      start = at;
    }
    state = match (state, byte) {
      // Cancel and substitute end any sequence.
      (_, 0x18 | 0x1a) => State::Ground,
      (State::String, 0x07) => State::Ground,
      (State::String, 0x1b) => State::StringEscape,
      (State::String, _) => State::String,
      (State::StringEscape, b'\\') => State::Ground,
      (_, 0x1b) => {
        start = at;
        State::Escape
      }
      (State::Ground, 0xc2..=0xdf) => State::Utf8(1),
      (State::Ground, 0xe0..=0xef) => State::Utf8(2),
      (State::Ground, 0xf0..=0xf4) => State::Utf8(3),
      (State::Ground, _) => State::Ground,
      (State::Utf8(left), 0x80..=0xbf) if left > 1 => State::Utf8(left - 1),
      (State::Utf8(_), _) => State::Ground,
      (State::Escape | State::StringEscape, b'[') => State::Csi,
      (State::Escape | State::StringEscape, b']' | b'P' | b'_' | b'^' | b'X') => State::String,
      (State::Escape | State::Intermediate | State::StringEscape, 0x20..=0x2f) => State::Intermediate,
      (State::Escape | State::Intermediate | State::StringEscape, _) => State::Ground,
      (State::Csi, 0x40..=0x7e) => State::Ground,
      (State::Csi, _) => State::Csi,
    };
  }
  if state == State::Ground {
    0
  } else {
    output.len() - start
  }
}
