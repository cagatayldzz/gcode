//! Git work on what a person has reviewed: the state of a repository with the previews of publishing it, diffs named by a
//! revision, and staging, committing, fetching, pulling and pushing that are refused when what was reviewed has changed.
//! Nothing here knows who asks, so that a phone, a window or a review flow can use the same rules.

use crate::commit::{commit_checked, git_path};
use crate::commit_actions::git;
use crate::*;
use git2::{BranchType, ObjectType, Oid, Repository, Status, StatusOptions};
use std::path::{Path, PathBuf};

/// The most commits a preview of publishing or pulling lists; the counts say how many there are.
pub const PREVIEW_COMMITS: usize = 30;

/// Why a reviewed operation did nothing, or did not finish.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefusalCode {
  /// What was reviewed is not what is there now.
  Stale,
  /// The remote has commits the branch lacks.
  FetchFirst,
  /// Uncommitted changes are in the way.
  LocalChanges,
  /// Conflicts have to be resolved first.
  Conflicts,
  /// The server turned the login down, or there was none.
  Login,
  /// Anything else, told by the message.
  Failed,
}

// Naming the codes for whoever sends them on.
impl RefusalCode {
  /// The word that names the code.
  pub fn word(self) -> &'static str {
    match self {
      Self::Stale => "stale",
      Self::FetchFirst => "fetch_first",
      Self::LocalChanges => "local_changes",
      Self::Conflicts => "conflicts",
      Self::Login => "login",
      Self::Failed => "failed",
    }
  }
}

/// A refused or failed operation with a sentence for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
  pub code: RefusalCode,
  pub message: String,
}

// Making refusals.
impl Refusal {
  /// Something that was reviewed changed since.
  fn stale(what: &str) -> Self {
    Self { code: RefusalCode::Stale, message: format!("{what} changed since you reviewed it. Look at it again.") }
  }

  /// A failure whose kind is read from what Git said.
  fn from_git(message: String) -> Self {
    let code = if message.contains(FETCH_FIRST) || message.contains("non-fast-forward") {
      RefusalCode::FetchFirst
    } else if message.contains(LOCAL_CHANGES_IN_THE_WAY) {
      RefusalCode::LocalChanges
    } else if message.contains("conflicts") {
      RefusalCode::Conflicts
    } else if message.contains(NO_LOGIN) || message.contains(TOKEN_REFUSED) || command::login_refused(&message) {
      RefusalCode::Login
    } else {
      RefusalCode::Failed
    };
    Self { code, message: without_logins(&message) }
  }
}

// Failures of reading are plain failures.
impl From<String> for Refusal {
  /// A failure with no more specific kind.
  fn from(message: String) -> Self {
    Self::from_git(message)
  }
}

/// The text with the user names and passwords of addresses taken out, so that none is shown or sent on.
pub fn without_logins(text: &str) -> String {
  let mut parts = text.split("://");
  let mut clean = parts.next().unwrap_or_default().to_string();
  for part in parts {
    let end = part.find(|c: char| c == '/' || c.is_whitespace() || c == '\'' || c == '"').unwrap_or(part.len());
    let start = part[..end].rfind('@').map_or(0, |at| at + 1);
    clean.push_str("://");
    clean.push_str(&part[start..]);
  }
  clean
}

/// One changed file on one side, with its path from the top of the repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SideChange {
  pub path: PathBuf,
  pub kind: ChangeKind,
}

/// One commit of a preview.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitLine {
  pub id: String,
  pub summary: String,
}

/// A branch of a remote and how the checked-out branch stands against it, as of the last fetch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteTarget {
  pub remote: String,
  pub branch: String,
  /// The remote's address without any login in it.
  pub url: String,
  /// The remote-tracking branch is not known here: a push would create it.
  pub new_branch: bool,
  pub ahead: usize,
  pub behind: usize,
  pub outgoing: Vec<CommitLine>,
  pub incoming: Vec<CommitLine>,
}

