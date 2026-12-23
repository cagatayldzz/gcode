//! What happens when the branch of a conversation cannot be merged by itself: its assistant combines both sides in copies of the
//! conflicting files, the result is committed to the conversation's branch, and the conversation waits for the user's approval again.
//! The base gets nothing before the user approves and merges anew.

use super::*;
use crate::chat::Chat;
use ws_conversation::WorkBranch;

/// What the assistant is asked, with places for the names and files.
const REQUEST: &str = include_str!("../../assets/resolve_conflicts.md");

/// Conflicts an assistant is working on.
pub(super) struct PendingConflicts {
  resolution: ws_git::Resolution,
  /// A turn runs whose end is still to be looked at. A conversation changes for other reasons too, which say nothing about the files.
  turn: bool,
}

/// The message that hands the conflicts to the assistant.
fn request(resolution: &ws_git::Resolution) -> String {
  let marked = resolution.marked.iter().map(|file| format!("- `{}`", file.display()));
  let kept = resolution
    .kept
    .iter()
    .map(|file| format!("- `{}` (removed or renamed on one side, changed on the other; the changed version is there and stays)", file.display()));
  // The names go in last: a file's name could hold something that looks like a place.
  REQUEST
    .trim_end()
    .replace("{branch}", &resolution.branch)
    .replace("{base}", &resolution.base)
    .replace("{folder}", &resolution.folder.display().to_string())
    .replace("{files}", &marked.chain(kept).collect::<Vec<_>>().join("\n"))
}

// Handing conflicts to the assistant and taking the result back.
impl Workspace {
  /// Writes the conflicting files out and asks the conversation's assistant to combine them. The user asked for the merge, and nothing
  /// but the conversation's own branch will change, so no further dialog is in the way.
  pub(super) fn resolve_conflicts(&mut self, chat: Entity<Chat>, target: WorkBranch, window: &mut Window, cx: &mut Context<Self>) {
    if !self.can_change_branch(&chat, window, cx) {
      return;
    }
    let conversation = &chat.read(cx).conversation;
    let (id, folder) = (conversation.id.clone(), conversation.folder.clone());
    let key = id.clone();
    // An earlier attempt is replaced together with its files.
    self.branch_conflicts.remove(&id);
    self.run_branch_job(
      id,
      move || ws_git::prepare_resolution(&folder, &target.name, &target.base),
      move |this, resolution, window, cx| {
        let Some(resolution) = resolution else {
          window.push_notification(Notification::info("The conflicts are gone. Merge again."), cx);
          return;
        };
        // The end of a turn that began meanwhile would be taken for the end of this work.
        if chat.read(cx).conversation.working {
          window.push_notification(Notification::info("Wait until the assistant has finished, then merge again."), cx);
          return;
        }
        let said =
          format!("{} conflicts with {}. The assistant is combining both sides; you approve the result.", resolution.branch, resolution.base);
        window.push_notification(Notification::info(said), cx);
        let message = request(&resolution);
        this.branch_conflicts.insert(key, PendingConflicts { resolution, turn: false });
        chat.update(cx, |chat, cx| chat.send(message, cx));
      },
      window,
      cx,
    );
  }

  /// Looks at a conversation that changed: when the turn that worked on its conflicts is over, the result is committed to its branch
  /// and the conversation waits for approval. An unfinished result stays with the assistant until the end of its next turn.
  pub(super) fn follow_conflicts(&mut self, chat: &Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    let conversation = &chat.read(cx).conversation;
    let id = conversation.id.clone();
    let busy = conversation.working || !conversation.waiting.is_empty();
    let Some(pending) = self.branch_conflicts.get_mut(&id) else { return };
    if busy {
      pending.turn = true;
      return;
    }
    if !pending.turn || self.branch_jobs.contains_key(&id) {
      return;
    }
    pending.turn = false;
    let (folder, project, resolution) = (conversation.folder.clone(), conversation.project.clone(), pending.resolution.clone());
    let (chat, target) = (chat.clone(), WorkBranch { name: resolution.branch.clone(), base: resolution.base.clone(), merged: false });
    self.run_branch_job(
      id.clone(),
      // A refused result is an answer here, not a failure of the job: the files stay for another turn.
      move || Ok(resolution.publish(&folder)),
      move |this, published, window, cx| {
        let warning = match published {
          Ok(warning) => warning,
          Err(error) => {
            let said = format!("{error} Answer the assistant so that it can finish, or merge again to start over. Nothing was merged.");
            window.push_notification(crate::failure(said), cx);
            return;
          }
        };
        this.branch_conflicts.remove(&id);
        let said = format!("The conflicts of {} with {} are resolved. Approve the result to merge it.", target.name, target.base);
        window.push_notification(Notification::success(said), cx);
        if let Some(warning) = warning {
          window.push_notification(crate::failure(warning), cx);
        }
        chat.update(cx, |chat, cx| {
          // Its branch still waits to be merged, so the conversation stands at changed code again.
          chat.set_branch(target, cx);
        });
        this.refresh_job_status(&project, cx);
        // What the turn changed beside the conflicts found the branch busy.
        this.branch_turn(chat, window, cx);
      },
      window,
      cx,
    );
  }
}
