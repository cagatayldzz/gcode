//! Sending the work of a conversation without a pull request: to the branches the user picks or names, the base included, or to
//! the checked-out branch it was committed to.

use super::*;
use crate::strings::{tr, trf};
use crate::{chat::Chat, connections::credentials_for_repository};
use gpui_kit::component::{
  combobox::{Combobox, ComboboxState},
  dialog::DialogFooter,
  select::SearchableVec,
  IndexPath,
};

/// How pushing to several branches went.
struct Pushes {
  pushed: Vec<String>,
  /// The branches that did not get the work, with why; `None` for one held back because of another.
  failed: Vec<(String, Option<String>)>,
  /// Set when the base got the work: what its branch on `origin` is at since.
  delivered: Option<Option<String>>,
}

/// The choice of where the work goes: any number of the known branches, and optionally one that does not exist yet.
struct PushTargets {
  branches: Entity<ComboboxState<SearchableVec<SharedString>>>,
  new_branch: Entity<InputState>,
}

impl PushTargets {
  /// Lists `names` with `base` ticked, as it is where the work most often goes.
  fn new(names: Vec<SharedString>, base: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let ticked = names.iter().position(|name| name.as_ref() == base).map(IndexPath::new).into_iter().collect();
    let branches = cx.new(|cx| ComboboxState::new(SearchableVec::new(names), ticked, window, cx).multiple(true).searchable(true));
    let new_branch = cx.new(|cx| InputState::new(window, cx).placeholder(tr("pushWorkNewBranch")));
    Self { branches, new_branch }
  }

  /// The chosen branches, each once. The base comes last: once the work is in it, there is nothing left to send elsewhere.
  fn targets(&self, base: &str, cx: &App) -> Vec<String> {
    let mut targets: Vec<String> = self.branches.read(cx).selected_values().iter().map(ToString::to_string).collect();
    let typed = self.new_branch.read(cx).value().trim().to_string();
    if !typed.is_empty() && !targets.contains(&typed) {
      targets.push(typed);
    }
    targets.sort_by_key(|target| target == base);
    targets
  }
}

/// The list of branches over the field for a new one.
impl Render for PushTargets {
  /// Draws both fields; what they hold is read when the dialog goes on.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    v_flex()
      .gap_2()
      .child(Combobox::new(&self.branches).placeholder(tr("pushWorkChoose")).search_placeholder(tr("commonBranchName")).w_full())
      .child(crate::components::soft_input(&self.new_branch, cx))
  }
}

impl Workspace {
  /// Reads the branches and asks which of them get the work.
  pub(super) fn ask_push_target(&mut self, chat: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    if !self.can_change_branch(&chat, window, cx) {
      return;
    }
    let conversation = &chat.read(cx).conversation;
    let Some(branch) = conversation.open_branch().cloned() else { return };
    let (id, folder) = (conversation.id.clone(), conversation.folder.clone());
    self.run_branch_job(
      id,
      move || ws_git::branch_entries(&folder),
      move |this, entries, window, cx| {
        // The work's own branch is not a target, and one that only another remote has would be made anew on `origin`.
        let mut names: Vec<SharedString> = entries
          .into_iter()
          .filter(|entry| entry.name != branch.name && entry.remote.as_deref().is_none_or(|remote| remote == "origin"))
          .map(|entry| entry.name.into())
          .collect();
        names.sort_by_key(|name| name.as_ref() != branch.base);
        this.choose_push_targets(chat, names, branch.base, window, cx);
      },
      window,
      cx,
    );
  }

