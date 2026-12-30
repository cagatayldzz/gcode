//! Work done in the shared folder, committed to a branch of its own and later merged back, without ever checking that branch out:
//! several conversations work in one folder, and a checkout would change the files under all of them.

use crate::claims::Part;
use crate::commit::{confined, literal, run, validate_paths, Head, IndexTransaction};
use git2::{BranchType, Index, IndexEntry, Oid, Repository, Tree};
use std::{
  collections::{HashMap, HashSet},
  ffi::{OsStr, OsString},
  fs,
  path::{Path, PathBuf},
};

mod aside;
mod base;
mod base_conflicts;
mod combine;
mod conflicts;
mod discard;
mod forward;
mod thread;

pub use aside::{bring_work_back, set_work_aside, MovedWork};
pub use base::fast_forward;
pub use base_conflicts::{prepare_base_resolution, BaseResolution};
pub use combine::{prepare_combination, Combination, Source};
pub use conflicts::{prepare_resolution, remote_conflicts, Resolution};
pub use discard::{discard_work, plan_discard, DiscardPlan, Discarded, ThreadWork};
pub use forward::{behind_origin, BehindBase};
pub use thread::{branch_changes, branch_file_diff, branch_file_patch, push_work, BranchChange};

/// The branch a new commit starts from when it does not exist yet, as `git update-ref` writes it.
const NO_COMMIT: &str = "0000000000000000000000000000000000000000";

/// The chosen files as they were when they were read, ready to be committed to a branch once there is a message for them.
#[derive(Clone, Debug)]
pub struct BranchCommit {
  /// The branch it goes to.
  pub branch: String,
  /// What the commit changes, for whoever writes its message.
  pub diff: String,
  tree: Oid,
  parent: Oid,
  /// The branch is there already and gets one more commit.
  exists: bool,
}

/// What merging a branch would bring.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchReview {
  pub commits: usize,
  /// The files it changes, relative to the repository.
  pub files: Vec<PathBuf>,
  /// The files both sides changed in ways Git cannot combine.
  pub conflicts: Vec<PathBuf>,
}

/// A finished merge.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BranchMerge {
  /// Files with newer edits in the folder: they were left as they are, and stay uncommitted.
  pub kept: Vec<PathBuf>,
  /// The merge is done, but something after it needs the user.
  pub warning: Option<String>,
}

/// The commit the base is at on `origin`, as last fetched.
fn remote_tip(repository: &Repository, base: &str) -> Option<Oid> {
  let remote = repository.find_branch(&format!("origin/{base}"), BranchType::Remote).ok()?;
  remote.get().peel_to_commit().ok().map(|commit| commit.id())
}

/// The content and mode of a file; `None` for one that is not there.
pub type Version = Option<(Oid, u32)>;

/// What a commit of work would hold.
#[derive(Clone, Debug)]
pub struct WorkCommit {
  /// `None` when the branch has all of it already.
  pub commit: Option<BranchCommit>,
  /// The files the commit changes, relative to the repository.
  pub files: Vec<PathBuf>,
  /// The files left out because a change in them builds on work the branch lacks. They can only be committed whole.
  pub tangled: Vec<PathBuf>,
}

/// The text of a libgit2 error.
pub(crate) fn message(error: git2::Error) -> String {
  error.message().to_owned()
}

/// The short code of a project, which its work branches start with: the first letters of the words of its name (`gCode` and
/// `great-code` are both `gc`), or the first two letters of a single word.
pub fn project_code(name: &str) -> String {
  let mut initials = String::new();
  let mut letters = String::new();
  let mut before: Option<char> = None;
  for letter in name.chars() {
    if letter.is_ascii_alphanumeric() {
      // A word starts after a separator, and at a capital that follows a small letter.
      let starts = before.is_none_or(|before| !before.is_ascii_alphanumeric() || (before.is_ascii_lowercase() && letter.is_ascii_uppercase()));
      if starts {
        initials.push(letter.to_ascii_lowercase());
      }
      letters.push(letter.to_ascii_lowercase());
    }
    before = Some(letter);
  }
  let code: String = if initials.len() > 1 { initials.chars().take(4).collect() } else { letters.chars().take(2).collect() };
  // A name without a single plain letter still needs a branch.
  if code.is_empty() {
    "work".into()
  } else {
    code
  }
}

