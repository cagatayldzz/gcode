//! What happens around the work of a branch: once committed it leaves the folder, which goes on showing the base, comes back before
//! the conversation works again, and conflicts with the base are handed to the assistant to combine.

use super::*;
use crate::strings::{tr, trf};
use crate::{
  chat::{Chat, Resolving},
  connections::credentials_for_repository,
};
use ws_conversation::WorkBranch;

/// The first few files by name, for a message.
pub(super) fn listed(files: &[PathBuf]) -> String {
  let shown: Vec<String> = files.iter().take(3).map(|file| file.display().to_string()).collect();
  let further = files.len().saturating_sub(shown.len());
  if further > 0 {
    trf("commonAndFurtherMore", &[&(shown.join(", ")), &further])
  } else {
    shown.join(", ")
  }
}

/// What the assistant is asked to do with the conflicting files of `root`.
fn request(resolution: &ws_git::Resolution, root: &Path) -> String {
  let ws_git::Resolution { branch, base, folder, marked, kept, .. } = resolution;
  let list = |files: &[PathBuf]| files.iter().map(|file| format!("- {}", root.join(folder).join(file).display())).collect::<Vec<_>>().join("\n");
  let mut text = format!("The pull request of `{branch}` conflicts with `{base}`. Resolve the conflicts.");
  if !marked.is_empty() {
    text.push_str(&format!(
      "\n\nThese copies hold conflict markers. Edit them so that the changes of both sides survive, and remove every marker:\n{}",
      list(marked)
    ));
  }
  if !kept.is_empty() {
    text.push_str(&format!("\n\nOne side removed these files and the other changed them. Check the kept version:\n{}", list(kept)));
  }
  text.push_str("\n\nEdit only these copies, not the files of the project, and run no Git command. The app commits and pushes the result.");
  text
}

/// What the assistant is asked to do when checks of the pull request of `branch` failed.
fn checks_request(number: u64, branch: &str, checks: &str) -> String {
  format!(
    "These checks of pull request #{number} (`{branch}`) failed: {checks}. Read their logs, find the causes and fix them in the \
     project. Do not commit or push. The app does that."
  )
}

/// What the assistant is asked to do with the uncommitted changes of `root` that are in the way of the base.
fn base_request(resolution: &ws_git::BaseResolution, root: &Path) -> String {
  let ws_git::BaseResolution { base, folder, marked, .. } = resolution;
  let list = marked.iter().map(|file| format!("- {}", root.join(folder).join(file).display())).collect::<Vec<_>>().join("\n");
  format!(
    "Uncommitted changes in the folder conflict with the new commits of `origin/{base}`. Resolve the conflicts.\n\n\
     These copies hold conflict markers. Edit them so that the changes of both sides survive, and remove every marker:\n{list}\n\n\
     Edit only these copies, not the files of the project, and run no Git command. The app updates `{base}` and leaves the \
     combined changes uncommitted."
  )
}

// Moving the work of an open pull request, and fixing its conflicts.
impl Workspace {
  /// Takes the work a conversation committed to its branch out of the folder, then merges the request `merge` names.
  pub(super) fn set_aside(&mut self, chat: Entity<Chat>, merge: Option<(WorkBranch, u64)>, window: &mut Window, cx: &mut Context<Self>) {
    let conversation = &chat.read(cx).conversation;
    // A turn that began meanwhile works on these files.
    if conversation.working || self.branch_jobs.contains_key(&conversation.id) {
      return;
    }
    let Some(branch) = conversation.open_branch().cloned() else { return };
    let (id, folder, project) = (conversation.id.clone(), conversation.folder.clone(), conversation.project.clone());
    if ws_git::checked_out_branch(&folder).as_deref() != Some(branch.base.as_str()) {
      // The folder shows another branch, so there is nothing to move before the merge.
      if let Some((target, number)) = merge {
        self.merge_request(chat, target, number, window, cx);
      }
      return;
    }
    // Other jobs of this conversation wait until the files are moved.
    self.branch_jobs.insert(id.clone(), Task::ready(()));
    // The approval button keeps spinning until it can be pressed again.
    chat.update(cx, |chat, cx| chat.set_pushing(true, cx));
    let (name, base) = (branch.name.clone(), branch.base.clone());
    self.move_in_folder(
      chat.read(cx).conversation.folder.clone(),
      move || ws_git::set_work_aside(&folder, &name, &base),
      move |this, result, window, cx| {
        this.branch_jobs.remove(&id);
        chat.update(cx, |chat, cx| chat.set_pushing(false, cx));
        match result {
          Ok(moved) => {
            if !moved.files.is_empty() {
              chat.update(cx, |chat, cx| chat.set_aside(true, cx));
            }
          }
          Err(error) => {
            this.tell_chat(&id, gpui_kit::component::notification::NotificationType::Error, trf("pullRequestWorkWorkStays", &[&error]), window, cx)
          }
        }
        this.refresh_job_status(&project, cx);
        // The panel lists what the branch holds from here on.
        this.reload_side_diff(cx);
        if let Some((target, number)) = merge {
          this.merge_request(chat, target, number, window, cx);
        }
        cx.notify();
      },
      window,
      cx,
    );
  }

