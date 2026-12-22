//! The `[Image #N]` marks that stand in a message for the pictures waiting with it, numbered as their thumbnails are.

/// What every mark starts with.
const OPENING: &str = "[Image #";

/// The mark of the picture with this number, counted from one.
pub fn mark(number: usize) -> String {
  format!("{OPENING}{number}]")
}

/// What is typed at the cursor for a new picture: its mark, apart from the word before it and from what follows.
pub fn insertion(before: &str, number: usize) -> String {
  let gap = if before.is_empty() || before.ends_with(char::is_whitespace) { "" } else { " " };
  format!("{gap}{} ", mark(number))
}

/// The text without the mark of a picture that was taken away; the later ones move down by one.
pub fn removed(text: &str, number: usize) -> String {
  renumbered(text, |found| match found.cmp(&number) {
    std::cmp::Ordering::Less => Some(found),
    std::cmp::Ordering::Equal => None,
    std::cmp::Ordering::Greater => Some(found - 1),
  })
}

/// The text with every mark moved up by `by`, for when other pictures are put in front of its own.
pub fn shifted(text: &str, by: usize) -> String {
  renumbered(text, |found| Some(found + by))
}

/// Rewrites every mark with the number `renumber` gives it; `None` drops the mark and the space after it.
fn renumbered(text: &str, renumber: impl Fn(usize) -> Option<usize>) -> String {
  let mut parts = text.split(OPENING);
  let mut out = parts.next().unwrap_or_default().to_string();
  for part in parts {
    let found = part.split_once(']').and_then(|(digits, rest)| Some((digits.parse::<usize>().ok()?, rest)));
    match found.map(|(number, rest)| (renumber(number), rest)) {
      Some((Some(number), rest)) => {
        out.push_str(&mark(number));
        out.push_str(rest);
      }
      Some((None, rest)) => out.push_str(rest.strip_prefix(' ').unwrap_or(rest)),
      // Words that only look like the start of a mark stay as they were typed.
      None => {
        out.push_str(OPENING);
        out.push_str(part);
      }
    }
  }
  out
}