/// The next free branch of a project: its code and the number after the highest one used here, on a remote or among `taken`, the
/// names that conversations keep for branches still to be made.
pub fn next_work_branch(path: &Path, code: &str, taken: &[String]) -> Result<String, String> {
  let repository = Repository::discover(path).map_err(message)?;
  let number = |name: &str| name.strip_prefix(code)?.strip_prefix('-')?.parse::<u64>().ok();
  let mut highest = taken.iter().filter_map(|name| number(name)).max().unwrap_or(0);
  for branch in repository.branches(None).map_err(message)? {
    let (branch, kind) = branch.map_err(message)?;
    let Some(name) = branch.name().ok().map(str::to_owned) else { continue };
    // The name of a remote branch starts with the remote.
    let name = if kind == BranchType::Remote { name.split_once('/').map_or(name.as_str(), |(_, name)| name) } else { name.as_str() };
    highest = highest.max(number(name).unwrap_or(0));
  }
  Ok(format!("{code}-{}", highest.saturating_add(1)))
}

/// The top folder of the repository that holds `path`: what the paths of its changes start from.
pub fn repository_root(path: &Path) -> Result<PathBuf, String> {
  let repository = Repository::discover(path).map_err(message)?;
  repository.workdir().map(Path::to_owned).ok_or_else(|| "The repository has no working folder.".into())
}

/// Whether there is a local branch of this name.
pub fn has_branch(path: &Path, name: &str) -> bool {
  Repository::discover(path).is_ok_and(|repository| repository.find_branch(name, BranchType::Local).is_ok())
}

/// Whether the checked-out branch has a commit.
pub fn has_commits(path: &Path) -> bool {
  Repository::discover(path).is_ok_and(|repository| repository.head().is_ok_and(|head| head.peel_to_commit().is_ok()))
}

/// Whether a local branch that is not checked out has no commit of its own: all of it is in the history of the checked-out commit.
pub fn is_empty_branch(path: &Path, name: &str) -> bool {
  let empty = || -> Option<bool> {
    let repository = Repository::discover(path).ok()?;
    let branch = repository.find_branch(name, BranchType::Local).ok()?;
    if branch.is_head() {
      return Some(false);
    }
    let tip = branch.get().peel_to_commit().ok()?.id();
    let head = repository.head().ok()?.peel_to_commit().ok()?.id();
    Some(tip == head || repository.graph_descendant_of(head, tip).ok()?)
  };
  empty().unwrap_or(false)
}

/// Creates a branch at the checked-out commit without switching to it, or brings one that has no commit of its own up to it.
pub fn place_empty_branch(path: &Path, name: &str) -> Result<(), String> {
  if has_branch(path, name) && !is_empty_branch(path, name) {
    return Ok(());
  }
  let repository = Repository::discover(path).map_err(message)?;
  let head = repository.head().and_then(|head| head.peel_to_commit()).map_err(message)?;
  repository.branch(name, &head, true).map(|_| ()).map_err(message)
}

/// The commit a local branch is at.
pub fn branch_tip(path: &Path, name: &str) -> Option<String> {
  let repository = Repository::discover(path).ok()?;
  let branch = repository.find_branch(name, BranchType::Local).ok()?;
  branch.get().peel_to_commit().ok().map(|commit| commit.id().to_string())
}

/// The commit `origin`'s branch of this name is at, as last fetched.
pub fn remote_branch_tip(path: &Path, name: &str) -> Option<String> {
  let repository = Repository::discover(path).ok()?;
  remote_tip(&repository, name).map(|id| id.to_string())
}

