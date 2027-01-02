//! What a phone may do with the history and the branches of a listed project's repository: read the commit graph, search it,
//! create and switch branches, compare, merge and rebase, and finish or abort what stopped on conflicts. Everything that changes
//! the repository names what the phone saw (the branch and its commit, the operation's token, the file's revision), so that an old
//! screen cannot act on a repository that moved meanwhile.

use serde::Deserialize;
use serde_json::{json, Value};
use std::{
  collections::HashSet,
  path::{Path, PathBuf},
};
use ws_git::{Changes, ConflictKind, GraphRow, MergeOutcome, MergeSide, Operation, OperationState, OperationStep, ResetMode, SearchKind};

/// The most commits of the graph sent at once.
const GRAPH_PAGE: usize = 200;

/// The most commits listed of each side of a comparison.
const COMPARE_LIMIT: usize = 100;

/// The most conflicting or changed files named in one answer.
const FILE_NAMES: usize = 500;

/// The longest conflicted text a phone edits, in bytes; a longer file is only resolved by choosing a side.
pub const CONFLICT_LIMIT: usize = 200_000;

/// What to do with uncommitted changes when leaving a branch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Carry {
  /// Stash them on the branch being left.
  Leave,
  /// Take them along.
  Bring,
}

/// How a conflicted file is resolved.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "choice", rename_all = "lowercase")]
pub enum Resolve {
  /// With the text the phone wrote.
  Text { text: String },
  /// With this branch's side.
  Ours,
  /// With the other side.
  Theirs,
}

/// What happens next to the operation that stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Step {
  Continue,
  Skip,
  Abort,
}

/// How much a reset takes back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reset {
  /// The branch only: what was committed stays staged.
  Soft,
  /// The branch and the index: the changes stay in the files.
  Mixed,
  /// Everything, uncommitted changes included.
  Hard,
}

/// One thing a phone does with a repository.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum RepositoryAction {
  /// Commits of every branch from `offset` on, or only the bookmarked ones.
  Graph {
    #[serde(default)]
    offset: usize,
    #[serde(default)]
    bookmarked: bool,
  },
  /// Commits whose message mentions a text, or whose changes added or removed it.
  Search {
    query: String,
    #[serde(default)]
    content: bool,
  },
  /// One commit with the files it changed.
  Commit {
    commit: String,
  },
  /// Stars or unstars a commit, as the desktop's graph does. The application answers this itself.
  Bookmark {
    commit: String,
    bookmarked: bool,
  },
  /// The local branches and the ones only a remote has.
  Branches,
  /// Makes a branch at the current commit and switches to it.
  Create {
    name: String,
    carry: Carry,
  },
  /// Switches to a branch. `current` is the branch the phone showed. Without `carry`, uncommitted changes are refused.
  Switch {
    name: String,
    current: String,
    #[serde(default)]
    carry: Option<Carry>,
  },
  /// How the current branch and another differ, and which files a merge would conflict in.
  Compare {
    branch: String,
    #[serde(default)]
    remote: Option<String>,
  },
  /// Merges a compared branch into the current one. `head` and `target` are the commits that were compared.
  Merge {
    branch: String,
    #[serde(default)]
    remote: Option<String>,
    current: String,
    head: String,
    target: String,
  },
  /// Replays the current branch onto a compared one.
  Rebase {
    branch: String,
    #[serde(default)]
    remote: Option<String>,
    current: String,
    head: String,
    target: String,
  },
  /// Adds a commit that undoes `commit`. `current` and `head` are the branch and commit the phone showed.
  Revert {
    commit: String,
    current: String,
    head: String,
  },
  /// Copies `commit` onto `branch`, which is switched to.
  CherryPick {
    commit: String,
    branch: String,
    current: String,
    head: String,
  },
  /// Moves the current branch to `commit`.
  Reset {
    commit: String,
    mode: Reset,
    current: String,
    head: String,
  },
  /// Takes back the last commit, which `commit` names, keeping its changes. Only one no remote has.
  /// Rewrites the message of the last commit, which no remote may have yet.
  Amend {
    commit: String,
    summary: String,
    #[serde(default)]
    description: String,
  },
  UndoCommit {
    commit: String,
  },
  /// Deletes a local branch other than the one checked out.
  DeleteBranch {
    name: String,
  },
  /// Renames a local branch.
  RenameBranch {
    name: String,
    to: String,
  },
  /// The operation that is under way and its conflicted files.
  Operation,
  /// The three versions of one conflicted file and what the working tree holds now.
  Conflict {
    path: String,
  },
  /// Resolves and stages one conflicted file.
  Resolve {
    path: String,
    token: String,
    revision: String,
    #[serde(flatten)]
    resolve: Resolve,
  },
  /// Continues, skips a commit of, or aborts the operation that `token` names.
  Step {
    token: String,
    step: Step,
  },
  /// Stashes, tags, patches, recovery, bisect and status. The application answers these itself.
  Maintenance {
    #[serde(flatten)]
    request: crate::Maintenance,
  },
}

