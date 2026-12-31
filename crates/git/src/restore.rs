//! Putting files back from a checkpoint so that a failure loses nothing. What the files hold is first saved under a recovery
//! reference of its own, a failed step rolls the earlier ones back, and what cannot be rolled back is named. Only the working
//! tree is written: the index and HEAD are never touched.
//!
//! A recovery point is a commit whose tree holds the raw bytes of each file under `files/`, and in `absent` the names that had no
//! file. Raw, because line ending settings and filters must not change what is given back.

use crate::coverage::{Coverage, Saved};
use crate::guard::git_command;
use git2::build::TreeUpdateBuilder;
use git2::{FileMode, Oid, Repository, Signature, Tree, TreeWalkMode, TreeWalkResult};
use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

// What a restore would do, for agreeing to it before it is done.
mod preview;
pub use preview::{content_name, preview_restore, restore_reviewed, RestorePatch, RestorePreview};

/// What a completed restore did.
#[derive(Debug)]
pub struct Restored {
  /// The files that differed and were changed.
  pub changed: Vec<PathBuf>,
  /// The files that were left as they are, because the checkpoint does not tell what they held.
  pub skipped: Vec<PathBuf>,
  /// The reference that gives the files as they were before, when any changed.
  pub recovery: Option<String>,
}

/// A restore that was not completed.
#[derive(Debug)]
pub struct RestoreFailure {
  /// What stopped it.
  pub reason: String,
  /// The files that could not be rolled back, each with why. Empty when the working tree is as it was before.
  pub left: Vec<(PathBuf, String)>,
  /// The reference that gives the files as they were before, when writing had begun.
  pub recovery: Option<String>,
}

// Everything that fails before the first write leaves nothing to roll back or recover.
impl From<String> for RestoreFailure {
  fn from(reason: String) -> Self {
    Self { reason, left: Vec::new(), recovery: None }
  }
}

/// What kind of file a path holds.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
  File,
  Executable,
  Link,
}

/// One file as it is, or as it is to be written.
struct State {
  /// The content, or where a link points.
  bytes: Vec<u8>,
  kind: Kind,
  /// Known for a file read from disk, so that a rollback keeps a private file private.
  permissions: Option<fs::Permissions>,
}

// Permissions do not make two states differ: restoring compares what the files hold.
impl PartialEq for State {
  fn eq(&self, other: &Self) -> bool {
    self.kind == other.kind && self.bytes == other.bytes
  }
}

/// What one path is to become.
enum Wanted {
  /// No file.
  Nothing,
  /// The file of a commit, written by Git with the repository's line ending settings.
  Committed(Oid),
  /// Exactly these bytes.
  Exactly(State),
}

/// One path of a restore.
struct Step {
  /// Relative to the working folder, with `/` between the parts.
  name: String,
  /// How the caller named the file.
  reported: PathBuf,
  wanted: Wanted,
}

/// A readable message for a libgit2 error.
fn message(error: git2::Error) -> String {
  error.message().to_string()
}

/// A readable message for a file system error.
fn disk(error: std::io::Error) -> String {
  error.to_string()
}

/// The repository that holds `path` and its working folder.
fn open(path: &Path) -> Result<(Repository, PathBuf), String> {
  let repository = Repository::discover(path).map_err(message)?;
  let root = repository.workdir().map(Path::to_owned).ok_or_else(|| "The repository has no working folder.".to_string())?;
  Ok((repository, root))
}

/// The tree of the commit at `reference`, and that commit's id.
fn tree_at<'a>(repository: &'a Repository, reference: &str) -> Result<(Oid, Tree<'a>), String> {
  let commit = repository.find_reference(reference).and_then(|reference| reference.peel_to_commit()).map_err(message)?;
  Ok((commit.id(), commit.tree().map_err(message)?))
}

/// The folders above `name`, outermost first.
fn folders(name: &str) -> impl Iterator<Item = &str> {
  name.match_indices('/').map(|(at, _)| &name[..at])
}

/// What is at `path` itself, without following a link.
fn metadata(path: &Path) -> Result<Option<fs::Metadata>, String> {
  match fs::symlink_metadata(path) {
    Ok(metadata) => Ok(Some(metadata)),
    Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => Ok(None),
    Err(error) => Err(disk(error)),
  }
}

