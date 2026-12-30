//! How long the copies in `attachments/` live: as long as something the app keeps still names them.

use std::{
  fs, io,
  path::{Path, PathBuf},
  time::{Duration, SystemTime},
};

use memchr::memmem::Finder;

/// How old a copy nothing names has to be before it goes: a message still in its box is not written down anywhere.
pub const UNUSED_ATTACHMENT_AGE: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// The folders of the data directory whose files may name an attachment, next to the files directly in it.
const REFERRING: [&str; 7] = ["conversations", "drafts", "relays", "restore-points", "profiles", "config", "state"];

/// What a file is called where something names it: as written plainly and inside a JSON string. The searches are prepared once
/// for each file, since every piece of text is searched for every file.
struct Needles([Finder<'static>; 2]);

// Matching is all the cleanup spends its time on once there is much text, so it is not done byte by byte.
impl Needles {
  /// `None` for a name that is not text, which nothing can be said to name or not to name.
  fn of(file: &Path) -> Option<Self> {
    let name = file.file_name()?.to_str()?;
    let quoted = serde_json::to_string(name).unwrap_or_default();
    let escaped = quoted.get(1..quoted.len().saturating_sub(1)).unwrap_or(name);
    Some(Self([name, escaped].map(|needle| Finder::new(needle).into_owned())))
  }

  /// Whether `contents` names the file.
  fn found_in(&self, contents: &[u8]) -> bool {
    self.0.iter().any(|needle| needle.find(contents).is_some())
  }
}

/// The attachments of `data` that `text` names, such as those of a conversation that is about to be deleted.
pub fn attachments_named_in(data: &Path, text: &str) -> Vec<PathBuf> {
  attachments(data).into_iter().filter(|file| Needles::of(file).is_none_or(|needles| needles.found_in(text.as_bytes()))).collect()
}

/// The database of the conversations and the files beside it start with this. Their bytes say nothing reliable: a long text is split
/// over pages, and what was deleted stays for a while. Its text is handed in by the caller instead.
const DATABASE: &str = "conversations.db";

/// Deletes those of `candidates` that nothing names any more, and returns how many went. `saved` hands over the text of what is
/// kept outside plain files, such as the conversations, piece by piece to its argument; no name may be split over two pieces. When
/// something that could name one cannot be read, nothing is deleted.
pub fn remove_unreferenced_attachments(
  data: &Path,
  candidates: Vec<PathBuf>,
  saved: impl FnOnce(&mut dyn FnMut(&str)) -> io::Result<()>,
) -> io::Result<usize> {
  let unnamed = unnamed_among(data, candidates, saved)?;
  Ok(unnamed.iter().filter(|file| fs::remove_file(file).is_ok()).count())
}

/// Those of `candidates` that nothing names. An error means that something could not be read, so none of them is known to be unused.
fn unnamed_among(data: &Path, candidates: Vec<PathBuf>, saved: impl FnOnce(&mut dyn FnMut(&str)) -> io::Result<()>) -> io::Result<Vec<PathBuf>> {
  // Reading everything that could name a copy is only worth it when there is a copy to name.
  if candidates.is_empty() {
    return Ok(candidates);
  }
  let mut unnamed: Vec<(PathBuf, Needles)> = candidates.into_iter().filter_map(|file| Needles::of(&file).map(|needles| (file, needles))).collect();
  // What was struck off before a failure does not matter: the failure leaves every copy where it is.
  saved(&mut |text| unnamed.retain(|(_, needles)| !needles.found_in(text.as_bytes())))?;
  let mut files = Vec::new();
  collect(data, false, &mut files)?;
  for folder in REFERRING {
    collect(&data.join(folder), true, &mut files)?;
  }
  files.retain(|file| !file.file_name().is_some_and(|name| name.to_string_lossy().starts_with(DATABASE)));
  for file in files {
    let contents = match fs::read(&file) {
      Ok(contents) => contents,
      // Gone since it was listed, so it names nothing.
      Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
      Err(error) => return Err(error),
    };
    unnamed.retain(|(_, needles)| !needles.found_in(&contents));
  }
  Ok(unnamed.into_iter().map(|(file, _)| file).collect())
}

/// Deletes the attachments nothing names that were made longer than `age` ago.
pub fn remove_old_attachments(data: &Path, age: Duration, saved: impl FnOnce(&mut dyn FnMut(&str)) -> io::Result<()>) -> io::Result<usize> {
  remove_unreferenced_attachments(data, older_than(data, age), saved)
}

/// The attachments [`remove_old_attachments`] would delete now, to say what a cleaning frees before it runs.
pub fn unused_attachments(data: &Path, age: Duration, saved: impl FnOnce(&mut dyn FnMut(&str)) -> io::Result<()>) -> io::Result<Vec<PathBuf>> {
  unnamed_among(data, older_than(data, age), saved)
}

/// The copies made longer than `age` ago.
fn older_than(data: &Path, age: Duration) -> Vec<PathBuf> {
  let now = SystemTime::now();
  // The name starts with the time the copy was made; the file's own times are those of the original.
  let old = attachments(data).into_iter().filter(|file| {
    let made = file.file_name().and_then(|name| name.to_str()?.split_once('-')?.0.parse::<u128>().ok());
    made.is_some_and(|made| now.duration_since(SystemTime::UNIX_EPOCH).is_ok_and(|now| now.as_nanos().saturating_sub(made) >= age.as_nanos()))
  });
  old.collect()
}

/// Every copy that is kept.
fn attachments(data: &Path) -> Vec<PathBuf> {
  let Ok(entries) = fs::read_dir(data.join("attachments")) else { return Vec::new() };
  entries.filter_map(|entry| Some(entry.ok()?.path())).filter(|path| path.is_file()).collect()
}

/// Adds the files of `folder`, also those further down when `deep`. A folder that is not there has none.
fn collect(folder: &Path, deep: bool, files: &mut Vec<PathBuf>) -> io::Result<()> {
  let entries = match fs::read_dir(folder) {
    Ok(entries) => entries,
    Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
    Err(error) => return Err(error),
  };
  for entry in entries {
    let entry = entry?;
    let kind = entry.file_type()?;
    if kind.is_file() {
      files.push(entry.path());
    } else if kind.is_dir() && deep {
      collect(&entry.path(), true, files)?;
    }
  }
  Ok(())
}
