//! Operations with a remote, and the address of it.

use crate::*;
use git2::Repository;
use std::path::{Path, PathBuf};

/// The folder name `git clone` would pick for `url`: `https://github.com/a/project.git` gives `project`.
pub fn repository_name(url: &str) -> Option<String> {
  let trimmed = url.trim().trim_end_matches('/');
  let last = trimmed.rsplit(['/', ':']).next()?;
  let name = last.strip_suffix(".git").unwrap_or(last);
  (!name.is_empty()).then(|| name.to_string())
}

/// Clones `url` into `parent/<repository name>` with the `git` program, so the user's own SSH keys and
/// credential helpers apply. It never asks for input: a repository that needs a login fails with git's message.
pub fn clone(url: &str, parent: &Path, credentials: Option<&Credentials>) -> Result<PathBuf, String> {
  clone_with_progress(url, parent, credentials, |_| {})
}

/// Clone a repository while reporting Git's progress without changing its credential handling.
pub fn clone_with_progress(url: &str, parent: &Path, credentials: Option<&Credentials>, on_progress: impl FnMut(&str)) -> Result<PathBuf, String> {
  let url = url.trim();
  let name = repository_name(url).ok_or("Enter a repository URL.")?;
  let path = parent.join(&name);
  if path.exists() {
    return Err(format!("{} already exists.", path.display()));
  }
  // Place the progress flag before the argument separator so URLs remain literal arguments.
  let (success, output) = run_git(parent, &["clone", "--", url, &name], credentials, on_progress)?;
  if success {
    Ok(path)
  } else {
    Err(last_line(&output).to_string())
  }
}

/// Pushes the current branch with the `git` program, so the user's own credentials apply; a branch without an upstream is
/// published to `origin`. `on_progress` gets git's progress lines ("Writing objects: 45% …") while it runs. With `credentials`
/// (a connected account's token) they are tried first, and the user's own login after a refusal.
pub fn push(path: &Path, credentials: Option<&Credentials>, mut on_progress: impl FnMut(&str)) -> Result<String, String> {
  with_login(path, credentials, |credentials| {
    let mut result = run_git(path, &["push"], credentials, &mut on_progress)?;
    if !result.0 && result.1.contains("no upstream branch") {
      result = run_git(path, &["push", "--set-upstream", "origin", "HEAD"], credentials, &mut on_progress)?;
    }
    finish(result, "git push failed.")
  })
}

/// Pushes one local branch to `origin` and makes that its upstream, whether or not the folder shows it. Nothing is checked out.
/// Where `origin` still has the branch of an earlier pull request whose work the default branch holds, the branch is replaced.
/// Credentials and progress work as in [`push`].
pub fn push_branch(path: &Path, branch: &str, credentials: Option<&Credentials>, mut on_progress: impl FnMut(&str)) -> Result<String, String> {
  // The full name keeps a branch called like an option or a tag from being read as one.
  let refspec = format!("refs/heads/{branch}:refs/heads/{branch}");
  with_login(path, credentials, |credentials| {
    let mut result = run_git(path, &["push", "--set-upstream", "origin", &refspec], credentials, &mut on_progress)?;
    // A refused push is tried again only where replacing what the remote has loses nothing.
    if !result.0 {
      if let Some(old) = landed_remote_tip(path, branch) {
        // The lease names the commit that was checked, so anything pushed there since then still refuses the push.
        let lease = format!("--force-with-lease=refs/heads/{branch}:{old}");
        result = run_git(path, &["push", "--set-upstream", &lease, "origin", &refspec], credentials, &mut on_progress)?;
      }
    }
    finish(result, "git push failed.")
  })
}

/// How many commits of the default branch are searched for the one that took in a branch.
const LANDED_SEARCH_LIMIT: usize = 200;

