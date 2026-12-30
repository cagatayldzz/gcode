//! Staging, committing and publishing from a phone, on the rules of `ws_git`'s reviewed operations: every change names what the
//! phone showed and is refused when that is not there any more. What can take long runs as a task the phone names and asks about,
//! so that a lost answer or a second sending starts nothing twice.

use serde::Deserialize;
use serde_json::{json, Value};
use std::{
  collections::VecDeque,
  path::{Component, Path, PathBuf},
  sync::{Arc, Condvar, Mutex, PoisonError},
  time::Duration,
};
use ws_git::{Credentials, Refusal, RefusalCode, RemoteTarget, SideChange, StageSide};

/// The most changed files of one side that are listed.
pub const STAGE_LIST: usize = 500;

/// The most bytes of a diff that are sent; hunks past it stay on the computer and the answer says so.
pub const DIFF_LIMIT: usize = 200_000;

/// The most finished tasks that are remembered for a phone that asks again.
const TASKS_KEPT: usize = 64;

/// Which side of a file's change is meant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GitSide {
  /// What is not yet staged, which staging moves over.
  Unstaged,
  /// What a commit would record, which unstaging moves back.
  Staged,
}

// The side as Git work names it.
impl From<GitSide> for StageSide {
  /// The same side.
  fn from(side: GitSide) -> Self {
    match side {
      GitSide::Unstaged => Self::Unstaged,
      GitSide::Staged => Self::Staged,
    }
  }
}

/// What can take long. Each one names what the phone previewed.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum GitAction {
  /// Commits what is staged.
  Commit {
    summary: String,
    #[serde(default)]
    description: String,
    branch: String,
    head: String,
    index: String,
  },
  Fetch {
    remote: String,
  },
  /// Brings in the upstream branch.
  Pull {
    branch: String,
    head: String,
    remote: String,
    remote_branch: String,
  },
  /// Sends exactly the commit `head`, never by force.
  Push {
    branch: String,
    head: String,
    remote: String,
    remote_branch: String,
  },
  /// Has the computer write a commit message for what is staged. With `reviewed` the user has seen what looks like a
  /// credential in it and lets it be sent.
  Message {
    index: String,
    #[serde(default)]
    reviewed: bool,
  },
}

/// The repository around a folder, and which part of it the phone was given.
struct Scope {
  top: PathBuf,
  folder: PathBuf,
}

// Keeping paths inside the folder.
impl Scope {
  /// The scope of `root`, which has to lie in a repository.
  fn of(root: &Path) -> Result<Self, String> {
    let gone = || "The folder is not in a Git repository.".to_string();
    let top = ws_git::workdir_file(root, Path::new("")).and_then(|top| top.canonicalize().ok()).ok_or_else(gone)?;
    let root = root.canonicalize().map_err(|_| gone())?;
    let folder = root.strip_prefix(&top).map_err(|_| gone())?.to_path_buf();
    Ok(Self { top, folder })
  }

  /// A path from the top of the repository as the phone names it; `None` outside the folder.
  fn shown(&self, path: &Path) -> Option<String> {
    path.strip_prefix(&self.folder).ok().map(|path| path.to_string_lossy().into_owned())
  }

  /// A path the phone named, from the top of the repository. Refuses anything that leaves the folder and Git's own data.
  fn file(&self, relative: &str) -> Result<PathBuf, String> {
    let path = Path::new(relative);
    let plain = |part: Component| matches!(part, Component::Normal(name) if !name.eq_ignore_ascii_case(".git"));
    if relative.is_empty() || !path.components().all(plain) {
      return Err("That file is not in this folder.".into());
    }
    Ok(self.folder.join(path))
  }

