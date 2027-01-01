//! A push whose outcome is told apart from what follows it: whether the remote has the commit, never took it, or cannot be said.

use crate::*;
use git2::Repository;
use std::{path::Path, process::Stdio};

/// Where a push of the checked-out branch goes, and the commit it takes there. Read before the push, so that a branch switch during
/// or after it does not change what is checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Destination {
  /// The name of the remote the branch is pushed to.
  pub remote: String,
  /// The full name of the branch on the remote.
  pub branch: String,
  /// The address the push uses when it differs from the one the remote is fetched from.
  push_url: Option<String>,
  /// The commit that was pushed.
  commit: git2::Oid,
}

/// How a push ended. Only [`PushOutcome::Failed`] says for certain that the remote did not take it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PushOutcome {
  /// The remote has the commit. `refresh` names the branch to fetch when what is known here does not show that yet.
  Published { refresh: Option<Destination> },
  /// The connection was lost on the way, and the remote could not be found to have the commit. The message is git's.
  Unknown(String),
  /// The push was stopped by request. The remote may have received it already.
  Stopped,
  /// Git reported that the push did not happen. The message says why.
  Failed(String),
}

/// What the message of a push with an unknown result starts with, for callers that have only a message.
pub const UNCONFIRMED: &str = "The push could not be confirmed and may have arrived; fetch before trying again.";

/// What git writes when the connection broke after it began talking to the remote, so that its answer never arrived.
const LOST_CONNECTION: [&str; 9] = [
  "the remote end hung up unexpectedly",
  "unexpected disconnect",
  "rpc failed",
  "early eof",
  "broken pipe",
  "connection reset",
  "remote failed to report status",
  "sideband demultiplexer",
  "died of signal",
];

/// Whether git's message leaves open that the remote took the push. A ref the remote turned down, and a refused login, do not.
fn outcome_open(message: &str) -> bool {
  let message = message.to_lowercase();
  let refused = message.contains("[rejected]") || message.contains("[remote rejected]") || command::login_refused(&message);
  // The messages for a turned down ref start with git's line without its `!`, which keeps the reason in parentheses.
  let turned_down = message.contains(FETCH_FIRST) || message.contains("non-fast-forward") || message.contains("hook declined");
  !refused && !turned_down && LOST_CONNECTION.iter().any(|sign| message.contains(sign))
}

/// The destination of a push of the checked-out branch; `None` when HEAD is not on a branch with a commit.
fn destination(path: &Path) -> Option<Destination> {
  let repository = Repository::discover(path).ok()?;
  let head = repository.head().ok().filter(|head| head.is_branch())?;
  let name = head.shorthand().ok()?.to_string();
  let commit = head.target()?;
  let config = repository.config().ok()?.snapshot().ok()?;
  let setting = |key: String| config.get_string(&key).ok();
  let followed = setting(format!("branch.{name}.remote"));
  let remote = setting(format!("branch.{name}.pushremote"))
    .or_else(|| setting("remote.pushdefault".into()))
    .or_else(|| followed.clone())
    .unwrap_or_else(|| "origin".into());
  // Only a push to the followed remote with these settings goes to a branch of another name.
  let renames = matches!(setting("push.default".into()).as_deref(), Some("upstream" | "tracking"));
  let branch = setting(format!("branch.{name}.merge"))
    .filter(|_| renames && followed.as_deref() == Some(remote.as_str()))
    .unwrap_or_else(|| format!("refs/heads/{name}"));
  let push_url = setting(format!("remote.{remote}.pushurl"));
  Some(Destination { remote, branch, push_url, commit })
}

/// Whether the tracking reference of the destination is at the pushed commit, which git sets when the remote confirms a push.
fn tracked(path: &Path, destination: &Destination) -> bool {
  let Ok(repository) = Repository::discover(path) else { return false };
  let Some(name) = destination.branch.strip_prefix("refs/heads/") else { return false };
  let reference = format!("refs/remotes/{}/{name}", destination.remote);
  repository.find_reference(&reference).ok().and_then(|reference| reference.target()) == Some(destination.commit)
}

