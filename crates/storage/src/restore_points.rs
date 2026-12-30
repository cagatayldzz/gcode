//! Restore points: a copy of every file a restore is about to replace, made before the first write, so a restore that went wrong, or was
//! the wrong one, can be undone. A restore point is a folder in `restore-points/` of the data folder:
//!
//! ```text
//! restore-points/<id>/journal.json   the state (`applying`, `done` or `undone`), the time and the files with whether each existed
//! restore-points/<id>/files/<path>   the copy of each file that existed
//! restore-points/<id>/secrets.sealed written by the hosting crate when the restore also replaces secrets
//! ```
//!
//! A restore marks its point `applying` before the first write and `done` after the last. A point still `applying` at the next start means
//! the process died halfway: [`recover`] puts every file back, so the data folder is whole again. Each file is replaced atomically, so
//! a file is always either the old one or the new one.

use serde_json::{json, Value};
use std::{
  fs, io,
  path::{Component, Path, PathBuf},
};

/// How many finished restore points are kept; older ones are removed.
pub const KEPT_RESTORE_POINTS: usize = 5;

/// The folder of the restore points inside the data folder.
const FOLDER: &str = "restore-points";

/// The file that records the state of a point.
const JOURNAL: &str = "journal.json";

/// The folder of the copies inside a point.
const FILES: &str = "files";

/// Where a restore is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PointState {
  /// Files are being replaced; a point that stays here was interrupted.
  Applying,
  /// The restore finished; the point can undo it.
  Done,
  /// The restore was undone (or rolled back).
  Undone,
}

impl PointState {
  /// The name written in the journal.
  fn name(self) -> &'static str {
    match self {
      Self::Applying => "applying",
      Self::Done => "done",
      Self::Undone => "undone",
    }
  }

  /// The state a journal names; an unknown name is read as interrupted, which is the safe reading (it is rolled back).
  fn from_name(name: &str) -> Self {
    match name {
      "done" => Self::Done,
      "undone" => Self::Undone,
      _ => Self::Applying,
    }
  }
}

/// A restore point as listed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RestorePoint {
  /// Names the folder; sorts by time.
  pub id: String,
  /// When the restore started, in seconds since the epoch.
  pub created: u64,
  pub state: PointState,
  /// The files the restore replaced, relative to the data folder, with whether each existed before.
  pub files: Vec<(String, bool)>,
  /// Whether the hosting crate saved the secrets in this point.
  pub secrets: bool,
}

/// The folder that holds every restore point.
pub fn points_dir(data_dir: &Path) -> PathBuf {
  data_dir.join(FOLDER)
}

/// The folder of one restore point.
pub fn point_dir(data_dir: &Path, id: &str) -> PathBuf {
  points_dir(data_dir).join(id)
}

/// Whether a relative path stays inside the data folder: no root, no `..`, nothing empty.
fn is_inside(relative: &str) -> bool {
  !relative.is_empty() && Path::new(relative).components().all(|part| matches!(part, Component::Normal(_)))
}

/// Creates a folder that only the user can enter.
#[cfg(unix)]
fn private_dir(path: &Path) -> io::Result<()> {
  use std::os::unix::fs::DirBuilderExt as _;
  fs::DirBuilder::new().recursive(true).mode(0o700).create(path)
}

/// Creates a folder; other systems give a folder the permissions of its parent.
#[cfg(not(unix))]
fn private_dir(path: &Path) -> io::Result<()> {
  fs::create_dir_all(path)
}

/// Writes a journal.
fn write_journal(dir: &Path, id: &str, created: u64, state: PointState, files: &[(String, bool)]) -> io::Result<()> {
  let list: Vec<Value> = files.iter().map(|(path, existed)| json!({ "path": path, "existed": existed })).collect();
  let value = json!({ "id": id, "created": created, "state": state.name(), "files": list });
  let text = serde_json::to_string_pretty(&value).map_err(io::Error::other)?;
  crate::write_private(&dir.join(JOURNAL), text.as_bytes())
}

/// Reads the journal of a point folder; a folder without a readable journal is not a point.
fn read_point(dir: &Path) -> Option<RestorePoint> {
  let value: Value = serde_json::from_str(&fs::read_to_string(dir.join(JOURNAL)).ok()?).ok()?;
  let files = value
    .get("files")?
    .as_array()?
    .iter()
    .filter_map(|item| Some((item.get("path")?.as_str()?.to_owned(), item.get("existed")?.as_bool()?)))
    .filter(|(path, _)| is_inside(path))
    .collect();
  Some(RestorePoint {
    id: value.get("id")?.as_str()?.to_owned(),
    created: value.get("created").and_then(Value::as_u64).unwrap_or(0),
    state: PointState::from_name(value.get("state").and_then(Value::as_str).unwrap_or("")),
    files,
    secrets: dir.join("secrets.sealed").is_file(),
  })
}

/// The restore points, newest first.
pub fn list(data_dir: &Path) -> Vec<RestorePoint> {
  let Ok(entries) = fs::read_dir(points_dir(data_dir)) else { return Vec::new() };
  let mut points: Vec<RestorePoint> = entries.filter_map(Result::ok).filter_map(|entry| read_point(&entry.path())).collect();
  points.sort_by(|a, b| b.id.cmp(&a.id));
  points
}