// Telling requests apart for the application.
impl RepositoryAction {
  /// Whether it changes files an editor may hold unsaved text of.
  pub fn rewrites_files(&self) -> bool {
    matches!(self, Self::Revert { .. } | Self::CherryPick { .. } | Self::Reset { mode: Reset::Hard, .. })
  }

  /// Whether it throws away work that is not committed.
  pub fn discards(&self) -> bool {
    matches!(self, Self::Reset { mode: Reset::Hard, .. })
  }

  /// The file a resolution writes, which must not have unsaved text on the computer.
  pub fn written_file(&self) -> Option<&str> {
    match self {
      Self::Resolve { path, .. } => Some(path),
      _ => None,
    }
  }
}

/// The word for an operation in an answer.
fn word(operation: Operation) -> &'static str {
  match operation {
    Operation::Idle => "none",
    Operation::Merge => "merge",
    Operation::Rebase => "rebase",
    Operation::CherryPick => "cherry-pick",
    Operation::Revert => "revert",
    Operation::Bisect => "bisect",
    Operation::ApplyMailbox => "patch",
  }
}

/// One operation with its conflicts, as the phone reads it.
fn state(state: OperationState) -> Value {
  let operation = state.operation;
  json!({
    "operation": word(operation),
    "label": operation.label(),
    "branch": state.branch,
    "token": state.token,
    "resumable": operation == Operation::Merge || operation.can_resume(),
    "skippable": operation.can_resume(),
    "files": state.files.iter().take(FILE_NAMES).map(|file| json!({ "path": file.path, "ours": file.ours, "theirs": file.theirs })).collect::<Vec<_>>(),
  })
}

/// Reads the operation again after something was done.
fn current_state(root: &Path) -> Result<Value, String> {
  ws_git::operation_state(root).map(state)
}

/// The commit `HEAD` names.
fn head_commit(root: &Path) -> String {
  ws_git::head_id(root).unwrap_or_default()
}

/// The branch checked out, or a refusal when it is not the one the phone showed.
fn expect_branch(root: &Path, current: &str) -> Result<(), String> {
  if ws_git::checked_out_branch(root).as_deref() == Some(current) {
    Ok(())
  } else {
    Err("The current branch changed. Refresh and try again.".into())
  }
}

/// Refuses a change of history when the branch or its commit moved since the phone showed them.
fn expect_shown(root: &Path, current: &str, head: &str) -> Result<(), String> {
  expect_branch(root, current)?;
  if head_commit(root) != head {
    return Err("The branch changed since it was read. Refresh and try again.".into());
  }
  Ok(())
}

/// The name Git knows a branch of the list by.
fn full_name(branch: &str, remote: Option<&str>) -> Result<String, String> {
  if branch.starts_with('-') || remote.is_some_and(|remote| remote.starts_with('-')) || branch.trim().is_empty() {
    return Err("Choose a branch.".into());
  }
  Ok(remote.map_or_else(|| branch.to_string(), |remote| format!("{remote}/{branch}")))
}

/// Refuses a merge or rebase when either side moved since the comparison was shown.
fn expect_compared(root: &Path, current: &str, head: &str, branch: &str, target: &str) -> Result<(), String> {
  expect_branch(root, current)?;
  if head_commit(root) != head || ws_git::commit_id(root, branch).as_deref() != Some(target) {
    return Err("The branches changed since they were compared. Compare them again.".into());
  }
  Ok(())
}