/// The file at `name`. A folder is no file, and neither is anything behind a link, which may lead out of the repository.
fn read_state(root: &Path, name: &str) -> Result<Option<State>, String> {
  for folder in folders(name) {
    if !metadata(&root.join(folder))?.is_some_and(|found| found.is_dir()) {
      return Ok(None);
    }
  }
  let path = root.join(name);
  let Some(found) = metadata(&path)? else { return Ok(None) };
  if found.is_symlink() {
    let bytes = fs::read_link(&path).map_err(disk)?.into_os_string().into_encoded_bytes();
    return Ok(Some(State { bytes, kind: Kind::Link, permissions: None }));
  }
  if !found.is_file() {
    return Ok(None);
  }
  #[cfg(unix)]
  let executable = std::os::unix::fs::PermissionsExt::mode(&found.permissions()) & 0o111 != 0;
  #[cfg(not(unix))]
  let executable = false;
  let kind = if executable { Kind::Executable } else { Kind::File };
  Ok(Some(State { bytes: fs::read(&path).map_err(disk)?, kind, permissions: Some(found.permissions()) }))
}

/// Makes a link at `path` that points where `target` says.
#[cfg(unix)]
fn make_link(target: &[u8], path: &Path) -> Result<(), String> {
  std::os::unix::fs::symlink(<std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(target), path).map_err(disk)
}

/// Makes a link at `path` that points where `target` says.
#[cfg(windows)]
fn make_link(target: &[u8], path: &Path) -> Result<(), String> {
  std::os::windows::fs::symlink_file(String::from_utf8_lossy(target).as_ref(), path).map_err(disk)
}

/// Removes a folder that holds nothing but empty folders, so that a file can take its place.
fn remove_empty_folders(path: &Path) -> Result<(), String> {
  for entry in fs::read_dir(path).map_err(disk)? {
    let entry = entry.map_err(disk)?;
    if entry.file_type().map_err(disk)?.is_dir() {
      remove_empty_folders(&entry.path())?;
    }
  }
  fs::remove_dir(path).map_err(disk)
}

/// Removes the file at `name`, if there is one.
fn remove(root: &Path, name: &str) -> Result<(), String> {
  if read_state(root, name)?.is_some() {
    fs::remove_file(root.join(name)).map_err(disk)?;
  }
  Ok(())
}

/// Writes `state` at `name`, replacing what is there.
fn write(root: &Path, name: &str, state: &State) -> Result<(), String> {
  let path = root.join(name);
  if let Some(folder) = path.parent() {
    fs::create_dir_all(folder).map_err(disk)?;
  }
  match metadata(&path)? {
    Some(found) if found.is_dir() => remove_empty_folders(&path)?,
    // Removed first, so that a link is replaced and not written through.
    Some(_) => fs::remove_file(&path).map_err(disk)?,
    None => {}
  }
  if state.kind == Kind::Link {
    return make_link(&state.bytes, &path);
  }
  fs::write(&path, &state.bytes).map_err(disk)?;
  if let Some(permissions) = &state.permissions {
    fs::set_permissions(&path, permissions.clone()).map_err(disk)?;
  }
  // A state from a recovery point has no permissions of its own, only whether it could be run.
  #[cfg(unix)]
  if state.permissions.is_none() && state.kind == Kind::Executable {
    use std::os::unix::fs::PermissionsExt;
    let mut permissions = fs::metadata(&path).map_err(disk)?.permissions();
    permissions.set_mode(permissions.mode() | 0o111);
    fs::set_permissions(&path, permissions).map_err(disk)?;
  }
  Ok(())
}

/// Whether every file under the folder at `name` is one of those the restore removes.
fn only_removed_inside(root: &Path, name: &str, removed: &HashSet<&str>) -> Result<bool, String> {
  for entry in fs::read_dir(root.join(name)).map_err(disk)? {
    let entry = entry.map_err(disk)?;
    let Some(part) = entry.file_name().to_str().map(str::to_owned) else { return Ok(false) };
    let child = format!("{name}/{part}");
    let goes = if entry.file_type().map_err(disk)?.is_dir() { only_removed_inside(root, &child, removed)? } else { removed.contains(child.as_str()) };
    if !goes {
      return Ok(false);
    }
  }
  Ok(true)
}

/// Refuses, before anything is written, a restore that would have to remove what it was not asked to.
fn preflight(root: &Path, steps: &[Step]) -> Result<(), String> {
  let removed: HashSet<&str> = steps.iter().filter(|step| matches!(step.wanted, Wanted::Nothing)).map(|step| step.name.as_str()).collect();
  for step in steps.iter().filter(|step| !matches!(step.wanted, Wanted::Nothing)) {
    for folder in folders(&step.name) {
      if metadata(&root.join(folder))?.is_some_and(|found| !found.is_dir()) && !removed.contains(folder) {
        return Err(format!("{folder} is in the way of {}.", step.name));
      }
    }
    let behind_link = folders(&step.name).any(|folder| removed.contains(folder));
    let is_folder = !behind_link && metadata(&root.join(&step.name))?.is_some_and(|found| found.is_dir());
    if is_folder && !only_removed_inside(root, &step.name, &removed)? {
      return Err(format!("{} is now a folder with other files in it.", step.name));
    }
  }
  Ok(())
}

