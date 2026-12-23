//! The turn-taking on files: a file that one conversation changed stays with it until its turn ends, and the others that want to
//! change it wait in line. Conversations may run in several windows and apps, so the line is kept in files, and file locks tell who
//! is still there; what a closed or crashed app held is free at once. One folder serves every conversation:
//!
//! ```text
//! <folder>/<file>.lock                  locked by the conversation that has the file
//! <folder>/<file>.holder                its id and title
//! <folder>/<file>.<since>.<id>.wait     locked by a conversation in line for the file
//! ```

use std::{
  collections::HashMap,
  fs::{self, File, OpenOptions},
  path::{Path, PathBuf},
  time::{SystemTime, UNIX_EPOCH},
};

/// How many conversations are followed when looking for a circle of them waiting for each other.
const CIRCLE_LIMIT: usize = 32;

/// The answer to asking for a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Turn {
  /// The file is this conversation's until it releases it.
  Granted,
  /// Another conversation has it; the text is that one's title.
  Waiting(String),
  /// The one that has it waits, directly or through others, for this one. Waiting would never end, so the change goes ahead.
  Circle,
}

/// The place of this conversation in the line of one file.
struct Ticket {
  path: PathBuf,
  /// Holds the lock that shows the place is still taken.
  _file: File,
}

// Leaving the line removes the file that marked the place.
impl Drop for Ticket {
  /// Removes the mark of the place.
  fn drop(&mut self) {
    let _ = fs::remove_file(&self.path);
  }
}

/// The files one conversation has or waits for.
pub struct EditLocks {
  folder: PathBuf,
  owner: String,
  held: HashMap<PathBuf, File>,
  tickets: HashMap<PathBuf, Ticket>,
}

// Asking for files and giving them back.
impl EditLocks {
  /// The locks of the conversation with the id `owner`, kept in `folder`.
  pub fn new(folder: PathBuf, owner: String) -> Self {
    Self { folder, owner, held: HashMap::new(), tickets: HashMap::new() }
  }

  /// Takes `file` for this conversation, or puts it in line. Asked again and again while waiting. A folder that cannot be written
  /// grants everything: the line is a convenience and must never stop the work.
  pub fn claim(&mut self, file: &Path, title: &str) -> Turn {
    if self.held.contains_key(file) {
      return Turn::Granted;
    }
    self.try_claim(file, title).unwrap_or(Turn::Granted)
  }

  /// The files this conversation has.
  pub fn held(&self) -> Vec<PathBuf> {
    self.held.keys().cloned().collect()
  }

  /// Gives up the place in the line of `file`, after the wish to change it was taken back.
  pub fn forget(&mut self, file: &Path) {
    self.tickets.remove(file);
  }

  /// Gives back every file and leaves every line.
  pub fn release(&mut self) {
    // The names go first, while the locks still keep others from writing theirs.
    for file in self.held.keys() {
      let _ = fs::remove_file(self.folder.join(format!("{}.holder", key(file))));
    }
    self.held.clear();
    self.tickets.clear();
  }