  /// The listed files of one side, with how many lie outside the folder.
  fn side(&self, changes: &[SideChange]) -> (Vec<Value>, usize, bool) {
    let mut inside = changes.iter().filter_map(|change| Some(json!({ "path": self.shown(&change.path)?, "kind": change.kind.mark() })));
    let listed: Vec<Value> = inside.by_ref().take(STAGE_LIST).collect();
    let more = inside.next().is_some();
    let outside = changes.iter().filter(|change| self.shown(&change.path).is_none()).count();
    (listed, outside, more)
  }
}

/// A preview of one remote branch.
fn target(target: &RemoteTarget) -> Value {
  let lines = |lines: &[ws_git::CommitLine]| {
    lines.iter().map(|line| json!({ "id": line.id.chars().take(7).collect::<String>(), "summary": line.summary })).collect::<Vec<_>>()
  };
  json!({
    "remote": target.remote,
    "branch": target.branch,
    "url": target.url,
    "new_branch": target.new_branch,
    "ahead": target.ahead,
    "behind": target.behind,
    "outgoing": lines(&target.outgoing),
    "incoming": lines(&target.incoming),
  })
}

/// What there is to review in the folder's repository. `remote` picks where a push would go.
pub fn git_status(root: &Path, remote: Option<&str>) -> Result<Value, String> {
  let scope = Scope::of(root)?;
  let state = ws_git::repository_state(&scope.top, remote)?;
  let (staged, outside, more_staged) = scope.side(&state.staged);
  let (unstaged, _, more_unstaged) = scope.side(&state.unstaged);
  let conflicted: Vec<String> = state.conflicted.iter().filter_map(|path| scope.shown(path)).take(STAGE_LIST).collect();
  let operation = match state.operation {
    ws_git::Operation::Idle => "",
    other => other.label(),
  };
  Ok(json!({
    "branch": state.branch,
    "head": state.head,
    "staged": staged,
    "unstaged": unstaged,
    "conflicted": conflicted,
    "index": state.index,
    "operation": operation,
    "remotes": state.remotes,
    "push": state.push.as_ref().map(target),
    "pull": state.pull.as_ref().map(target),
    "fetch": state.fetch,
    "outside": outside,
    "truncated": more_staged || more_unstaged,
  }))
}

/// The diff of one file on one side, in hunks.
pub fn git_diff(root: &Path, path: &str, side: GitSide) -> Result<Value, String> {
  let scope = Scope::of(root)?;
  let diff = ws_git::reviewed_diff(&scope.top, &scope.file(path)?, side.into())?;
  // What stands before the first hunk says what kind of change it is: a new file, a mode, a binary.
  let mut note = String::new();
  let mut hunks: Vec<(String, String)> = Vec::new();
  for line in diff.patch.split_inclusive('\n') {
    if line.starts_with("@@ ") {
      hunks.push((line.trim_end().to_string(), String::new()));
    } else if let Some((_, text)) = hunks.last_mut() {
      text.push_str(line);
    } else if ["new file", "deleted file", "old mode", "new mode", "Binary files"].iter().any(|start| line.starts_with(start)) {
      note.push_str(line);
    }
  }
  let mut size = 0;
  let total = hunks.len();
  let sent: Vec<Value> = hunks
    .into_iter()
    .take_while(|(header, text)| {
      size += header.len() + text.len();
      size <= DIFF_LIMIT
    })
    .map(|(header, text)| json!({ "header": header, "text": text }))
    .collect();
  Ok(json!({
    "revision": diff.revision,
    "partial": diff.partial,
    "note": note.trim_end(),
    "truncated": sent.len() < total,
    "hunks": sent,
  }))
}

/// Stages or unstages a file, or some of its hunks, while its diff still has `revision`.
pub fn git_stage(root: &Path, path: &str, side: GitSide, revision: &str, hunks: &[usize]) -> Result<Value, String> {
  let scope = Scope::of(root)?;
  let done = ws_git::stage_reviewed(&scope.top, &scope.file(path)?, side.into(), revision, hunks);
  Ok(outcome(done.map(|()| String::new())))
}

