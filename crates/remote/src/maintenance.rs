//! A phone's maintenance and recovery of a listed project's repository: stashes, tags, patches, the reflog, bisect, and the
//! state of submodules, LFS, signing, hooks and health. It uses the operations the desktop's tools use. What changes the
//! repository names the state the phone showed, so that an old screen cannot act on a repository that moved meanwhile.
//! Credentials stay on this computer: Git runs here with the user's own, and no address is sent with a login in it.

use crate::upload::upload_data;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::Path;
use ws_git::{Mark, SigningFormat, SubmoduleState};

/// The most reflog entries sent.
const REFLOG_LIMIT: usize = 100;

/// The most commits listed of a recovery.
const RECOVERY_LIMIT: usize = 50;

/// The most tags, and files kept by LFS, named in one answer.
const NAME_LIMIT: usize = 500;

/// The longest patch a phone is given to keep, in bytes.
pub const EXPORT_LIMIT: usize = 2 * 1024 * 1024;

/// The longest text of an imported patch that is shown, in bytes.
const SHOWN_PATCH: usize = 200_000;

/// The verdict on the commit a bisect checked out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
  Good,
  Bad,
  Skip,
}

/// One maintenance request. `state` is the name of the repository's state that came with what the phone showed.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "tool", rename_all = "snake_case")]
pub enum Maintenance {
  /// The stash entries.
  Stashes,
  /// What one stash would change.
  Stash { stash: String },
  /// Puts a stash's changes back and keeps the entry.
  ApplyStash { stash: String, state: String },
  /// Removes a stash for good.
  DropStash { stash: String },
  /// The local tags.
  Tags,
  /// Tags a commit, with a message for an annotated tag.
  CreateTag {
    name: String,
    commit: String,
    #[serde(default)]
    message: Option<String>,
  },
  /// Removes a local tag while its reference still names `object`.
  DeleteTag { name: String, object: String },
  /// The uncommitted changes of tracked files, or one commit, as a patch.
  ExportPatch {
    #[serde(default)]
    commit: Option<String>,
  },
  /// What an uploaded patch would change and whether it fits.
  PreviewPatch { upload: String },
  /// Applies the previewed patch to the working tree.
  ApplyPatch { upload: String, revision: String, state: String },
  /// Where HEAD has been.
  Reflog,
  /// What a branch at `commit` would bring back.
  Recovery { commit: String },
  /// Makes that branch, without switching to it. `head` is the commit the preview was made against.
  Recover { commit: String, name: String, head: String },
  /// Whether a bisect is running and where it stands.
  Bisect,
  /// Starts a bisect between two commits.
  BisectStart { bad: String, good: String, state: String },
  /// Records a verdict and moves on.
  BisectMark { mark: Verdict, state: String },
  /// Ends the bisect and returns to where it started.
  BisectReset { state: String },
  /// Submodules, LFS, signing, hooks, and what cannot be done from here.
  Status,
  /// The health checks, which take longer.
  Health,
  /// Clones missing submodules and checks each at its recorded commit, as a task.
  UpdateSubmodules { task: String, state: String },
  /// Downloads the contents of LFS files, as a task.
  LfsPull { task: String, state: String },
}

// Telling requests apart for the application.
impl Maintenance {
  /// Whether it rewrites files of the working tree, which unsaved text in a desktop editor must not be in the way of.
  pub fn rewrites_files(&self) -> bool {
    matches!(
      self,
      Self::ApplyStash { .. }
        | Self::ApplyPatch { .. }
        | Self::BisectStart { .. }
        | Self::BisectMark { .. }
        | Self::BisectReset { .. }
        | Self::UpdateSubmodules { .. }
        | Self::LfsPull { .. }
    )
  }

  /// The id of the task that does the work, for what can take longer than a request.
  pub fn task(&self) -> Option<&str> {
    match self {
      Self::UpdateSubmodules { task, .. } | Self::LfsPull { task, .. } => Some(task),
      _ => None,
    }
  }
}

/// The name of the state the repository is in, refused when it is not the one the phone showed.
fn expect_state(root: &Path, shown: &str) -> Result<(), String> {
  if ws_git::worktree_state(root)? == shown {
    Ok(())
  } else {
    Err("The repository changed since this was shown. Look at it again.".into())
  }
}

/// The commit `HEAD` names.
fn head(root: &Path) -> String {
  ws_git::head_id(root).unwrap_or_default()
}

/// A text cut to `limit` bytes at a character, and whether it was.
fn cut(text: &str, limit: usize) -> (&str, bool) {
  let mut end = text.len().min(limit);
  while !text.is_char_boundary(end) {
    end -= 1;
  }
  (&text[..end], end < text.len())
}

