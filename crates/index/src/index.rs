//! The file index of a project: every file that Git's ignore rules let through, with its size and time of change.
//!
//! The index is saved in a cache folder. Opening the project again reads that file and checks it with one `stat` per folder and per
//! ignore file: a folder's time of change moves when something in it is created, deleted or renamed. If nothing moved, the saved
//! index is used as it is, without walking the tree; if something did, the tree is walked again in parallel and saved.

use crate::Touched;
use ignore::{WalkBuilder, WalkState};
use std::{
  fs, io,
  path::{Path, PathBuf},
  sync::{
    atomic::{AtomicUsize, Ordering},
    mpsc,
  },
  time::{SystemTime, UNIX_EPOCH},
};

const MAGIC: &[u8; 4] = b"VKIX";
const VERSION: u32 = 1;

/// Numbers the temporary files of concurrent saves.
static SAVES: AtomicUsize = AtomicUsize::new(0);

/// One file of the project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEntry {
  /// The path below the project folder.
  pub path: PathBuf,
  pub size: u64,
  /// Nanoseconds since 1970 when the file last changed; 0 when the platform does not say.
  pub modified: i64,
}

/// The files of a project, in path order, and what to check to know whether they are still the files there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectIndex {
  /// Return the project path that owns the indexed entries.
  root: PathBuf,
  files: Vec<FileEntry>,
  /// The folders and ignore files whose change means the files may have changed, with their times of change (`-1`: absent).
  stamps: Vec<(PathBuf, i64)>,
}

/// What is known about the saved index of a project, for showing it and deciding whether to rebuild it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexInfo {
  /// Where the index is kept.
  pub path: PathBuf,
  /// There is a saved index that can be read.
  pub saved: bool,
  /// The folders and ignore files are as they were when it was made, so it is used as it is.
  pub fresh: bool,
  /// How many files it lists, and how many bytes they add up to.
  pub files: usize,
  pub total_bytes: u64,
  /// The size of the saved index itself.
  pub saved_bytes: u64,
  /// When the index was saved.
  pub saved_at: Option<SystemTime>,
}

/// An index that was opened, and where it came from.
pub struct Opened {
  pub index: ProjectIndex,
  /// The saved index was still right and no walk was needed.
  pub from_cache: bool,
}

impl ProjectIndex {
  /// Walks the project and builds its index.
  pub fn scan(root: &Path) -> Self {
    let (sender, receiver) = mpsc::channel();
    walker(root).build_parallel().run(|| {
      let sender = sender.clone();
      Box::new(move |entry| {
        if let Ok(entry) = entry {
          if let Some(kind) = entry.file_type() {
            let metadata = entry.metadata().ok();
            let _ =
              sender.send((entry.into_path(), kind.is_dir(), metadata.as_ref().map_or(0, fs::Metadata::len), metadata.as_ref().map_or(0, modified)));
          }
        }
        WalkState::Continue
      })
    });
    drop(sender);
    let mut files = Vec::new();
    let mut stamps = vec![(PathBuf::new(), stamp(root))];
    for (path, is_dir, size, modified) in receiver {
      let Ok(relative) = path.strip_prefix(root) else { continue };
      if relative.as_os_str().is_empty() {
        continue;
      }
      if is_dir {
        stamps.push((relative.to_path_buf(), modified));
      } else {
        if relative.file_name().is_some_and(|name| name == ".gitignore") {
          stamps.push((relative.to_path_buf(), modified));
        }
        files.push(FileEntry { path: relative.to_path_buf(), size, modified });
      }
    }
    // The file that Git keeps its own ignore rules in.
    let exclude = PathBuf::from(".git/info/exclude");
    let exclude_stamp = stamp(&root.join(&exclude));
    stamps.push((exclude, exclude_stamp));
    files.sort_unstable_by(|left, right| left.path.cmp(&right.path));
    stamps.sort_unstable_by(|left, right| left.0.cmp(&right.0));
    Self { root: root.to_path_buf(), files, stamps }
  }

