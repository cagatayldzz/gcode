//! A project named in a message with `#`. The text keeps the name and the folder, so that the assistant knows where the project
//! is, while the boxes and the sent message show only `[name]`.

use std::borrow::Cow;
use std::ops::Range;
use std::path::{Path, PathBuf};

/// What stands between the name and the folder of a mark. It makes the mark a Markdown link that nobody writes by hand.
const LINK: &str = "](<project:";

/// One project named in a text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectMark {
  /// Where the whole mark is in the text.
  pub range: Range<usize>,
  pub name: String,
  pub path: PathBuf,
}

impl ProjectMark {
  /// What is shown instead of the mark.
  pub fn label(&self) -> String {
    format!("[{}]", self.name)
  }
}

/// The text that names the project at `path` in a message.
pub fn mark(name: &str, path: &Path) -> String {
  // A bracket in the name would end the mark too early.
  let name = name.replace(['[', ']'], "");
  format!("[{name}{LINK}{}>)", path.display())
}

/// The projects named in a text, in order.
pub fn find(text: &str) -> impl Iterator<Item = ProjectMark> + '_ {
  text.match_indices(LINK).filter_map(|(middle, _)| {
    // The name starts at the nearest bracket before the link, on the same line.
    let start = text[..middle].rfind(['[', ']', '\n']).filter(|at| text[*at..].starts_with('['))?;
    let rest = &text[middle + LINK.len()..];
    let path = &rest[..rest.find(">)")?];
    if path.is_empty() || path.contains('\n') {
      return None;
    }
    let end = middle + LINK.len() + path.len() + 2;
    Some(ProjectMark { range: start..end, name: text[start + 1..middle].to_string(), path: PathBuf::from(path) })
  })
}

/// The text with every mark shortened to its label, for places that only show it.
pub fn readable(text: &str) -> Cow<'_, str> {
  // Most texts name no project and are not copied.
  if !text.contains(LINK) {
    return Cow::Borrowed(text);
  }
  let (mut shown, mut copied) = (String::new(), 0);
  for found in find(text) {
    shown.push_str(&text[copied..found.range.start]);
    shown.push_str(&found.label());
    copied = found.range.end;
  }
  shown.push_str(&text[copied..]);
  Cow::Owned(shown)
}