/// What a person reviews before staging, committing or publishing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepositoryState {
  /// `None` while HEAD is detached.
  pub branch: Option<String>,
  /// The commit HEAD is on; empty before the first commit.
  pub head: String,
  pub staged: Vec<SideChange>,
  pub unstaged: Vec<SideChange>,
  pub conflicted: Vec<PathBuf>,
  /// The name of what is staged, which a commit has to match.
  pub index: String,
  pub operation: Operation,
  pub remotes: Vec<String>,
  /// Where a push would go, and what it would send.
  pub push: Option<RemoteTarget>,
  /// What a pull would bring in: the upstream branch.
  pub pull: Option<RemoteTarget>,
  /// The remote a fetch would ask.
  pub fetch: Option<String>,
}

/// The diff of one file on one side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewedDiff {
  /// The patch as text.
  pub patch: String,
  /// The name of this state of the file, which staging has to match.
  pub revision: String,
  /// Whether single hunks can be moved; otherwise only the whole file.
  pub partial: bool,
  raw: StageDiff,
}

/// The repository around `path` and its working folder.
fn open(path: &Path) -> Result<(Repository, PathBuf), String> {
  let repository = Repository::discover(path).map_err(|error| error.message().to_string())?;
  let workdir = repository.workdir().ok_or("The repository has no working folder.")?.to_path_buf();
  Ok((repository, workdir))
}

/// A short name for some bytes.
fn name_of(bytes: &[u8]) -> Result<String, String> {
  Oid::hash_object(ObjectType::Blob, bytes).map(|id| id.to_string()).map_err(|error| error.message().to_string())
}

/// The checked-out branch and the commit HEAD is on.
fn head_of(repository: &Repository) -> (Option<String>, String) {
  let branch = repository
    .find_reference("HEAD")
    .ok()
    .and_then(|head| head.symbolic_target().ok().flatten().and_then(|name| name.strip_prefix("refs/heads/")).map(str::to_string));
  let head = repository.head().ok().and_then(|head| head.peel_to_commit().ok()).map(|commit| commit.id().to_string()).unwrap_or_default();
  (branch, head)
}

/// The name of what differs between HEAD and the index, so that any staging or unstaging changes it.
fn index_revision(repository: &Repository) -> Result<String, String> {
  let message = |error: git2::Error| error.message().to_string();
  let tree = repository.head().ok().and_then(|head| head.peel_to_tree().ok());
  let mut index = repository.index().map_err(message)?;
  index.read(false).map_err(message)?;
  let diff = repository.diff_tree_to_index(tree.as_ref(), Some(&index), None).map_err(message)?;
  let mut listed = Vec::new();
  for delta in diff.deltas() {
    let file = delta.new_file();
    listed.extend_from_slice(file.path_bytes().unwrap_or_default());
    listed.extend_from_slice(format!("\0{}\0{:o}\n", file.id(), u32::from(file.mode())).as_bytes());
  }
  name_of(&listed)
}

/// The staged, the unstaged and the conflicted files.
type Changes = (Vec<SideChange>, Vec<SideChange>, Vec<PathBuf>);

/// The changed files of each side. Renames are not guessed: they show as a removal and an addition, which is what is staged.
fn changes(repository: &Repository) -> Result<Changes, String> {
  let mut options = StatusOptions::new();
  options.include_untracked(true).recurse_untracked_dirs(true).include_ignored(false);
  let statuses = repository.statuses(Some(&mut options)).map_err(|error| format!("Could not read the working tree status: {}", error.message()))?;
  let (mut staged, mut unstaged, mut conflicted) = (Vec::new(), Vec::new(), Vec::new());
  for entry in statuses.iter() {
    let Some(path) = git_path(entry.path_bytes()).map(PathBuf::from) else { continue };
    let status = entry.status();
    if status.contains(Status::CONFLICTED) {
      conflicted.push(path);
      continue;
    }
    let kind = |new: Status, deleted: Status, other: Status| {
      if status.contains(new) {
        Some(ChangeKind::New)
      } else if status.contains(deleted) {
        Some(ChangeKind::Deleted)
      } else {
        status.intersects(other).then_some(ChangeKind::Modified)
      }
    };
    if let Some(kind) = kind(Status::INDEX_NEW, Status::INDEX_DELETED, Status::INDEX_MODIFIED | Status::INDEX_TYPECHANGE) {
      staged.push(SideChange { path: path.clone(), kind });
    }
    if let Some(kind) = kind(Status::WT_NEW, Status::WT_DELETED, Status::WT_MODIFIED | Status::WT_TYPECHANGE) {
      unstaged.push(SideChange { path, kind });
    }
  }
  Ok((staged, unstaged, conflicted))
}