/// Starts a restore point for the files (relative to the data folder) that a restore is about to replace: copies those that exist and
/// records the state as `applying`. `now` is the time in seconds since the epoch.
pub fn begin(data_dir: &Path, relative: &[String], now: u64) -> io::Result<RestorePoint> {
  // The time keeps the ids in order; a counter keeps two restores in the same second apart.
  let mut id = format!("{}-{now:012}", crate::file_stamp(now));
  let mut number = 2;
  while point_dir(data_dir, &id).exists() {
    id = format!("{}-{now:012}-{number}", crate::file_stamp(now));
    number += 1;
  }
  let dir = point_dir(data_dir, &id);
  private_dir(&dir.join(FILES))?;
  let mut files = Vec::new();
  for path in relative {
    if !is_inside(path) {
      return Err(io::Error::new(io::ErrorKind::InvalidInput, "A restore point cannot hold a path outside the data folder."));
    }
    let source = data_dir.join(path);
    let existed = source.is_file();
    if existed {
      let copy = dir.join(FILES).join(path);
      if let Some(parent) = copy.parent() {
        private_dir(parent)?;
      }
      crate::write_private(&copy, &fs::read(&source)?)?;
    }
    files.push((path.clone(), existed));
  }
  write_journal(&dir, &id, now, PointState::Applying, &files)?;
  Ok(RestorePoint { id, created: now, state: PointState::Applying, files, secrets: false })
}

/// Marks a point finished and removes the oldest ones beyond [`KEPT_RESTORE_POINTS`]. Returns the ids that were removed, so the caller can
/// forget anything it keeps elsewhere for them (the key of a sealed copy of the secrets).
pub fn finish(data_dir: &Path, id: &str) -> io::Result<Vec<String>> {
  let point = read_point(&point_dir(data_dir, id)).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "The restore point is gone."))?;
  write_journal(&point_dir(data_dir, id), id, point.created, PointState::Done, &point.files)?;
  let mut removed = Vec::new();
  for old in list(data_dir).into_iter().filter(|point| point.state != PointState::Applying).skip(KEPT_RESTORE_POINTS) {
    if fs::remove_dir_all(point_dir(data_dir, &old.id)).is_ok() {
      removed.push(old.id);
    }
  }
  Ok(removed)
}

/// Puts the files of a point back: a file that existed gets its copy, a file that did not exist is removed. Returns how many files it
/// touched. Every file is replaced atomically, so running it again after an interruption is safe.
fn put_back(data_dir: &Path, point: &RestorePoint) -> io::Result<usize> {
  let dir = point_dir(data_dir, &point.id);
  let mut touched = 0;
  for (path, existed) in &point.files {
    let target = crate::layout::restore_target(data_dir, path);
    if *existed {
      let bytes = fs::read(dir.join(FILES).join(path))?;
      if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
      }
      // Trust and the commit settings are private; the others keep the mode the restore found.
      if matches!(target.file_name().and_then(|name| name.to_str()), Some("trust.json" | "commit.json")) {
        crate::write_private(&target, &bytes)?;
      } else {
        crate::write_atomic(&target, &bytes)?;
      }
      touched += 1;
    } else if target.is_file() {
      fs::remove_file(&target)?;
      touched += 1;
    }
  }
  Ok(touched)
}

/// Rolls a point back after a failed restore: puts the files back and marks the point undone.
pub fn rollback(data_dir: &Path, id: &str) -> io::Result<usize> {
  let point = read_point(&point_dir(data_dir, id)).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "The restore point is gone."))?;
  let touched = put_back(data_dir, &point)?;
  write_journal(&point_dir(data_dir, id), id, point.created, PointState::Undone, &point.files)?;
  Ok(touched)
}

/// Rolls back every restore that was interrupted (a point still `applying`), as the start of the app and of the command line tool do.
/// Returns the points it rolled back.
pub fn recover(data_dir: &Path) -> io::Result<Vec<RestorePoint>> {
  let mut recovered = Vec::new();
  for point in list(data_dir).into_iter().filter(|point| point.state == PointState::Applying) {
    rollback(data_dir, &point.id)?;
    recovered.push(point);
  }
  Ok(recovered)
}

/// Undoes the newest restore that is not undone yet: its files are put back and it is marked undone. Returns the point, so the caller can
/// also put the secrets back from it.
pub fn undo(data_dir: &Path) -> Result<RestorePoint, String> {
  recover(data_dir).map_err(|error| format!("Could not finish an interrupted restore: {error}"))?;
  let point = list(data_dir).into_iter().find(|point| point.state == PointState::Done).ok_or("There is no restore to undo.")?;
  put_back(data_dir, &point).map_err(|error| format!("Could not put the files back: {error}"))?;
  write_journal(&point_dir(data_dir, &point.id), &point.id, point.created, PointState::Undone, &point.files)
    .map_err(|error| format!("Could not record the undo: {error}"))?;
  Ok(point)
}