/// The branch `origin` delivers to by default, with the commit it is at as last fetched or pushed.
pub fn remote_default_tip(path: &Path) -> Option<(String, String)> {
  let repository = Repository::discover(path).ok()?;
  // A clone notes the default branch; a repository that got its remote later does not, so the usual names follow.
  let noted = repository
    .find_reference("refs/remotes/origin/HEAD")
    .ok()
    .and_then(|head| head.symbolic_target().ok().flatten().and_then(|target| target.strip_prefix("refs/remotes/origin/").map(str::to_string)));
  noted.into_iter().chain(["main", "master"].map(str::to_string)).find_map(|name| {
    let tip = remote_tip(&repository, &name)?.to_string();
    Some((name, tip))
  })
}

/// The commit of `origin`'s `base` that `branch` goes on from, as last fetched; `None` once `origin` has the branch.
pub fn unpushed_fork_point(path: &Path, branch: &str, base: &str) -> Option<String> {
  let repository = Repository::discover(path).ok()?;
  if remote_tip(&repository, branch).is_some() {
    return None;
  }
  let tip = repository.find_branch(branch, BranchType::Local).ok()?.get().peel_to_commit().ok()?.id();
  repository.merge_base(tip, remote_tip(&repository, base)?).ok().map(|id| id.to_string())
}

/// The branch finished work goes to: the repository's default one, when it is there locally.
pub fn main_branch(path: &Path) -> Option<String> {
  let entries = crate::branch_entries(path).ok()?;
  entries.into_iter().find(|entry| entry.default && entry.remote.is_none()).map(|entry| entry.name)
}

/// Those of `files` (relative to the repository) that are not in the folder as they are on `branch`: what a commit would add to it.
pub fn missing_on_branch(path: &Path, branch: &str, files: &[PathBuf]) -> Result<HashSet<PathBuf>, String> {
  if files.is_empty() {
    return Ok(HashSet::new());
  }
  let repository = Repository::discover(path).map_err(message)?;
  let tree = repository.find_branch(branch, BranchType::Local).and_then(|branch| branch.get().peel_to_tree()).map_err(message)?;
  let mut options = git2::DiffOptions::new();
  options.include_untracked(true).recurse_untracked_dirs(true).disable_pathspec_match(true);
  for file in files {
    // A path libgit2 refuses matches nothing, so the result is ignored.
    let _ = options.pathspec(file);
  }
  let diff = repository.diff_tree_to_workdir(Some(&tree), Some(&mut options)).map_err(message)?;
  Ok(diff.deltas().flat_map(|delta| [delta.new_file().path().map(Path::to_owned), delta.old_file().path().map(Path::to_owned)]).flatten().collect())
}

/// Reads `files` (relative to the repository) as they are in the folder into a commit for `branch`. A branch that exists gets the
/// commit on top; a new one starts at the current commit. Neither the folder, the index nor any branch changes.
pub fn prepare_branch_commit(path: &Path, branch: &str, files: &[PathBuf]) -> Result<BranchCommit, String> {
  if files.is_empty() {
    return Err("Choose at least one file to commit.".into());
  }
  let exists = has_branch(path, branch);
  prepare_work_commit(path, branch, &[], files)?
    .commit
    .ok_or_else(|| format!("The chosen files hold nothing that is not already on {}.", if exists { branch } else { "this branch" }))
}

