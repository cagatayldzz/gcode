//! Reading the `@` mentions of files out of a message.

use crate::attachment_marks::Kind;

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

/// A conversation's title as it is read: a mentioned file shows as its name, not its whole path.
pub(crate) fn readable_title(title: &str) -> String {
  let title = crate::project_marks::readable(title);
  mentions(&title).into_iter().fold(title.to_string(), |text, path| {
    let Some(name) = std::path::Path::new(&path).file_name().map(|name| format!("@{}", name.to_string_lossy())) else { return text };
    // The closing quote is missing when the title was cut inside the path.
    text.replace(&format!("@\"{path}\""), &name).replace(&format!("@\"{path}"), &name).replace(&format!("@{path}"), &name)
  })
}

/// Copies a picture or a video into `folder` and returns the copy. One dragged from a screenshot's temporary folder or from the
/// clipboard's cache is gone soon after, and a conversation that only named its file would show an empty box.
pub(crate) fn keep_copy(path: &std::path::Path, folder: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
  std::fs::create_dir_all(folder)?;
  let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| "attachment".to_string());
  // The time in front keeps two files of the same name apart.
  let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.as_nanos());
  let kept = folder.join(format!("{stamp}-{name}"));
  std::fs::copy(path, &kept)?;
  Ok(kept)
}

/// The mentions of a paragraph that holds nothing else; `None` as soon as there are words among them.
fn only_mentions(paragraph: &str) -> Option<Vec<String>> {
  let mut rest = paragraph.trim();
  let mut found = Vec::new();
  while !rest.is_empty() {
    let after = rest.strip_prefix('@')?;
    let (path, left) = match after.strip_prefix('"') {
      Some(quoted) => quoted.split_once('"')?,
      None => after.split_at(after.find(char::is_whitespace).unwrap_or(after.len())),
    };
    if path.is_empty() || !(left.is_empty() || left.starts_with(char::is_whitespace)) {
      return None;
    }
    found.push(path.to_string());
    rest = left.trim_start();
  }
  (!found.is_empty()).then_some(found)
}

/// Splits a sent message into what is attached to it and the text without those mentions. Relative paths are read from `folder`.
/// Attachments are sent as a last paragraph of mentions, in the order of their marks. Pictures and videos mentioned anywhere
/// else in a message without such a paragraph are taken out too, as earlier versions wrote them after the words.
pub(crate) fn split_attachments(text: &str, folder: &std::path::Path) -> (Vec<std::path::PathBuf>, String) {
  let trimmed = text.trim_end();
  let (head, last) = trimmed.rsplit_once("\n\n").unwrap_or(("", trimmed));
  if let Some(found) = only_mentions(last) {
    return (found.iter().map(|path| folder.join(path)).collect(), head.trim_end().to_string());
  }
  let mut media = Vec::new();
  let mut rest = text.to_string();
  for mention in mentions(text) {
    let path = folder.join(&mention);
    if !matches!(Kind::of(&path), Kind::Image | Kind::Video) || media.contains(&path) {
      continue;
    }
    // Both spellings of a mention are removed, so that the text keeps only what the user typed.
    rest = rest.replace(&format!("@\"{mention}\""), "").replace(&format!("@{mention}"), "");
    media.push(path);
  }
  // A message without them stays exactly as it was written.
  if media.is_empty() {
    return (media, text.trim().to_string());
  }
  // Earlier versions numbered only the pictures, so these come first to keep their marks right; the sort keeps each group's order.
  media.sort_by_key(|path| Kind::of(path) != Kind::Image);
  // Removing a mention leaves its spaces behind; lines are kept and the gaps inside them are closed.
  let rest = rest.lines().map(|line| line.split_whitespace().collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\n");
  (media, rest.trim().to_string())
}
