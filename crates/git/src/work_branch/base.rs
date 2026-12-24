//! The base of the folder, brought forward to what `origin` has. The folder is shared, so it usually holds uncommitted work, some
//! of it in files the new commits change too: that work is combined with them, or the base stays where it is.

use super::{aside::combined, *};
use crate::run_git;

/// The mode of a submodule, which is a folder on disk and not a file.
const SUBMODULE: u32 = 0o160000;

/// Moves the checked-out `base` forward to what was last fetched from `origin`, keeping every uncommitted change.
///
/// [`MovedWork::files`] are the files the new commits changed. When uncommitted changes overlap them, or one of those files has
/// staged changes, [`MovedWork::kept`] names them and nothing at all is changed: the call can be repeated once they are out of
/// the way. A base that has commits `origin` lacks is left as it is, with an error when both sides have some. Another branch
/// being checked out is no failure: there is nothing in the folder to move then.
pub fn fast_forward(path: &Path, base: &str) -> Result<MovedWork, String> {
  advance(path, base, None)
}

/// The files of the move that were combined by hand, with the two commits they were combined for.
pub(super) struct Combined {
  pub head: Oid,
  pub target: Oid,
  /// By file: the folder's version that was combined, and what takes its place.
  pub files: HashMap<PathBuf, (Version, Version)>,
}

/// The move itself, which may bring versions that were combined by hand.
pub(super) fn advance(path: &Path, base: &str, combined_by_hand: Option<&Combined>) -> Result<MovedWork, String> {
  let repository = Repository::discover(path).map_err(message)?;
  if !is_checked_out(&repository, base) {
    return Ok(MovedWork::default());
  }
  crate::operation::require_idle(&repository)?;
  let head = repository.head().and_then(|head| head.peel_to_commit()).map_err(message)?;
  let target = repository.find_reference(&format!("refs/remotes/origin/{base}")).and_then(|reference| reference.peel_to_commit()).map_err(message)?;
  let (head_id, target_id) = (head.id(), target.id());
  // Versions combined by hand only fit the commits they were made from.
  if combined_by_hand.is_some_and(|by_hand| (by_hand.head, by_hand.target) != (head_id, target_id)) {
    return Err(format!("{base} or origin/{base} moved while the conflicts were being resolved. Update again."));
  }
  // Nothing new has arrived, also when only the local base has commits.
  if head_id == target_id || repository.graph_descendant_of(head_id, target_id).map_err(message)? {
    return Ok(MovedWork::default());
  }
  if !repository.graph_descendant_of(target_id, head_id).map_err(message)? {
    return Err(format!("{base} and origin/{base} both have commits of their own, so {base} was left as it is."));
  }
  // Read before the move, since afterwards both names show the same files.
  let files = changed_files(&repository, &head.tree().map_err(message)?, &target.tree().map_err(message)?)?;

  // Git moves the base itself when no change is in the way, which covers whatever it knows about the folder. The options keep a
  // user's settings from stashing changes, and ignored files from being replaced.
  let id = target_id.to_string();
  let arguments = ["merge", "--ff-only", "--no-autostash", "--no-overwrite-ignore", &id];
  let refused = run_git(path, &arguments, None, &mut |_: &str| {})?;
  if refused.0 {
    return Ok(MovedWork { files, kept: Vec::new() });
  }
  // Git refuses as soon as a file differs, also where the two changes do not touch each other.
  move_over_changes(&repository, base, head_id, target_id, files, combined_by_hand)
}