/// The stash list with the state an apply has to name.
fn stashes(root: &Path) -> Result<Value, String> {
  let entries: Vec<Value> = ws_git::stashes(root)?
    .into_iter()
    .map(|entry| json!({ "id": entry.id, "selector": entry.selector, "subject": entry.subject, "time": entry.time }))
    .collect();
  Ok(json!({ "entries": entries, "state": ws_git::worktree_state(root)? }))
}

/// The tags with what each reference names, which a removal has to repeat.
fn tags(root: &Path) -> Result<Value, String> {
  let all = ws_git::tags(root)?;
  let shown: Vec<Value> = all
    .iter()
    .take(NAME_LIMIT)
    .map(|tag| {
      let id = ws_git::tag_id(root, &tag.name).unwrap_or_default();
      json!({ "name": tag.name, "id": id, "target": tag.target, "message": tag.message })
    })
    .collect();
  Ok(json!({ "tags": shown, "head": head(root), "truncated": all.len() > NAME_LIMIT }))
}

/// The files of a patch with their line counts.
fn patch_files(files: &[ws_git::PatchFile]) -> Vec<Value> {
  files
    .iter()
    .take(NAME_LIMIT)
    .map(|file| json!({ "path": file.path, "added": file.added, "removed": file.removed, "binary": file.binary }))
    .collect()
}

/// A patch for the phone to keep. The bytes go encoded, since a patch need not be UTF-8.
fn export(root: &Path, commit: Option<&str>) -> Result<Value, String> {
  let (name, patch) = match commit {
    Some(typed) => {
      // A person types a short id; Git's patch writer takes the whole one.
      let commit = ws_git::commit_id(root, typed).ok_or_else(|| format!("There is no commit named {typed}."))?;
      (format!("{}.patch", &commit[..7]), ws_git::commit_patch(root, &commit)?)
    }
    None => ("changes.patch".to_string(), ws_git::changes_patch(root)?),
  };
  if patch.len() > EXPORT_LIMIT {
    return Err(format!("This patch is larger than {} MB. Export it on the computer.", EXPORT_LIMIT / 1024 / 1024));
  }
  let files = ws_git::patch_files(&patch)?;
  Ok(json!({ "name": name, "data": STANDARD.encode(&patch), "files": patch_files(&files) }))
}

/// The name of a patch's content, so that only the previewed one is applied.
fn content_name(bytes: &[u8]) -> String {
  STANDARD.encode(ring::digest::digest(&ring::digest::SHA256, bytes))
}

/// What an uploaded patch holds and whether it fits, read without changing anything.
fn preview(root: &Path, uploads: &Path, upload: &str) -> Result<Value, String> {
  // Named before the check, so that a change in between is refused when applying.
  let state = ws_git::worktree_state(root)?;
  let file = upload_data(uploads, upload)?;
  let preview = ws_git::preview_patch(root, &file)?;
  let bytes = std::fs::read(&file).map_err(|error| format!("Could not read the patch: {error}"))?;
  let (text, truncated) = cut(&preview.text, SHOWN_PATCH);
  Ok(json!({
    "files": patch_files(&preview.files),
    "text": text,
    "truncated": truncated,
    "problem": preview.problem,
    "revision": content_name(&bytes),
    "state": state,
  }))
}

/// Applies the previewed patch, when neither it nor the working tree changed since.
fn apply(root: &Path, uploads: &Path, upload: &str, revision: &str, state: &str) -> Result<Value, String> {
  let file = upload_data(uploads, upload)?;
  let bytes = std::fs::read(&file).map_err(|error| format!("Could not read the patch: {error}"))?;
  if content_name(&bytes) != revision {
    return Err("The patch changed since the preview. Open it again.".into());
  }
  ws_git::require_no_operation(root)?;
  expect_state(root, state)?;
  ws_git::apply_patch(root, &file, &String::from_utf8_lossy(&bytes))?;
  // It is in the working tree now; a failure to tidy up leaves a file the next upload removes.
  let _ = crate::cancel_upload(uploads, upload);
  Ok(json!({ "message": "The patch was applied to the working tree. Nothing was committed." }))
}

/// The movements of HEAD.
fn reflog(root: &Path) -> Result<Value, String> {
  let entries: Vec<Value> = ws_git::reflog(root, REFLOG_LIMIT)?
    .into_iter()
    .map(|entry| json!({ "id": entry.id, "message": entry.message, "time": entry.time, "lost": entry.lost }))
    .collect();
  Ok(json!({ "head": head(root), "branch": ws_git::checked_out_branch(root), "entries": entries }))
}

