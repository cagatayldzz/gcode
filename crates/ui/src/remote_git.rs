//! A paired phone's staging, committing and publishing. The folder, the accounts and whoever writes commit messages are taken
//! from the windows on the interface thread; the repository work is `ws_remote`'s and runs off it.

use crate::host;
use crate::remote_views::{root, Job};
use crate::strings::tr;
use gpui_kit::*;
use std::{path::Path, sync::LazyLock, time::Duration};
use ws_remote::{GitAction, GitTasks, Method, Place};

/// How long a request waits for the task it started or asks about. Well within what a phone waits for an answer.
const STARTED: Duration = Duration::from_secs(8);
/// The same for a later look, which the phone repeats.
const LOOKED: Duration = Duration::from_secs(5);

/// The tasks phones started. They outlive connections and switching mobile access off, as the Git work they do does.
static TASKS: LazyLock<GitTasks> = LazyLock::new(GitTasks::default);

/// Writes a commit message for a patch: the summary, the description and whether only part of it was read. Blocking.
pub(crate) type Writer = Box<dyn FnOnce(&str) -> Result<(String, String, bool), String> + Send>;

/// The work for one of these requests.
pub(crate) fn job(method: &Method, cx: &App) -> Result<Job, String> {
  Ok(match method.clone() {
    Method::GitStatus { place, remote } => {
      let root = root(&place, cx)?;
      Box::new(move || ws_remote::git_status(&root, remote.as_deref()))
    }
    Method::GitDiff { place, path, side } => {
      let root = root(&place, cx)?;
      Box::new(move || ws_remote::git_diff(&root, &path, side))
    }
    Method::GitStage { place, path, side, revision, hunks } => {
      let root = root(&place, cx)?;
      Box::new(move || ws_remote::git_stage(&root, &path, side, &revision, &hunks))
    }
    Method::GitTask { task } => Box::new(move || Ok(TASKS.state(&task, LOOKED))),
    Method::GitRun { place, task, action } => run(&place, task, action, cx)?,
    _ => return Err(tr("remoteNoRepository").to_string()),
  })
}

/// Runs other long repository work as one of the phones' tasks, so that only one works on a repository at a time.
pub(crate) fn run_task(
  task: &str,
  root: &Path,
  asked: String,
  work: impl FnOnce() -> serde_json::Value + Send + 'static,
) -> Result<serde_json::Value, String> {
  TASKS.run(task, root, asked, work, STARTED)
}

/// The work that starts a task, with what it needs from the window that lists the folder.
fn run(place: &Place, task: String, action: GitAction, cx: &App) -> Result<Job, String> {
  let root = root(place, cx)?;
  let windows: Vec<_> = host::windows(cx).into_iter().map(|(_, workspace)| workspace).collect();
  // The window that lists the project has its accounts and trust; a conversation's folder may be listed nowhere.
  let window = windows
    .iter()
    .find(|workspace| workspace.read(cx).remote_projects().iter().any(|(project, _)| root.as_path() == Path::new(project)))
    .or_else(|| windows.first())
    .ok_or_else(|| tr("remoteNoProject").to_string())?
    .read(cx);
  let accounts = window.remote_accounts(cx);
  let writer = matches!(action, GitAction::Message { .. }).then(|| window.remote_commit_writer(&root, cx));
  let asked = format!("{action:?}");
  Ok(Box::new(move || {
    let folder = root.clone();
    let work = move || match action {
      GitAction::Message { index, reviewed } => ws_remote::git_message(&folder, &index, reviewed, |patch| match writer {
        Some(Ok(write)) => write(patch),
        Some(Err(error)) => Err(error),
        None => Err(tr("remoteNoRepository").to_string()),
      }),
      action => {
        let remote = match &action {
          GitAction::Fetch { remote } | GitAction::Pull { remote, .. } | GitAction::Push { remote, .. } => Some(remote),
          _ => None,
        };
        // The Keychain is read here, off the interface thread.
        let credentials =
          remote.and_then(|remote| ws_git::remote_address(&folder, remote)).and_then(|url| crate::connections::credentials_for_url(&accounts, &url));
        ws_remote::git_action(&folder, &action, credentials.as_ref())
      }
    };
    TASKS.run(&task, &root, asked, work, STARTED)
  }))
}