/// Moves `base` from `head` to `target` file by file, combining the uncommitted changes with the incoming ones.
fn move_over_changes(
  repository: &Repository,
  base: &str,
  head: Oid,
  target: Oid,
  files: Vec<PathBuf>,
  combined_by_hand: Option<&Combined>,
) -> Result<MovedWork, String> {
  let workdir = repository.workdir().ok_or("The repository has no working folder.")?;
  // Holding the index lock keeps other Git commands from staging or committing under the move.
  let index = IndexTransaction::open(repository, workdir)?;
  let staged = Index::open(&index.shadow).map_err(message)?;
  if staged.has_conflicts() {
    return Err("Resolve the conflicting files of the folder first.".into());
  }
  let tree = |id: Oid| repository.find_commit(id).and_then(|commit| commit.tree()).map_err(message);
  let (old, new) = (tree(head)?, tree(target)?);

  // What the folder holds now. An index without the cached state of the real one makes Git read every one of these files.
  let folder = index.scratch.path().join("folder");
  run(workdir, &folder, "read-tree", [head.to_string()])?;
  add_from_folder(workdir, &folder, &files)?;
  let folder = Index::open(&folder).map_err(message)?;

  // Everything is decided before anything is changed.
  let incoming: HashSet<&Path> = files.iter().map(PathBuf::as_path).collect();
  let (mut writes, mut stages, mut kept) = (Vec::new(), Vec::new(), Vec::new());
  for file in &files {
    let (before, after) = (in_tree(&old, file), in_tree(&new, file));
    let (here, stage) = (in_index(&folder, file), in_index(&staged, file));
    // Staged changes are the user's own preparation of a commit; only what is staged as it arrives may stay.
    if stage != before && !(stage == after && here == after) {
      kept.push(file.clone());
      continue;
    }
    if stage != after {
      stages.push((file.clone(), after));
    }
    if here == after {
      continue;
    }
    if after.is_some() && obstructed(workdir, file, here, after, &incoming)? {
      kept.push(file.clone());
      continue;
    }
    // A version combined by hand counts only while the folder still holds what it was made from.
    let by_hand = combined_by_hand.and_then(|by_hand| by_hand.files.get(file)).filter(|(seen, _)| *seen == here);
    let next = match by_hand {
      _ if here == before => Some(after),
      Some((_, version)) => Some(*version),
      None => combined(repository, before, here, after)?.map(Some),
    };
    match next {
      Some(next) if next != here => writes.push((file.clone(), before, next)),
      Some(_) => {}
      None => kept.push(file.clone()),
    }
  }
  if !kept.is_empty() {
    return Ok(MovedWork { files: Vec::new(), kept });
  }

  // Removals come first, so that a file may take the place of a folder and the other way round.
  stages.sort_by_key(|(_, version)| version.is_some());
  writes.sort_by_key(|(_, _, version)| version.is_some());
  // Entry by entry, since a path given to `git reset` would also take what is staged below it.
  for (file, version) in &stages {
    set_entry(workdir, &index.shadow, file, *version)?;
  }
  // The folder gets the combined contents, which the user's index must not: they stay uncommitted.
  let result = index.scratch.path().join("result");
  fs::copy(&index.shadow, &result).map_err(|error| format!("Could not copy Git's index: {error}"))?;

  move_branch(repository, base, target, &head.to_string(), &format!("fast-forward to origin/{base}"))?;
  // The base has moved from here on: what goes wrong now is told, not taken back.
  (|| {
    for (file, before, version) in &writes {
      // A removed submodule leaves its folder, as `git merge` leaves it, unless it is empty.
      if version.is_none() && before.is_some_and(|(_, mode)| mode == SUBMODULE) {
        let _ = fs::remove_dir(confined(workdir, file)?);
        continue;
      }
      if version.is_some() {
        set_entry(workdir, &result, file, *version)?;
      }
      write_merged(workdir, &result, file, version.is_some())?;
    }
    index.publish()
  })()
  .map_err(|error: String| format!("{base} moved forward, but the folder could not be brought up to date. Review its changes. {error}"))?;
  Ok(MovedWork { files, kept: Vec::new() })
}

/// Sets or removes one entry of an index.
fn set_entry(workdir: &Path, index: &Path, file: &Path, version: Version) -> Result<(), String> {
  let arguments = match version {
    Some((id, mode)) => {
      let mut entry = OsString::from(format!("{mode:o},{id},"));
      entry.push(file.as_os_str());
      vec!["--add".into(), "--cacheinfo".into(), entry]
    }
    None => vec!["--force-remove".into(), "--".into(), file.as_os_str().to_owned()],
  };
  run(workdir, index, "update-index", arguments).map(|_| ())
}

/// Whether writing `file` would replace something the folder's version of it does not stand for: a file where a folder has to be,
/// a folder where the file has to be, or a file Git did not read under this name (another spelling on a disk that ignores case).
fn obstructed(workdir: &Path, file: &Path, here: Version, after: Version, incoming: &HashSet<&Path>) -> Result<bool, String> {
  // A parent that is a file may only go when the new commits remove it, and then its own changes are checked.
  for parent in file.ancestors().skip(1).filter(|parent| !parent.as_os_str().is_empty()) {
    if workdir.join(parent).symlink_metadata().is_ok_and(|found| !found.is_dir()) && !incoming.contains(parent) {
      return Ok(true);
    }
  }
  let Ok(found) = confined(workdir, file)?.symlink_metadata() else { return Ok(false) };
  if !found.is_dir() {
    return Ok(here.is_none());
  }
  if after.is_some_and(|(_, mode)| mode == SUBMODULE) {
    return Ok(false);
  }
  holds_others(workdir, file, incoming)
}

/// Whether a folder holds a file the new commits do not remove.
fn holds_others(workdir: &Path, folder: &Path, incoming: &HashSet<&Path>) -> Result<bool, String> {
  let read = |error: std::io::Error| format!("Could not read {}: {error}", folder.display());
  for entry in fs::read_dir(workdir.join(folder)).map_err(read)? {
    let entry = entry.map_err(read)?;
    let path = folder.join(entry.file_name());
    let other = if entry.file_type().map_err(read)?.is_dir() { holds_others(workdir, &path, incoming)? } else { !incoming.contains(path.as_path()) };
    if other {
      return Ok(true);
    }
  }
  Ok(false)
}
