//! What a paired phone does with parallel work: it lists the conversations with who opened which and where each works, reads
//! the linked worktrees of a project and what a conversation's branch holds, and has a reviewed pull request merged. It starts,
//! stops and retries nothing of its own; the phone uses the requests of a conversation for that.

use crate::{chat::Chat, host, mentions::readable_title, remote::RemoteAccess, remote_views::Job, strings::tr};
use gpui_kit::*;
use serde_json::{json, Value};
use std::{
  collections::{BTreeMap, HashMap, HashSet},
  path::PathBuf,
};
use ws_conversation::Status;

/// How many conversations of one assistant may be at work at once, where assistants can open conversations at all.
#[cfg(unix)]
const WORKER_LIMIT: Option<usize> = Some(crate::workspace::WORKING_LIMIT);
/// Elsewhere they cannot, so there is no number to tell.
#[cfg(not(unix))]
const WORKER_LIMIT: Option<usize> = None;

/// Whether the user lets paired phones merge reviewed work.
fn merge_allowed(cx: &App) -> bool {
  cx.try_global::<RemoteAccess>().is_some_and(RemoteAccess::merge_allowed)
}

/// Whether a conversation is parallel work: opened by another or opening others, at work, waiting, held or not merged yet.
fn parallel(chat: &Chat, parents: &HashSet<String>) -> bool {
  let conversation = &chat.conversation;
  conversation.started_by.is_some()
    || parents.contains(&conversation.id)
    || chat.shown_status() == Status::Working
    || !conversation.waiting.is_empty()
    || conversation.held
    || conversation.unmerged()
}

/// The page of parallel work, newest first. `before` is the cursor of the page before it.
pub(crate) fn list(before: Option<&str>, cx: &App) -> Result<Value, String> {
  // One copy per conversation, the one that changed last when several windows hold it.
  let mut all: BTreeMap<String, (Entity<Chat>, String)> = BTreeMap::new();
  for (chat, project) in host::conversations(cx) {
    let conversation = &chat.read(cx).conversation;
    if conversation.archived || conversation.items.is_empty() {
      continue;
    }
    let newer = all.get(&conversation.id).is_none_or(|(known, _)| known.read(cx).conversation.updated < conversation.updated);
    if newer {
      all.insert(conversation.id.clone(), (chat, project));
    }
  }
  let parents: HashSet<String> = all.values().filter_map(|(chat, _)| chat.read(cx).conversation.started_by.clone()).collect();
  // Who is at work in which folder, which tells the phone where writers are not isolated from each other.
  let mut at_work: HashMap<PathBuf, usize> = HashMap::new();
  for (chat, _) in all.values() {
    let shown = chat.read(cx);
    if shown.shown_status() == Status::Working {
      *at_work.entry(shown.conversation.folder.clone()).or_default() += 1;
    }
  }
  let lines: Vec<Value> = all
    .values()
    .filter(|(chat, _)| parallel(chat.read(cx), &parents))
    .map(|(chat, project)| {
      let shown = chat.read(cx);
      let mut line = ws_remote::task_line(&shown.conversation, &readable_title(&shown.conversation.title), project);
      if shown.shown_status() == Status::Working {
        line["status"] = json!(ws_remote::status_name(Status::Working));
      }
      line
    })
    .collect();
  let mut page = match before {
    Some(before) => ws_remote::older_threads(lines, before).ok_or_else(|| tr("remoteGone").to_string())?,
    None => {
      let (threads, older) = ws_remote::first_page(lines);
      json!({ "threads": threads, "older": older })
    }
  };
  // The folders are looked at only for the lines that are sent, and once for those that share one.
  let mut places: HashMap<(PathBuf, PathBuf), Value> = HashMap::new();
  for line in page["threads"].as_array_mut().into_iter().flatten() {
    let Some((chat, _)) = line["id"].as_str().and_then(|id| all.get(id)) else { continue };
    let shown = chat.read(cx);
    let (project, folder) = (&shown.conversation.project, &shown.conversation.folder);
    let place = places.entry((project.clone(), folder.clone())).or_insert_with(|| ws_remote::workspace(project, folder));
    line["workspace"] = place.clone();
    let working = usize::from(shown.shown_status() == Status::Working);
    line["writers"] = json!(at_work.get(folder).copied().unwrap_or_default().saturating_sub(working));
  }
  page["limit"] = json!(WORKER_LIMIT);
  page["merge"] = json!(merge_allowed(cx));
  Ok(page)
}

/// The work that reads the linked worktrees of a listed project.
pub(crate) fn worktrees(project: &str, cx: &App) -> Result<Job, String> {
  crate::remote_views::listed(project, cx)?;
  let listed: Vec<PathBuf> = host::projects(cx).into_keys().map(PathBuf::from).collect();
  let root = PathBuf::from(project);
  Ok(Box::new(move || ws_remote::worktrees(&root, &listed)))
}

/// The work that reads what a conversation's branch holds. What only the windows know is taken now.
pub(crate) fn review(thread: &str, file: Option<&str>, cx: &App) -> Result<Job, String> {
  let (chat, _) = host::find(thread, cx)?;
  let shown = chat.read(cx);
  let conversation = &shown.conversation;
  let folder = conversation.folder.clone();
  let branch = conversation.open_branch().cloned();
  let blocked = crate::workspace::merge_blocker(&chat, merge_allowed(cx), cx);
  let mut answer = json!({
    "branch": null,
    "base": null,
    "revision": null,
    "commits": 0,
    "files": [],
    "more": false,
    "conflicts": [],
    "patch": null,
    "pull_request": branch.as_ref().and_then(|branch| branch.pull_request),
    "uncommitted": conversation.loose_files().len(),
    "merging": crate::workspace::branch_busy(&conversation.id, cx),
    "problem": crate::workspace::branch_problem(&conversation.id, cx),
    "done": conversation.board_status() == Status::Done,
  });
  let file = file.map(str::to_string);
  Ok(Box::new(move || {
    let mut blocked = blocked;
    if let Some(branch) = branch {
      let read = ws_remote::branch_review(&folder, &branch.name, &branch.base, file.as_deref())?;
      if read["conflicts"].as_array().is_some_and(|conflicts| !conflicts.is_empty()) {
        blocked.get_or_insert_with(|| tr("remoteMergeConflicts").to_string());
      }
      for (name, value) in read.as_object().into_iter().flatten() {
        answer[name.as_str()] = value.clone();
      }
    }
    answer["blocked"] = json!(blocked);
    Ok(answer)
  }))
}

/// Has the pull request of a conversation merged by the window that holds it, while its branch is at `revision`. It answers
/// once the merge is under way; how it ended is read with the review.
pub(crate) fn merge(thread: &str, revision: &str, cx: &mut App) -> Result<Value, String> {
  let (chat, _) = host::find(thread, cx)?;
  if let Some(reason) = crate::workspace::merge_blocker(&chat, merge_allowed(cx), cx) {
    return Err(reason);
  }
  let id = chat.entity_id();
  let (window, workspace) = host::windows(cx)
    .into_iter()
    .find(|(_, workspace)| workspace.read(cx).remote_chats().iter().any(|held| held.entity_id() == id))
    .ok_or_else(|| tr("remoteGone").to_string())?;
  let revision = revision.to_string();
  window
    .update(cx, |_, window, cx| workspace.update(cx, |this, cx| this.remote_merge(chat, &revision, window, cx)))
    .map_err(|_| tr("remoteGone").to_string())??;
  Ok(json!({ "started": true }))
}