  /// The index of the project: the saved one if it is still right, else a new walk, saved for next time. A failure to save is
  /// not an error: the index is only a cache.
  pub fn open(cache_dir: &Path, root: &Path) -> Opened {
    if let Some(saved) = Self::load(cache_dir, root).filter(Self::is_fresh) {
      return Opened { index: saved, from_cache: true };
    }
    let index = Self::scan(root);
    let _ = index.save(cache_dir);
    Opened { index, from_cache: false }
  }

  /// Whether `relative` is one of the listed files.
  pub(crate) fn lists(&self, relative: &Path) -> bool {
    self.files.binary_search_by(|file| file.path.as_path().cmp(relative)).is_ok()
  }

  /// The nearest folder at or above `relative` that the index lists, which is where a change below it shows.
  pub(crate) fn known_folder(&self, relative: &Path) -> Option<PathBuf> {
    relative.ancestors().find(|folder| self.stamps.binary_search_by(|(path, _)| path.as_path().cmp(folder)).is_ok()).map(Path::to_path_buf)
  }

  /// Read one listed folder again: its own files, folders that are new (with all they hold) and folders that are gone. Returns
  /// what changed: the files, only the listed folders, or nothing. Ignored files and folders are left out as in a full walk.
  pub(crate) fn reread(&mut self, folder: &Path) -> Touched {
    let directory = self.root.join(folder);
    if !directory.is_dir() {
      // Its parent reports it as gone.
      return folder.parent().map_or(Touched::Nothing, |parent| self.reread(parent));
    }
    let before = (self.files.clone(), self.stamps.clone());
    let mut present = std::collections::BTreeSet::new();
    let mut files = Vec::new();
    let mut added = Vec::new();
    for entry in walker(&directory).max_depth(Some(1)).build().flatten() {
      let Ok(relative) = entry.path().strip_prefix(&self.root).map(Path::to_path_buf) else { continue };
      let (Some(kind), Ok(metadata)) = (entry.file_type(), entry.metadata()) else { continue };
      if entry.depth() == 0 {
        self.set_stamp(relative, modified(&metadata));
        continue;
      }
      present.insert(relative.clone());
      if !kind.is_dir() {
        files.push(FileEntry { path: relative, size: metadata.len(), modified: modified(&metadata) });
      } else if self.stamps.binary_search_by(|(path, _)| path.cmp(&relative)).is_err() {
        added.push(relative);
      }
    }
    // Forget the folder's own files, and everything below what is no longer in it.
    let gone = |path: &Path| path.strip_prefix(folder).ok().and_then(|rest| rest.components().next()).map(|first| folder.join(first));
    self.files.retain(|file| file.path.parent() != Some(folder) && gone(&file.path).is_none_or(|child| present.contains(&child)));
    self.stamps.retain(|(path, _)| {
      // Ignore files are stamped besides the folders; a stamp for Git's own rules is below a folder that is never listed.
      path.starts_with(".git") || gone(path).is_none_or(|child| present.contains(&child))
    });
    for new in added {
      for entry in walker(&self.root.join(&new)).build().flatten() {
        let Ok(relative) = entry.path().strip_prefix(&self.root).map(Path::to_path_buf) else { continue };
        let (Some(kind), Ok(metadata)) = (entry.file_type(), entry.metadata()) else { continue };
        if kind.is_dir() {
          self.set_stamp(relative, modified(&metadata));
        } else {
          if relative.file_name().is_some_and(|name| name == ".gitignore") {
            self.set_stamp(relative.clone(), modified(&metadata));
          }
          files.push(FileEntry { path: relative, size: metadata.len(), modified: modified(&metadata) });
        }
      }
    }
    self.files.extend(files);
    self.files.sort_unstable_by(|left, right| left.path.cmp(&right.path));
    // A folder's time of change alone is not a change of what is listed.
    if before.0 != self.files {
      Touched::Repository
    } else if !before.1.iter().map(|(path, _)| path).eq(self.stamps.iter().map(|(path, _)| path)) {
      Touched::Tree
    } else {
      Touched::Nothing
    }
  }

  /// Record a folder's or ignore file's time of change, keeping the list in order.
  fn set_stamp(&mut self, path: PathBuf, time: i64) {
    match self.stamps.binary_search_by(|(known, _)| known.cmp(&path)) {
      Ok(at) => self.stamps[at].1 = time,
      Err(at) => self.stamps.insert(at, (path, time)),
    }
  }