/// Like [`prepare_branch_commit`], but takes only the changes in `parts` from files others work on too; the files in `whole` are
/// committed as they are in the folder.
pub fn prepare_work_commit(path: &Path, branch: &str, parts: &[Part], whole: &[PathBuf]) -> Result<WorkCommit, String> {
  validate_paths(whole)?;
  let repository = Repository::discover(path).map_err(message)?;
  let workdir = repository.workdir().ok_or("The repository has no working folder.")?;
  crate::operation::require_idle(&repository)?;
  let head = Head::read(&repository)?.tip.ok_or("Make a first commit before moving work to a branch.")?;
  let existing = repository.find_branch(branch, BranchType::Local).ok();
  let parent = match &existing {
    Some(existing) => {
      // Committing to a branch under a folder that has it checked out would leave that folder behind its own branch.
      if existing.is_head() {
        return Err(format!("{branch} is checked out here. Switch to the branch it should be merged into first."));
      }
      crate::linked::require_branch_available(&repository, branch)?;
      existing.get().peel_to_commit().map_err(message)?.id()
    }
    None => {
      crate::check_new_branch(path, branch)?;
      head
    }
  };
  // An index of its own keeps what the user staged out of the commit, and the commit out of the index.
  let scratch = tempfile::Builder::new().prefix("branch-").tempdir_in(repository.path()).map_err(|error| error.to_string())?;
  let index = scratch.path().join("index");
  let parent_tree = repository.find_commit(parent).and_then(|commit| commit.tree()).map_err(message)?;
  let (applied, tangled) = crate::claims::apply(&repository, &parent_tree, parts)?;
  run(workdir, &index, "read-tree", [applied.to_string()])?;
  add_from_folder(workdir, &index, whole)?;
  let tree = write_tree(workdir, &index)?;
  let tangled = tangled.into_iter().filter(|file| !whole.contains(file)).collect();
  if tree == parent_tree.id() {
    return Ok(WorkCommit { commit: None, files: Vec::new(), tangled });
  }
  let new_tree = repository.find_tree(tree).map_err(message)?;
  let diff = repository.diff_tree_to_tree(Some(&parent_tree), Some(&new_tree), None).map_err(message)?;
  let files = changed_files(&repository, &parent_tree, &new_tree)?;
  let commit = BranchCommit { branch: branch.to_owned(), diff: crate::patch_text(&diff)?, tree, parent, exists: existing.is_some() };
  Ok(WorkCommit { commit: Some(commit), files, tangled })
}

impl BranchCommit {
  /// Commits it with this message and moves (or creates) the branch. Fails without a trace when the branch changed meanwhile.
  pub fn publish(&self, path: &Path, summary: &str, description: &str) -> Result<(), String> {
    let (summary, description) = (summary.trim(), description.trim());
    if summary.is_empty() {
      return Err("Write a summary for the commit.".into());
    }
    let text = if description.is_empty() { summary.to_owned() } else { format!("{summary}\n\n{description}") };
    let repository = Repository::discover(path).map_err(message)?;
    let id = commit_tree(&repository, path, self.tree, &[self.parent], &text)?;
    let before = if self.exists { self.parent.to_string() } else { NO_COMMIT.to_owned() };
    move_branch(&repository, &self.branch, id, &before, summary)
  }
}

/// Reads what merging `branch` into `base` would do; nothing changes.
pub fn review_branch(path: &Path, branch: &str, base: &str) -> Result<BranchReview, String> {
  let repository = Repository::discover(path).map_err(message)?;
  let (head, other) = merge_sides(&repository, branch, base)?;
  let (commits, _) = repository.graph_ahead_behind(other, head).map_err(message)?;
  let (head, other) = (repository.find_commit(head).map_err(message)?, repository.find_commit(other).map_err(message)?);
  let mut merged = repository.merge_commits(&head, &other, None).map_err(message)?;
  let conflicts = conflicting(&merged)?;
  let files = if conflicts.is_empty() {
    let tree = merged.write_tree_to(&repository).and_then(|id| repository.find_tree(id)).map_err(message)?;
    changed_files(&repository, &head.tree().map_err(message)?, &tree)?
  } else {
    conflicts.clone()
  };
  Ok(BranchReview { commits, files, conflicts })
}