  /// Puts the work of a conversation back into the folder, then sends the message that waited for it.
  pub(super) fn bring_back(&mut self, chat: Entity<Chat>, message: String, window: &mut Window, cx: &mut Context<Self>) {
    let conversation = &chat.read(cx).conversation;
    let (id, folder, project) = (conversation.id.clone(), conversation.folder.clone(), conversation.project.clone());
    let Some(branch) = conversation.open_branch().cloned() else { return };
    // A further message joins the queue of the turn that is about to begin.
    if self.returning_work.contains(&id) {
      chat.update(cx, |chat, _| chat.later.push(message));
      return;
    }
    if !self.can_change_branch(&chat, window, cx) {
      chat.update(cx, |chat, cx| chat.restore_to_box(&message, window, cx));
      return;
    }
    self.branch_jobs.insert(id.clone(), Task::ready(()));
    self.returning_work.insert(id.clone());
    let (name, base) = (branch.name.clone(), branch.base.clone());
    self.move_in_folder(
      chat.read(cx).conversation.folder.clone(),
      move || ws_git::bring_work_back(&folder, &name, &base),
      move |this, result, window, cx| {
        this.branch_jobs.remove(&id);
        this.returning_work.remove(&id);
        match result {
          Ok(moved) => {
            let mut message = message;
            // Files with overlapping edits stay as they are without a notification; only the assistant needs to know.
            if !moved.kept.is_empty() {
              let files = listed(&moved.kept);
              message = format!("{message}\n\n[These files lack the earlier changes of `{}`, since other edits overlap: {files}]", branch.name);
            }
            chat.update(cx, |chat, cx| {
              chat.set_aside(false, cx);
              chat.send(message, cx);
            });
          }
          Err(error) => {
            chat.update(cx, |chat, cx| chat.restore_to_box(&message, window, cx));
            this.tell_chat(&chat.read(cx).conversation.id.clone(), gpui_kit::component::notification::NotificationType::Error, error, window, cx);
          }
        }
        this.refresh_job_status(&project, cx);
        cx.notify();
      },
      window,
      cx,
    );
  }

  /// Says that a pull request cannot be merged, with a button that has the assistant fix it.
  pub(super) fn offer_fix(&mut self, chat: Entity<Chat>, said: String, window: &mut Window, cx: &mut Context<Self>) {
    let about = Some(chat.read(cx).conversation.id.clone());
    let chat = chat.downgrade();
    self.offer(
      about,
      said,
      tr("commonFix"),
      move |workspace, window, cx| {
        // The conversation may have been deleted while the notification stood there.
        if let Some(chat) = chat.upgrade() {
          workspace.fix_conflicts(chat, window, cx);
        }
      },
      window,
      cx,
    );
  }

  /// Says that a pull request was not merged because of failed checks, with a button that has the assistant fix them.
  pub(super) fn offer_check_fix(&mut self, chat: Entity<Chat>, number: u64, checks: &[String], window: &mut Window, cx: &mut Context<Self>) {
    let checks = checks.join(", ");
    let said = trf("branchesPullRequest", &[&number, &checks]);
    // Only the record is wanted here; the notification itself is made when it is shown.
    let _ = crate::failure(said.clone());
    let about = Some(chat.read(cx).conversation.id.clone());
    let chat = chat.downgrade();
    self.offer_in(
      about,
      move || Notification::error(said.clone()),
      tr("commonFix"),
      move |_, _, cx| {
        // The conversation may have been deleted, or its work merged elsewhere, while the notification stood there.
        let Some(chat) = chat.upgrade() else { return };
        let Some(branch) = chat.read(cx).conversation.open_branch().map(|branch| branch.name.clone()) else { return };
        // Sending brings the work back into the folder first, when it was taken out for the merge.
        chat.update(cx, |chat, cx| chat.send(checks_request(number, &branch, &checks), cx));
      },
      window,
      cx,
    );
  }

