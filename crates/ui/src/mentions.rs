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

/// A conversation's title as it is read: a mentioned file shows as its name, not its whole path.
pub(crate) fn readable_title(title: &str) -> String {
  mentions(title).into_iter().fold(title.to_string(), |text, path| {
    let Some(name) = std::path::Path::new(&path).file_name().map(|name| format!("@{}", name.to_string_lossy())) else { return text };
    // The closing quote is missing when the title was cut inside the path.
    text.replace(&format!("@\"{path}\""), &name).replace(&format!("@\"{path}"), &name).replace(&format!("@{path}"), &name)
  })
}

/// Copies a picture into `folder` and returns the copy. A picture dragged from a screenshot's temporary folder or from the clipboard's
/// cache is gone soon after, and a conversation that only named its file would show an empty box.
pub(crate) fn keep_picture(path: &std::path::Path, folder: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
  std::fs::create_dir_all(folder)?;
  let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| "picture".to_string());
  // The time in front keeps two pictures of the same name apart.
  let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.as_nanos());
  let kept = folder.join(format!("{stamp}-{name}"));
  std::fs::copy(path, &kept)?;
  Ok(kept)
}

/// Whether a file is a picture the conversation shows as a thumbnail.
pub(crate) fn is_picture(path: &std::path::Path) -> bool {
  let extension = path.extension().and_then(|extension| extension.to_str()).map(str::to_ascii_lowercase);
  matches!(extension.as_deref(), Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp"))
}

/// Splits a sent message into the pictures it mentions and the text without those mentions. Relative paths are read from `folder`.
pub(crate) fn split_pictures(text: &str, folder: &std::path::Path) -> (Vec<std::path::PathBuf>, String) {
  let mut pictures = Vec::new();
  let mut rest = text.to_string();
  for mention in mentions(text) {
    let path = folder.join(&mention);
    if !is_picture(&path) || pictures.contains(&path) {
      continue;
    }
    // Both spellings of a mention are removed, so that the text keeps only what the user typed.
    rest = rest.replace(&format!("@\"{mention}\""), "").replace(&format!("@{mention}"), "");
    pictures.push(path);
  }
  // Removing a mention leaves its spaces behind; lines are kept and the gaps inside them are closed.
  let rest = rest.lines().map(|line| line.split_whitespace().collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\n");
  (pictures, rest.trim().to_string())
}