/// Merges `branch` into `base` as a single commit, without a merge commit (a squash). When `base` is not checked out only that branch moves and the folder stays as
/// it is, since it shows another branch. Otherwise the folder usually still holds the merged work as
/// uncommitted changes, which `git merge` refuses to touch; here a file that already has the merged content becomes committed, one
/// that is as it was before gets the merged content, and one with newer edits is left alone. Conflicts change nothing.
pub fn merge_work_branch(path: &Path, branch: &str, base: &str) -> Result<BranchMerge, String> {
  let repository = Repository::discover(path).map_err(message)?;
  let workdir = repository.workdir().ok_or("The repository has no working folder.")?;
  let here = is_checked_out(&repository, base);
  // Another folder that shows the branch would fall behind it.
  if !here {
    crate::linked::require_branch_available(&repository, base)?;
  }
  let index = IndexTransaction::open(&repository, workdir)?;
  crate::operation::require_idle(&repository)?;
  let (head, other) = merge_sides(&repository, branch, base)?;
  // The branch was merged elsewhere already, for example in a terminal.
  if repository.graph_descendant_of(head, other).map_err(message)? || head == other {
    return Ok(BranchMerge::default());
  }
  let (ours, theirs) = (repository.find_commit(head).map_err(message)?, repository.find_commit(other).map_err(message)?);
  let mut merged = repository.merge_commits(&ours, &theirs, None).map_err(message)?;
  let conflicts = conflicting(&merged)?;
  if !conflicts.is_empty() {
    return Err(format!("{branch} conflicts with {base} in {}. Nothing was changed.", names(&conflicts)));
  }
  let old = ours.tree().map_err(message)?;
  let tree = merged.write_tree_to(&repository).and_then(|id| repository.find_tree(id)).map_err(message)?;
  // A squashed branch never becomes part of the history of `base`, so one that brings nothing new was merged before.
  if tree.id() == old.id() {
    return Ok(BranchMerge::default());
  }
  let reason = format!("Squash branch '{branch}'");
  // A branch that is one commit on top of `base` already is the single commit wanted. Taking it as it is keeps its author and
  // signature, and the graph does not show the same work twice.
  let single = theirs.parent_count() == 1 && theirs.parent_id(0).map_err(message)? == head;
  let squash = || {
    if single {
      return Ok(other);
    }
    commit_tree(&repository, path, tree.id(), &[head], &squash_message(&repository, &[head], other, &reason)?)
  };
  if !here {
    move_branch(&repository, base, squash()?, &head.to_string(), &reason)?;
    return Ok(BranchMerge::default());
  }
  let files = changed_files(&repository, &old, &tree)?;

  // What the folder holds now, read through Git's own filters into a copy of the index.
  let folder = index.scratch.path().join("folder");
  fs::copy(&index.shadow, &folder).map_err(|error| format!("Could not copy Git's index: {error}"))?;
  add_from_folder(workdir, &folder, &files)?;
  let (folder, staged) = (Index::open(&folder).map_err(message)?, Index::open(&index.shadow).map_err(message)?);
  let (mut update, mut kept) = (Vec::new(), Vec::new());
  for file in &files {
    let (before, after) = (in_tree(&old, file), in_tree(&tree, file));
    let (here, stage) = (in_index(&folder, file), in_index(&staged, file));
    // Content that is only in the index would be lost when the index moves to the merge.
    if stage != before && stage != after && stage != here {
      return Err(format!("{} has staged changes that differ from the folder. Commit or unstage them first.", file.display()));
    }
    if here == after {
      continue;
    }
    if here == before {
      update.push(file.clone());
    } else {
      kept.push(file.clone());
    }
  }

  let id = squash()?;
  move_branch(&repository, base, id, &head.to_string(), &reason)?;
  // The merge stands from here on: what goes wrong now is told, not taken back.
  let result = (|| {
    if !files.is_empty() {
      let specs = files.iter().map(|file| literal(file.as_os_str()));
      let arguments = [OsString::from("--quiet"), id.to_string().into(), "--".into()].into_iter().chain(specs);
      run(workdir, &index.shadow, "reset", arguments)?;
    }
    for file in &update {
      write_merged(workdir, &index.shadow, file, in_tree(&tree, file).is_some())?;
    }
    index.publish()
  })();
  let warning = result.err().map(|error| format!("{branch} was merged, but the folder could not be brought up to date. Review its changes. {error}"));
  Ok(BranchMerge { kept, warning })
}

/// The title and description of a pull request for `branch`, written from the commits it has and `base` does not, here or on
/// `origin`: the message of its only commit, or the first summary with all of them listed.
pub fn branch_message(path: &Path, branch: &str, base: &str) -> Result<(String, String), String> {
  let repository = Repository::discover(path).map_err(message)?;
  let (head, other) = merge_sides(&repository, branch, base)?;
  // The local base may be behind the remote one, whose commits are not part of this work.
  let remote = repository.find_branch(&format!("origin/{base}"), BranchType::Remote).ok();
  let remote = remote.and_then(|remote| remote.get().peel_to_commit().ok()).map(|commit| commit.id());
  let hidden: Vec<Oid> = std::iter::once(head).chain(remote).collect();
  let text = squash_message(&repository, &hidden, other, branch)?;
  let (title, description) = text.split_once('\n').unwrap_or((&text, ""));
  Ok((title.trim().to_owned(), description.trim().to_owned()))
}

