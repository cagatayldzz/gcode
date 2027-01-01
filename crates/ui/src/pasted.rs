//! The `[Pasted text #1 +561 lines]` marks that stand in a message box for long pastes. The box lays out only the mark, so it stays
//! fast however much was pasted; the text itself is put back when the message is sent. A very long one goes as a file the message
//! names instead, since an assistant reads all of a message again with every step of its work.

use std::{
  io,
  path::{Path, PathBuf},
};

/// What every mark starts with.
const OPENING: &str = "[Pasted text #";

/// The most lines a paste may have and still be typed into the box as it is: as many as the box shows without scrolling.
const MOST_LINES: usize = 8;

/// The most characters a paste may have and still be typed as it is, for long text with few line breaks.
const MOST_CHARACTERS: usize = 2000;

/// The most characters a paste may have and still be part of the sent message. Longer ones, such as the log of a build, are mostly
/// lines the assistant does not need, so it is given a file to search.
const MOST_SENT_CHARACTERS: usize = 20_000;

/// How much of the start of a paste that went into a file stays in the message, to say what it is.
const PREVIEW_LINES: usize = 3;

/// The most characters of that start, for text with very long lines.
const PREVIEW_CHARACTERS: usize = 300;

/// Whether a text is too long to be laid out in a message box.
pub fn is_long(text: &str) -> bool {
  text.lines().count() > MOST_LINES || text.chars().count() > MOST_CHARACTERS
}

/// The mark of the kept text with this number, counted from one. It says how much it stands for: lines, or characters when there is
/// only one line.
fn mark(number: usize, text: &str) -> String {
  match text.lines().count() {
    0 | 1 => format!("{OPENING}{number} +{} chars]", text.chars().count()),
    lines => format!("{OPENING}{number} +{lines} lines]"),
  }
}

/// Keeps `text` aside and returns the mark that stands for it. A text that is already kept gets its mark again.
pub fn keep(text: &str, kept: &mut Vec<String>) -> String {
  // The box writes line breaks as one character, so the kept text does the same.
  let text = text.replace("\r\n", "\n");
  let at = kept.iter().position(|known| *known == text).unwrap_or_else(|| {
    kept.push(text);
    kept.len() - 1
  });
  mark(at + 1, &kept[at])
}

/// A sent message as it goes back into a box: what was pasted into it shows as its mark again, and a message that is still long, such
/// as one from before the app started, is kept whole.
pub fn folded(message: &str, kept: &mut Vec<String>) -> String {
  let mut text = message.to_string();
  for (at, known) in kept.iter().enumerate() {
    text = text.replace(known.as_str(), &mark(at + 1, known));
  }
  match is_long(&text) {
    // The original and not the partly folded text: marks inside a kept text would never be opened.
    true => keep(message, kept),
    false => text,
  }
}

/// What stands in a sent message for a paste that went into the file at `path`.
fn reference(text: &str, path: &Path) -> String {
  let lines = text.lines().count();
  let start = text.lines().take(PREVIEW_LINES).collect::<Vec<_>>().join("\n").chars().take(PREVIEW_CHARACTERS).collect::<String>();
  format!(
    "[A pasted text of {lines} lines is saved in the file `{}`. Search it and read only the parts you need. It begins:\n{start}\n…]",
    path.display()
  )
}

/// The message as it is sent: every very long paste in it is handed to `save` and replaced by words that name the file. A paste
/// that cannot be saved stays in the message, so that nothing is lost, and the error is returned with it.
pub fn filed(mut message: String, kept: &[String], mut save: impl FnMut(&str) -> io::Result<PathBuf>) -> (String, Option<io::Error>) {
  let mut failure = None;
  for text in kept {
    // The message may have been trimmed after its marks were opened, so the paste is looked for without its outer blank space.
    let block = text.trim();
    if block.chars().count() <= MOST_SENT_CHARACTERS || !message.contains(block) {
      continue;
    }
    match save(text) {
      Ok(path) => message = message.replace(block, &reference(block, &path)),
      Err(error) => failure = Some(error),
    }
  }
  (message, failure)
}

/// The text with every mark replaced by what it stands for.
pub fn expanded(text: &str, kept: &[String]) -> String {
  replaced(text, kept, str::to_string)
}

/// The text with every mark replaced by what `with` makes of the text it stands for. It reads the text once, so marks inside a
/// pasted text stay as they are.
pub(crate) fn replaced(text: &str, kept: &[String], mut with: impl FnMut(&str) -> String) -> String {
  let mut out = String::new();
  let mut rest = text;
  while let Some(start) = rest.find(OPENING) {
    out.push_str(&rest[..start]);
    rest = &rest[start..];
    let digits: String = rest[OPENING.len()..].chars().take_while(char::is_ascii_digit).collect();
    let known = digits.parse::<usize>().ok().and_then(|number| Some((number, kept.get(number.checked_sub(1)?)?)));
    // Only a mark exactly as it was typed is opened; words that merely look like one stay.
    match known.map(|(number, text)| (mark(number, text), text)).filter(|(mark, _)| rest.starts_with(mark.as_str())) {
      Some((mark, text)) => {
        out.push_str(&with(text));
        rest = &rest[mark.len()..];
      }
      None => {
        out.push_str(OPENING);
        rest = &rest[OPENING.len()..];
      }
    }
  }
  out.push_str(rest);
  out
}