/// The answer of a finished task or staging.
fn outcome(done: Result<String, Refusal>) -> Value {
  match done {
    Ok(message) => json!({ "state": "done", "ok": true, "message": ws_git::without_logins(&message) }),
    Err(refusal) => json!({ "state": "done", "ok": false, "code": refusal.code.word(), "message": refusal.message }),
  }
}

/// A refusal told as a finished task.
fn refused(code: RefusalCode, message: impl Into<String>) -> Value {
  outcome(Err(Refusal { code, message: message.into() }))
}

/// Carries out a commit, fetch, pull or push. Blocking. `credentials` are those of the remote it names.
pub fn git_action(root: &Path, action: &GitAction, credentials: Option<&Credentials>) -> Value {
  let scope = match Scope::of(root) {
    Ok(scope) => scope,
    Err(error) => return refused(RefusalCode::Failed, error),
  };
  let top = &scope.top;
  outcome(match action {
    GitAction::Commit { summary, description, branch, head, index } => {
      // A commit records everything staged, so none of it may be where the phone cannot look.
      match ws_git::repository_state(top, None) {
        Ok(state) if state.staged.iter().any(|change| scope.shown(&change.path).is_none()) => {
          return refused(RefusalCode::Failed, "Changes outside this folder are staged. Commit them on the computer.");
        }
        _ => {}
      }
      ws_git::commit_reviewed(top, summary, description, branch, head, index).map(|done| match done.warning {
        Some(warning) => format!("Committed {}. {warning}", done.id),
        None => format!("Committed {}.", done.id),
      })
    }
    GitAction::Fetch { remote } => ws_git::fetch_reviewed(top, remote, credentials),
    GitAction::Pull { branch, head, remote, remote_branch } => ws_git::pull_reviewed(top, branch, head, remote, remote_branch, credentials),
    GitAction::Push { branch, head, remote, remote_branch } => ws_git::push_reviewed(top, branch, head, remote, remote_branch, credentials),
    GitAction::Message { .. } => return refused(RefusalCode::Failed, "No commit message writer is available."),
  })
}

/// Has `write` compose a message for what is staged, unless the staged changes moved on or they hold what looks like a
/// credential the user has not reviewed. `write` returns the summary, the description and whether only part of the diff was read.
pub fn git_message(root: &Path, index: &str, reviewed: bool, write: impl FnOnce(&str) -> Result<(String, String, bool), String>) -> Value {
  let patch = || -> Result<String, Refusal> {
    let scope = Scope::of(root)?;
    let state = ws_git::repository_state(&scope.top, None)?;
    let message = if state.index != index {
      Some((RefusalCode::Stale, "What is staged changed since you reviewed it. Look at it again."))
    } else if state.staged.is_empty() {
      Some((RefusalCode::Failed, "Stage something first."))
    } else if state.staged.iter().any(|change| scope.shown(&change.path).is_none()) {
      Some((RefusalCode::Failed, "Changes outside this folder are staged. Commit them on the computer."))
    } else {
      None
    };
    match message {
      Some((code, message)) => Err(Refusal { code, message: message.into() }),
      None => Ok(ws_git::staged_patch(&scope.top)?),
    }
  };
  let patch = match patch() {
    Ok(patch) => patch,
    Err(refusal) => return outcome(Err(refusal)),
  };
  // Nothing leaves the computer before the user has seen what looks like a credential in it; only kinds and places are told.
  if !reviewed {
    let findings: Vec<Value> = ws_activity::scan_diff(&patch)
      .into_iter()
      .take(STAGE_LIST)
      .map(|finding| json!({ "kind": finding.kind, "file": finding.file, "line": finding.line }))
      .collect();
    if !findings.is_empty() {
      return json!({ "state": "review", "findings": findings });
    }
  }
  match write(&patch) {
    Ok((summary, description, truncated)) => {
      json!({ "state": "done", "ok": true, "message": "", "summary": summary, "description": description, "truncated": truncated })
    }
    Err(error) => refused(RefusalCode::Failed, error),
  }
}

