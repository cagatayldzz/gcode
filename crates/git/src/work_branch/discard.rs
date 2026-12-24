//! The work of one conversation taken back: its changes leave the folder and its branch is deleted. Only what is known to be its own is
//! undone, file by file; where other edits cannot be told apart the file stays and is named. What is removed is kept under a ref first.

use super::{aside::combined, *};
use crate::claims::updated;
use std::{
  collections::BTreeSet,
  time::{SystemTime, UNIX_EPOCH},
};

/// Where the commits that keep discarded work are referenced from.
const RECOVERY: &str = "refs/discarded";

/// What a conversation changed, as its owner knows it.
#[derive(Clone, Debug, Default)]
pub struct ThreadWork {
  /// The branch that holds its committed work and still waits to be merged, with the branch it goes to.
  pub branch: Option<(String, String)>,
  /// The commit the branch was at before the work went onto it, for a branch that was there before the conversation: it is taken
  /// back to it instead of deleted.
  pub adopted: Option<String>,
  /// Its changes that are not committed yet, in the order they were made.
  pub parts: Vec<Part>,
  /// Files (relative to the repository) it changed in ways `parts` do not fully describe.
  pub unclear: Vec<PathBuf>,
  /// The uncommitted changes of other conversations in the same folder, which must survive.
  pub others: Vec<Part>,
  /// The branches (with their bases) of other conversations, whose work must survive as well.
  pub other_branches: Vec<(String, String)>,
}

/// What discarding would do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiscardPlan {
  /// The files whose changes are removed.
  pub files: Vec<PathBuf>,
  /// The files left as they are, since their changes cannot be told apart from others.
  pub kept: Vec<PathBuf>,
  /// The summaries of the commits that are deleted with the branch.
  pub commits: Vec<String>,
  /// The branch that is deleted.
  pub deleted_branch: Option<String>,
  /// The branch that was there before and is taken back to where it was.
  pub rewound_branch: Option<String>,
  /// Why commits of the work stay, when they do.
  pub staying: Option<String>,
}

/// A finished discard.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Discarded {
  /// What was done: the files and the branch that really went.
  pub done: DiscardPlan,
  /// The commands that bring the removed work back.
  pub restore: Option<String>,
  /// What could not be removed and is still there.
  pub failure: Option<String>,
}

/// A decided discard: the plan, and what carrying it out needs.
struct Decision {
  plan: DiscardPlan,
  /// Each file to write, with what it holds now and what it gets.
  writes: Vec<(PathBuf, Version, Version)>,
  /// The commit of the branch to delete or take back, and the one it goes back to.
  tip: Option<Oid>,
  back: Option<Oid>,
  head: Oid,
}

/// Reads what discarding the work would do; nothing changes.
pub fn plan_discard(path: &Path, work: &ThreadWork) -> Result<DiscardPlan, String> {
  let repository = Repository::discover(path).map_err(message)?;
  Ok(decide(&repository, path, work)?.plan)
}