  /// Whether the folders and ignore files are as they were when the index was made.
  pub fn is_fresh(&self) -> bool {
    self.stamps.iter().all(|(path, saved)| stamp(&self.root.join(path)) == *saved)
  }

  /// Return the project path that owns the indexed entries.
  pub fn root(&self) -> &Path {
    &self.root
  }

  /// Every file, by path below the project folder.
  pub fn files(&self) -> &[FileEntry] {
    &self.files
  }

  /// The full paths of the files, in path order.
  pub fn paths(&self) -> impl Iterator<Item = PathBuf> + '_ {
    self.files.iter().map(|file| self.root.join(&file.path))
  }

  /// What the saved index of `root` looks like now. Reads the saved file and checks it against the folders; it does not walk the tree.
  pub fn info(cache_dir: &Path, root: &Path) -> IndexInfo {
    let path = Self::cache_file(cache_dir, root);
    let metadata = fs::metadata(&path).ok();
    let saved_bytes = metadata.as_ref().map_or(0, fs::Metadata::len);
    let saved_at = metadata.and_then(|metadata| metadata.modified().ok());
    match Self::load(cache_dir, root) {
      Some(index) => IndexInfo {
        path,
        saved: true,
        fresh: index.is_fresh(),
        files: index.files.len(),
        total_bytes: index.files.iter().map(|file| file.size).sum(),
        saved_bytes,
        saved_at,
      },
      None => IndexInfo { path, saved: false, fresh: false, files: 0, total_bytes: 0, saved_bytes, saved_at },
    }
  }

  /// Walks the project again whatever the saved index says, saves the result and returns it.
  pub fn rebuild(cache_dir: &Path, root: &Path) -> io::Result<Self> {
    let index = Self::scan(root);
    index.save(cache_dir)?;
    Ok(index)
  }

  /// Deletes the saved index of `root`. Returns whether there was one. The next time the project is opened it is walked again.
  pub fn remove(cache_dir: &Path, root: &Path) -> io::Result<bool> {
    match fs::remove_file(Self::cache_file(cache_dir, root)) {
      Ok(()) => Ok(true),
      Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
      Err(error) => Err(error),
    }
  }

  /// Where the index of `root` is kept inside `cache_dir`.
  pub fn cache_file(cache_dir: &Path, root: &Path) -> PathBuf {
    cache_dir.join(format!("{:016x}.idx", fnv(&path_bytes(root))))
  }

  /// Persist the file list and the metadata needed to reject stale cache entries.
  pub fn save(&self, cache_dir: &Path) -> io::Result<()> {
    fs::create_dir_all(cache_dir)?;
    let mut out = Vec::with_capacity(64 + self.files.len() * 48);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&VERSION.to_le_bytes());
    put_bytes(&mut out, &path_bytes(&self.root));
    out.extend_from_slice(&(self.stamps.len() as u32).to_le_bytes());
    for (path, time) in &self.stamps {
      put_bytes(&mut out, &path_bytes(path));
      out.extend_from_slice(&time.to_le_bytes());
    }
    out.extend_from_slice(&(self.files.len() as u32).to_le_bytes());
    for file in &self.files {
      put_bytes(&mut out, &path_bytes(&file.path));
      out.extend_from_slice(&file.size.to_le_bytes());
      out.extend_from_slice(&file.modified.to_le_bytes());
    }
    // Written beside the file and moved over it, so that a crash never leaves half an index. The temporary name is this call's own:
    // the background refresh and a search may save the same project's index at the same time.
    let target = Self::cache_file(cache_dir, &self.root);
    let temporary = target.with_extension(format!("{}-{}.tmp", std::process::id(), SAVES.fetch_add(1, Ordering::Relaxed)));
    fs::write(&temporary, out)?;
    fs::rename(&temporary, target).inspect_err(|_| {
      let _ = fs::remove_file(&temporary);
    })
  }

  /// The saved index of `root`; `None` when there is none, it is damaged, or it belongs to another version or folder.
  pub fn load(cache_dir: &Path, root: &Path) -> Option<Self> {
    let data = fs::read(Self::cache_file(cache_dir, root)).ok()?;
    let mut input = Reader(&data);
    if input.take(4)? != MAGIC || u32::from_le_bytes(input.take(4)?.try_into().ok()?) != VERSION {
      return None;
    }
    if read_path(input.bytes()?)? != root {
      return None;
    }
    let stamp_count = input.u32()? as usize;
    let mut stamps = Vec::with_capacity(stamp_count.min(1 << 20));
    for _ in 0..stamp_count {
      let path = read_path(input.bytes()?)?;
      stamps.push((path, input.i64()?));
    }
    let file_count = input.u32()? as usize;
    let mut files = Vec::with_capacity(file_count.min(1 << 22));
    for _ in 0..file_count {
      let path = read_path(input.bytes()?)?;
      files.push(FileEntry { path, size: input.u64()?, modified: input.i64()? });
    }
    input.0.is_empty().then_some(Self { root: root.to_path_buf(), files, stamps })
  }
}

