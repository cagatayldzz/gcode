//! What is kept of a Git command's output. A hook can write without end, so only the start and the end stay in memory: the start
//! names what went wrong (a list of files in the way), the end says how it ended.

use std::collections::VecDeque;

/// The longest line kept or reported, in bytes.
pub const LINE_LIMIT: usize = 4 * 1024;

/// How much of the start of the output is kept, in bytes.
pub const HEAD_LIMIT: usize = 16 * 1024;

/// How much of the end of the output is kept, in bytes.
pub const TAIL_LIMIT: usize = 48 * 1024;

/// Written where lines were left out.
pub const OMITTED: &str = "[… output shortened …]";

/// Written at the end of a line that was cut.
const CUT: &str = "…";

/// Collects the output of a command line by line, in a bounded amount of memory.
#[derive(Default)]
pub struct OutputTail {
  /// The line being written, at most [`LINE_LIMIT`] bytes of it.
  line: Vec<u8>,
  /// The line being written was longer than what is kept.
  cut: bool,
  /// The first lines, each with its separator.
  head: String,
  /// The head is full, so later lines go to the tail even when they would still fit.
  head_full: bool,
  /// The latest lines after the head.
  tail: VecDeque<String>,
  tail_bytes: usize,
  /// Lines between the head and the tail were dropped.
  omitted: bool,
  /// The line reported last, so that one redrawn without a change is not reported again.
  reported: String,
}

// Output goes in as bytes and comes out as the text that is kept.
impl OutputTail {
  /// Takes the next bytes of the output and hands each finished line to `on_line`. Git redraws progress with a carriage return,
  /// which ends a line here like a line feed does.
  pub fn push(&mut self, bytes: &[u8], on_line: &mut dyn FnMut(&str)) {
    for &byte in bytes {
      if matches!(byte, b'\r' | b'\n') {
        self.end_line(byte as char, on_line);
      } else if self.line.len() < LINE_LIMIT {
        self.line.push(byte);
      } else {
        self.cut = true;
      }
    }
  }

  /// Ends the output and returns what was kept of it.
  pub fn finish(mut self, on_line: &mut dyn FnMut(&str)) -> String {
    if !self.line.is_empty() {
      self.end_line('\n', on_line);
    }
    let mut text = self.head;
    if self.omitted {
      text.push_str(OMITTED);
      text.push('\n');
    }
    text.extend(self.tail);
    text
  }

  /// Reports the line that just ended and keeps it.
  fn end_line(&mut self, separator: char, on_line: &mut dyn FnMut(&str)) {
    // A cut may fall inside a character, which is then dropped rather than shown as a replacement mark.
    let end = match std::str::from_utf8(&self.line) {
      Err(error) if self.cut && error.error_len().is_none() => error.valid_up_to(),
      _ => self.line.len(),
    };
    let mut line = String::from_utf8_lossy(&self.line[..end]).into_owned();
    if std::mem::take(&mut self.cut) {
      line.push_str(CUT);
    }
    self.line.clear();
    let shown = line.trim();
    if !shown.is_empty() && shown != self.reported {
      on_line(shown);
      self.reported = shown.to_string();
    }
    line.push(separator);
    self.keep(line);
  }

  /// Adds a line to the head while it has room, then to the tail, dropping the oldest of the tail.
  fn keep(&mut self, line: String) {
    if !self.head_full && self.head.len() + line.len() <= HEAD_LIMIT {
      self.head.push_str(&line);
      return;
    }
    self.head_full = true;
    self.tail_bytes += line.len();
    self.tail.push_back(line);
    while self.tail_bytes > TAIL_LIMIT {
      let Some(dropped) = self.tail.pop_front() else { break };
      self.tail_bytes -= dropped.len();
      self.omitted = true;
    }
  }
}