/// One commit of the graph.
fn row(row: &GraphRow, bookmarks: &HashSet<&str>, lanes: bool) -> Value {
  let edges: Vec<Value> = if lanes { row.edges.iter().map(|edge| json!([edge.from, edge.to, u8::from(edge.upper)])).collect() } else { Vec::new() };
  json!({
    "id": row.info.id,
    "short": row.info.short,
    "summary": row.info.summary,
    "author": row.info.author,
    "time": row.info.time,
    "refs": row.refs,
    "lane": if lanes { row.lane } else { 0 },
    "edges": edges,
    "bookmarked": bookmarks.contains(row.info.id.as_str()),
  })
}

/// A page of the graph, or all bookmarked commits without their lines.
fn graph(root: &Path, offset: usize, bookmarked: bool, bookmarks: &[String]) -> Result<Value, String> {
  let bookmarks: HashSet<&str> = bookmarks.iter().map(String::as_str).collect();
  // The stamp changes when the references do, so that the phone does not join pages of two different graphs.
  let stamp = ws_git::history_stamp(root).unwrap_or_default();
  if bookmarked {
    let all = ws_git::graph(root, ws_git::GRAPH_LIMIT)?;
    let rows: Vec<Value> = all.iter().filter(|r| bookmarks.contains(r.info.id.as_str())).map(|r| row(r, &bookmarks, false)).collect();
    return Ok(json!({ "rows": rows, "more": false, "stamp": stamp }));
  }
  let end = offset.saturating_add(GRAPH_PAGE).min(ws_git::GRAPH_LIMIT);
  // Lanes depend on every earlier row, so the graph is read from the start and the page cut from it.
  let all = ws_git::graph(root, end.saturating_add(1).min(ws_git::GRAPH_LIMIT))?;
  let rows: Vec<Value> = all.iter().take(end).skip(offset).map(|r| row(r, &bookmarks, true)).collect();
  Ok(json!({ "rows": rows, "more": all.len() > end, "stamp": stamp }))
}

/// Commits that match a search.
fn search(root: &Path, query: &str, content: bool) -> Result<Value, String> {
  let found = ws_git::search_commits(root, query, if content { SearchKind::Content } else { SearchKind::Message })?;
  let commits: Vec<Value> = found.into_iter().map(|c| json!({ "id": c.id, "summary": c.summary, "author": c.author, "time": c.time })).collect();
  Ok(json!({ "commits": commits }))
}

/// One commit with the files it changed.
fn commit(root: &Path, id: &str, bookmarks: &[String]) -> Result<Value, String> {
  let detail = ws_git::commit_detail(root, id)?;
  let files: Vec<Value> =
    detail.files.iter().take(FILE_NAMES).map(|file| json!({ "path": file.path.to_string_lossy(), "kind": file.kind.mark() })).collect();
  Ok(json!({
    "id": detail.info.id,
    "summary": detail.info.summary,
    "body": detail.body,
    "author": detail.info.author,
    "time": detail.info.time,
    "parents": detail.info.parents,
    "additions": detail.additions,
    "deletions": detail.deletions,
    "files": files,
    "truncated": detail.files.len() > FILE_NAMES,
    "bookmarked": bookmarks.contains(&detail.info.id),
  }))
}

/// The branches with what the phone needs to switch and compare.
fn branches(root: &Path) -> Result<Value, String> {
  let current = ws_git::checked_out_branch(root);
  let branches: Vec<Value> = ws_git::branch_entries(root)?
    .into_iter()
    .map(|entry| json!({ "name": entry.name, "remote": entry.remote, "time": entry.time, "default": entry.default, "gone": entry.gone }))
    .collect();
  Ok(json!({ "current": current, "head": head_commit(root), "dirty": ws_git::has_changes(root), "branches": branches }))
}

/// The two sides of a comparison and the predicted conflicts.
fn compare(root: &Path, branch: &str) -> Result<Value, String> {
  let comparison = ws_git::compare(root, branch, COMPARE_LIMIT)?;
  let lines = |commits: &[ws_git::CommitInfo]| -> Vec<Value> {
    commits.iter().map(|c| json!({ "id": c.id, "summary": c.summary, "author": c.author, "time": c.time })).collect()
  };
  let conflicts = ws_git::predicted_conflicts(root, branch)?;
  Ok(json!({
    "current": ws_git::checked_out_branch(root),
    "head": head_commit(root),
    "target": ws_git::commit_id(root, branch),
    "ahead": comparison.ahead_count,
    "behind": comparison.behind_count,
    "ahead_commits": lines(&comparison.ahead),
    "behind_commits": lines(&comparison.behind),
    "conflicts": conflicts.iter().take(FILE_NAMES).collect::<Vec<_>>(),
  }))
}