/// The commit `origin` has for `branch`, as last known, if the local branch left it behind and the default branch of `origin`
/// took its work in. That is what a squashed or rebased pull request leaves when the remote keeps its branch.
fn landed_remote_tip(path: &Path, branch: &str) -> Option<git2::Oid> {
  let repository = Repository::discover(path).ok()?;
  let commit_of = |name: String| repository.find_reference(&name).and_then(|reference| reference.peel_to_commit()).ok();
  let old = commit_of(format!("refs/remotes/origin/{branch}"))?.id();
  let new = commit_of(format!("refs/heads/{branch}"))?.id();
  // A branch that only grew needs no replacing.
  if old == new || repository.graph_descendant_of(new, old).ok()? {
    return None;
  }
  let main = ["HEAD", "main", "master"].iter().find_map(|name| commit_of(format!("refs/remotes/origin/{name}")))?.id();
  let mut walk = repository.revwalk().ok()?;
  walk.push(main).ok()?;
  walk.hide(old).ok()?;
  // Each commit is asked by itself, since later commits may have changed the same lines again.
  let landed = walk.take(LANDED_SEARCH_LIMIT).filter_map(Result::ok).any(|id| merged_into_commit(&repository, old, id));
  landed.then_some(old)
}

/// Whether `origin`, as last fetched, has the work of `branch` in `base` or in its default branch: by a merge, or by a squash or
/// rebase, after which merging the branch again would bring nothing.
pub fn merged_on_remote(path: &Path, branch: &str, base: &str) -> bool {
  let Ok(repository) = Repository::discover(path) else { return false };
  let tip = repository.find_branch(branch, git2::BranchType::Local).and_then(|branch| branch.get().peel_to_commit());
  let Ok(tip) = tip else { return false };
  [format!("refs/remotes/origin/{base}"), "refs/remotes/origin/HEAD".to_string()].iter().any(|name| merged_into(&repository, tip.id(), name))
}

/// Whether the branch at `reference` has the work of the commit `tip`, so that merging `tip` into it would change nothing.
fn merged_into(repository: &Repository, tip: git2::Oid, reference: &str) -> bool {
  let target = repository.find_reference(reference).and_then(|reference| reference.peel_to_commit());
  target.is_ok_and(|target| merged_into_commit(repository, tip, target.id()))
}

/// As [`merged_into`], for one commit.
fn merged_into_commit(repository: &Repository, tip: git2::Oid, target: git2::Oid) -> bool {
  if target == tip || repository.graph_descendant_of(target, tip).unwrap_or(false) {
    return true;
  }
  // A squash or rebase leaves no trace in the history, so the content is compared instead.
  let (Ok(target), Ok(tip)) = (repository.find_commit(target), repository.find_commit(tip)) else { return false };
  let Ok(mut merged) = repository.merge_commits(&target, &tip, None) else { return false };
  !merged.has_conflicts() && merged.write_tree_to(repository).is_ok_and(|tree| tree == target.tree_id())
}

/// A local branch and where the branch of the same name it follows was before the remote was asked.
struct Followed {
  name: String,
  /// The full name of the remote-tracking reference.
  reference: String,
  /// The commit that reference was at.
  tip: git2::Oid,
}

/// The local branches that follow a branch of their own name which is still known here.
fn followed_branches(path: &Path) -> Vec<Followed> {
  let Ok(repository) = Repository::discover(path) else { return Vec::new() };
  let Ok(branches) = repository.branches(Some(git2::BranchType::Local)) else { return Vec::new() };
  branches
    .filter_map(Result::ok)
    .filter_map(|(branch, _)| {
      let name = branch.name().ok()?.to_string();
      let upstream = branch.upstream().ok()?;
      let reference = upstream.get().name().ok()?.to_string();
      // A branch started from another one (`topic` following `origin/main`) is not that branch's local copy.
      reference.ends_with(&format!("/{name}")).then_some(())?;
      let tip = upstream.get().target()?;
      Some(Followed { name, reference, tip })
    })
    .collect()
}

