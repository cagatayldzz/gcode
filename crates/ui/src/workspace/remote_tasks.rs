//! The merge a paired phone asks for, which goes the way of the approval on the computer, and what became of the latest work
//! on a conversation's branch, so that the phone can say why something did not happen.

use super::*;
use crate::{chat::Chat, strings::tr};
use std::collections::HashMap;

/// Why the latest job on a conversation's branch failed, by conversation id, until the next one starts.
#[derive(Default)]
struct BranchProblems(HashMap<String, String>);

impl Global for BranchProblems {}

/// Keeps why a job on a conversation's branch did not finish.
pub(super) fn note_branch_problem(id: &str, problem: String, cx: &mut App) {
  cx.default_global::<BranchProblems>().0.insert(id.to_string(), problem);
}

/// Forgets the earlier failure, since the branch is being worked on again.
pub(super) fn clear_branch_problem(id: &str, cx: &mut App) {
  if cx.has_global::<BranchProblems>() {
    cx.global_mut::<BranchProblems>().0.remove(id);
  }
}

/// Why the latest job on the conversation's branch failed.
pub(crate) fn branch_problem(id: &str, cx: &App) -> Option<String> {
  cx.try_global::<BranchProblems>().and_then(|problems| problems.0.get(id).cloned())
}

/// Whether any window runs a job on the conversation's branch now.
pub(crate) fn branch_busy(id: &str, cx: &App) -> bool {
  crate::host::windows(cx).into_iter().any(|(_, workspace)| workspace.read(cx).branch_jobs.contains_key(id))
}

/// Why a phone may not have the work of this conversation merged now; `None` when it may. `allowed` is the user's switch.
pub(crate) fn merge_blocker(chat: &Entity<Chat>, allowed: bool, cx: &App) -> Option<String> {
  let shown = chat.read(cx);
  let conversation = &shown.conversation;
  let trusted = || {
    let holds = |workspace: &Entity<Workspace>| workspace.read(cx).remote_chats().iter().any(|held| held.entity_id() == chat.entity_id());
    let held = crate::host::windows(cx).into_iter().find(|(_, workspace)| holds(workspace));
    held.is_some_and(|(_, workspace)| workspace.read(cx).remote_trusted(&conversation.project, cx))
  };
  let ready = conversation.board_status() == ws_conversation::Status::PullRequest
    && conversation.open_branch().is_some_and(|branch| branch.pushed && branch.pull_request.is_some());
  let reason = if !allowed {
    "remoteMergeOff"
  } else if shown.open_elsewhere() {
    "remoteElsewhere"
  } else if conversation.working || !conversation.waiting.is_empty() || conversation.pushing || branch_busy(&conversation.id, cx) {
    "remoteBusy"
  } else if !ready {
    "remoteMergeNotReady"
  } else if !conversation.loose_files().is_empty() {
    "remoteMergeLoose"
  } else if !trusted() {
    "remoteMergeUntrusted"
  } else {
    return None;
  };
  Some(tr(reason).to_string())
}

// What the phone has the window do.
impl Workspace {
  /// Whether this window or another one runs a job on the conversation's branch. Asked through the workspace, since a window
  /// that is being updated is not among those that can be looked at.
  pub(crate) fn remote_branch_busy(&self, id: &str, cx: &App) -> bool {
    self.branch_jobs.contains_key(id) || branch_busy(id, cx)
  }

  /// Why the folder or branch of a conversation of this window cannot be changed for a phone now; `None` when it can.
  pub(crate) fn work_blocker(&self, chat: &Entity<Chat>, cx: &App) -> Option<String> {
    let shown = chat.read(cx);
    let conversation = &shown.conversation;
    let reason = if crate::remote_continuation::held(&conversation.id, cx) {
      "continuationHeld"
    } else if shown.open_elsewhere() {
      "remoteElsewhere"
    } else if conversation.working || !conversation.waiting.is_empty() || conversation.pushing || self.remote_branch_busy(&conversation.id, cx) {
      "remoteBusy"
    } else if !self.remote_trusted(&conversation.project, cx) {
      "remoteWorkUntrusted"
    } else {
      return None;
    };
    Some(tr(reason).to_string())
  }

  /// Merges the pull request of the conversation as the second approval does, but only the commit `revision` that was reviewed.
  pub(crate) fn remote_merge(&mut self, chat: Entity<Chat>, revision: &str, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
    let conversation = &chat.read(cx).conversation;
    let id = conversation.id.clone();
    let branch = conversation.open_branch().cloned().ok_or_else(|| tr("remoteMergeNotReady").to_string())?;
    let number = branch.pull_request.ok_or_else(|| tr("remoteMergeNotReady").to_string())?;
    // Asked again here, where the window's own jobs are at hand: a merge must not replace one that is under way.
    if self.branch_jobs.contains_key(&id) {
      return Err(tr("remoteBusy").to_string());
    }
    if ws_git::branch_tip(&conversation.folder, &branch.name).as_deref() != Some(revision) {
      return Err(tr("remoteMergeMoved").to_string());
    }
    self.merge_reviewed(chat, branch, number, Some(revision.to_string()), window, cx);
    Ok(())
  }
}