/// The three versions of a conflicted file with the working copy.
fn conflict(root: &Path, path: &str) -> Result<Value, String> {
  let operation = ws_git::operation_state(root)?;
  let working = ws_git::conflict_working_file(root, path, CONFLICT_LIMIT)?;
  let versions = ws_git::conflict_versions(root, path)?;
  let text = working.bytes.and_then(|bytes| String::from_utf8(bytes).ok()).filter(|text| !text.contains('\0'));
  // A side that is too long to send is not sent in part: the file is then resolved by choosing a side.
  let long = [&versions.base, &versions.ours, &versions.theirs].into_iter().flatten().any(|side| side.len() > CONFLICT_LIMIT);
  let editable = !versions.binary && !long && text.is_some();
  let side = |text: Option<String>| text.filter(|_| !long);
  let entry = operation.files.iter().find(|file| file.path == path);
  Ok(json!({
    "path": path,
    "kind": match versions.kind {
      ConflictKind::BothModified => "both_modified",
      ConflictKind::AddedByBoth => "added_by_both",
      ConflictKind::DeletedByUs => "deleted_by_us",
      ConflictKind::DeletedByThem => "deleted_by_them",
      ConflictKind::DeletedByBoth => "deleted_by_both",
    },
    "ours_exists": entry.is_some_and(|file| file.ours),
    "theirs_exists": entry.is_some_and(|file| file.theirs),
    "base": side(versions.base),
    "ours": side(versions.ours),
    "theirs": side(versions.theirs),
    "result": text.filter(|_| editable),
    "editable": editable,
    "token": operation.token,
    "revision": working.revision,
  }))
}

/// The state of the operation `token` names, or a refusal when the repository moved on.
fn expect_operation(root: &Path, token: &str) -> Result<OperationState, String> {
  let state = ws_git::operation_state(root)?;
  if state.token != token || state.operation == Operation::Idle {
    return Err("The Git operation changed. Refresh before trying again.".into());
  }
  Ok(state)
}

/// Resolves one file, when neither the operation nor the file changed since the phone read them.
fn resolve(root: &Path, path: &str, token: &str, revision: &str, resolve: &Resolve) -> Result<Value, String> {
  expect_operation(root, token)?;
  if ws_git::conflict_working_file(root, path, 0)?.revision != revision {
    return Err("The file changed on the computer. Open it again.".into());
  }
  match resolve {
    Resolve::Text { text } => ws_git::resolve_with_text(root, path, text)?,
    Resolve::Ours => ws_git::resolve_with_side(root, path, MergeSide::Current)?,
    Resolve::Theirs => ws_git::resolve_with_side(root, path, MergeSide::Incoming)?,
  }
  current_state(root)
}

/// Continues, skips or aborts the operation that was shown.
fn step(root: &Path, token: &str, step: Step) -> Result<Value, String> {
  let shown = expect_operation(root, token)?;
  if step == Step::Continue && !shown.files.is_empty() {
    return Err("Resolve every conflicted file before continuing.".into());
  }
  if shown.operation == Operation::Merge {
    if step == Step::Skip {
      return Err("A merge has no commit to skip.".into());
    }
    ws_git::read_merge(root)?.finish(root, step == Step::Abort)?;
  } else {
    let step = match step {
      Step::Continue => OperationStep::Continue,
      Step::Skip => OperationStep::Skip,
      Step::Abort => OperationStep::Abort,
    };
    if let Err(error) = ws_git::resume_operation(root, shown.operation, step) {
      // Git also reports failure when it went on and stopped at the next commit's conflicts, which the new state shows.
      if ws_git::operation_state(root)?.token == shown.token {
        return Err(error);
      }
    }
  }
  current_state(root)
}