/// Saves what the steps are about to replace under a new reference next to `reference`. An earlier one is never written over.
fn save_recovery(repository: &Repository, reference: &str, before: &[(&Step, Option<State>)]) -> Result<String, String> {
  let empty = repository.treebuilder(None).and_then(|builder| builder.write()).map_err(message)?;
  let empty = repository.find_tree(empty).map_err(message)?;
  let mut update = TreeUpdateBuilder::new();
  let mut absent = Vec::new();
  for (step, state) in before {
    let Some(state) = state else {
      absent.push(step.name.as_str());
      continue;
    };
    let mode = match state.kind {
      Kind::File => FileMode::Blob,
      Kind::Executable => FileMode::BlobExecutable,
      Kind::Link => FileMode::Link,
    };
    let blob = repository.blob(&state.bytes).map_err(message)?;
    update.upsert(format!("files/{}", step.name), blob, mode).map_err(message)?;
  }
  let blob = repository.blob(absent.join("\0").as_bytes()).map_err(message)?;
  update.upsert("absent", blob, FileMode::Blob).map_err(message)?;
  let tree = update.create_updated(repository, &empty).map_err(message)?;
  let tree = repository.find_tree(tree).map_err(message)?;
  let signature = Signature::now("Checkpoint", "checkpoint@localhost").map_err(message)?;
  let commit = repository.commit(None, &signature, &signature, "Recovery", &tree, &[]).map_err(message)?;
  // Recovering from a recovery point names the new one after the same checkpoint.
  let base = reference.split("-recovery-").next().unwrap_or(reference);
  let time = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_nanos());
  let mut attempt = 0;
  loop {
    let name = format!("{base}-recovery-{time}-{attempt}");
    match repository.reference(&name, commit, false, "recovery") {
      Ok(_) => return Ok(name),
      Err(error) if error.code() == git2::ErrorCode::Exists => attempt += 1,
      Err(error) => return Err(message(error)),
    }
  }
}

/// Carries out one step.
fn apply(root: &Path, step: &Step) -> Result<(), String> {
  match &step.wanted {
    Wanted::Nothing => remove(root, &step.name),
    Wanted::Exactly(state) => write(root, &step.name, state),
    Wanted::Committed(commit) => {
      if metadata(&root.join(&step.name))?.is_some_and(|found| found.is_dir()) {
        remove_empty_folders(&root.join(&step.name))?;
      }
      let mut command = git_command(root)?;
      command.args(["--literal-pathspecs", "restore", "--worktree"]).arg(format!("--source={commit}")).arg("--").arg(&step.name);
      let output = command.output().map_err(disk)?;
      if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
      }
      Ok(())
    }
  }
}

/// Puts the files of a failed restore back as they were, and names those that could not be.
fn roll_back(root: &Path, before: &[(&Step, Option<State>)]) -> Vec<(PathBuf, String)> {
  let mut errors = vec![None; before.len()];
  // Removals first: a file the restore made may stand where a folder has to come back.
  for removing in [true, false] {
    for (at, (step, state)) in before.iter().enumerate() {
      if state.is_none() != removing || read_state(root, &step.name).is_ok_and(|current| current == *state) {
        continue;
      }
      errors[at] = match state {
        Some(state) => write(root, &step.name, state),
        None => remove(root, &step.name),
      }
      .err();
    }
  }
  // What is on disk decides, not what the calls said.
  let differing = before.iter().zip(errors).filter_map(|((step, state), error)| match read_state(root, &step.name) {
    Ok(current) if current == *state => None,
    Ok(_) => Some((step.reported.clone(), error.unwrap_or_else(|| "It still differs.".to_string()))),
    Err(unreadable) => Some((step.reported.clone(), error.unwrap_or(unreadable))),
  });
  differing.collect()
}

/// Saves, applies and, when a step fails, rolls back. Removals come first, to make room for folders and files.
fn run(repository: &Repository, root: &Path, reference: &str, mut steps: Vec<Step>) -> Result<Restored, RestoreFailure> {
  if steps.is_empty() {
    return Ok(Restored { changed: Vec::new(), skipped: Vec::new(), recovery: None });
  }
  preflight(root, &steps)?;
  let changed = steps.iter().map(|step| step.reported.clone()).collect();
  steps.sort_by_key(|step| !matches!(step.wanted, Wanted::Nothing));
  let before = steps.iter().map(|step| Ok((step, read_state(root, &step.name)?))).collect::<Result<Vec<_>, String>>()?;
  let recovery = save_recovery(repository, reference, &before)?;
  for step in &steps {
    if let Err(error) = apply(root, step) {
      let reason = format!("{}: {error}", step.name);
      return Err(RestoreFailure { reason, left: roll_back(root, &before), recovery: Some(recovery) });
    }
  }
  Ok(Restored { changed, skipped: Vec::new(), recovery: Some(recovery) })
}