/// Takes the work out of the folder and deletes its branch. `name` tells the ref that keeps what is removed from those of others.
pub fn discard_work(path: &Path, work: &ThreadWork, name: &str) -> Result<Discarded, String> {
  let repository = Repository::discover(path).map_err(message)?;
  let workdir = repository.workdir().ok_or("The repository has no working folder.")?;
  crate::operation::require_idle(&repository)?;
  let Decision { mut plan, writes, tip, back, head } = decide(&repository, path, work)?;
  if let Some(branch) = plan.deleted_branch.as_ref().or(plan.rewound_branch.as_ref()) {
    crate::linked::require_branch_available(&repository, branch)?;
  }
  if writes.is_empty() && plan.deleted_branch.is_none() && plan.rewound_branch.is_none() {
    plan.files.clear();
    return Ok(Discarded { done: plan, ..Discarded::default() });
  }
  // Kept before the first change, so that whatever happens later can be taken back.
  let reference = keep(&repository, name, head, tip, &writes)?;

  let scratch = tempfile::Builder::new().prefix("discard-").tempdir_in(repository.path()).map_err(|error| error.to_string())?;
  let index = scratch.path().join("index");
  run(workdir, &index, "read-tree", [head.to_string()])?;
  let (mut removed, mut failed, mut problem) = (Vec::new(), Vec::new(), None);
  for (file, _, version) in &writes {
    let written = (|| {
      if let Some((id, mode)) = version {
        let mut entry = OsString::from(format!("{mode:o},{id},"));
        entry.push(file.as_os_str());
        run(workdir, &index, "update-index", [OsString::from("--add"), "--cacheinfo".into(), entry])?;
      }
      write_merged(workdir, &index, file, version.is_some())
    })();
    match written {
      Ok(()) => removed.push(file.clone()),
      Err(error) => {
        failed.push(file.clone());
        problem.get_or_insert(error);
      }
    }
  }

  let mut failure = problem.map(|error| format!("These files still hold the work: {}. {error}", names(&failed)));
  if let Some(branch) = plan.deleted_branch.take() {
    // The branch stays while the folder still holds some of its work.
    let deleted = match (&failure, tip) {
      (None, Some(tip)) => delete_at(workdir, &branch, tip),
      _ => Err("The branch was kept.".to_owned()),
    };
    match deleted {
      Ok(()) => plan.deleted_branch = Some(branch),
      Err(error) => {
        plan.commits.clear();
        let text = format!("The branch {branch} is still there. {error}");
        failure = Some(failure.map_or(text.clone(), |failure| format!("{failure} {text}")));
      }
    }
  }
  if let Some(branch) = plan.rewound_branch.take() {
    let moved = match (&failure, tip, back) {
      (None, Some(tip), Some(back)) => move_branch(&repository, &branch, back, &tip.to_string(), "Discard the work of a conversation"),
      _ => Err("The branch was left as it is.".to_owned()),
    };
    match moved {
      Ok(()) => plan.rewound_branch = Some(branch),
      Err(error) => {
        plan.commits.clear();
        let text = format!("The branch {branch} still holds the work. {error}");
        failure = Some(failure.map_or(text.clone(), |failure| format!("{failure} {text}")));
      }
    }
  }
  let mut restore = Vec::new();
  if let (Some(branch), Some(tip)) = (&plan.deleted_branch, tip) {
    restore.push(format!("git branch {branch} {tip}"));
  }
  if let (Some(branch), Some(tip)) = (&plan.rewound_branch, tip) {
    restore.push(format!("git branch --force {branch} {tip}"));
  }
  if !removed.is_empty() {
    let files: Vec<String> = removed.iter().map(|file| format!("'{}'", file.display())).collect();
    restore.push(format!("git restore --source={reference} --worktree -- {}", files.join(" ")));
  }
  plan.files = removed;
  plan.kept.extend(failed);
  Ok(Discarded { done: plan, restore: (!restore.is_empty()).then(|| restore.join("\n")), failure })
}

/// Deletes a branch that is still at the commit it was read at.
pub(super) fn delete_at(workdir: &Path, branch: &str, tip: Oid) -> Result<(), String> {
  let output = crate::commit_actions::git(workdir, &["update-ref", "-d", &format!("refs/heads/{branch}"), &tip.to_string()])?;
  if output.status.success() {
    Ok(())
  } else {
    Err(crate::commit_actions::failure(&output, "Git could not delete the branch."))
  }
}

