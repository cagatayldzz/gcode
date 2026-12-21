//! Reading the `@` mentions of files out of a message.

/// The files named with `@` in a message; a path with spaces is written `@"…"`.
pub(crate) fn mentions(text: &str) -> Vec<String> {
  let mut found = Vec::new();
  let mut rest = text;
  let mut at_word_start = true;
  while let Some(first) = rest.chars().next() {
    if first == '@' && at_word_start {
      let after = &rest[1..];
      let (path, left) = match after.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"').unwrap_or((quoted, "")),
        None => after.split_at(after.find(char::is_whitespace).unwrap_or(after.len())),
      };
      // A word like `@gmail.com` inside an address never gets here, and a lone `@` names nothing.
      let path = path.trim_end_matches([',', ';', ':', '.', ')', '?', '!']);
      if !path.is_empty() {
        found.push(path.to_string());
      }
      rest = left;
      at_word_start = false;
      continue;
    }
    at_word_start = first.is_whitespace();
    rest = &rest[first.len_utf8()..];
  }
  found
}