/// The name of `file` (absolute) inside the working folder, when it is inside.
fn name_in(root: &Path, settled: &Path, file: &Path) -> Option<String> {
  // The folder may be named through a link, so the file's own folder is resolved too; the file itself may be gone.
  let resolved = file.parent().and_then(|folder| folder.canonicalize().ok()).zip(file.file_name()).map(|(folder, name)| folder.join(name));
  let relative = file.strip_prefix(root).or_else(|_| resolved.as_deref().unwrap_or(file).strip_prefix(settled)).ok()?;
  // A path that climbs out of the repository is nothing of it.
  let parts = relative.components().map(|part| match part {
    Component::Normal(part) => part.to_str(),
    _ => None,
  });
  let name = parts.collect::<Option<Vec<_>>>()?.join("/");
  (!name.is_empty()).then_some(name)
}

/// Puts `files` (absolute) back to how the checkpoint at `reference` has them; one that was not there then is removed. Files
/// outside the repository or outside what the checkpoint covers are left alone and named.
pub fn restore_checkpoint(path: &Path, reference: &str, files: &[PathBuf]) -> Result<Restored, RestoreFailure> {
  let (repository, root) = open(path)?;
  let settled = root.canonicalize().map_err(disk)?;
  let (commit, tree) = tree_at(&repository, reference)?;
  let coverage = Coverage::read(&repository, commit)?;
  let mut seen = HashSet::new();
  let mut steps = Vec::new();
  let mut skipped = Vec::new();
  for file in files {
    let Some(name) = name_in(&root, &settled, file) else {
      skipped.push(file.clone());
      continue;
    };
    if !seen.insert(name.clone()) {
      continue;
    }
    let current = read_state(&root, &name)?;
    let wanted = match coverage.lookup(&repository, &tree, &root, &name)? {
      Saved::File { id, mode } => {
        // Read now, so that a damaged checkpoint stops the restore before it writes.
        let blob = repository.find_blob(id).map_err(message)?;
        let same = match &current {
          Some(state) if mode == i32::from(FileMode::Link) => state.kind == Kind::Link && state.bytes == blob.content(),
          // Compared as Git would store it, so that line ending settings do not count as a change.
          Some(state) => state.kind != Kind::Link && repository.blob_path(&root.join(&name)).is_ok_and(|found| found == id),
          None => false,
        };
        if same {
          continue;
        }
        Wanted::Committed(commit)
      }
      // What may have been there without being saved is neither removed nor replaced.
      Saved::Outside => {
        skipped.push(file.clone());
        continue;
      }
      Saved::Absent if current.is_some() => Wanted::Nothing,
      Saved::Absent => continue,
    };
    steps.push(Step { name, reported: file.clone(), wanted });
  }
  let restored = run(&repository, &root, reference, steps)?;
  Ok(Restored { skipped, ..restored })
}

/// Gives back the files saved at `recovery` before a restore. It keeps a recovery point of its own, and `recovery` stays.
pub fn recover_files(path: &Path, recovery: &str) -> Result<Restored, RestoreFailure> {
  let (repository, root) = open(path)?;
  let (_, tree) = tree_at(&repository, recovery)?;
  let absent = tree.get_name("absent").ok_or_else(|| format!("{recovery} is not a recovery point."))?;
  let absent = repository.find_blob(absent.id()).map_err(message)?;
  let mut wanted: Vec<(String, Option<State>)> =
    String::from_utf8_lossy(absent.content()).split('\0').filter(|name| !name.is_empty()).map(|name| (name.to_string(), None)).collect();
  if let Some(files) = tree.get_name("files") {
    let files = repository.find_tree(files.id()).map_err(message)?;
    let mut entries = Vec::new();
    files
      .walk(TreeWalkMode::PreOrder, |folder, entry| {
        if entry.kind() == Some(git2::ObjectType::Blob) {
          entries.push((format!("{folder}{}", String::from_utf8_lossy(entry.name_bytes())), entry.id(), entry.filemode()));
        }
        TreeWalkResult::Ok
      })
      .map_err(message)?;
    for (name, id, mode) in entries {
      let kind = match mode {
        mode if mode == i32::from(FileMode::Link) => Kind::Link,
        mode if mode == i32::from(FileMode::BlobExecutable) && cfg!(unix) => Kind::Executable,
        _ => Kind::File,
      };
      let bytes = repository.find_blob(id).map_err(message)?.content().to_vec();
      wanted.push((name, Some(State { bytes, kind, permissions: None })));
    }
  }
  let mut steps = Vec::new();
  for (name, state) in wanted {
    if read_state(&root, &name)? == state {
      continue;
    }
    let reported = root.join(&name);
    let wanted = state.map_or(Wanted::Nothing, Wanted::Exactly);
    steps.push(Step { name, reported, wanted });
  }
  run(&repository, &root, recovery, steps)
}