/// The commits `from` has and `hidden` lack, newest first, up to the preview's length, with how many there are.
fn commits(repository: &Repository, from: Oid, hidden: &[Oid]) -> Result<(usize, Vec<CommitLine>), String> {
  let message = |error: git2::Error| error.message().to_string();
  let mut walk = repository.revwalk().map_err(message)?;
  walk.push(from).map_err(message)?;
  for id in hidden {
    walk.hide(*id).map_err(message)?;
  }
  let (mut count, mut listed) = (0, Vec::new());
  for id in walk {
    let id = id.map_err(message)?;
    count += 1;
    if listed.len() < PREVIEW_COMMITS {
      let commit = repository.find_commit(id).map_err(message)?;
      let summary = commit.summary().ok().flatten().unwrap_or_default().to_string();
      listed.push(CommitLine { id: id.to_string(), summary });
    }
  }
  Ok((count, listed))
}

/// The remote and branch the checked-out branch follows.
fn upstream(repository: &Repository, branch: &str) -> Option<(String, String)> {
  let config = repository.config().ok()?;
  let remote = config.get_string(&format!("branch.{branch}.remote")).ok()?;
  let merge = config.get_string(&format!("branch.{branch}.merge")).ok()?;
  Some((remote, merge.strip_prefix("refs/heads/")?.to_string()))
}

/// The preview of one remote branch.
fn target(repository: &Repository, remote: &str, branch: &str, head: &str) -> Result<RemoteTarget, String> {
  let found = repository.find_remote(remote).map_err(|_| format!("There is no remote named {remote}."))?;
  let url = without_logins(found.url().ok().unwrap_or_default());
  let tracked = repository.find_reference(&format!("refs/remotes/{remote}/{branch}")).ok().and_then(|reference| reference.target());
  let head = Oid::from_str(head).ok().filter(|_| !head.is_empty());
  // A branch the remote is not known to have would send what no remote has yet.
  let known: Vec<Oid> = match tracked {
    Some(id) => vec![id],
    None => repository.references_glob("refs/remotes/*").map_err(|error| error.message().to_string())?.filter_map(|r| r.ok()?.target()).collect(),
  };
  let (ahead, outgoing) = head.map(|head| commits(repository, head, &known)).transpose()?.unwrap_or_default();
  let (behind, incoming) = match (tracked, head) {
    (Some(tracked), Some(head)) => commits(repository, tracked, &[head])?,
    _ => Default::default(),
  };
  Ok(RemoteTarget { remote: remote.into(), branch: branch.into(), url, new_branch: tracked.is_none(), ahead, behind, outgoing, incoming })
}

/// Reads what there is to review. `remote` picks where a push would go instead of the branch's own choice.
pub fn repository_state(path: &Path, remote: Option<&str>) -> Result<RepositoryState, String> {
  let (repository, _) = open(path)?;
  let (branch, head) = head_of(&repository);
  let (staged, unstaged, conflicted) = changes(&repository)?;
  let remotes: Vec<String> =
    repository.remotes().map_err(|error| error.message().to_string())?.iter().filter_map(|name| name.ok().map(str::to_string)).collect();
  let followed = branch.as_deref().and_then(|branch| upstream(&repository, branch)).filter(|(remote, _)| remotes.contains(remote));
  let origin = remotes.iter().find(|name| *name == "origin").or_else(|| remotes.first()).cloned();
  let fetch = followed.as_ref().map(|(remote, _)| remote.clone()).or_else(|| origin.clone());
  let push = match branch.as_deref() {
    Some(branch) => {
      let config = repository.config().map_err(|error| error.message().to_string())?;
      // Git's own order for where a push goes.
      let chosen = remote
        .map(str::to_string)
        .or_else(|| config.get_string(&format!("branch.{branch}.pushRemote")).ok())
        .or_else(|| config.get_string("remote.pushDefault").ok())
        .or_else(|| fetch.clone());
      // Only a branch of the same name is followed: one started from `origin/main` must not be pushed to `main`.
      chosen.map(|remote| target(&repository, &remote, branch, &head)).transpose()?
    }
    None => None,
  };
  let pull = followed.map(|(remote, name)| target(&repository, &remote, &name, &head)).transpose()?;
  Ok(RepositoryState {
    index: index_revision(&repository)?,
    operation: Operation::read(&repository),
    branch,
    head,
    staged,
    unstaged,
    conflicted,
    remotes,
    push,
    pull,
    fetch,
  })
}

