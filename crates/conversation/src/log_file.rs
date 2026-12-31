//! One session log as far as it was read. A log only grows while its session runs, so a later scan reads what was added to
//! it; anything else, such as another file at its path or a shorter one, has it read again from the start.

use crate::{Entry, Line, Reading};
use std::{
  fs::{File, Metadata},
  hash::{DefaultHasher, Hasher as _},
  io::{self, BufRead as _, BufReader, Read as _, Seek as _, SeekFrom},
  path::Path,
  time::SystemTime,
};

/// How much of the start and of the end of what was read is compared before reading on.
const CHECKED: u64 = 4096;

/// The state one log is gone on with.
#[derive(Default)]
pub(crate) struct LogFile {
  /// When the file had last changed as it was read; `None` before the first reading.
  modified: Option<SystemTime>,
  /// Which file that was, so that another one put at the same path is noticed.
  identity: Option<(u64, u64)>,
  /// How many bytes were read.
  length: u64,
  /// Hashes of the start and the end of those bytes.
  marks: [u64; 2],
  /// The bytes after the last line break: a line that may still be being written.
  partial: Vec<u8>,
  /// What the complete lines said.
  reading: Reading,
  /// What the partial line says as it stands. It is not taken in, since the line is read again once it is complete.
  tail: Line,
}

/// Reading a log, and going on with it.
impl LogFile {
  /// Whether the file is as it was last read, so that it need not be opened.
  pub(crate) fn is_fresh(&self, modified: SystemTime, length: u64) -> bool {
    // The identity is not asked for here: the walk over the folders only tells time and length.
    self.modified == Some(modified) && self.length == length
  }

  /// Reads what was added to the file, or all of it when it is not the file read before. Returns how many bytes were read.
  pub(crate) fn update(&mut self, path: &Path, session: &str, read: fn(&str, &str, &Reading) -> Line) -> io::Result<u64> {
    let mut file = File::open(path)?;
    // Asked of the open file, so that it describes what is about to be read even if the path is given to another one.
    let metadata = file.metadata()?;
    let (length, identity) = (metadata.len(), identity(&metadata));
    let mut bytes = 0;
    // Only a longer file can have been appended to; the same length with another time means it was written anew.
    let mut appended = self.modified.is_some() && identity == self.identity && length > self.length;
    if appended {
      let (marks, checked) = marks(&mut file, self.length)?;
      bytes += checked;
      appended = marks == self.marks;
    }
    if !appended {
      *self = Self::default();
    }

    // Reading stops at the length asked for above: what is written meanwhile belongs to the next scan.
    file.seek(SeekFrom::Start(self.length))?;
    let mut added = BufReader::new((&mut file).take(length - self.length));
    loop {
      let count = added.read_until(b'\n', &mut self.partial)?;
      bytes += count as u64;
      self.length += count as u64;
      if self.partial.last() != Some(&b'\n') {
        break;
      }
      // A line that is not UTF-8 is read with the rest of the file left readable.
      let line = read(&String::from_utf8_lossy(&self.partial[..self.partial.len() - 1]), session, &self.reading);
      self.reading.apply(line);
      self.partial.clear();
    }
    // One long line must not leave its room behind in every cached log.
    self.partial.shrink_to_fit();
    // A last line without a break counts when it is already whole, as it does to a reader of the complete file.
    self.tail = read(&String::from_utf8_lossy(&self.partial), session, &self.reading);

    let (marks, checked) = marks(&mut file, self.length)?;
    self.marks = marks;
    self.identity = identity;
    self.modified = metadata.modified().ok();
    Ok(bytes + checked)
  }

  /// The replies of the log, the one of its last line included.
  pub(crate) fn entries(&self) -> impl Iterator<Item = &Entry> {
    // The last line may be a later block of a reply already read, whose count it then replaces.
    let tail = self.tail.entry.as_ref();
    let replaced = tail.and_then(|entry| entry.key.as_ref()).and_then(|key| self.reading.places.get(key).copied());
    let added = tail.filter(|_| replaced.is_none());
    // A partly written total counts as unknown until the last line, or a later one, covers it.
    let pending = self.tail.pending.as_ref().or_else(|| self.reading.pending.as_ref().filter(|_| self.tail.total.is_none()));
    let read = self.reading.entries.iter().enumerate().map(move |(at, entry)| tail.filter(|_| replaced == Some(at)).unwrap_or(entry));
    read.chain(added).chain(pending)
  }
}

/// Hashes of the first and the last bytes before `end`, and how many bytes were read for them.
fn marks(file: &mut File, end: u64) -> io::Result<([u64; 2], u64)> {
  let length = end.min(CHECKED);
  let mut marks = [0; 2];
  let mut buffer = vec![0; length as usize];
  for (mark, from) in marks.iter_mut().zip([0, end - length]) {
    file.seek(SeekFrom::Start(from))?;
    file.read_exact(&mut buffer)?;
    let mut hasher = DefaultHasher::new();
    hasher.write(&buffer);
    *mark = hasher.finish();
  }
  Ok((marks, length * 2))
}

/// The device and file number, which stay with a file as it grows and differ for one that replaced it.
#[cfg(unix)]
fn identity(metadata: &Metadata) -> Option<(u64, u64)> {
  use std::os::unix::fs::MetadataExt as _;

  Some((metadata.dev(), metadata.ino()))
}

/// Other systems do not tell it through the standard library; the compared bytes have to do there.
#[cfg(not(unix))]
fn identity(_metadata: &Metadata) -> Option<(u64, u64)> {
  None
}
