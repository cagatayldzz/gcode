//! How the folders and pull requests of the conversations stand against `origin`: whether new work would start from old files,
//! and whether an open pull request conflicts with its base. Both are read from what was fetched, so nothing here waits for the
//! network.

use super::*;
use crate::strings::{tr, trf};
use std::collections::{HashMap, HashSet};
use ws_git::BehindBase;

/// What was last found, and the check that is running.
#[derive(Default)]
pub(super) struct BaseChecks {
  /// The folders whose checked-out branch is behind `origin`.
  pub behind: HashMap<PathBuf, BehindBase>,
  /// The running check, and whether something changed since it started, so that another one follows.
  task: Option<Task<()>>,
  again: bool,
}

// Looking at the repositories and bringing a base forward.
impl Workspace {
  /// Looks at every folder a conversation works in, or would start in, and at every open pull request.
  pub(super) fn check_bases(&mut self, cx: &mut Context<Self>) {
    if self.base_checks.task.is_some() {
      self.base_checks.again = true;
      return;
    }
    let mut folders: HashSet<PathBuf> = self.projects.active.iter().cloned().collect();
    folders.extend(self.composer.as_ref().map(|composer| composer.project.clone()));
    let mut requests = Vec::new();
    for chat in &self.chats {
      let conversation = &chat.read(cx).conversation;
      if conversation.archived {
        continue;
      }
      folders.insert(conversation.folder.clone());
      let open = conversation.open_branch().filter(|_| conversation.board_status() == ws_conversation::Status::PullRequest);
      if let Some(branch) = open {
        requests.push((chat.entity_id(), conversation.folder.clone(), branch.name.clone(), branch.base.clone()));
      }
    }
    let work = cx.background_executor().spawn(async move {
      let behind: HashMap<PathBuf, BehindBase> =
        folders.into_iter().filter_map(|folder| ws_git::behind_origin(&folder).map(|behind| (folder, behind))).collect();
      // A branch that cannot be read is not called conflicting.
      let conflicted: HashSet<EntityId> = requests
        .into_iter()
        .filter(|(_, folder, branch, base)| ws_git::remote_conflicts(folder, branch, base).is_ok_and(|files| !files.is_empty()))
        .map(|(chat, ..)| chat)
        .collect();
      (behind, conflicted)
    });
    self.base_checks.task = Some(cx.spawn(async move |this, cx| {
      let (behind, conflicted) = work.await;
      let _ = this.update(cx, |this, cx| {
        this.base_checks.task = None;
        this.base_checks.behind = behind;
        for chat in this.chats.clone() {
          let behind = this.base_checks.behind.get(&chat.read(cx).conversation.folder).cloned();
          let conflicted = conflicted.contains(&chat.entity_id());
          chat.update(cx, |chat, cx| chat.set_base_state(behind, conflicted, cx));
        }
        cx.notify();
        if std::mem::take(&mut this.base_checks.again) {
          this.check_bases(cx);
        }
      });
    }));
  }

  /// Brings the checked-out `base` of `folder` up to `origin`, keeping what is not committed. Only the user's own action leads
  /// here: approving a merge, or pressing *Update*. `merged` says that a merge just happened, for the words of a failure.
  pub(super) fn catch_up(&mut self, folder: PathBuf, base: String, merged: bool, window: &mut Window, cx: &mut Context<Self>) {
    let (place, branch, retry) = (folder.clone(), base.clone(), folder.clone());
    // In line with the tools of the folder, so that no conversation is given the merged files as its own change.
    self.move_in_folder(
      folder,
      move || ws_git::fast_forward(&place, &branch),
      move |this, result, window, cx| {
        // Files in the way leave everything as it was, which is as much a failure to the user as an error is.
        let result = result.and_then(|moved| match moved.kept.is_empty() {
          true => Ok(()),
          false => Err(trf(
            "Uncommitted or staged changes overlap the new commits in {}. Nothing was changed.",
            &[&(super::pull_request_work::listed(&moved.kept))],
          )),
        });
        if let Err(error) = result {
          let said = if merged { trf("The work is merged, but the folder was not updated. {error}", &[&error]) } else { error };
          this.offer_update(retry.clone(), base, said, window, cx);
        }
        this.refresh_job_status(&retry, cx);
        this.check_bases(cx);
      },
      window,
      cx,
    );
  }

  /// Says why a base could not be moved, with a button that tries again.
  fn offer_update(&self, folder: PathBuf, base: String, said: String, window: &mut Window, cx: &mut Context<Self>) {
    let workspace = cx.entity().downgrade();
    // As content the button sits under the message instead of squeezing it.
    let notification = Notification::warning(said).autohide(false).content(move |_, _, cx| {
      let (workspace, folder, base) = (workspace.clone(), folder.clone(), base.clone());
      h_flex()
        .pt_2()
        .child(Button::new("retry-update-base").label(tr("Try again")).small().primary().on_click(cx.listener(move |this, _, window, cx| {
          this.dismiss(window, cx);
          let _ = workspace.update(cx, |workspace, cx| workspace.catch_up(folder.clone(), base.clone(), false, window, cx));
        })))
        .into_any_element()
    });
    window.push_notification(notification, cx);
  }
}
