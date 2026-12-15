//! What a Markdown document is allowed to reach from its preview. A document can come from anywhere, so showing it must not
//! contact a server, open a program, or read files outside its own folder.

use std::path::{Component, Path, PathBuf};

/// Documents larger than this are not formatted: the whole text is parsed again after every edit.
pub const PREVIEW_LIMIT: usize = 512 * 1024;

/// Whether a clicked link may be handed to the system: web and mail addresses only.
pub fn is_safe_link(url: &str) -> bool {
  let url = url.trim();
  ["https://", "http://", "mailto:"].iter().any(|scheme| url.get(..scheme.len()).is_some_and(|start| start.eq_ignore_ascii_case(scheme)))
}

/// The file an image of a document in `folder` names, if it is inside that folder. Remote addresses, absolute paths and paths
/// that climb out, directly or through a symbolic link, give `None`.
pub fn local_image(folder: &Path, uri: &str) -> Option<PathBuf> {
  if uri.contains(':') {
    return None;
  }
  let relative = Path::new(uri);
  if !relative.components().all(|part| matches!(part, Component::Normal(_) | Component::CurDir)) {
    return None;
  }
  let file = folder.join(relative).canonicalize().ok()?;
  file.starts_with(folder.canonicalize().ok()?).then_some(file)
}