  /// `claim` for a folder that can be written.
  fn try_claim(&mut self, file: &Path, title: &str) -> std::io::Result<Turn> {
    fs::create_dir_all(&self.folder)?;
    let key = key(file);
    let lock = open(&self.folder.join(format!("{key}.lock")))?;
    // Who has waited longer goes first, so that a newcomer never overtakes the line.
    let ahead = self.ahead(&key, self.tickets.get(file).map(|ticket| ticket.path.as_path()));
    if ahead.is_none() && lock.try_lock().is_ok() {
      fs::write(self.folder.join(format!("{key}.holder")), format!("{}\n{title}", self.owner))?;
      self.held.insert(file.to_owned(), lock);
      self.tickets.remove(file);
      return Ok(Turn::Granted);
    }
    // The one that has the file, else the first in line for it.
    let (owner, holder) = self.holder(&key).or_else(|| ahead.map(|owner| (owner, String::new()))).unwrap_or_default();
    if self.circles(&owner) {
      self.tickets.remove(file);
      return Ok(Turn::Circle);
    }
    if !self.tickets.contains_key(file) {
      let since = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_nanos());
      let path = self.folder.join(format!("{key}.{since:032}.{}.wait", self.owner));
      let mark = open(&path)?;
      mark.lock()?;
      self.tickets.insert(file.to_owned(), Ticket { path, _file: mark });
    }
    Ok(Turn::Waiting(holder))
  }

  /// The id and title of the conversation that has the file of `key`.
  fn holder(&self, key: &str) -> Option<(String, String)> {
    if !taken(&self.folder.join(format!("{key}.lock"))) {
      return None;
    }
    let text = fs::read_to_string(self.folder.join(format!("{key}.holder"))).ok()?;
    let (owner, title) = text.split_once('\n')?;
    Some((owner.to_string(), title.to_string()))
  }

  /// The places that are still taken, each as the key of the file, the id of who waits and the path of the mark, oldest first per
  /// file. Marks left by an app that is gone are removed.
  fn line(&self) -> Vec<(String, String, PathBuf)> {
    let Ok(entries) = fs::read_dir(&self.folder) else { return Vec::new() };
    let mut line: Vec<(String, String, PathBuf)> = entries
      .filter_map(Result::ok)
      .filter_map(|entry| {
        let path = entry.path();
        let name = path.file_name()?.to_str()?.strip_suffix(".wait")?.to_string();
        let mut parts = name.splitn(3, '.');
        let (key, owner) = (parts.next()?.to_string(), parts.nth(1)?.to_string());
        if !taken(&path) {
          let _ = fs::remove_file(&path);
          return None;
        }
        Some((key, owner, path))
      })
      .collect();
    // The time in the name has a fixed width, so the names sort by it.
    line.sort_by(|a, b| a.2.cmp(&b.2));
    line
  }

  /// Who waits for the file of `key` since before this conversation, whose own place is `mine`.
  fn ahead(&self, key: &str, mine: Option<&Path>) -> Option<String> {
    let first = self.line().into_iter().find(|(file, _, _)| file == key)?;
    (first.1 != self.owner && mine != Some(first.2.as_path())).then_some(first.1)
  }

  /// Whether `owner` waits for a file of this conversation, itself or through the ones it waits for.
  fn circles(&self, owner: &str) -> bool {
    let line = self.line();
    let mut next = vec![owner.to_string()];
    for _ in 0..CIRCLE_LIMIT {
      let Some(waiter) = next.pop() else { return false };
      for (key, _, _) in line.iter().filter(|(_, id, _)| *id == waiter) {
        match self.holder(key) {
          Some((holder, _)) if holder == self.owner => return true,
          Some((holder, _)) => next.push(holder),
          None => {}
        }
      }
    }
    false
  }
}

// A conversation that goes away leaves nothing behind.
impl Drop for EditLocks {
  /// Gives everything back.
  fn drop(&mut self) {
    self.release();
  }
}

/// Opens a file of the line, making it first.
fn open(path: &Path) -> std::io::Result<File> {
  OpenOptions::new().create(true).truncate(false).read(true).write(true).open(path)
}

/// Whether somebody holds the lock of a file.
fn taken(path: &Path) -> bool {
  let Ok(file) = OpenOptions::new().read(true).open(path) else { return false };
  // A shared try does not keep another reader from looking at the same moment.
  file.try_lock_shared().is_err()
}

/// The name a file goes by in the folder. It is FNV-1a, which every version of the app computes alike.
fn key(file: &Path) -> String {
  // Two spellings of one file, such as through a linked folder, must give one name; a file that is yet to be made has none.
  let parent = file.parent().and_then(|parent| parent.canonicalize().ok());
  let file = match (parent, file.file_name()) {
    (Some(parent), Some(name)) => parent.join(name),
    _ => file.to_owned(),
  };
  let hash =
    file.as_os_str().as_encoded_bytes().iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3));
  format!("{hash:016x}")
}
