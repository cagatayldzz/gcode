//! What a paired phone reads from a terminal and does to it. The phone works on the same session as the pane, so coming back
//! to it never starts a second program.

use super::*;
use std::{cell::RefCell, sync::Weak};
use ws_remote::{Typed, HISTORY_LIMIT};

/// The most earlier commands sent with a terminal.
const COMMANDS: usize = 50;

/// The smallest and largest size a phone may give a program.
const COLUMNS: std::ops::RangeInclusive<usize> = 20..=300;
const LINES: std::ops::RangeInclusive<usize> = 5..=200;

/// Who has the size of a terminal. Shared with the pane's layout, which leaves the size alone while it is lent.
#[derive(Clone, Default)]
pub(super) struct Lent(Rc<RefCell<Weak<()>>>);

impl Lent {
  /// Whether a phone that still follows the terminal has set its size.
  pub(super) fn is_lent(&self) -> bool {
    self.0.borrow().strong_count() > 0
  }

  /// Gives the size back to the pane.
  pub(super) fn take_back(&self) {
    *self.0.borrow_mut() = Weak::new();
  }
}

impl Terminal {
  /// Gives the program the phone's size for as long as `holder` lives. The pane shows it at that size meanwhile.
  pub(crate) fn lend_size(&mut self, holder: Weak<()>, columns: u16, lines: u16, cx: &mut Context<Self>) {
    *self.lent.0.borrow_mut() = holder;
    let columns = usize::from(columns).clamp(*COLUMNS.start(), *COLUMNS.end());
    let lines = usize::from(lines).clamp(*LINES.start(), *LINES.end());
    if self.session.resize(columns, lines) {
      cx.notify();
    }
  }

  /// The end of the terminal as a phone draws it: styled rows, the cursor, and the commands the shell ran. Secrets are
  /// removed from the rows and the commands.
  pub(crate) fn console(&self, history: u32) -> serde_json::Value {
    let palette = Palette::dark();
    let tail = self.session.styled_tail((history as usize).min(HISTORY_LIMIT), &palette);
    let records = self.session.commands();
    let commands: Vec<serde_json::Value> = records
      .iter()
      .skip(records.len().saturating_sub(COMMANDS))
      .map(|record| serde_json::json!({ "number": record.number, "command": ws_terminal::redact(&record.command, &[]), "status": record.status }))
      .collect();
    serde_json::json!({
      "rows": ws_remote::console_rows(&tail.rows, &palette),
      "caret": tail.cursor.map(|(row, column)| [row, column]),
      "columns": tail.columns,
      "lines": tail.lines,
      "earlier": tail.history_size.saturating_sub(history as usize),
      "title": self.title.as_ref(),
      "ended": self.exited,
      "status": self.exit_status,
      "commands": commands,
    })
  }

  /// Types what a phone sent: its text as a paste, then its key.
  pub(crate) fn type_from_phone(&mut self, typed: &Typed, cx: &mut Context<Self>) {
    let modes = self.session.modes();
    if let Some(text) = typed.text.as_deref().filter(|text| !text.is_empty()) {
      self.session.write(paste_bytes(text, modes.bracketed_paste));
    }
    let held = TermModifiers { control: typed.control, alt: typed.alt, shift: typed.shift, command: false };
    if let Some(bytes) = typed.key.as_deref().and_then(|key| encode_key(key, None, held, modes.app_cursor)) {
      self.session.write(bytes);
    }
    self.selection = None;
    cx.notify();
  }
}
