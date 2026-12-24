//! Work that waits on its branch, taken out of the folder that shows the base and brought back when it is worked on again. Left in
//! the folder, it would end up in the branches of other conversations, whose pull requests would then conflict with this one. Only
//! files of the folder change: no branch, no index and no other change in them.

use super::*;
use git2::{merge_file, FileMode, MergeFileInput};

/// What moving work out of or into the folder did; the paths are relative to the repository.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MovedWork {
  /// The files that were changed.
  pub files: Vec<PathBuf>,
  /// The files left as they are, since other edits overlap the work or are staged.
  /// After [`fast_forward`](super::fast_forward), any of them means that nothing was changed.
  pub kept: Vec<PathBuf>,
}

/// Takes the work of `branch` out of the folder. Nothing happens unless the folder shows `base`.
pub fn set_work_aside(path: &Path, branch: &str, base: &str) -> Result<MovedWork, String> {
  move_work(path, branch, base, true)
}

/// Puts the work of `branch` back into the folder, so that it can be worked on. Nothing happens unless the folder shows `base`.
pub fn bring_work_back(path: &Path, branch: &str, base: &str) -> Result<MovedWork, String> {
  move_work(path, branch, base, false)
}

/// The commit the work of a branch starts from: the newest one it shares with the local base or with that of `origin`. The second
/// is newer once conflicts with `origin` were resolved on the branch, and what arrived with that is not part of the work.
pub(super) fn start_of(repository: &Repository, tip: Oid, head: Oid, base: &str) -> Result<Oid, String> {
  let local = repository.merge_base(head, tip).map_err(message)?;
  let remote = remote_tip(repository, base).and_then(|remote| repository.merge_base(remote, tip).ok());
  Ok(match remote {
    Some(remote) if repository.graph_descendant_of(remote, local).map_err(message)? => remote,
    _ => local,
  })
}

/// Both changes of one text file in one version; `None` when they overlap or the file is no text.
pub(super) fn combined(repository: &Repository, ancestor: Version, here: Version, wanted: Version) -> Result<Version, String> {
  let (Some(ancestor), Some(here), Some(wanted)) = (ancestor, here, wanted) else { return Ok(None) };
  // Links and submodules are single values, of which nothing can be combined.
  if [ancestor, here, wanted].iter().any(|(_, mode)| mode & 0o170000 != 0o100000) {
    return Ok(None);
  }
  let blob = |id: Oid| repository.find_blob(id).map_err(message);
  let (old, ours, theirs) = (blob(ancestor.0)?, blob(here.0)?, blob(wanted.0)?);
  if old.is_binary() || ours.is_binary() || theirs.is_binary() {
    return Ok(None);
  }
  let input = |content| {
    let mut input = MergeFileInput::new();
    input.content(content).mode(Some(FileMode::Blob));
    input
  };
  let (old, ours, theirs) = (input(old.content()), input(ours.content()), input(theirs.content()));
  let merged = merge_file(&old, &ours, &theirs, None).map_err(message)?;
  if !merged.is_automergeable() {
    return Ok(None);
  }
  let mode = if here.1 == ancestor.1 { wanted.1 } else { here.1 };
  Ok(Some((repository.blob(merged.content()).map_err(message)?, mode)))
}

/// Changes each file of the work from the version with it to the one without (`aside`), or the other way round, keeping what else
/// was changed in the folder.
fn move_work(path: &Path, branch: &str, base: &str, aside: bool) -> Result<MovedWork, String> {
  let repository = Repository::discover(path).map_err(message)?;
  let workdir = repository.workdir().ok_or("The repository has no working folder.")?;
  if !is_checked_out(&repository, base) {
    return Ok(MovedWork::default());
  }
  crate::operation::require_idle(&repository)?;
  let (head, tip) = merge_sides(&repository, branch, base)?;
  let tree = |id: Oid| repository.find_commit(id).and_then(|commit| commit.tree()).map_err(message);
  let (start, work, head) = (tree(start_of(&repository, tip, head, base)?)?, tree(tip)?, tree(head)?);
  let files = changed_files(&repository, &start, &work)?;
  let (from, to) = if aside { (&work, &start) } else { (&start, &work) };

  // What the folder holds now, read through Git's own filters into a copy of the index.
  let scratch = tempfile::Builder::new().prefix("aside-").tempdir_in(repository.path()).map_err(|error| error.to_string())?;
  let (folder, result) = (scratch.path().join("folder"), scratch.path().join("result"));
  fs::copy(repository.path().join("index"), &folder).map_err(|error| format!("Could not copy Git's index: {error}"))?;
  let staged = Index::open(&folder).map_err(message)?;
  let staged: Vec<Version> = files.iter().map(|file| in_index(&staged, file)).collect();
  add_from_folder(workdir, &folder, &files)?;
  run(workdir, &result, "read-tree", [head.id().to_string()])?;
  let folder = Index::open(&folder).map_err(message)?;

  // Everything is decided before the first file is written.
  let (mut moved, mut writes) = (MovedWork::default(), Vec::new());
  for (file, staged) in files.into_iter().zip(staged) {
    let (before, after, here) = (in_tree(from, &file), in_tree(to, &file), in_index(&folder, &file));
    if here == after {
      continue;
    }
    // Staged changes are the user's own preparation of a commit.
    let next = match staged == in_tree(&head, &file) {
      true if here == before => Some(after),
      true => combined(&repository, before, here, after)?.map(Some),
      false => None,
    };
    match next {
      Some(next) if next != here => writes.push((file, next)),
      Some(_) => {}
      None => moved.kept.push(file),
    }
  }
  for (file, version) in writes {
    if let Some((id, mode)) = version {
      let mut entry = OsString::from(format!("{mode:o},{id},"));
      entry.push(file.as_os_str());
      run(workdir, &result, "update-index", [OsString::from("--add"), "--cacheinfo".into(), entry])?;
    }
    write_merged(workdir, &result, &file, version.is_some())?;
    moved.files.push(file);
  }
  Ok(moved)
}