/// The message of the commit that stands for a whole branch: that of its only commit, or the summary of the first one with the
/// summaries of all in a list under it. `fallback` is for a branch that holds nothing but merges.
fn squash_message(repository: &Repository, hidden: &[Oid], other: Oid, fallback: &str) -> Result<String, String> {
  let mut walk = repository.revwalk().map_err(message)?;
  walk.set_sorting(git2::Sort::TOPOLOGICAL | git2::Sort::REVERSE).map_err(message)?;
  walk.push(other).map_err(message)?;
  for id in hidden {
    walk.hide(*id).map_err(message)?;
  }
  let mut texts = Vec::new();
  for id in walk {
    let commit = repository.find_commit(id.map_err(message)?).map_err(message)?;
    // Merges that only brought the branch up to date say nothing about its work.
    if commit.parent_count() < 2 {
      texts.push(String::from_utf8_lossy(commit.message_bytes()).trim().to_owned());
    }
  }
  if texts.len() < 2 {
    return Ok(texts.pop().filter(|text| !text.is_empty()).unwrap_or_else(|| fallback.to_owned()));
  }
  let summaries: Vec<&str> = texts.iter().filter_map(|text| text.lines().next()).collect();
  let title = summaries.first().copied().unwrap_or(fallback);
  let list: Vec<String> = summaries.iter().map(|summary| format!("- {summary}")).collect();
  Ok(format!("{title}\n\n{}", list.join("\n")))
}

/// Whether the folder shows this branch.
fn is_checked_out(repository: &Repository, branch: &str) -> bool {
  repository.head().is_ok_and(|head| head.is_branch() && head.shorthand().ok() == Some(branch))
}

/// The commits of a merge: that of `base` and that of `branch`.
fn merge_sides(repository: &Repository, branch: &str, base: &str) -> Result<(Oid, Oid), String> {
  let tip = |name: &str| {
    let found = repository.find_branch(name, BranchType::Local).map_err(|_| format!("There is no local branch named {name}."))?;
    found.get().peel_to_commit().map(|commit| commit.id()).map_err(message)
  };
  Ok((tip(base)?, tip(branch)?))
}

/// Takes the files as they are in the folder into `index`; one that is gone from the folder leaves it.
fn add_from_folder(workdir: &Path, index: &Path, files: &[PathBuf]) -> Result<(), String> {
  let known = Index::open(index).map_err(message)?;
  let mut specs = Vec::new();
  for file in files {
    // Git refuses a path that is neither in the folder nor in the index, and there is nothing to take in for it.
    let there = confined(workdir, file)?.symlink_metadata().is_ok();
    if there || known.get_path(file, 0).is_some() {
      specs.push(literal(file.as_os_str()));
    }
  }
  if specs.is_empty() {
    return Ok(());
  }
  // Forced, since a tracked file may match an ignore rule.
  let arguments = ["--all", "--force", "--"].into_iter().map(OsString::from).chain(specs);
  run(workdir, index, "add", arguments).map(|_| ())
}

/// Writes the tree of an index and returns its id.
fn write_tree(workdir: &Path, index: &Path) -> Result<Oid, String> {
  let output = run(workdir, index, "write-tree", [] as [&OsStr; 0])?;
  Oid::from_str(String::from_utf8_lossy(&output.stdout).trim()).map_err(message)
}