/// The diff of one file (from the top of the repository) on one side, with the name of what was read.
pub fn reviewed_diff(path: &Path, file: &Path, side: StageSide) -> Result<ReviewedDiff, String> {
  let (repository, workdir) = open(path)?;
  let files = [file.to_path_buf()];
  let raw = staging_diff(&workdir, &files, side)?;
  // A file Git does not follow yet has no patch of the index, so its contents are shown as added.
  let patch = if raw.has_changes() && raw.text().is_empty() { diff_files(&workdir, &files)? } else { raw.text() };
  let mut seen = format!("{side:?}\0").into_bytes();
  seen.extend_from_slice(patch.as_bytes());
  let mut index = repository.index().map_err(|error| error.message().to_string())?;
  index.read(false).map_err(|error| error.message().to_string())?;
  if let Some(entry) = index.get_path(file, 0) {
    seen.extend_from_slice(format!("\0{}\0{:o}", entry.id, entry.mode).as_bytes());
  }
  // The contents themselves, since a patch says nothing of what changed inside a binary file.
  if side == StageSide::Unstaged {
    let place = workdir.join(file);
    let contents = match std::fs::symlink_metadata(&place) {
      Ok(found) if found.is_file() => Oid::hash_file(ObjectType::Blob, &place).map(|id| id.to_string()).map_err(|error| error.to_string())?,
      Ok(found) if found.is_symlink() => std::fs::read_link(&place).map_err(|error| error.to_string())?.to_string_lossy().into_owned(),
      _ => String::new(),
    };
    seen.extend_from_slice(format!("\0{contents}").as_bytes());
  }
  let partial = raw.hunks().next().is_some();
  Ok(ReviewedDiff { revision: name_of(&seen)?, partial, patch, raw })
}

/// Stages (from the unstaged side) or unstages (from the staged side) a file, or the hunks at the positions of the reviewed diff.
/// Refused when the diff is no longer the one with `revision`.
pub fn stage_reviewed(path: &Path, file: &Path, side: StageSide, revision: &str, hunks: &[usize]) -> Result<(), Refusal> {
  let (repository, workdir) = open(path)?;
  // Adding a conflicted file would mark it resolved with its markers in it.
  if repository.index().is_ok_and(|index| index.has_conflicts()) && changes(&repository)?.2.iter().any(|conflicted| conflicted == file) {
    return Err(Refusal { code: RefusalCode::Conflicts, message: "Resolve this file's conflicts on the computer first.".into() });
  }
  let now = reviewed_diff(&workdir, file, side)?;
  if now.revision != revision || !now.raw.has_changes() {
    return Err(Refusal::stale("This diff"));
  }
  let files = [file.to_path_buf()];
  let done = if hunks.is_empty() {
    change_index(&workdir, &files, side, None)
  } else if now.partial {
    // Compares the diff once more under the index lock.
    change_index_hunks(&workdir, &files, side, Some((&now.raw, hunks)))
  } else {
    Err("This change can only be staged as a whole file.".into())
  };
  done.map_err(|error| if error.contains("diff changed") { Refusal::stale("This diff") } else { Refusal::from_git(error) })
}

