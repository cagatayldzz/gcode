//! What happens around a pull request: its work leaves the folder, which goes on showing the base, comes back before the
//! conversation works again, and conflicts with the base are handed to the assistant to combine.

use super::*;
use crate::{chat::Chat, connections::credentials_for_repository};
use ws_conversation::WorkBranch;

/// The first few files by name, for a message.
fn listed(files: &[PathBuf]) -> String {
  let shown: Vec<String> = files.iter().take(3).map(|file| file.display().to_string()).collect();
  let further = files.len().saturating_sub(shown.len());
  if further > 0 {
    format!("{} and {further} more", shown.join(", "))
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

// Moving the work of an open pull request, and fixing its conflicts.
impl Workspace {
  /// Takes the work of a conversation whose pull request is open out of the folder, then merges the request `merge` names.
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
      &chat.clone(),
      move || ws_git::set_work_aside(&folder, &name, &base),
      move |this, result, window, cx| {
        this.branch_jobs.remove(&id);
        chat.update(cx, |chat, cx| chat.set_pushing(false, cx));
        match result {
          Ok(moved) => {
            if !moved.files.is_empty() {
              chat.update(cx, |chat, cx| chat.set_aside(true, cx));
            }
            if !moved.kept.is_empty() {
              let said = format!("Left in the folder, since other edits overlap: {}", listed(&moved.kept));
              window.push_notification(Notification::warning(said), cx);
            }
          }
          Err(error) => window.push_notification(crate::failure(format!("The work stays in the folder. {error}")), cx),
        }
        this.refresh_job_status(&project, cx);
        if let Some((target, number)) = merge {
          this.merge_request(chat, target, number, window, cx);
        }
        cx.notify();
      },
      window,
      cx,
    );
  }

  /// Brings the checked-out base up to the merge that just happened, so that the folder shows the merged work.
  pub(super) fn catch_up(&mut self, chat: &Entity<Chat>, base: String, window: &mut Window, cx: &mut Context<Self>) {
    let (chat, target) = (chat.clone(), base.clone());
    let conversation = &chat.read(cx).conversation;
    let (folder, project) = (conversation.folder.clone(), conversation.project.clone());
    // In line with the tools of the folder, so that no conversation is given the merged files as its own change.
    self.move_in_folder(
      &chat.clone(),
      move || ws_git::fast_forward(&folder, &target),
      move |this, result, window, cx| {
        match result {
          // Changes in the folder overlap the merge, so nothing moved: the user clears them and asks again.
          Ok(moved) if !moved.kept.is_empty() => {
            let said = format!("The work is merged, but `{base}` stays behind: uncommitted or staged changes overlap it in {}.", listed(&moved.kept));
            let chat = chat.downgrade();
            this.offer(
              said,
              "Try again",
              move |workspace, window, cx| {
                // The conversation may have been deleted while the notification stood there.
                if let Some(chat) = chat.upgrade() {
                  workspace.catch_up(&chat, base.clone(), window, cx);
                }
              },
              window,
              cx,
            );
          }
          Ok(_) => {}
          Err(error) => window.push_notification(crate::failure(format!("The work is merged, but the folder was not updated. {error}")), cx),
        }
        this.refresh_job_status(&project, cx);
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
      &chat.clone(),
      move || ws_git::bring_work_back(&folder, &name, &base),
      move |this, result, window, cx| {
        this.branch_jobs.remove(&id);
        this.returning_work.remove(&id);
        match result {
          Ok(moved) => {
            let mut message = message;
            if !moved.kept.is_empty() {
              let files = listed(&moved.kept);
              window.push_notification(Notification::warning(format!("{} could not be brought back into: {files}", branch.name)), cx);
              message = format!("{message}\n\n[These files lack the earlier changes of `{}`, since other edits overlap: {files}]", branch.name);
            }
            chat.update(cx, |chat, cx| {
              chat.set_aside(false, cx);
              chat.send(message, cx);
            });
          }
          Err(error) => {
            chat.update(cx, |chat, cx| chat.restore_to_box(&message, window, cx));
            window.push_notification(crate::failure(error), cx);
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
  pub(super) fn offer_fix(&self, chat: Entity<Chat>, said: String, window: &mut Window, cx: &mut Context<Self>) {
    let chat = chat.downgrade();
    self.offer(
      said,
      "Fix",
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

  /// A warning that stays until it is closed or its one button, which runs `action`, is pressed.
  fn offer(
    &self,
    said: String,
    label: &'static str,
    action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let (workspace, action) = (cx.entity().downgrade(), std::rc::Rc::new(action));
    // As content the button sits under the message instead of squeezing it.
    let notification = Notification::warning(said).autohide(false).content(move |_, _, cx| {
      let (workspace, action) = (workspace.clone(), action.clone());
      h_flex()
        .pt_2()
        .child(Button::new("offered-action").label(label).small().primary().on_click(cx.listener(move |this, _, window, cx| {
          this.dismiss(window, cx);
          let _ = workspace.update(cx, |workspace, cx| action(workspace, window, cx));
        })))
        .into_any_element()
    });
    window.push_notification(notification, cx);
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
    window.push_notification(Notification::info(format!("Reading the conflicts of {}…", branch.name)), cx);
    self.run_branch_job(
      id,
      move || {
        let credentials = credentials_for_repository(&accounts, &folder);
        ws_git::fetch(&folder, credentials.as_ref(), |_| {})?;
        let root = ws_git::repository_root(&folder)?;
        Ok(ws_git::prepare_resolution(&folder, &branch.name, &branch.base)?.map(|resolution| (resolution, root)))
      },
      move |_, prepared, window, cx| {
        let Some((resolution, root)) = prepared else {
          window.push_notification(Notification::info("There is no conflict any more. Merge the pull request again."), cx);
          return;
        };
        let message = request(&resolution, &root);
        chat.update(cx, |chat, cx| {
          chat.resolving = Some(resolution);
          chat.send(message, cx);
        });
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
    let Some(resolution) = chat.update(cx, |chat, _| chat.resolving.take()) else { return };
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
        ws_git::push_branch(&folder, &branch, credentials.as_ref(), |_| {})?;
        Ok(Ok(warning))
      },
      move |this, result, window, cx| {
        match result {
          Ok(warning) => {
            chat.update(cx, |chat, cx| chat.mark_pushed(cx));
            if let Some(warning) = warning {
              window.push_notification(crate::failure(warning), cx);
            }
            // Merging by itself goes on with the fixed branch; otherwise the user approves the merge again.
            let open = chat.read(cx).conversation.open_branch().cloned().and_then(|branch| Some((branch.pull_request?, branch)));
            match open.filter(|_| this.merges_by_itself(cx)) {
              Some((number, target)) => this.merge_request(chat, target, number, window, cx),
              None => window.push_notification(Notification::success(format!("Fixed the conflicts of {done}. Merge the pull request again.")), cx),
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