/// Commits the folder's version of the files that are about to change, on top of the branch and the current commit, and names it with
/// a ref of its own, which keeps both from being collected.
fn keep(repository: &Repository, name: &str, head: Oid, tip: Option<Oid>, writes: &[(PathBuf, Version, Version)]) -> Result<String, String> {
  let commit = |id: Oid| repository.find_commit(id).map_err(message);
  let head = commit(head)?;
  let tree = updated(repository, &head.tree().map_err(message)?, writes.iter().map(|(file, here, _)| (file.as_path(), *here)))?;
  let tree = repository.find_tree(tree).map_err(message)?;
  let tip = tip.map(commit).transpose()?;
  let parents: Vec<&git2::Commit> = std::iter::once(&head).chain(tip.as_ref()).collect();
  // A repository without an identity still has to keep the copy.
  let signature = repository.signature().or_else(|_| git2::Signature::now("Recovery", "recovery@localhost")).map_err(message)?;
  let id = repository.commit(None, &signature, &signature, "Keep discarded work", &tree, &parents).map_err(message)?;
  let time = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_millis());
  let reference = format!("{RECOVERY}/{name}-{time}");
  repository.reference(&reference, id, true, "Keep discarded work").map_err(message)?;
  Ok(reference)
}

/// Whether the change `part` is in this version of its file.
fn holds(repository: &Repository, part: &Part, version: Version) -> Result<bool, String> {
  if version == part.after {
    return Ok(true);
  }
  if version == part.before {
    return Ok(false);
  }
  Ok(combined(repository, part.after, version, part.before)?.is_some_and(|without| Some(without) != version))
}

/// The version of a file without the change from `before` to `after`; `None` when the two cannot be told apart from later edits.
fn without(repository: &Repository, here: Version, before: Version, after: Version) -> Result<Option<Version>, String> {
  if here == after {
    return Ok(Some(before));
  }
  if here == before {
    return Ok(Some(here));
  }
  Ok(combined(repository, after, here, before)?.map(Some))
}

/// The committed work of a branch: the commit it starts from and the one it is at.
fn committed(repository: &Repository, branch: &str, base: &str) -> Result<Option<(Oid, Oid)>, String> {
  if repository.find_branch(branch, BranchType::Local).is_err() || repository.find_branch(base, BranchType::Local).is_err() {
    return Ok(None);
  }
  let (head, tip) = merge_sides(repository, branch, base)?;
  Ok(Some((aside::start_of(repository, tip, head, base)?, tip)))
}