/// One task a phone named.
struct Task {
  id: String,
  /// The repository it works on; one works on a repository at a time.
  repository: PathBuf,
  /// What was asked, so that an id is not taken for something else.
  asked: String,
  answer: Mutex<Option<Value>>,
  ended: Condvar,
}

// Reading and waiting for a task.
impl Task {
  /// The answer so far, waited for up to `patience`.
  fn answer(&self, patience: Duration) -> Value {
    let answer = self.answer.lock().unwrap_or_else(PoisonError::into_inner);
    let (answer, _) = self.ended.wait_timeout_while(answer, patience, |answer| answer.is_none()).unwrap_or_else(PoisonError::into_inner);
    answer.clone().unwrap_or_else(|| json!({ "state": "running" }))
  }
}

/// Ends a task whose work stopped without saying why, so that it is not told as running for ever.
struct Ending(Arc<Task>);

// Settling the task.
impl Drop for Ending {
  /// Gives a task without an answer one, and wakes who waits.
  fn drop(&mut self) {
    let mut answer = self.0.answer.lock().unwrap_or_else(PoisonError::into_inner);
    answer.get_or_insert_with(|| refused(RefusalCode::Failed, "The computer could not finish this. Look at the repository before trying again."));
    self.0.ended.notify_all();
  }
}

/// The tasks of phones. They go on without the phone, and are kept in memory while the app runs.
#[derive(Default)]
pub struct GitTasks(Mutex<VecDeque<Arc<Task>>>);

// Starting tasks and asking about them.
impl GitTasks {
  /// Starts `work` as the task `id` on the repository around `root`, or finds the one started under that id, and returns its
  /// answer after waiting up to `patience`.
  pub fn run(
    &self,
    id: &str,
    root: &Path,
    asked: String,
    work: impl FnOnce() -> Value + Send + 'static,
    patience: Duration,
  ) -> Result<Value, String> {
    let repository = Scope::of(root)?.top;
    let task = {
      let mut tasks = self.0.lock().unwrap_or_else(PoisonError::into_inner);
      match tasks.iter().find(|task| task.id == id) {
        Some(task) if task.asked != asked || task.repository != repository => return Err("The request is not understood. Update the apps.".into()),
        Some(task) => task.clone(),
        None => {
          let busy = tasks.iter().any(|task| task.repository == repository && task.answer.lock().unwrap_or_else(PoisonError::into_inner).is_none());
          if busy {
            return Ok(json!({ "state": "done", "ok": false, "code": "busy", "message": "Another Git task of this repository is still running." }));
          }
          let task = Arc::new(Task { id: id.into(), repository, asked, answer: Mutex::new(None), ended: Condvar::new() });
          let ending = Ending(task.clone());
          std::thread::Builder::new()
            .name("remote-git".into())
            .spawn(move || {
              let done = work();
              *ending.0.answer.lock().unwrap_or_else(PoisonError::into_inner) = Some(done);
            })
            .map_err(|error| format!("Could not start the task: {error}"))?;
          tasks.push_back(task.clone());
          while tasks.len() > TASKS_KEPT {
            let Some(finished) = tasks.iter().position(|task| task.answer.lock().unwrap_or_else(PoisonError::into_inner).is_some()) else { break };
            tasks.remove(finished);
          }
          task
        }
      }
    };
    Ok(task.answer(patience))
  }

  /// How the task `id` stands. An unknown one was never started here or is forgotten, as after a restart.
  pub fn state(&self, id: &str, patience: Duration) -> Value {
    let task = self.0.lock().unwrap_or_else(PoisonError::into_inner).iter().find(|task| task.id == id).cloned();
    task.map_or_else(|| json!({ "state": "unknown" }), |task| task.answer(patience))
  }
}