/// What a branch at `commit` would bring back, against the commit HEAD is on.
fn recovery(root: &Path, commit: &str) -> Result<Value, String> {
  let head = head(root);
  let commits: Vec<Value> = ws_git::lost_commits(root, commit, RECOVERY_LIMIT)?
    .into_iter()
    .map(|c| json!({ "id": c.id, "summary": c.summary, "author": c.author, "time": c.time }))
    .collect();
  Ok(json!({ "commit": commit, "head": head, "commits": commits }))
}

/// Whether a bisect runs, with the state a step has to name. A finished one says which commit it found.
fn bisect(root: &Path, said: Option<String>) -> Result<Value, String> {
  let running = ws_git::bisect_state(root)?;
  // Git records the finding in the search's log, so it is still known after the phone or the app was closed.
  let found = running.as_ref().and_then(|_| {
    let log = bisect_log(root)?;
    log.lines().find_map(|line| line.strip_prefix("# first bad commit: ").map(|commit| format!("First bad commit: {commit}")))
  });
  let message = found.clone().or(said).or_else(|| running.as_ref().map(|bisect| bisect.message.clone()));
  Ok(json!({
    "running": running.is_some(),
    "found": found.is_some(),
    "current": running.map(|bisect| bisect.current),
    "message": message,
    "state": ws_git::worktree_state(root)?,
  }))
}

/// The record of the running bisect.
fn bisect_log(root: &Path) -> Option<String> {
  std::fs::read_to_string(ws_git::git_directory(root)?.join("BISECT_LOG")).ok()
}

/// Submodules, LFS, signing and hooks, with what cannot be done from the phone and why.
fn status(root: &Path) -> Result<Value, String> {
  let trusted = ws_git::is_trusted_repository(root);
  let state = ws_git::worktree_state(root)?;
  let modules = ws_git::submodules(root)?;
  let submodules: Vec<Value> = modules
    .iter()
    .map(|module| {
      let state = match module.state {
        SubmoduleState::Missing => "missing",
        SubmoduleState::Clean => "clean",
        SubmoduleState::Moved => "moved",
        SubmoduleState::Dirty => "dirty",
      };
      json!({ "name": module.name, "path": module.path, "url": ws_git::without_logins(&module.url), "state": state })
    })
    .collect();
  // Git LFS is a program of its own, which may be missing; the rest is shown all the same.
  let lfs = ws_git::lfs(root);
  let lfs_reason = match &lfs {
    Err(error) => Some(error.clone()),
    Ok(lfs) if lfs.patterns.is_empty() && lfs.files.is_empty() => Some("This repository keeps no files in LFS.".to_string()),
    Ok(_) => None,
  };
  let lfs = lfs.unwrap_or_default();
  let files: Vec<Value> = lfs.files.iter().take(NAME_LIMIT).map(|file| json!({ "path": file.path, "downloaded": file.downloaded })).collect();
  let signing = ws_git::signing(root)?;
  let format = match signing.format {
    SigningFormat::Gpg => "GPG",
    SigningFormat::Ssh => "SSH",
    SigningFormat::X509 => "X.509",
  };
  let hooks: Vec<Value> = ws_git::hooks(root)?
    .into_iter()
    .map(|hook| json!({ "name": hook.name, "runs": trusted && hook.executable, "executable": hook.executable }))
    .collect();
  let submodule_reason = if modules.is_empty() {
    Some("This repository has no submodules.")
  } else if !trusted {
    Some("Submodules run what their own configuration names. Trust this project on the computer first.")
  } else {
    None
  };
  Ok(json!({
    "trusted": trusted,
    "state": state,
    "submodules": submodules,
    "submodules_unavailable": submodule_reason,
    "lfs": { "patterns": lfs.patterns, "files": files, "missing": lfs.files.iter().filter(|file| !file.downloaded).count() },
    "lfs_unavailable": lfs_reason,
    // The key itself is not sent: its name can hold a path of this computer.
    "signing": { "enabled": signing.enabled, "format": format, "key": signing.key.is_some() },
    "hooks": hooks,
    "on_computer": ["Change commit signing", "Turn hooks on or off", "Track more files with LFS", "Clean up or repair the object database"],
  }))
}

/// The health checks in sentences.
fn health(root: &Path) -> Result<Value, String> {
  let findings: Vec<Value> =
    ws_git::repository_health(root)?.into_iter().map(|finding| json!({ "healthy": finding.healthy, "text": finding.text })).collect();
  Ok(json!({ "findings": findings }))
}