/// Works out, file by file, what the folder holds without the work.
fn decide(repository: &Repository, path: &Path, work: &ThreadWork) -> Result<Decision, String> {
  let workdir = repository.workdir().ok_or("The repository has no working folder.")?;
  let head = repository.head().and_then(|head| head.peel_to_commit()).map_err(message)?;
  let tree = |id: Oid| repository.find_commit(id).and_then(|commit| commit.tree()).map_err(message);
  let head_tree = head.tree().map_err(message)?;
  let mut plan = DiscardPlan::default();

  // The committed work, and whether its branch goes.
  let mut branch_trees = None;
  let (mut tip_of_deleted, mut back) = (None, None);
  if let Some((name, base)) = &work.branch {
    if let Some((start, tip)) = committed(repository, name, base)? {
      if is_checked_out(repository, name) {
        plan.staying = Some(format!("{name} is checked out here, so its commits stay."));
      } else if crate::main_branch(path).as_deref() == Some(name.as_str()) {
        plan.staying = Some(format!("{name} is the main branch, so its commits stay."));
      } else {
        // A branch that was there before goes back to where it was; one that no longer descends from there is left alone.
        let adopted = work.adopted.as_ref().and_then(|id| Oid::from_str(id).ok());
        let adopted = adopted.filter(|id| *id == tip || repository.graph_descendant_of(tip, *id).unwrap_or(false));
        let start = adopted.unwrap_or(start);
        if adopted.is_some() {
          plan.rewound_branch = (start != tip).then(|| name.clone());
          back = Some(start);
        } else if work.adopted.is_some() {
          plan.staying = Some(format!("{name} was changed elsewhere, so its commits stay."));
        } else {
          plan.deleted_branch = Some(name.clone());
        }
        if plan.staying.is_none() {
          plan.commits = summaries(repository, start, tip)?;
          tip_of_deleted = Some(tip);
          branch_trees = Some((tree(start)?, tree(tip)?));
        }
      }
    }
  }

  // What other conversations changed, which must still be there afterwards.
  let mut others = work.others.clone();
  for (name, base) in &work.other_branches {
    let Some((start, tip)) = committed(repository, name, base)? else { continue };
    let (start, tip) = (tree(start)?, tree(tip)?);
    for file in changed_files(repository, &start, &tip)? {
      others.push(Part { before: in_tree(&start, &file), after: in_tree(&tip, &file), file });
    }
  }

  let committed_files = match &branch_trees {
    Some((start, tip)) => changed_files(repository, start, tip)?,
    None => Vec::new(),
  };
  let files: BTreeSet<PathBuf> =
    work.parts.iter().map(|part| part.file.clone()).chain(committed_files.iter().cloned()).chain(work.unclear.iter().cloned()).collect();
  let files: Vec<PathBuf> = files.into_iter().collect();
  validate_paths(&files)?;

  // What the folder holds now, read through Git's own filters into a copy of the index.
  let scratch = tempfile::Builder::new().prefix("discard-").tempdir_in(repository.path()).map_err(|error| error.to_string())?;
  let folder = scratch.path().join("folder");
  match fs::copy(repository.path().join("index"), &folder) {
    Ok(_) => {}
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
      run(workdir, &folder, "read-tree", [head.id().to_string()])?;
    }
    Err(error) => return Err(format!("Could not copy Git's index: {error}")),
  }
  let staged = Index::open(&folder).map_err(message)?;
  let staged: Vec<Version> = files.iter().map(|file| in_index(&staged, file)).collect();
  add_from_folder(workdir, &folder, &files)?;
  let folder = Index::open(&folder).map_err(message)?;

  let mut writes = Vec::new();
  for (file, staged) in files.into_iter().zip(staged) {
    let here = in_index(&folder, &file);
    let mut next = Some(here);
    // The newest change goes first, since each one builds on those before it.
    for part in work.parts.iter().rev().filter(|part| part.file == file) {
      let Some(version) = next else { break };
      next = without(repository, version, part.before, part.after)?;
    }
    if let (Some((start, tip)), Some(version)) = (&branch_trees, next) {
      let (before, after) = (in_tree(start, &file), in_tree(tip, &file));
      // Work that is in the checked-out history is no change of the folder.
      if before != after && in_tree(&head_tree, &file) != after {
        next = without(repository, version, before, after)?;
      }
    }
    // Staged changes are the user's own preparation of a commit.
    let Some(next) = next.filter(|next| *next == here || staged == in_tree(&head_tree, &file)) else {
      plan.kept.push(file);
      continue;
    };
    let mut lost = false;
    for other in others.iter().filter(|other| other.file == file) {
      lost |= holds(repository, other, here)? && !holds(repository, other, next)?;
    }
    if lost {
      plan.kept.push(file);
      continue;
    }
    // Something of it may be left that nobody can name.
    if work.unclear.contains(&file) && next != in_tree(&head_tree, &file) {
      plan.kept.push(file.clone());
    }
    if next != here {
      plan.files.push(file.clone());
      writes.push((file, here, next));
    }
  }
  Ok(Decision { plan, writes, tip: tip_of_deleted, back, head: head.id() })
}

/// The first line of each commit after `start` up to `tip`, the oldest first.
fn summaries(repository: &Repository, start: Oid, tip: Oid) -> Result<Vec<String>, String> {
  let mut walk = repository.revwalk().map_err(message)?;
  walk.set_sorting(git2::Sort::TOPOLOGICAL | git2::Sort::REVERSE).map_err(message)?;
  walk.push(tip).map_err(message)?;
  walk.hide(start).map_err(message)?;
  walk
    .map(|id| {
      let commit = repository.find_commit(id.map_err(message)?).map_err(message)?;
      Ok(String::from_utf8_lossy(commit.message_bytes()).lines().next().unwrap_or_default().to_owned())
    })
    .collect()
}