  /// The dialog with the branches to tick. Nothing is sent from here; going on asks once more.
  fn choose_push_targets(&mut self, chat: Entity<Chat>, names: Vec<SharedString>, base: String, window: &mut Window, cx: &mut Context<Self>) {
    let form = cx.new(|cx| PushTargets::new(names, &base, window, cx));
    let workspace = cx.entity();
    window.open_dialog(cx, move |dialog, _, _| {
      let (workspace, chat, chosen, base) = (workspace.clone(), chat.clone(), form.clone(), base.clone());
      let next = Button::new("push-targets-next").primary().label(tr("commonContinue")).on_click(move |_, window, cx| {
        let targets = chosen.read(cx).targets(&base, cx);
        if targets.is_empty() {
          window.push_notification(Notification::info(tr("pushWorkChoose")), cx);
          return;
        }
        window.close_dialog(cx);
        workspace.update(cx, |this, cx| this.confirm_push(chat.clone(), targets, window, cx));
      });
      let cancel = Button::new("push-targets-cancel").outline().label(tr("commonCancel"));
      dialog
        .centered_modal()
        .title(tr("pushWorkTitle"))
        .p_5()
        .child(form.clone())
        .footer(DialogFooter::new().child(cancel.on_click(|_, window, cx| window.close_dialog(cx))).child(next))
    });
  }

  /// Names every branch about to get the work, and pushes only on the button that says so.
  fn confirm_push(&mut self, chat: Entity<Chat>, targets: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
    let workspace = cx.entity();
    window.open_dialog(cx, move |dialog, _, _| {
      let (workspace, chat, chosen) = (workspace.clone(), chat.clone(), targets.clone());
      let push = Button::new("push-confirm").primary().label(tr("pushWorkPush")).on_click(move |_, window, cx| {
        window.close_dialog(cx);
        workspace.update(cx, |this, cx| {
          if let Err(error) = this.push_to(&chat, chosen.clone(), window, cx) {
            window.push_notification(crate::failure(error), cx);
          }
        });
      });
      let cancel = Button::new("push-confirm-cancel").outline().label(tr("commonCancel"));
      dialog
        .text_size(FONT_SIZE)
        .centered_modal()
        .title(tr("pushWorkConfirm"))
        .p_5()
        .child(v_flex().gap_1().children(targets.iter().map(|target| Label::new(SharedString::from(target)))))
        .footer(DialogFooter::new().child(cancel.on_click(|_, window, cx| window.close_dialog(cx))).child(push))
    });
  }

  /// Pushes what is committed to each of `targets`, in order. Work that reached its base is done, and the base here is brought up to it.
  fn push_to(&mut self, chat: &Entity<Chat>, targets: Vec<String>, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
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
    let chat = chat.clone();
    chat.update(cx, |chat, cx| chat.set_pushing(true, cx));
    let (place, name, base) = (folder.clone(), branch.name.clone(), branch.base.clone());
    let key = id.clone();
    self.run_branch_job(
      id,
      move || {
        let credentials = credentials_for_repository(&accounts, &place);
        let (mut pushed, mut failed) = (Vec::new(), Vec::new());
        // What the base's branch is at once it holds the work.
        let mut delivered = None;
        for target in targets {
          // With the work in its base the thread is done, so a branch that failed could not be tried again.
          if target == base && !failed.is_empty() {
            failed.push((target, None));
            continue;
          }
          match ws_git::push_work(&place, &name, &base, &target, credentials.as_ref()) {
            Ok(()) => {
              if target == base {
                delivered = Some(ws_git::remote_branch_tip(&place, &target));
              }
              pushed.push(target);
            }
            Err(error) => failed.push((target, Some(error))),
          }
        }
        Ok(Pushes { pushed, failed, delivered })
      },
      move |this, Pushes { pushed, failed, delivered }, window, cx| {
        if !pushed.is_empty() {
          window.push_notification(Notification::success(trf("pushWorkPushed", &[&pushed.join(", ")])), cx);
        }
        for (target, error) in failed {
          match error {
            Some(error) => this.branch_job_failure(&key, trf("pushWorkFailed", &[&target, &error]), window, cx),
            None => window.push_notification(Notification::info(trf("pushWorkHeldBack", &[&target])), cx),
          }
        }
        if let Some(commit) = delivered {
          chat.update(cx, |chat, cx| {
            chat.note_delivered(commit);
            chat.settle(cx);
          });
          this.catch_up(folder, branch.base, true, window, cx);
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
