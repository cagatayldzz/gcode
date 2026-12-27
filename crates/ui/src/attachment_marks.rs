//! The `[Image #N]`, `[Video #N]`, `[File #N]` and `[Folder #N]` marks that stand in a message for what is attached to it. All kinds
//! share one numbering, the same as on the tiles above the box, so a number names exactly one attachment.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

/// Whether a path without a known extension is a folder, as the disk said the first time. Messages ask again on every frame.
static FOLDERS: LazyLock<Mutex<HashMap<PathBuf, bool>>> = LazyLock::new(Default::default);

/// Asks the disk once whether `path` is a folder. A path that cannot be read is asked about again.
fn is_folder(path: &Path) -> bool {
  let mut known = FOLDERS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
  if let Some(&folder) = known.get(path) {
    return folder;
  }
  let Ok(metadata) = std::fs::metadata(path) else { return false };
  known.insert(path.to_path_buf(), metadata.is_dir());
  metadata.is_dir()
}

/// The same answer for code that draws, which never waits for the disk: a path not asked about yet counts as a file, and a
/// thread of its own asks, so that a later frame shows what it is.
fn is_folder_drawn(path: &Path) -> bool {
  let mut known = FOLDERS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
  if let Some(&folder) = known.get(path) {
    return folder;
  }
  // The provisional answer keeps the following frames from starting more threads for the same path.
  known.insert(path.to_path_buf(), false);
  let path = path.to_path_buf();
  std::thread::spawn(move || {
    let folder = std::fs::metadata(&path).is_ok_and(|metadata| metadata.is_dir());
    FOLDERS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(path, folder);
  });
  false
}

/// What an attached path is, which decides the word of its mark and how it is previewed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
  Image,
  Video,
  File,
  Folder,
}

impl Kind {
  /// Every kind, for looking for their marks.
  const ALL: [Kind; 4] = [Kind::Image, Kind::Video, Kind::File, Kind::Folder];

  /// Reads the kind from the extension; only a path without a known one is asked from the disk whether it is a folder, once.
  pub fn of(path: &Path) -> Self {
    Self::told(path, is_folder)
  }

  /// [`Self::of`] for code that draws: it reads nothing on the calling thread.
  pub fn drawn(path: &Path) -> Self {
    Self::told(path, is_folder_drawn)
  }

  /// Decides by the extension, and by `folder` for a path without a known one.
  fn told(path: &Path, folder: fn(&Path) -> bool) -> Self {
    let extension = path.extension().and_then(|extension| extension.to_str()).unwrap_or_default();
    // Compared in place: this is asked for every mark on every frame and every keystroke.
    let among = |known: &[&str]| known.iter().any(|one| extension.eq_ignore_ascii_case(one));
    if among(&["png", "jpg", "jpeg", "gif", "webp", "bmp"]) {
      Kind::Image
    } else if among(&["mov", "mp4", "m4v", "webm", "mkv", "avi"]) {
      Kind::Video
    } else if folder(path) {
      Kind::Folder
    } else {
      Kind::File
    }
  }

  /// The word inside the mark. It is part of the message that is sent and read back, so it is not translated.
  fn word(self) -> &'static str {
    match self {
      Kind::Image => "Image",
      Kind::Video => "Video",
      Kind::File => "File",
      Kind::Folder => "Folder",
    }
  }
}

/// One mark found in a text: where it is, what it says it stands for and its number, counted from one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
  pub range: Range<usize>,
  pub kind: Kind,
  pub number: usize,
}

/// The mark of the attachment with this number.
pub fn mark(kind: Kind, number: usize) -> String {
  format!("[{} #{number}]", kind.word())
}

/// What is typed at the cursor for a new attachment: its mark, apart from the word before it and from what follows.
pub fn insertion(before: &str, kind: Kind, number: usize) -> String {
  let gap = if before.is_empty() || before.ends_with(char::is_whitespace) { "" } else { " " };
  format!("{gap}{} ", mark(kind, number))
}

/// The marks of a text in order. Words that only look like the start of a mark are not one.
pub fn find(text: &str) -> Vec<Mark> {
  marks(text).collect()
}

/// [`find`] one mark at a time, for what only looks through them and keeps no list.
pub(crate) fn marks(text: &str) -> impl Iterator<Item = Mark> + '_ {
  text.match_indices('[').filter_map(|(start, _)| {
    let rest = &text[start + 1..];
    let (kind, after) = Kind::ALL.iter().find_map(|kind| Some((*kind, rest.strip_prefix(kind.word())?.strip_prefix(" #")?)))?;
    let (digits, _) = after.split_once(']')?;
    let number = digits.parse::<usize>().ok().filter(|number| *number > 0)?;
    let end = text.len() - after.len() + digits.len() + 1;
    Some(Mark { range: start..end, kind, number })
  })
}

/// The text without the mark of an attachment that was taken away; the later ones move down by one.
pub fn removed(text: &str, number: usize) -> String {
  renumbered(text, |found| match found.cmp(&number) {
    std::cmp::Ordering::Less => Some(found),
    std::cmp::Ordering::Equal => None,
    std::cmp::Ordering::Greater => Some(found - 1),
  })
}

/// Takes away the attachments whose mark was in the text at the last look and is not any more, which is how deleting a mark removes
/// its file. `marked` keeps what had a mark, so that an attachment that never had one stays. Returns the text with the remaining
/// marks renumbered when something was taken away.
pub fn drop_unmarked(text: &str, attachments: &mut Vec<PathBuf>, marked: &mut Vec<PathBuf>) -> Option<String> {
  let numbers: Vec<usize> = find(text).into_iter().map(|mark| mark.number).collect();
  let mut rewritten = None;
  // From the last one down, so that taking one away leaves the numbers still to be looked at as they are.
  for index in (0..attachments.len()).rev() {
    if marked.contains(&attachments[index]) && !numbers.contains(&(index + 1)) {
      attachments.remove(index);
      rewritten = Some(removed(rewritten.as_deref().unwrap_or(text), index + 1));
    }
  }
  // The paths are copied only when which of them have a mark changed, not after every keystroke.
  let current = rewritten.as_deref().unwrap_or(text);
  if !with_marks(current, attachments).eq(marked.iter()) {
    *marked = marked_among(current, attachments);
  }
  rewritten
}

/// The attachments that have their mark in the text.
pub fn marked_among(text: &str, attachments: &[PathBuf]) -> Vec<PathBuf> {
  with_marks(text, attachments).cloned().collect()
}

/// [`marked_among`] without copying the paths.
fn with_marks<'a>(text: &'a str, attachments: &'a [PathBuf]) -> impl Iterator<Item = &'a PathBuf> {
  let has_mark = move |index: usize| marks(text).any(|mark| mark.number == index + 1);
  attachments.iter().enumerate().filter(move |(index, _)| has_mark(*index)).map(|(_, path)| path)
}

/// The text with every mark moved up by `by`, for when other attachments are put in front of its own.
pub fn shifted(text: &str, by: usize) -> String {
  renumbered(text, |found| Some(found + by))
}

/// Rewrites every mark with the number `renumber` gives it; `None` drops the mark and the space after it.
pub(crate) fn renumbered(text: &str, mut renumber: impl FnMut(usize) -> Option<usize>) -> String {
  let mut out = String::new();
  let mut copied = 0;
  for found in find(text) {
    out.push_str(&text[copied..found.range.start]);
    copied = found.range.end;
    match renumber(found.number) {
      Some(number) => out.push_str(&mark(found.kind, number)),
      None if text[copied..].starts_with(' ') => copied += 1,
      None => {}
    }
  }
  out.push_str(&text[copied..]);
  out
}