/// Asks the remote, changing nothing, whether its branch is at the pushed commit.
fn remote_has(path: &Path, destination: &Destination, credentials: Option<&Credentials>) -> Result<bool, String> {
  let target = destination.push_url.as_deref().unwrap_or(&destination.remote);
  let listed = with_login(path, credentials, |credentials| {
    let trusted = guard::is_trusted(path);
    let mut command = guard::git_command(path)?;
    // As for every other command, an untrusted repository gets no stored login and cannot name the program that serves it.
    command::credential_options(&mut command, credentials.filter(|_| trusted));
    command.arg("ls-remote");
    if !trusted {
      command.arg("--upload-pack=git-upload-pack");
    }
    command.args(["--", target, &destination.branch]).env("GIT_TERMINAL_PROMPT", "0").stdin(Stdio::null());
    let output = cancel::output(&mut command)?;
    if !output.status.success() {
      return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
  })?;
  let commit = destination.commit.to_string();
  Ok(listed.lines().any(|line| line.split_once('\t') == Some((commit.as_str(), destination.branch.as_str()))))
}

/// Pushes the current branch as [`push`] does, once, and says what is known about the result. Nothing is fetched: a confirmed push
/// has already moved the tracking reference. When the connection was lost the remote is asked what it has; the push is never
/// repeated.
pub fn publish(path: &Path, credentials: Option<&Credentials>, on_progress: impl FnMut(&str)) -> PushOutcome {
  let destination = destination(path);
  settle(path, destination, credentials, push(path, credentials, on_progress))
}

/// As [`publish`], for [`push_branch`]: one branch goes to `origin`, whether or not the folder shows it.
pub fn publish_branch(path: &Path, branch: &str, credentials: Option<&Credentials>, on_progress: impl FnMut(&str)) -> PushOutcome {
  // Read before the push, as for the checked-out branch.
  let destination = Repository::discover(path).ok().and_then(|repository| {
    let commit = repository.find_branch(branch, git2::BranchType::Local).ok()?.get().target()?;
    let push_url = repository.config().ok()?.snapshot().ok()?.get_string("remote.origin.pushurl").ok();
    Some(Destination { remote: "origin".into(), branch: format!("refs/heads/{branch}"), push_url, commit })
  });
  settle(path, destination, credentials, push_branch(path, branch, credentials, on_progress))
}

/// As [`publish`], for a commit sent to a branch of `origin` by name, once `pushed` says how Git ended.
pub(crate) fn publish_commit(
  path: &Path,
  commit: git2::Oid,
  target: &str,
  credentials: Option<&Credentials>,
  pushed: Result<String, String>,
) -> PushOutcome {
  let push_url =
    Repository::discover(path).ok().and_then(|repository| repository.config().ok()?.snapshot().ok()?.get_string("remote.origin.pushurl").ok());
  let destination = Destination { remote: "origin".into(), branch: format!("refs/heads/{target}"), push_url, commit };
  settle(path, Some(destination), credentials, pushed)
}

/// What is known about a push to `destination` that ended with `pushed`.
fn settle(path: &Path, destination: Option<Destination>, credentials: Option<&Credentials>, pushed: Result<String, String>) -> PushOutcome {
  let refresh = |destination: Option<Destination>| destination.filter(|destination| !tracked(path, destination));
  match pushed {
    Ok(_) => PushOutcome::Published { refresh: refresh(destination) },
    Err(message) if message.starts_with(CANCELLED) => PushOutcome::Stopped,
    Err(message) if outcome_open(&message) => match destination {
      Some(destination) if remote_has(path, &destination, credentials).unwrap_or(false) => {
        PushOutcome::Published { refresh: refresh(Some(destination)) }
      }
      // A branch that differs may still be on its way there, so this is not a failure either.
      _ => PushOutcome::Unknown(message),
    },
    Err(message) => PushOutcome::Failed(message),
  }
}

// The outcome for a caller that only goes on when the push happened.
impl PushOutcome {
  /// `Ok` when the remote has the commit, after bringing what is known here up to date. A refresh that fails does not turn a
  /// push into a failure, and a result nobody knows says so, so that it is not taken for a refusal and repeated blindly.
  pub fn settled(self, path: &Path, credentials: Option<&Credentials>) -> Result<(), String> {
    match self {
      Self::Published { refresh } => {
        if let Some(destination) = refresh {
          if let Err(error) = refresh_destination(path, &destination, credentials) {
            ws_activity::error("git", || format!("pushed, but the branch could not be fetched afterwards: {error}"));
          }
        }
        Ok(())
      }
      Self::Unknown(error) => Err(format!("{UNCONFIRMED} {error}")),
      Self::Stopped => Err(CANCELLED.into()),
      Self::Failed(message) => Err(message),
    }
  }
}

/// Where a push of the checked-out branch goes, for saying so before and after it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PushPlace {
  /// The name of the remote.
  pub remote: String,
  /// The address of the repository's remote, for the account that serves it.
  pub url: String,
  /// Whether the branch already follows a remote branch; without one the push publishes it.
  pub upstream: bool,
}

/// The [`PushPlace`] of the checked-out branch, read from the repository without a status walk.
pub fn push_place(path: &Path) -> PushPlace {
  let upstream = Repository::discover(path).is_ok_and(|repository| {
    let head = repository.head().ok().and_then(|head| head.name().ok().map(str::to_string));
    head.is_some_and(|head| repository.branch_upstream_name(&head).is_ok())
  });
  let remote = destination(path).map_or_else(|| "origin".into(), |destination| destination.remote);
  PushPlace { remote, url: remote_url(path).unwrap_or_default(), upstream }
}

/// Fetches only the pushed branch, which moves its tracking reference where the remote's settings have one. Nothing is pruned or
/// deleted, and it does not matter which branch is checked out by now.
pub fn refresh_destination(path: &Path, destination: &Destination, credentials: Option<&Credentials>) -> Result<(), String> {
  let arguments = ["fetch", "--no-tags", destination.remote.as_str(), destination.branch.as_str()];
  with_login(path, credentials, |credentials| finish(run_git(path, &arguments, credentials, |_| {})?, "git fetch failed.")).map(|_| ())
}
