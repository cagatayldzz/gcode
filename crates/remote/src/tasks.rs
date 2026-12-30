//! What a phone is shown of parallel work: the lines of the conversations with where each works and what of it waits for
//! review, the linked worktrees of a project, and what a conversation's branch holds. Everything here only reads.

use crate::wire;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use ws_conversation::Conversation;

/// The most worktrees of one answer; the rest is told as left out.
pub const WORKTREES: usize = 50;

/// The most files of a branch named in one review.
pub const REVIEW_FILES: usize = 200;

/// The most characters of one file's patch sent to the phone.
pub const PATCH_LIMIT: usize = 60_000;

/// Where a conversation works: the project's own folder, a linked worktree, another folder, or one that is gone. It is named,
/// not located.
pub fn workspace(project: &Path, folder: &Path) -> Value {
  let kind = if !folder.is_dir() {
    "missing"
  } else if ws_git::main_checkout(folder).is_some() {
    "worktree"
  } else if folder == project {
    "project"
  } else {
    "folder"
  };
  json!({ "kind": kind, "name": folder.file_name().map(|name| name.to_string_lossy()) })
}

/// One line of the phone's list of parallel work: the line of the conversation list with who opened it, what it runs on, what it
/// cost and what of it waits for review. The caller adds where it works.
pub fn task_line(conversation: &Conversation, title: &str, project: &str) -> Value {
  let mut line = wire::summary(conversation, title, project);
  // Only what the assistants reported is added up; without any report the cost is unknown, not zero.
  let cost = match (conversation.session_cost, conversation.earlier_cost) {
    (None, earlier) if earlier <= 0.0 => None,
    (session, earlier) => Some(session.unwrap_or_default() + earlier),
  };
  let model = Some(conversation.reported_model.clone()).filter(|model| !model.is_empty()).or_else(|| conversation.model.clone());
  line["parent"] = json!(conversation.started_by);
  line["model"] = json!(model);
  line["held"] = json!(conversation.held);
  line["cost"] = json!(cost);
  line["pushing"] = json!(conversation.pushing);
  line["changed"] = json!(conversation.changed);
  line["review"] = json!(conversation
    .open_branch()
    .map(|branch| json!({ "branch": branch.name, "base": branch.base, "pushed": branch.pushed, "pull_request": branch.pull_request })));
  line
}

/// The linked worktrees of the repository at `root`. `listed` are the projects of the computer: only a worktree that is one of
/// them is named by its path, since a phone starts conversations in listed projects alone.
pub fn worktrees(root: &Path, listed: &[PathBuf]) -> Result<Value, String> {
  // Compared as resolved, so that a project listed through a link is still recognized.
  let resolved = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
  let checkouts = ws_git::linked_checkouts(root)?;
  let more = checkouts.len() > WORKTREES;
  let worktrees: Vec<Value> = checkouts
    .into_iter()
    .take(WORKTREES)
    .map(|checkout| {
      let place = resolved(&checkout.path);
      let project = listed.iter().find(|project| resolved(project) == place);
      // Unknown is not clean: without a readable status no number is told.
      let changed = (!checkout.missing)
        .then(|| ws_git::summary(&checkout.path))
        .flatten()
        .filter(|summary| summary.is_known())
        .map(|summary| summary.changes.len());
      json!({
        "name": checkout.path.file_name().map(|name| name.to_string_lossy()),
        "project": project.map(|project| project.to_string_lossy()),
        "branch": checkout.branch,
        "changed": changed,
        "locked": checkout.locked,
        "missing": checkout.missing,
      })
    })
    .collect();
  Ok(json!({ "worktrees": worktrees, "more": more }))
}

/// What merging the branch of a conversation would bring, at the commit it is at now. `file` asks for the patch of one of its
/// files as well. The `revision` is what an approval of the merge has to name.
pub fn branch_review(folder: &Path, branch: &str, base: &str, file: Option<&str>) -> Result<Value, String> {
  let revision = ws_git::branch_tip(folder, branch).ok_or_else(|| format!("There is no local branch named {branch}."))?;
  let review = ws_git::review_branch(folder, branch, base)?;
  // The pull request is merged on the service, so conflicts are those with the base as it was last fetched from there.
  let conflicts = ws_git::remote_conflicts(folder, branch, base).unwrap_or(review.conflicts);
  let changes = ws_git::branch_changes(folder, branch, base)?;
  let more = changes.len() > REVIEW_FILES;
  let patch = match file {
    Some(file) => {
      // Only a file the branch changes can be asked for.
      let changed = changes.iter().any(|change| change.change.path == Path::new(file));
      let whole = if changed { ws_git::branch_file_patch(folder, branch, base, Path::new(file))? } else { String::new() };
      let cut = whole.char_indices().nth(PATCH_LIMIT).map(|(end, _)| end);
      let text = &whole[..cut.unwrap_or(whole.len())];
      Some(json!({ "file": file, "text": text, "truncated": cut.is_some() }))
    }
    None => None,
  };
  let files: Vec<Value> =
    changes.iter().take(REVIEW_FILES).map(|change| json!({ "path": change.change.path, "added": change.added, "removed": change.removed })).collect();
  // Told last: a commit made while this was read would give the files of one commit the name of another.
  if ws_git::branch_tip(folder, branch).as_ref() != Some(&revision) {
    return Err("The branch changed while it was read. Look again.".into());
  }
  Ok(json!({
    "branch": branch,
    "base": base,
    "revision": revision,
    "commits": review.commits,
    "files": files,
    "more": more,
    "conflicts": conflicts,
    "patch": patch,
  }))
}
