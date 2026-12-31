//! Noticing what other running apps save. One observer serves every window of an app, and while nothing was written it asks the
//! file system only, so that an idle app does not go through every saved conversation each second.

use crate::{database, store, Conversation};
use std::{
  collections::HashMap,
  path::{Path, PathBuf},
  time::{Duration, Instant, SystemTime},
};

/// The longest a change can go unnoticed when the file times did not show it: the database is asked and the folder of the old
/// files is read this often anyway.
const FALLBACK: Duration = Duration::from_secs(10);

/// What changed since the look before.
#[derive(Default)]
pub struct Changes {
  /// The conversations that are new or were saved again, as they are now.
  pub changed: Vec<Conversation>,
  /// The ids of those that are gone.
  pub removed: Vec<String>,
}

/// The length and time of the database and of its log; a save changes one of them.
type Stamp = [Option<(u64, SystemTime)>; 2];

/// Follows the saved conversations of one folder.
pub struct Observer {
  folder: PathBuf,
  /// When each was last saved, as far as it has been handed out.
  seen: HashMap<String, u64>,
  /// The database files when `seen` was last brought up to date; `None` makes the next look ask the database.
  database: Option<Stamp>,
  asked: Instant,
  /// The time of the folder when its old files were last read: one that is added or replaced changes it.
  folder_time: Option<SystemTime>,
  scanned: Instant,
}

/// The length and time of one file.
fn stamp_of(path: &Path) -> Option<(u64, SystemTime)> {
  let metadata = std::fs::metadata(path).ok()?;
  Some((metadata.len(), metadata.modified().ok()?))
}

impl Observer {
  /// Starts from what is saved now. Made before the conversations are read, so that a save in between is reported.
  pub fn new(folder: &Path) -> Self {
    let now = Instant::now();
    let seen = store::revisions(folder).unwrap_or_default();
    Self { folder: folder.to_path_buf(), seen, database: None, asked: now, folder_time: None, scanned: now }
  }

  /// The folder that is followed.
  pub fn folder(&self) -> &Path {
    &self.folder
  }

  /// What was saved or deleted since the last look. A conversation that cannot be read now is not counted as seen, so the next
  /// look reads it again.
  pub fn look(&mut self) -> Changes {
    self.take_in_old_files();
    let database = self.folder.join(database::FILE);
    // Taken before the question, so that a save during it shows at the next look.
    let stamp: Stamp = [stamp_of(&database), stamp_of(&self.folder.join(format!("{}-wal", database::FILE)))];
    if self.database == Some(stamp) && self.asked.elapsed() < FALLBACK {
      return Changes::default();
    }
    // A database that cannot be read says nothing, so nothing counts as removed.
    let Ok(revisions) = store::revisions(&self.folder) else { return Changes::default() };
    self.asked = Instant::now();
    let mut changes = Changes { changed: Vec::new(), removed: self.seen.keys().filter(|id| !revisions.contains_key(*id)).cloned().collect() };
    changes.removed.iter().for_each(|id| {
      self.seen.remove(id);
    });
    let mut missed = false;
    for (id, saved) in revisions {
      if self.seen.get(&id) == Some(&saved) {
        continue;
      }
      match store::read(&self.folder, &id) {
        Ok(Some(mut conversation)) => {
          conversation.items.mark_read();
          changes.changed.push(conversation);
          self.seen.insert(id, saved);
        }
        // Deleted since the list was read, or unreadable for now: the next look asks again.
        Ok(None) | Err(_) => missed = true,
      }
    }
    self.database = (!missed).then_some(stamp);
    changes
  }

  /// Takes in what an earlier version of the app wrote, when the folder says something was written or the fallback is due.
  fn take_in_old_files(&mut self) {
    let folder_time = std::fs::metadata(&self.folder).and_then(|metadata| metadata.modified()).ok();
    if folder_time == self.folder_time && self.scanned.elapsed() < FALLBACK {
      return;
    }
    // What cannot be taken in is reported when the app starts; here the rows stay as they are.
    if store::take_in_all(&self.folder).is_ok() {
      self.folder_time = folder_time;
      self.scanned = Instant::now();
    }
  }
}
