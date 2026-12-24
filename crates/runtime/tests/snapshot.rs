//! Checks that a snapshot draws the same screen again, and that unfinished output is found.

use alacritty_terminal::{
  event::VoidListener,
  grid::Dimensions,
  index::{Column, Line},
  term::{cell::Flags, Config, Term},
  vte::ansi::{Processor, StdSyncHandler},
};
use ws_runtime::snapshot::{snapshot, unfinished};

/// The size used by both emulators.
struct Size;

impl Dimensions for Size {
  fn total_lines(&self) -> usize {
    5
  }

  fn screen_lines(&self) -> usize {
    5
  }

  fn columns(&self) -> usize {
    12
  }
}

/// An emulator that has read `bytes`.
fn terminal(bytes: &[u8]) -> Term<VoidListener> {
  let mut term = Term::new(Config::default(), &Size, VoidListener);
  Processor::<StdSyncHandler>::new().advance(&mut term, bytes);
  term
}

/// Everything a person could see: each cell of the history and the screen, the cursor and the modes.
fn picture(term: &Term<VoidListener>) -> String {
  let mut text = format!("{:?} {:?}\n", term.grid().cursor.point, term.mode());
  for line in -(term.grid().history_size() as i32)..term.screen_lines() as i32 {
    for column in 0..term.columns() {
      let cell = &term.grid()[Line(line)][Column(column)];
      let flags = cell.flags - Flags::LEADING_WIDE_CHAR_SPACER;
      text.push_str(&format!("{}{:?}{:?}{:?}{:?}|", cell.c, cell.zerowidth(), cell.fg, cell.bg, flags));
    }
    text.push('\n');
  }
  text
}

#[test]
fn a_snapshot_draws_the_same_screen_and_history() {
  let outputs: [&[u8]; 5] = [
    b"one\r\ntwo\r\n\r\nfour\r\nfive\r\nsix\r\nseven\r\neight",
    b"\x1b[1;31mred bold\x1b[0m \x1b[38;5;200;48;2;1;2;3mcolors\x1b[0m\r\n\x1b[4;7mmarked\x1b[0m",
    b"a line that is much longer than the terminal is wide, so that it wraps several times over",
    "wide 漢字漢字漢字漢字 e\u{301}".as_bytes(),
    b"shell$ \x1b[?1049h\x1b[2J\x1b[Heditor\x1b[?2004h\x1b[?1h\x1b[?25l\x1b[3;4H",
  ];
  for output in outputs {
    let first = terminal(output);
    let second = terminal(&snapshot(&first));
    // The alternate screen has no history, and the screen behind it is not part of a snapshot.
    assert_eq!(picture(&second), picture(&first), "{}", String::from_utf8_lossy(output));
  }
}

#[test]
fn unfinished_sequences_are_found() {
  for (output, pending) in [
    (&b"text"[..], 0),
    (b"text\x1b", 1),
    (b"text\x1b[3", 3),
    (b"text\x1b[31m", 0),
    (b"\x1b]0;title", 9),
    (b"\x1b]0;title\x07", 0),
    (b"\x1b]0;title\x1b", 10),
    (b"\x1b]0;title\x1b\\", 0),
    (b"a\xe6\xbc", 2),
    (b"a\xe6\xbc\xa2", 0),
    (b"\x1b(", 2),
    (b"\x1b(B", 0),
  ] {
    assert_eq!(unfinished(output), pending, "{output:?}");
  }
}