/// A walk of a folder that leaves out what Git ignores, and Git's own folder.
fn walker(folder: &Path) -> WalkBuilder {
  let mut builder = WalkBuilder::new(folder);
  builder.hidden(false).git_ignore(true).git_exclude(true).require_git(false).follow_links(false).filter_entry(|entry| entry.file_name() != ".git");
  builder
}

/// The time of change of a file or folder in nanoseconds since 1970; -1 when it is not there.
fn stamp(path: &Path) -> i64 {
  fs::metadata(path).map_or(-1, |metadata| modified(&metadata))
}

/// Convert filesystem modification time into the timestamp stored in the index.
fn modified(metadata: &fs::Metadata) -> i64 {
  metadata.modified().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok()).map_or(0, |time| time.as_nanos() as i64)
}

/// Hash cache identity bytes with a stable algorithm across runs.
fn fnv(bytes: &[u8]) -> u64 {
  bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3))
}

/// Encode a byte field with its length so it can be decoded without delimiters.
fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
  out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
  out.extend_from_slice(bytes);
}

/// Reads the saved format, giving `None` instead of panicking on a short or damaged file.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
  /// Consume exactly the requested number of bytes or reject a truncated index.
  fn take(&mut self, count: usize) -> Option<&'a [u8]> {
    let (head, tail) = self.0.split_at_checked(count)?;
    self.0 = tail;
    Some(head)
  }

  /// Decode the next four bytes in the index's little-endian representation.
  fn u32(&mut self) -> Option<u32> {
    Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
  }

  /// Decode the next unsigned 64-bit value in the cached index.
  fn u64(&mut self) -> Option<u64> {
    Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
  }

  /// Decode the next signed 64-bit timestamp in the cached index.
  fn i64(&mut self) -> Option<i64> {
    Some(i64::from_le_bytes(self.take(8)?.try_into().ok()?))
  }

  /// Read one length-prefixed field from the cached index.
  fn bytes(&mut self) -> Option<&'a [u8]> {
    let length = self.u32()? as usize;
    self.take(length)
  }
}

/// Keep the Unix cache format and borrow its native path bytes.
#[cfg(unix)]
fn path_bytes(path: &Path) -> std::borrow::Cow<'_, [u8]> {
  path.as_os_str().as_encoded_bytes().into()
}

/// Reconstruct a Unix cache path, including bytes outside UTF-8.
#[cfg(unix)]
fn read_path(bytes: &[u8]) -> Option<PathBuf> {
  use std::os::unix::ffi::OsStringExt as _;

  Some(std::ffi::OsString::from_vec(bytes.to_vec()).into())
}

/// Store Windows cache paths as little-endian native UTF-16 code units.
#[cfg(windows)]
fn path_bytes(path: &Path) -> Vec<u8> {
  use std::os::windows::ffi::OsStrExt as _;

  path.as_os_str().encode_wide().flat_map(u16::to_le_bytes).collect()
}

/// Decode a complete sequence of Windows path code units.
#[cfg(windows)]
fn read_path(bytes: &[u8]) -> Option<PathBuf> {
  use std::os::windows::ffi::OsStringExt as _;

  let (units, remainder) = bytes.as_chunks::<2>();
  if !remainder.is_empty() {
    return None;
  }
  let wide: Vec<_> = units.iter().copied().map(u16::from_le_bytes).collect();
  Some(std::ffi::OsString::from_wide(&wide).into())
}
