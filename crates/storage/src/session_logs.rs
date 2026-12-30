//! The session logs the agents keep for the added sign-ins. An agent reads a log to go on with its session, so only old ones are
//! offered for removal. Everything else of a sign-in folder, such as the agent's memory and settings, stays.

use std::{
  collections::BTreeMap,
  fs, io,
  path::{Path, PathBuf},
  time::{Duration, SystemTime},
};

/// The logs of the sessions in the data directory `data` that nothing was written to for `age`: files and session folders.
pub fn old_session_logs(data: &Path, age: Duration) -> Vec<PathBuf> {
  let now = SystemTime::now();
  let mut found = Vec::new();
  for account in folders(&data.join("agent-accounts")) {
    // Claude keeps `<session>.jsonl` and a folder `<session>` beside it, which are one session and go together.
    for project in folders(&account.join("projects")) {
      let mut sessions: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
      for path in entries(&project) {
        let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
        let session = name.strip_suffix(".jsonl").unwrap_or(name);
        // Only names that are session ids, so that the memory folder of a project is never taken.
        if is_session_id(session) {
          sessions.entry(session.to_string()).or_default().push(path);
        }
      }
      found.extend(sessions.into_values().filter(|paths| paths.iter().all(|path| is_older(path, now, age))).flatten());
    }
    // Codex files its logs by date under `sessions`.
    rollouts(&account.join("sessions"), now, age, &mut found);
  }
  found
}

/// Removes what [`old_session_logs`] finds now, going on past a failure and returning the first one.
pub fn remove_session_logs(data: &Path, age: Duration) -> io::Result<()> {
  let mut failure = Ok(());
  for path in old_session_logs(data, age) {
    // A link is removed as a link, so nothing outside the data directory is touched.
    let folder = fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_dir());
    let removed = if folder { fs::remove_dir_all(&path) } else { fs::remove_file(&path) };
    failure = failure.and(removed);
  }
  failure
}

/// Adds the old Codex logs under `folder`; links are not followed.
fn rollouts(folder: &Path, now: SystemTime, age: Duration, found: &mut Vec<PathBuf>) {
  for path in entries(folder) {
    let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
    if is_folder(&path) {
      rollouts(&path, now, age, found);
    } else if name.starts_with("rollout-") && name.ends_with(".jsonl") && is_older(&path, now, age) {
      found.push(path);
    }
  }
}

/// Whether `name` has the shape of a session id: 36 hexadecimal digits and hyphens.
fn is_session_id(name: &str) -> bool {
  name.len() == 36 && name.chars().all(|character| character.is_ascii_hexdigit() || character == '-')
}

/// Whether nothing in `path` was written for `age`. What cannot be read counts as new, so that it stays.
fn is_older(path: &Path, now: SystemTime, age: Duration) -> bool {
  let Ok(metadata) = fs::symlink_metadata(path) else { return false };
  if metadata.is_dir() {
    // A folder's own time does not move when a file in it grows, so the files decide.
    return fs::read_dir(path).is_ok_and(|entries| entries.flatten().all(|entry| is_older(&entry.path(), now, age)));
  }
  metadata.modified().ok().and_then(|modified| now.duration_since(modified).ok()).is_some_and(|since| since > age)
}

/// What is in `folder`, or nothing when it cannot be read.
fn entries(folder: &Path) -> impl Iterator<Item = PathBuf> {
  fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path())
}

/// Whether `path` is a folder itself and not a link to one.
fn is_folder(path: &Path) -> bool {
  fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_dir())
}

/// The folders in `folder`.
fn folders(folder: &Path) -> impl Iterator<Item = PathBuf> {
  entries(folder).filter(|path| is_folder(path))
}