  /// Says `said` with a button that merges the pull request, since the notification covers the one in the title band.
  fn offer_merge(
    &mut self,
    chat: &Entity<Chat>,
    kind: gpui_kit::component::notification::NotificationType,
    said: String,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let about = Some(chat.read(cx).conversation.id.clone());
    let chat = chat.downgrade();
    self.offer_in(
      about,
      move || Notification::new().message(said.clone()).with_type(kind),
      tr("commonMergePullRequest"),
      move |workspace, window, cx| {
        // The notification stays, so the request may be merged or gone by now. Approving then would push new work instead.
        let open = |chat: &Entity<Chat>| {
          let conversation = &chat.read(cx).conversation;
          conversation.open_branch().is_some() && conversation.board_status() == ws_conversation::Status::PullRequest
        };
        if let Some(chat) = chat.upgrade().filter(open) {
          workspace.approve(chat, window, cx);
        }
      },
      window,
      cx,
    );
  }

  /// A warning that stays until it is closed or its one button, which runs `action`, is pressed. One `about` a conversation is
  /// shown with that conversation only.
  pub(super) fn offer(
    &mut self,
    about: Option<String>,
    said: String,
    label: &'static str,
    action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    self.offer_in(about, move || Notification::warning(said.clone()), label, action, window, cx);
  }

  /// The same for a `notification` of any kind.
  fn offer_in(
    &mut self,
    about: Option<String>,
    notification: impl Fn() -> Notification + 'static,
    label: &'static str,
    action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let (workspace, action) = (cx.entity().downgrade(), std::rc::Rc::new(action));
    // As content the button sits under the message instead of squeezing it.
    let build = move || {
      let (workspace, action) = (workspace.clone(), action.clone());
      notification().autohide(false).content(move |_, _, cx| {
        let (workspace, action) = (workspace.clone(), action.clone());
        h_flex()
          .pt_2()
          .child(Button::new("offered-action").label(label).small().primary().on_click(cx.listener(move |this, _, window, cx| {
            this.dismiss(window, cx);
            let _ = workspace.update(cx, |workspace, cx| action(workspace, window, cx));
          })))
          .into_any_element()
      })
    };
    match about {
      Some(chat) => self.tell_chat_with(&chat, build, window, cx),
      None => window.push_notification(build(), cx),
    }
  }

  /// Writes out the files that conflict with the base on `origin` and asks the conversation's assistant to combine them.
  pub(super) fn fix_conflicts(&mut self, chat: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    if !self.can_change_branch(&chat, window, cx) {
      return;
    }
    let conversation = &chat.read(cx).conversation;
    let Some(branch) = conversation.open_branch().cloned() else { return };
    let (id, folder) = (conversation.id.clone(), conversation.folder.clone());
    let accounts = self.settings.read(cx).accounts.clone();
    self.tell_chat(
      &id,
      gpui_kit::component::notification::NotificationType::Info,
      trf("pullRequestWorkReadingConflicts", &[&branch.name]),
      window,
      cx,
    );
    self.run_branch_job(
      id,
      move || {
        let credentials = credentials_for_repository(&accounts, &folder);
        ws_git::fetch(&folder, credentials.as_ref(), |_| {})?;
        let root = ws_git::repository_root(&folder)?;
        Ok(ws_git::prepare_resolution(&folder, &branch.name, &branch.base)?.map(|resolution| (resolution, root)))
      },
      move |this, prepared, window, cx| {
        let Some((resolution, root)) = prepared else {
          // The fetch showed that the conflict is gone; until that is read, merging would look for it again.
          this.check_bases(cx);
          let said = tr("pullRequestWorkNoConflict").to_string();
          this.offer_merge(&chat, gpui_kit::component::notification::NotificationType::Info, said, window, cx);
          return;
        };
        let message = request(&resolution, &root);
        chat.update(cx, |chat, cx| {
          chat.resolving = Some(Resolving::Branch(resolution));
          chat.send(message, cx);
        });
      },
      window,
      cx,
    );
  }

