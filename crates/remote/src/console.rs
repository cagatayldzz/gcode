//! The rows of a terminal as a phone is sent them: each row is its runs of one style, and each run is
//! `[text, foreground, background, style]`, so that a plain row stays small.

use serde_json::{json, Value};
use ws_terminal::{Palette, Rgb, Span};

/// The most rows of history sent above the screen.
pub const HISTORY_LIMIT: usize = 2_000;

/// The bits of a run's style.
const BOLD: u8 = 1;
const ITALIC: u8 = 2;
const UNDERLINE: u8 = 4;
const STRIKEOUT: u8 = 8;

/// The rows drawn with `palette`. A foreground of the palette and a missing background are sent as null, so the phone uses its own.
pub fn console_rows(rows: &[Vec<Span>], palette: &Palette) -> Value {
  let number = |rgb: Rgb| (u32::from(rgb.r) << 16) | (u32::from(rgb.g) << 8) | u32::from(rgb.b);
  let run = |span: &Span| {
    let style = [(span.bold, BOLD), (span.italic, ITALIC), (span.underline, UNDERLINE), (span.strikeout, STRIKEOUT)]
      .into_iter()
      .filter(|(on, _)| *on)
      .fold(0, |style, (_, bit)| style | bit);
    let foreground = (span.foreground != palette.foreground).then(|| number(span.foreground));
    json!([span.text, foreground, span.background.map(number), style])
  };
  rows.iter().map(|row| row.iter().map(run).collect::<Value>()).collect()
}