/// Deletes the local branches whose remote branch the last command pruned and whose work is in the default branch. Any other is
/// kept, because a removed remote branch (a closed request, a deletion by mistake) can leave the local one as the only copy. The
/// default branch and (by [`delete_branch`]) a branch that is checked out here or in a worktree are kept too.
fn delete_gone_branches(path: &Path, followed: Vec<Followed>) {
  let Ok(repository) = Repository::discover(path) else { return };
  // Without a default branch there is nothing to prove the work is kept elsewhere.
  let Some(default) = main_branch(path) else { return };
  for Followed { name, reference, tip } in followed {
    if default == name || repository.find_reference(&reference).is_ok() {
      continue;
    }
    let local = repository.find_branch(&name, git2::BranchType::Local).ok().and_then(|branch| branch.get().target());
    let Some(local) = local else { continue };
    // Having been pushed is not enough; the work has to still be there, in the default branch here or on the remote. Commits made
    // after the last push are part of that comparison, so they keep the branch as well.
    let pushed = local == tip || repository.graph_descendant_of(tip, local).unwrap_or(false);
    if pushed && (merged_on_remote(path, &name, &default) || merged_into(&repository, local, &format!("refs/heads/{default}"))) {
      // The remote command has its own outcome; a branch that cannot be deleted simply stays in the list.
      if let Err(error) = delete_branch(path, &name) {
        ws_activity::error("git", || format!("the branch removed on the remote was kept here: {error}"));
      }
    }
  }
}

/// Fetches the remote of the current branch (`git fetch --prune`): branches removed there leave the list here too (see
/// [`delete_gone_branches`]). Changes nothing in the working tree.
pub fn fetch(path: &Path, credentials: Option<&Credentials>, mut on_progress: impl FnMut(&str)) -> Result<String, String> {
  // Read before the command, which removes the references that say what each branch had on the remote.
  let followed = followed_branches(path);
  let result =
    with_login(path, credentials, |credentials| finish(run_git(path, &["fetch", "--prune"], credentials, &mut on_progress)?, "git fetch failed."));
  delete_gone_branches(path, followed);
  result
}

/// Brings in the remote's new commits with `git pull`: a branch that only fell behind moves forward, and one
/// that has commits of its own gets a merge commit. The user's `pull.rebase` setting is honored; without one the pull merges,
/// instead of asking git to choose. A merge that conflicts stays in progress (see [`read_merge`]) for the conflict resolver, and
/// the error says so.
pub fn pull(path: &Path, credentials: Option<&Credentials>, mut on_progress: impl FnMut(&str)) -> Result<String, String> {
  let repository = Repository::discover(path).map_err(|error| error.message().to_string())?;
  operation::require_idle(&repository)?;
  let rebase_configured = repository.config().is_ok_and(|config| config.get_entry("pull.rebase").is_ok());
  let arguments: &[&str] = if rebase_configured { &["pull", "--prune"] } else { &["pull", "--prune", "--no-rebase", "--no-edit"] };
  // Read before the command, which removes the references that say what each branch had on the remote.
  let followed = followed_branches(path);
  let result = with_login(path, credentials, |credentials| {
    let result = run_git(path, arguments, credentials, &mut on_progress)?;
    // git reports the conflicting files on its standard output, which is not read: the state of the repository says it.
    if !result.0 {
      match Operation::read(&repository) {
        Operation::Merge => return Err("The pull has merge conflicts. Resolve them to finish the merge, or abort it.".into()),
        Operation::Rebase => {
          return Err("The pull stopped during rebase. Resolve and stage the conflicts, then continue or abort the rebase.".into())
        }
        _ => {}
      }
    }
    finish(result, "git pull failed.")
  });
  // Also after a failure: the fetch half may have pruned already.
  delete_gone_branches(path, followed);
  result
}

/// Pulls over uncommitted changes: they are stashed first and put back after the pull. If putting them back conflicts, or the pull
/// fails, they stay in the branch's stash and the error says so.
pub fn pull_over_local_changes(path: &Path, credentials: Option<&Credentials>, on_progress: impl FnMut(&str)) -> Result<String, String> {
  let repository = Repository::discover(path).map_err(|error| error.message().to_string())?;
  let branch = repository.head().ok().and_then(|head| head.shorthand().ok().map(str::to_string)).ok_or("There is no branch to pull.")?;
  drop(repository);
  stash_changes(path, &branch)?;
  let pulled = pull(path, credentials, on_progress);
  match restore_stash(path, &branch) {
    Ok(()) => {
      let _ = discard_stash(path, &branch);
      pulled
    }
    Err(error) => Err(format!(
      "{} Your changes are kept in this branch's stash: {error}",
      pulled.err().unwrap_or_else(|| "The pull finished, but your changes could not be put back.".to_string())
    )),
  }
}