/// Does the long work of a task and says how it ended, in the words of a Git task.
fn finish(root: &Path, request: &Maintenance) -> Result<&'static str, String> {
  match request {
    Maintenance::UpdateSubmodules { state, .. } => {
      expect_state(root, state)?;
      ws_git::update_submodules(root)?;
      Ok("The submodules are at their recorded commits.")
    }
    Maintenance::LfsPull { state, .. } => {
      expect_state(root, state)?;
      ws_git::lfs_pull(root)?;
      Ok("The LFS files were downloaded.")
    }
    _ => Err("This request is not understood.".into()),
  }
}

/// Runs a request that has a [`Maintenance::task`], on the repository around `root`. It blocks for as long as Git does.
pub fn maintenance_task(root: &Path, request: &Maintenance) -> Value {
  let result = ws_git::repository_root(root).and_then(|root| finish(&root, request));
  match result {
    Ok(message) => json!({ "state": "done", "ok": true, "message": message }),
    Err(error) => json!({ "state": "done", "ok": false, "code": "failed", "message": ws_git::without_logins(&error) }),
  }
}

/// Answers a maintenance request about the repository of the project at `root`. `uploads` is where the phone's files arrive.
pub fn maintenance(root: &Path, request: &Maintenance, uploads: &Path) -> Result<Value, String> {
  let root = ws_git::repository_root(root).map_err(|_| "This folder has no Git repository that can be read.".to_string())?;
  let root = root.as_path();
  match request {
    Maintenance::Stashes => stashes(root),
    Maintenance::Stash { stash } => Ok(json!({ "id": stash, "patch": ws_git::stash_patch(root, stash)? })),
    Maintenance::ApplyStash { stash, state } => {
      expect_state(root, state)?;
      ws_git::apply_stash(root, stash)?;
      stashes(root)
    }
    // The entry is named by its commit, so one that is gone or replaced is refused.
    Maintenance::DropStash { stash } => {
      ws_git::drop_stash(root, stash)?;
      stashes(root)
    }
    Maintenance::Tags => tags(root),
    Maintenance::CreateTag { name, commit, message } => {
      match message.as_deref().filter(|text| !text.trim().is_empty()) {
        Some(text) => ws_git::create_annotated_tag(root, commit, name, text)?,
        None => ws_git::create_tag(root, commit, name)?,
      }
      tags(root)
    }
    Maintenance::DeleteTag { name, object } => {
      if ws_git::tag_id(root, name).as_deref() != Some(object) {
        return Err("That tag changed since it was shown. Look at the list again.".into());
      }
      ws_git::delete_tag(root, name)?;
      tags(root)
    }
    Maintenance::ExportPatch { commit } => export(root, commit.as_deref()),
    Maintenance::PreviewPatch { upload } => preview(root, uploads, upload),
    Maintenance::ApplyPatch { upload, revision, state } => apply(root, uploads, upload, revision, state),
    Maintenance::Reflog => reflog(root),
    Maintenance::Recovery { commit } => recovery(root, commit),
    Maintenance::Recover { commit, name, head: shown } => {
      if head(root) != *shown {
        return Err("The repository changed since this was shown. Look at it again.".into());
      }
      ws_git::create_branch_at(root, commit, name)?;
      Ok(json!({ "message": format!("The branch {} was made. Nothing else changed.", name.trim()) }))
    }
    Maintenance::Bisect => bisect(root, None),
    Maintenance::BisectStart { bad, good, state } => {
      expect_state(root, state)?;
      let step = ws_git::bisect_start(root, bad, good)?;
      bisect(root, Some(step.message))
    }
    Maintenance::BisectMark { mark, state } => {
      expect_state(root, state)?;
      let mark = match mark {
        Verdict::Good => Mark::Good,
        Verdict::Bad => Mark::Bad,
        Verdict::Skip => Mark::Skip,
      };
      let step = ws_git::bisect_mark(root, mark)?;
      bisect(root, Some(step.message))
    }
    Maintenance::BisectReset { state } => {
      expect_state(root, state)?;
      ws_git::bisect_reset(root)?;
      bisect(root, Some("The bisect ended.".to_string()))
    }
    Maintenance::Status => status(root),
    Maintenance::Health => health(root),
    // The application runs these as tasks, so that they go on without the phone.
    Maintenance::UpdateSubmodules { .. } | Maintenance::LfsPull { .. } => Err("This request is not answered here.".into()),
  }
}