/// The staged changes as a patch, which is what a commit would record.
pub fn staged_patch(path: &Path) -> Result<String, String> {
  let output = git(path, &["diff", "--cached", "--no-color", "--no-ext-diff", "--no-textconv"])?;
  if !output.status.success() {
    return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
  }
  Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Commits what is staged, only while the branch, HEAD and the staged changes are the reviewed ones.
pub fn commit_reviewed(path: &Path, summary: &str, description: &str, branch: &str, head: &str, index: &str) -> Result<CommitOutcome, Refusal> {
  let mut refusal = None;
  // Asked while Git's index is locked, so that nothing is staged between the look and the commit.
  let mut check = |repository: &Repository| -> Result<(), String> {
    let (now_branch, now_head) = head_of(repository);
    let found = if now_branch.unwrap_or_default() != branch || now_head != head {
      Some(Refusal::stale("The branch"))
    } else if index_revision(repository)? != index {
      Some(Refusal::stale("What is staged"))
    } else {
      None
    };
    match found {
      Some(found) => {
        let message = found.message.clone();
        refusal = Some(found);
        Err(message)
      }
      None => Ok(()),
    }
  };
  let done = commit_checked(path, summary, description, &mut check);
  done.map_err(|error| refusal.unwrap_or_else(|| Refusal::from_git(error)))
}

/// Refuses when the checked-out branch or its commit is not the reviewed one.
fn expect_head(path: &Path, branch: &str, head: &str) -> Result<(), Refusal> {
  let (repository, _) = open(path)?;
  let (now_branch, now_head) = head_of(&repository);
  if now_branch.as_deref() != Some(branch) || now_head != head {
    return Err(Refusal::stale("The branch"));
  }
  Ok(())
}

/// Fetches one remote by name, removing remote branches that are gone there. No local branch and no file changes.
pub fn fetch_reviewed(path: &Path, remote: &str, credentials: Option<&Credentials>) -> Result<String, Refusal> {
  let (repository, _) = open(path)?;
  repository.find_remote(remote).map_err(|_| Refusal::stale("The list of remotes"))?;
  command::with_login(path, credentials, |credentials| {
    command::finish(command::run_git(path, &["fetch", "--prune", "--", remote], credentials, |_| {})?, "git fetch failed.")
  })
  .map_err(Refusal::from_git)
}

/// Pulls the upstream branch into the checked-out one, only while both are the reviewed ones. See [`pull`].
pub fn pull_reviewed(
  path: &Path,
  branch: &str,
  head: &str,
  remote: &str,
  remote_branch: &str,
  credentials: Option<&Credentials>,
) -> Result<String, Refusal> {
  expect_head(path, branch, head)?;
  let (repository, _) = open(path)?;
  if upstream(&repository, branch) != Some((remote.to_string(), remote_branch.to_string())) {
    return Err(Refusal::stale("The upstream branch"));
  }
  pull(path, credentials, |_| {}).map_err(Refusal::from_git)
}

/// Pushes exactly the reviewed commit to a branch of a remote, never by force. A branch without an upstream follows it afterwards.
pub fn push_reviewed(
  path: &Path,
  branch: &str,
  head: &str,
  remote: &str,
  remote_branch: &str,
  credentials: Option<&Credentials>,
) -> Result<String, Refusal> {
  expect_head(path, branch, head)?;
  let (repository, _) = open(path)?;
  repository.find_remote(remote).map_err(|_| Refusal::stale("The list of remotes"))?;
  if head.is_empty() || !git2::Reference::is_valid_name(&format!("refs/heads/{remote_branch}")) {
    return Err(Refusal::from_git("There is nothing to push to that branch.".into()));
  }
  // The commit is named by its id, so that one made meanwhile is not sent along.
  let refspec = format!("{head}:refs/heads/{remote_branch}");
  let message = command::with_login(path, credentials, |credentials| {
    command::finish(command::run_git(path, &["push", "--", remote, &refspec], credentials, |_| {})?, "git push failed.")
  })
  .map_err(Refusal::from_git)?;
  if upstream(&repository, branch).is_none() {
    if let Ok(mut local) = repository.find_branch(branch, BranchType::Local) {
      // The push happened; a branch that cannot be made to follow it is left as it is.
      if let Err(error) = local.set_upstream(Some(&format!("{remote}/{remote_branch}"))) {
        ws_activity::error("git", || format!("the pushed branch has no upstream: {}", error.message()));
      }
    }
  }
  Ok(message)
}

/// The address of a remote, for choosing the login it is given.
pub fn remote_address(path: &Path, remote: &str) -> Option<String> {
  let repository = Repository::discover(path).ok()?;
  let found = repository.find_remote(remote).ok()?;
  found.pushurl().ok().flatten().or_else(|| found.url().ok()).map(str::to_string)
}