  /// Writes out the uncommitted changes that keep `base` from moving and asks the conversation's assistant to combine them.
  pub(super) fn resolve_base(&mut self, chat: Entity<Chat>, base: String, window: &mut Window, cx: &mut Context<Self>) {
    if !self.can_change_branch(&chat, window, cx) {
      return;
    }
    let conversation = &chat.read(cx).conversation;
    let (id, folder) = (conversation.id.clone(), conversation.folder.clone());
    self.run_branch_job(
      id,
      move || {
        let root = ws_git::repository_root(&folder)?;
        Ok((ws_git::prepare_base_resolution(&folder, &base)?, root, folder, base))
      },
      move |this, (prepared, root, folder, base), window, cx| {
        // Without a conflict left the move goes through, or says what else is in the way.
        let Some(resolution) = prepared else {
          this.catch_up(folder, base, false, window, cx);
          return;
        };
        let message = base_request(&resolution, &root);
        chat.update(cx, |chat, cx| {
          chat.resolving = Some(Resolving::Base(resolution));
          chat.send(message, cx);
        });
      },
      window,
      cx,
    );
  }

  /// Moves the base forward with the combined files.
  fn finish_base_update(&mut self, chat: Entity<Chat>, resolution: ws_git::BaseResolution, window: &mut Window, cx: &mut Context<Self>) {
    let folder = chat.read(cx).conversation.folder.clone();
    let (place, retry, base) = (folder.clone(), folder.clone(), resolution.base.clone());
    // In line with the tools of the folder, as every move of its files.
    self.move_in_folder(
      folder,
      move || resolution.publish(&place),
      move |this, result, window, cx| {
        match result {
          Ok(moved) if moved.kept.is_empty() => this.tell_chat(
            &chat.read(cx).conversation.id.clone(),
            gpui_kit::component::notification::NotificationType::Success,
            trf("pullRequestWorkUpdated", &[&base]),
            window,
            cx,
          ),
          Ok(moved) => {
            let said = trf("pullRequestWorkFilesChanged", &[&(listed(&moved.kept))]);
            this.offer_update(retry.clone(), base, said, true, window, cx);
          }
          Err(error) => this.offer_update(retry.clone(), base, error, true, window, cx),
        }
        this.refresh_job_status(&retry, cx);
        this.check_bases(cx);
      },
      window,
      cx,
    );
  }

  /// Commits the combined files to the branch and pushes it, after which the pull request can be merged.
  pub(super) fn finish_fix(&mut self, chat: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    let conversation = &chat.read(cx).conversation;
    // A waiting message started another turn, whose end comes here again.
    if conversation.working || !conversation.waiting.is_empty() || self.branch_jobs.contains_key(&conversation.id) {
      return;
    }
    let (id, folder, project) = (conversation.id.clone(), conversation.folder.clone(), conversation.project.clone());
    let resolution = match chat.update(cx, |chat, _| chat.resolving.take()) {
      Some(Resolving::Branch(resolution)) => resolution,
      Some(Resolving::Base(resolution)) => return self.finish_base_update(chat, resolution, window, cx),
      None => return,
    };
    let accounts = self.settings.read(cx).accounts.clone();
    let branch = resolution.branch.clone();
    let done = branch.clone();
    chat.update(cx, |chat, cx| chat.set_pushing(true, cx));
    self.run_branch_job(
      id,
      move || {
        // What is wrong with the files is offered for another try; a failed push is an ordinary failure.
        let warning = match resolution.publish(&folder) {
          Ok(warning) => warning,
          Err(error) => return Ok(Err(error)),
        };
        let credentials = credentials_for_repository(&accounts, &folder);
        ws_git::publish_branch(&folder, &branch, credentials.as_ref(), |_| {}).settled(&folder, credentials.as_ref())?;
        Ok(Ok(warning))
      },
      move |this, result, window, cx| {
        match result {
          Ok(warning) => {
            chat.update(cx, |chat, cx| chat.mark_pushed(cx));
            if let Some(warning) = warning {
              this.tell_chat(&chat.read(cx).conversation.id.clone(), gpui_kit::component::notification::NotificationType::Error, warning, window, cx);
            }
            // Merging by itself goes on with the fixed branch; otherwise the user approves the merge again.
            let open = chat.read(cx).conversation.open_branch().cloned().and_then(|branch| Some((branch.pull_request?, branch)));
            match open.filter(|_| this.merges_by_itself(cx)) {
              Some((number, target)) => this.merge_request(chat, target, number, window, cx),
              None => {
                // The pushed branch no longer conflicts, which the button of the notification has to know.
                this.check_bases(cx);
                let said = trf("pullRequestWorkFixedConflicts", &[&done]);
                this.offer_merge(&chat, gpui_kit::component::notification::NotificationType::Success, said, window, cx);
              }
            }
          }
          Err(error) => this.offer_fix(chat, error, window, cx),
        }
        this.refresh_job_status(&project, cx);
      },
      window,
      cx,
    );
  }
}