/// Makes a commit of a tree with the user's identity, signed when the repository signs its commits. No branch moves.
fn commit_tree(repository: &Repository, path: &Path, tree: Oid, parents: &[Oid], text: &str) -> Result<Oid, String> {
  let workdir = repository.workdir().ok_or("The repository has no working folder.")?;
  let scratch = tempfile::Builder::new().prefix("message-").tempdir_in(repository.path()).map_err(|error| error.to_string())?;
  let file = scratch.path().join("message");
  fs::write(&file, text).map_err(|error| format!("Could not prepare the commit message: {error}"))?;
  let mut arguments: Vec<OsString> = Vec::new();
  // `git commit-tree` does not follow `commit.gpgsign` by itself.
  if crate::signing(path)?.enabled {
    arguments.push("-S".into());
  }
  for parent in parents {
    arguments.extend(["-p".into(), parent.to_string().into()]);
  }
  arguments.extend(["-F".into(), file.into_os_string(), tree.to_string().into()]);
  let output = run(workdir, &scratch.path().join("index"), "commit-tree", arguments)?;
  Oid::from_str(String::from_utf8_lossy(&output.stdout).trim()).map_err(message)
}

/// Moves a branch from the commit it was read at; Git refuses when it moved meanwhile.
fn move_branch(repository: &Repository, branch: &str, to: Oid, from: &str, reason: &str) -> Result<(), String> {
  let workdir = repository.workdir().ok_or("The repository has no working folder.")?;
  let output = crate::commit_actions::git(workdir, &["update-ref", "-m", reason, &format!("refs/heads/{branch}"), &to.to_string(), from])?;
  if output.status.success() {
    Ok(())
  } else {
    Err(crate::commit_actions::failure(&output, "Git could not move the branch."))
  }
}

/// Brings one file of the folder to its merged content, or removes it with the folders that become empty.
fn write_merged(workdir: &Path, index: &Path, file: &Path, exists: bool) -> Result<(), String> {
  if exists {
    return run(workdir, index, "checkout-index", [OsStr::new("--force"), OsStr::new("--"), file.as_os_str()]).map(|_| ());
  }
  let place = confined(workdir, file)?;
  if place.symlink_metadata().is_ok() {
    fs::remove_file(&place).map_err(|error| format!("Could not remove {}: {error}", file.display()))?;
  }
  // Removing a folder that still holds something fails, which ends the walk.
  let mut parent = place.parent();
  while let Some(folder) = parent.filter(|folder| *folder != workdir && fs::remove_dir(folder).is_ok()) {
    parent = folder.parent();
  }
  Ok(())
}

/// The files that differ between two trees; a renamed file is there under both names.
pub(crate) fn changed_files(repository: &Repository, old: &Tree, new: &Tree) -> Result<Vec<PathBuf>, String> {
  let diff = repository.diff_tree_to_tree(Some(old), Some(new), None).map_err(message)?;
  Ok(diff.deltas().filter_map(|delta| delta.new_file().path().or(delta.old_file().path()).map(Path::to_owned)).collect())
}

/// The files a prospective merge could not combine, each once.
fn conflicting(index: &Index) -> Result<Vec<PathBuf>, String> {
  let mut found = Vec::new();
  let mut seen = HashSet::new();
  for conflict in index.conflicts().map_err(message)? {
    let conflict = conflict.map_err(message)?;
    for entry in [conflict.our, conflict.their, conflict.ancestor].into_iter().flatten() {
      if let Some(path) = crate::commit::git_path(&entry.path).map(PathBuf::from).filter(|path| seen.insert(path.clone())) {
        found.push(path);
      }
    }
  }
  Ok(found)
}

/// The content and mode of a file in a tree.
pub(crate) fn in_tree(tree: &Tree, file: &Path) -> Version {
  tree.get_path(file).ok().map(|entry| (entry.id(), entry.filemode() as u32))
}

/// The content and mode of a file in an index.
fn in_index(index: &Index, file: &Path) -> Option<(Oid, u32)> {
  index.get_path(file, 0).map(|IndexEntry { id, mode, .. }| (id, mode))
}

/// The first few files by name, for a message.
fn names(files: &[PathBuf]) -> String {
  let shown: Vec<String> = files.iter().take(3).map(|file| file.display().to_string()).collect();
  let further = files.len().saturating_sub(shown.len());
  if further > 0 {
    format!("{} and {further} more", shown.join(", "))
  } else {
    shown.join(", ")
  }
}
