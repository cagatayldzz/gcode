//! Moving the checked-out base up to what `origin` has, without losing anything that is not committed. `git merge --ff-only`
//! refuses as soon as a file of the incoming commits differs in the folder, which is normal in a folder that several
//! conversations share. Here such a file keeps both changes when they do not overlap.

use super::*;
use crate::commit::IndexTransaction;

/// How far the checked-out branch is behind `origin`, as last fetched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BehindBase {
  /// The checked-out branch.
  pub base: String,
  /// The commits `origin` has that it lacks.
  pub commits: usize,
}

/// Whether the branch the folder shows is behind the one of the same name on `origin`. Only what was fetched is read, so this
/// never waits for the network.
pub fn behind_origin(path: &Path) -> Option<BehindBase> {
  let base = crate::checked_out_branch(path)?;
  let repository = Repository::discover(path).ok()?;
  let head = repository.head().ok()?.peel_to_commit().ok()?.id();
  let (_, commits) = repository.graph_ahead_behind(head, remote_tip(&repository, &base)?).ok()?;
  (commits > 0).then_some(BehindBase { base, commits })
}

/// Moves the checked-out `base` forward to what was last fetched from `origin`, and says which files that changed. Uncommitted
/// edits survive: those of a file the incoming commits change too are combined with them. Nothing at all is changed when some
/// overlap, when such a file has staged changes, or when the base has commits of its own. Another branch being checked out is no
/// failure: there is nothing in the folder to move then.
pub fn fast_forward(path: &Path, base: &str) -> Result<MovedWork, String> {
  if crate::checked_out_branch(path).as_deref() != Some(base) {
    return Ok(MovedWork::default());
  }
  let repository = Repository::discover(path).map_err(message)?;
  let workdir = repository.workdir().ok_or("The repository has no working folder.")?;
  let index = IndexTransaction::open(&repository, workdir)?;
  crate::operation::require_idle(&repository)?;
  let head = repository.head().and_then(|head| head.peel_to_commit()).map_err(message)?;
  let upstream = remote_tip(&repository, base).ok_or_else(|| format!("{base} has no branch on origin."))?;
  // What origin has may already be part of the base.
  if head.id() == upstream || repository.graph_descendant_of(head.id(), upstream).map_err(message)? {
    return Ok(MovedWork::default());
  }
  if !repository.graph_descendant_of(upstream, head.id()).map_err(message)? {
    return Err(format!("{base} has commits of its own, so it cannot move forward to origin. Pull it to combine both."));
  }
  let old = head.tree().map_err(message)?;
  let new = repository.find_commit(upstream).and_then(|commit| commit.tree()).map_err(message)?;
  let files = changed_files(&repository, &old, &new)?;

  // What the folder holds now, read through Git's own filters into a copy of the index.
  let folder = index.scratch.path().join("folder");
  fs::copy(&index.shadow, &folder).map_err(|error| format!("Could not copy Git's index: {error}"))?;
  add_from_folder(workdir, &folder, &files)?;
  let (folder, staged) = (Index::open(&folder).map_err(message)?, Index::open(&index.shadow).map_err(message)?);

  // Everything is decided before the first file is written.
  let (mut writes, mut overlapping, mut prepared) = (Vec::new(), Vec::new(), Vec::new());
  for file in &files {
    let (before, after) = (in_tree(&old, file), in_tree(&new, file));
    let (here, stage) = (in_index(&folder, file), in_index(&staged, file));
    // Staged changes are the user's own preparation of a commit, which moving the index would drop.
    if stage != before && stage != after {
      prepared.push(file.clone());
    } else if here == before && here != after {
      writes.push((file, after));
    } else if here != after {
      match aside::combined(&repository, before, here, after)? {
        Some(both) => writes.push((file, Some(both))),
        None => overlapping.push(file.clone()),
      }
    }
  }
  if !prepared.is_empty() {
    return Err(format!("{} has staged changes. Commit or unstage them, then update {base}.", names(&prepared)));
  }
  if !overlapping.is_empty() {
    return Err(format!("Uncommitted edits overlap the new commits in {}. Nothing was changed.", names(&overlapping)));
  }

  move_branch(&repository, base, upstream, &head.id().to_string(), "Fast-forward to origin")?;
  // The base has moved: what goes wrong from here is told, not taken back.
  let result = (|| {
    if !files.is_empty() {
      let specs = files.iter().map(|file| literal(file.as_os_str()));
      let arguments = [OsString::from("--quiet"), upstream.to_string().into(), "--".into()].into_iter().chain(specs);
      run(workdir, &index.shadow, "reset", arguments)?;
    }
    // Combined content goes to the folder through an index of its own: the real one holds what was committed.
    let output = index.scratch.path().join("result");
    run(workdir, &output, "read-tree", [upstream.to_string()])?;
    for (file, version) in &writes {
      // A submodule is a repository of its own, which moving the base leaves as it is.
      if version.is_some_and(|(_, mode)| mode == 0o160000) {
        continue;
      }
      if let Some((id, mode)) = version {
        let mut entry = OsString::from(format!("{mode:o},{id},"));
        entry.push(file.as_os_str());
        run(workdir, &output, "update-index", [OsString::from("--add"), "--cacheinfo".into(), entry])?;
      }
      write_merged(workdir, &output, file, version.is_some())?;
    }
    index.publish()
  })();
  result.map_err(|error| format!("{base} moved forward, but the folder could not be brought up to date. Review its changes. {error}"))?;
  Ok(MovedWork { files, kept: Vec::new() })
}