/// Whether a branch is neither here nor on `origin`, as last fetched: it was removed there and [`fetch`] removed it here.
pub fn branch_is_gone(path: &Path, name: &str) -> bool {
  Repository::discover(path).is_ok_and(|repository| {
    repository.find_branch(name, git2::BranchType::Local).is_err()
      && repository.find_branch(&format!("origin/{name}"), git2::BranchType::Remote).is_err()
  })
}

/// Whether a remote branch already has the commit.
pub(crate) fn on_remote(repository: &Repository, id: git2::Oid) -> bool {
  let Ok(references) = repository.references_glob("refs/remotes/*") else { return false };
  references
    .filter_map(Result::ok)
    .filter_map(|reference| reference.target())
    .any(|tip| tip == id || repository.graph_descendant_of(tip, id).unwrap_or(false))
}

/// Takes the last commit back, like `git reset --soft HEAD~1`: the branch goes to the commit before it, and the files and the
/// index stay as they are, so its changes are back in the list of changes. Returns the message it had, as (summary, description),
/// to put back in the commit box. Only the commit HEAD is on can be undone, not a merge or the first commit, and not one a remote
/// branch already has: that would rewrite published history.
pub fn undo_commit(path: &Path, id: &str) -> Result<(String, String), String> {
  let repository = Repository::discover(path).map_err(|error| error.message().to_string())?;
  operation::require_idle(&repository)?;
  let commit = repository.head().ok().and_then(|head| head.peel_to_commit().ok()).ok_or("There is no commit to undo.")?;
  if commit.id().to_string() != id {
    return Err("Only the last commit of the branch can be undone.".into());
  }
  if commit.parent_count() != 1 {
    return Err(
      if commit.parent_count() == 0 { "The first commit of a repository cannot be undone." } else { "A merge commit cannot be undone here." }.into(),
    );
  }
  if on_remote(&repository, commit.id()) {
    return Err("This commit is already on the remote; undoing it would rewrite published history.".into());
  }
  let parent = commit.parent(0).map_err(|error| error.message().to_string())?;
  repository.reset(parent.as_object(), git2::ResetType::Soft, None).map_err(|error| error.message().to_string())?;
  let message = commit.message().unwrap_or("");
  let (summary, rest) = message.split_once('\n').unwrap_or((message, ""));
  Ok((summary.trim().to_string(), rest.trim().to_string()))
}

/// The name of the remote the current branch follows, else `origin`, else the first remote; `None` without remotes.
pub(crate) fn main_remote_name(repository: &Repository) -> Option<String> {
  let remotes = repository.remotes().ok()?;
  let followed = repository
    .head()
    .ok()
    .and_then(|head| head.name().ok().map(str::to_string))
    .and_then(|name| repository.branch_upstream_remote(&name).ok())
    .and_then(|remote| remote.as_str().ok().map(str::to_string));
  followed
    .or_else(|| remotes.iter().flatten().find(|name| *name == "origin").map(str::to_string))
    .or_else(|| remotes.iter().flatten().next().map(str::to_string))
}

/// The URL of the remote the current branch follows, else `origin`, else the first remote; `None` without remotes.
pub fn remote_url(path: &Path) -> Option<String> {
  let repository = Repository::discover(path).ok()?;
  let name = main_remote_name(&repository)?;
  let remote = repository.find_remote(&name).ok()?;
  remote.url().ok().map(str::to_string)
}

/// Points the remote that [`remote_url`] reports at `url` (a repository that was renamed or moved), or adds `origin` when there is
/// no remote yet. Branches keep following the same remote, so nothing else changes. Fetching afterwards brings in what is there.
pub fn set_remote_url(path: &Path, url: &str) -> Result<(), String> {
  let url = url.trim();
  if url.is_empty() || url.chars().any(char::is_whitespace) {
    return Err("The remote address must not be empty or contain spaces.".into());
  }
  let repository = Repository::discover(path).map_err(|_| "This folder is not a Git repository.".to_string())?;
  match main_remote_name(&repository) {
    Some(name) => repository.remote_set_url(&name, url),
    None => repository.remote("origin", url).map(|_| ()),
  }
  .map_err(|error| error.message().to_string())
}

/// How many remotes the repository has; none outside a repository.
pub fn remote_count(path: &Path) -> usize {
  Repository::discover(path).ok().and_then(|repository| repository.remotes().ok().map(|remotes| remotes.len())).unwrap_or(0)
}