/// Answers a request about the repository of the project at `root`. `bookmarks` are the project's starred commits.
pub fn repository(root: &Path, action: &RepositoryAction, bookmarks: &[String]) -> Result<Value, String> {
  let root: PathBuf = ws_git::repository_root(root).map_err(|_| "This folder has no Git repository that can be read.".to_string())?;
  let root = root.as_path();
  match action {
    RepositoryAction::Graph { offset, bookmarked } => graph(root, *offset, *bookmarked, bookmarks),
    RepositoryAction::Search { query, content } => search(root, query, *content),
    RepositoryAction::Commit { commit: id } => commit(root, id, bookmarks),
    // Kept with the application's projects, which only it can write.
    // Maintenance needs the place of the phone's uploads and runs its long work as tasks.
    RepositoryAction::Bookmark { .. } | RepositoryAction::Maintenance { .. } => Err("This request is not answered here.".into()),
    RepositoryAction::Branches => branches(root),
    RepositoryAction::Create { name, carry } => {
      ws_git::create_branch_with(root, name, changes(*carry))?;
      branches(root)
    }
    RepositoryAction::Switch { name, current, carry } => {
      expect_branch(root, current)?;
      match carry {
        Some(carry) => ws_git::switch_branch_with(root, name, changes(*carry))?,
        None if ws_git::has_changes(root) => return Err("Choose what happens to your uncommitted changes.".into()),
        None => ws_git::switch_branch(root, name)?,
      }
      branches(root)
    }
    RepositoryAction::Compare { branch, remote } => compare(root, &full_name(branch, remote.as_deref())?),
    RepositoryAction::Merge { branch, remote, current, head, target } => {
      let name = full_name(branch, remote.as_deref())?;
      expect_compared(root, current, head, &name, target)?;
      // Conflicts are not a failure: the answer is the merge that waits for them.
      match ws_git::start_merge(root, &name, current)? {
        MergeOutcome::Finished | MergeOutcome::Conflicted(_) => current_state(root),
      }
    }
    RepositoryAction::Rebase { branch, remote, current, head, target } => {
      let name = full_name(branch, remote.as_deref())?;
      let expected = ws_git::history_head(root)?;
      expect_compared(root, current, head, &name, target)?;
      ws_git::rebase_onto(root, &expected, branch, remote.as_deref())?;
      current_state(root)
    }
    RepositoryAction::Revert { commit: id, current, head } => {
      expect_shown(root, current, head)?;
      ws_git::revert_commit(root, id)?;
      branches(root)
    }
    RepositoryAction::CherryPick { commit: id, branch, current, head } => {
      expect_shown(root, current, head)?;
      ws_git::cherry_pick(root, id, branch)?;
      branches(root)
    }
    RepositoryAction::Reset { commit: id, mode, current, head } => {
      let expected = ws_git::history_head(root)?;
      expect_shown(root, current, head)?;
      let mode = match mode {
        Reset::Soft => ResetMode::Soft,
        Reset::Mixed => ResetMode::Mixed,
        Reset::Hard => ResetMode::Hard,
      };
      ws_git::reset_to_commit(root, &expected, id, mode)?;
      branches(root)
    }
    RepositoryAction::Amend { commit: id, summary, description } => {
      if head_commit(root) != *id {
        return Err("The last commit changed. Look at the history again.".into());
      }
      ws_git::amend_commit(root, &[], summary.trim(), description.trim())?;
      branches(root)
    }
    RepositoryAction::UndoCommit { commit: id } => {
      ws_git::undo_commit(root, id)?;
      branches(root)
    }
    RepositoryAction::DeleteBranch { name } => {
      ws_git::delete_branch(root, name)?;
      branches(root)
    }
    RepositoryAction::RenameBranch { name, to } => {
      ws_git::rename_branch(root, name, to)?;
      branches(root)
    }
    RepositoryAction::Operation => current_state(root),
    RepositoryAction::Conflict { path } => conflict(root, path),
    RepositoryAction::Resolve { path, token, revision, resolve: with } => resolve(root, path, token, revision, with),
    RepositoryAction::Step { token, step: next } => step(root, token, *next),
  }
}

/// The library's word for what to do with uncommitted changes.
fn changes(carry: Carry) -> Changes {
  match carry {
    Carry::Leave => Changes::Leave,
    Carry::Bring => Changes::Bring,
  }
}
