//! Sending the work of a conversation without a pull request: to a branch the user names, the base included, or to the
//! checked-out branch it was committed to.

use super::*;
use crate::strings::{tr, trf};
use crate::{chat::Chat, connections::credentials_for_repository};

impl Workspace {
  /// Asks for the branch of `origin` that gets the work, offering the base it started from.
  pub(super) fn ask_push_target(&mut self, chat: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    if !self.can_change_branch(&chat, window, cx) {
      return;
    }
    let Some(base) = chat.read(cx).conversation.open_branch().map(|branch| branch.base.clone()) else { return };
    self.ask_name(tr("pushWorkTitle"), tr("commonBranchName"), tr("pushWorkHint"), &base, window, cx, move |this, target, window, cx| {
      this.push_to(&chat, target.trim(), window, cx)
    });
  }

  /// Pushes what is committed to `target`. Work that reached its base is done, and the base here is brought up to it.
  fn push_to(&mut self, chat: &Entity<Chat>, target: &str, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
    let conversation = &chat.read(cx).conversation;
    // A turn may have begun while the dialog was open.
    if conversation.working || self.branch_jobs.contains_key(&conversation.id) {
      return Err(tr("branchesWaitUntilWork").into());
    }
    // Sending only a part of the work would look like sending all of it.
    if !conversation.loose_files().is_empty() {
      return Err(tr("pushWorkCommitFirst").into());
    }
    let Some(branch) = conversation.open_branch().cloned() else { return Ok(()) };
    let (id, folder, project) = (conversation.id.clone(), conversation.folder.clone(), conversation.project.clone());
    let accounts = self.settings.read(cx).accounts.clone();
    let (chat, target) = (chat.clone(), target.to_owned());
    chat.update(cx, |chat, cx| chat.set_pushing(true, cx));
    let (place, name, to, base) = (folder.clone(), branch.name.clone(), target.clone(), branch.base.clone());
    self.run_branch_job(
      id,
      move || {
        let credentials = credentials_for_repository(&accounts, &place);
        ws_git::push_work(&place, &name, &base, &to, credentials.as_ref())?;
        // What the remote's branch is at now holds the work.
        Ok(ws_git::remote_branch_tip(&place, &to))
      },
      move |this, commit: Option<String>, window, cx| {
        window.push_notification(Notification::success(trf("pushWorkPushed", &[&target])), cx);
        if target == branch.base {
          chat.update(cx, |chat, cx| {
            chat.note_delivered(commit);
            chat.settle(cx);
          });
          this.catch_up(folder, target, true, window, cx);
        }
        this.refresh_job_status(&project, cx);
        this.reload_side_diff(cx);
      },
      window,
      cx,
    );
    Ok(())
  }

  /// Pushes the checked-out branch after the work was committed to it directly. Nothing waits for a pull request then.
  pub(super) fn push_checked_out(&mut self, chat: Entity<Chat>, branch: String, window: &mut Window, cx: &mut Context<Self>) {
    if !self.can_change_branch(&chat, window, cx) {
      return;
    }
    chat.update(cx, |chat, cx| chat.set_pushing(true, cx));
    let conversation = &chat.read(cx).conversation;
    let (id, folder, project) = (conversation.id.clone(), conversation.folder.clone(), conversation.project.clone());
    let accounts = self.settings.read(cx).accounts.clone();
    let name = branch.clone();
    self.run_branch_job(
      id,
      move || {
        // The folder may show another branch by now, and that one was not asked for.
        if ws_git::checked_out_branch(&folder).as_deref() != Some(name.as_str()) {
          return Err(trf("pushWorkNotCheckedOut", &[&name]));
        }
        // A plain push: a remote that moved on refuses it, and nothing there is ever replaced.
        ws_git::push(&folder, credentials_for_repository(&accounts, &folder).as_ref(), |_| {})?;
        Ok(ws_git::branch_tip(&folder, &name))
      },
      move |this, commit: Option<String>, window, cx| {
        window.push_notification(Notification::success(trf("pushWorkPushed", &[&branch])), cx);
        chat.update(cx, |chat, cx| {
          chat.note_delivered(commit);
          chat.settle(cx);
        });
        this.refresh_job_status(&project, cx);
        this.reload_side_diff(cx);
      },
      window,
      cx,
    );
  }
}
