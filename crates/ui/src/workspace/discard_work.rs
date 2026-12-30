//! Taking back the work of a conversation: a dialog lists what goes, and on confirmation its changes leave the folder and its branch is
//! deleted. What is on the remote is only touched when the user ticks it. The Git side is `ws_git::discard_work`.

use super::work_branches::{repository_of, settled};
use super::*;
use crate::strings::{tr, trf, trn};
use crate::{chat::Chat, connections::credentials_for_repository};
use gpui_kit::component::dialog::DialogFooter;
use std::sync::{Arc, Mutex};
use ws_git::{DiscardPlan, Discarded, ThreadWork};

// The same discard asked for by a paired phone.
mod remote;

/// Asked with the work as it is read right before it is discarded; a refusal changes nothing.
type Verify = Box<dyn FnOnce(&Prepared) -> Result<(), String> + Send>;

/// Whether a conversation has work that could be discarded, or that the dialog has something to say about.
pub(super) fn has_work(chat: &Chat) -> bool {
  let conversation = &chat.conversation;
  conversation.unmerged() || !conversation.loose_files().is_empty() || !chat.turn_parts.pending().is_empty() || conversation.branch.is_some()
}

/// What is read on the interface thread before the folder is looked at.
struct Inputs {
  folder: PathBuf,
  /// What is known without looking at the folder; the branch and the unclear files are completed in the background.
  work: ThreadWork,
  /// Its branch that still waits, with whether its commits are on the remote and its pull request.
  open: Option<ws_conversation::WorkBranch>,
  /// The branch made for a name the user chose, which no work may have reached.
  reserved: Option<String>,
  /// Its branch was merged, so what is in the base stays.
  merged: bool,
  /// Its files (absolute) with changes that are not on a branch, known in full or not.
  loose: Vec<PathBuf>,
  unclear: Vec<PathBuf>,
}

/// The inputs with the folder looked at: what to discard and what to tell about it.
struct Prepared {
  folder: PathBuf,
  work: ThreadWork,
  merged: bool,
  /// The branch is on `origin` too, under this name.
  pushed: Option<String>,
  request: Option<u64>,
}

impl Inputs {
  /// Completes the work with what only the repository can say. Reads the folder, so call it off the interface thread.
  fn prepare(self) -> Result<Prepared, String> {
    let Self { folder, mut work, open, reserved, mut merged, loose, unclear } = self;
    let root = settled(&ws_git::repository_root(&folder)?);
    let relative = |file: &PathBuf| settled(file).strip_prefix(&root).ok().map(Path::to_owned);
    // A loose file no part speaks of was changed in ways nobody kept track of.
    let known: std::collections::HashSet<&Path> = work.parts.iter().map(|part| part.file.as_path()).collect();
    let unknown = loose.iter().filter_map(relative).filter(|file| !known.contains(file.as_path()));
    let mut files: Vec<PathBuf> = unknown.chain(unclear.iter().filter_map(relative)).collect();
    files.sort();
    files.dedup();
    work.unclear = files;
    let (mut pushed, mut request) = (None, None);
    if let Some(open) = open {
      // Merged on the remote without the app having heard of it: what is in the base is not rewritten.
      if open.pushed && ws_git::merged_on_remote(&folder, &open.name, &open.base) {
        merged = true;
      } else {
        if open.pushed || open.pull_request.is_some() || ws_git::upstream_remote(&folder, &open.name).is_some() {
          pushed = Some(open.name.clone());
        }
        request = open.pull_request;
        work.branch = Some((open.name, open.base));
      }
    } else if let Some(name) = reserved.filter(|name| ws_git::is_empty_branch(&folder, name)) {
      work.branch = ws_git::checked_out_branch(&folder).map(|current| (name, current));
    }
    Ok(Prepared { folder, work, merged, pushed, request })
  }
}

/// The dialog's content: what goes, what stays, and the boxes for what is on the remote.
struct DiscardChoice {
  plan: DiscardPlan,
  merged: bool,
  pushed: Option<String>,
  request: Option<u64>,
  delete_remote: bool,
  close_request: bool,
}

impl DiscardChoice {
  /// Whether there is anything the button would do.
  fn has_effect(&self) -> bool {
    let plan = &self.plan;
    !plan.files.is_empty() || plan.deleted_branch.is_some() || plan.rewound_branch.is_some() || self.pushed.is_some() || self.request.is_some()
  }
}

/// A heading with the lines under it, or nothing without any.
fn section(title: String, lines: &[String]) -> Option<impl IntoElement> {
  (!lines.is_empty()).then(|| {
    v_flex().gap_0p5().child(div().font_weight(FontWeight::SEMIBOLD).child(title)).children(lines.iter().map(|line| div().pl_2().child(line.clone())))
  })
}

impl Render for DiscardChoice {
  /// The files, the commits and the branch, then what cannot be taken back by itself.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let warning = cx.theme().warning;
    let shown = |files: &[PathBuf]| files.iter().map(|file| file.display().to_string()).collect::<Vec<_>>();
    let plan = &self.plan;
    let mut notes = Vec::new();
    if self.merged {
      notes.push(tr("discardWorkWorkMerged").to_string());
    }
    notes.extend(plan.staying.clone());
    if let Some(branch) = &self.pushed {
      notes.push(trf("discardWorkBranchPushed", &[&branch]));
    }
    if !self.has_effect() {
      notes.push(tr("discardWorkNothingCan").to_string());
    }
    let delete_remote = self.pushed.clone().map(|branch| {
      Checkbox::new("discard-delete-remote").label(trf("discardWorkAlsoDelete", &[&branch])).checked(self.delete_remote).on_click(cx.listener(
        |this, checked: &bool, _, cx| {
          this.delete_remote = *checked;
          cx.notify();
        },
      ))
    });
    let close_request = self.request.map(|number| {
      Checkbox::new("discard-close-request").label(trf("discardWorkAlsoClose", &[&number])).checked(self.close_request).on_click(cx.listener(
        |this, checked: &bool, _, cx| {
          this.close_request = *checked;
          cx.notify();
        },
      ))
    });
    v_flex()
      .id("discard-plan")
      .max_h_80()
      .overflow_y_scrollbar()
      .gap_2()
      .children(section(tr("discardWorkChangesRemoved").into(), &shown(&plan.files)))
      .children(section(tr("discardWorkLeftSince").into(), &shown(&plan.kept)))
      .children(section(trf("discardWorkDeleted", &[&(trn(plan.commits.len(), "commonCommit", "commonCommits"))]), &plan.commits))
      .children(plan.deleted_branch.as_ref().map(|branch| div().child(trf("discardWorkBranchBranch", &[&branch]))))
      .children(plan.rewound_branch.as_ref().map(|branch| div().child(trf("discardWorkBranchBranchGoes", &[&branch]))))
      .children(notes.into_iter().map(|note| div().text_color(warning).child(note)))
      .children(delete_remote)
      .children(close_request)
  }
}

/// What the transcript and the notification say after a discard.
fn report(discarded: &Discarded) -> String {
  let done = &discarded.done;
  let mut text = trf("discardWorkWorkThread", &[&(trn(done.files.len(), "commonFile2", "commonFiles"))]);
  if let Some(branch) = &done.deleted_branch {
    text.push_str(&trf("discardWorkBranchBranchDeleted", &[&branch]));
  }
  if let Some(branch) = &done.rewound_branch {
    text.push_str(&trf("discardWorkBranchBranchTaken", &[&branch]));
  }
  text.push('.');
  if !done.kept.is_empty() {
    text.push_str(&trf("discardWorkLeft", &[&(done.kept.iter().map(|file| file.display().to_string()).collect::<Vec<_>>().join(", "))]));
  }
  text.extend(done.staying.iter().map(|staying| trf("discardWorkStaying", &[&staying])));
  if let Some(restore) = &discarded.restore {
    text.push_str(&trf("discardWorkRestoreRemoved", &[&restore]));
  }
  text
}

// Asking about a discard and carrying it out.
impl Workspace {
  /// Gathers what is known about the work of a conversation.
  fn discard_inputs(&self, chat: &Entity<Chat>, cx: &App) -> Inputs {
    let shown = chat.read(cx);
    let conversation = &shown.conversation;
    let mut work = ThreadWork { parts: shown.turn_parts.pending(), ..ThreadWork::default() };
    // What others changed in the same folder has to survive.
    for other in self.chats.iter().filter(|other| *other != chat) {
      let other = other.read(cx);
      if other.conversation.folder != conversation.folder {
        continue;
      }
      work.others.extend(other.turn_parts.pending());
      work.other_branches.extend(other.conversation.open_branch().map(|branch| (branch.name.clone(), branch.base.clone())));
    }
    let open = conversation.open_branch().cloned();
    work.adopted = conversation.adopted_at.clone();
    let made = conversation.branch_named && conversation.branch.is_none() && conversation.adopted_at.is_none();
    let reserved = conversation.branch_name.clone().filter(|_| made);
    Inputs {
      folder: conversation.folder.clone(),
      work,
      open,
      reserved,
      merged: conversation.branch.as_ref().is_some_and(|branch| branch.merged),
      loose: conversation.loose_files(),
      unclear: shown.unclear.clone(),
    }
  }

  /// Reads what discarding the work of a conversation would do, and asks about it.
  pub(super) fn ask_discard(&mut self, chat: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    if !self.can_change_branch(&chat, window, cx) {
      return;
    }
    let inputs = self.discard_inputs(&chat, cx);
    let id = chat.read(cx).conversation.id.clone();
    self.run_branch_job(
      id,
      move || {
        let prepared = inputs.prepare()?;
        let plan = ws_git::plan_discard(&prepared.folder, &prepared.work)?;
        Ok((plan, prepared.merged, prepared.pushed, prepared.request))
      },
      move |this, (plan, merged, pushed, request), window, cx| {
        let choice = cx.new(|_| DiscardChoice { plan, merged, pushed, request, delete_remote: false, close_request: false });
        this.confirm_discard(chat, choice, window, cx);
      },
      window,
      cx,
    );
  }

  /// The dialog before a discard. Cancel is the button Enter presses; the destructive one names what it does.
  fn confirm_discard(&mut self, chat: Entity<Chat>, choice: Entity<DiscardChoice>, window: &mut Window, cx: &mut Context<Self>) {
    let workspace = cx.entity();
    window.open_dialog(cx, move |dialog, _, cx| {
      let (workspace, chat, chosen) = (workspace.clone(), chat.clone(), choice.clone());
      let effect = choice.read(cx).has_effect();
      let discard = effect.then(|| {
        Button::new("discard-confirm").label(tr("discardWorkDiscardWork")).danger().on_click(move |_, window, cx| {
          window.close_dialog(cx);
          let (remote, request) = {
            let choice = chosen.read(cx);
            (choice.pushed.clone().filter(|_| choice.delete_remote), choice.request.filter(|_| choice.close_request))
          };
          workspace.update(cx, |this, cx| this.discard(chat.clone(), remote, request, None, window, cx));
        })
      });
      let cancel = Button::new("discard-cancel").label(if effect { tr("commonCancel") } else { tr("commonClose") }).primary();
      dialog
        .text_size(crate::theme::FONT_SIZE)
        .centered_modal()
        .title(tr("discardWorkDiscardWorkThread"))
        .p_5()
        .child(choice.clone())
        .footer(DialogFooter::new().child(cancel.on_click(|_, window, cx| window.close_dialog(cx))).children(discard))
    });
  }

  /// Discards the work, as it stands now, and then what was ticked on the remote. With `verify` it was asked for by a phone:
  /// only the reviewed work is discarded, and the remote is left alone unless everything in the folder went.
  fn discard(
    &mut self,
    chat: Entity<Chat>,
    remote: Option<String>,
    request: Option<u64>,
    verify: Option<Verify>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if !self.can_change_branch(&chat, window, cx) {
      return;
    }
    // Read again: a turn or another thread may have changed files since the dialog was opened.
    let inputs = self.discard_inputs(&chat, cx);
    let conversation = &chat.read(cx).conversation;
    let (id, folder, project) = (conversation.id.clone(), conversation.folder.clone(), conversation.project.clone());
    // Other jobs of this conversation wait until the files are moved.
    self.branch_jobs.insert(id.clone(), Task::ready(()));
    let result: Arc<Mutex<Option<Discarded>>> = Arc::default();
    let (slot, name) = (result.clone(), id.clone());
    let reviewed = verify.is_some();
    self.move_in_folder(
      folder.clone(),
      move || {
        let prepared = inputs.prepare()?;
        verify.map_or(Ok(()), |verify| verify(&prepared))?;
        let discarded = ws_git::discard_work(&prepared.folder, &prepared.work, &name)?;
        let moved = ws_git::MovedWork { files: discarded.done.files.clone(), kept: discarded.done.kept.clone() };
        *slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(discarded);
        Ok(moved)
      },
      move |this, moved, window, cx| {
        this.branch_jobs.remove(&id);
        let discarded = result.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
        let complete = discarded.as_ref().is_some_and(|discarded| discarded.failure.is_none());
        match (moved, discarded) {
          (Ok(_), Some(discarded)) => this.finish_discard(&chat, discarded, window, cx),
          (Err(error), _) => {
            // Kept for a paired phone, which does not see the notifications of this computer.
            super::remote_tasks::note_branch_problem(&id, error.clone(), cx);
            this.tell_chat(&id, gpui_kit::component::notification::NotificationType::Error, error, window, cx)
          }
          (Ok(_), None) => {}
        }
        this.refresh_job_status(&project, cx);
        this.check_bases(cx);
        if (complete || !reviewed) && (remote.is_some() || request.is_some()) {
          this.discard_remote(id, folder, remote, request, window, cx);
        }
        cx.notify();
      },
      window,
      cx,
    );
  }

  /// Marks the conversation as discarded and says what was done, and what is left when something failed.
  fn finish_discard(&mut self, chat: &Entity<Chat>, discarded: Discarded, window: &mut Window, cx: &mut Context<Self>) {
    let said = report(&discarded);
    if let Some(failure) = &discarded.failure {
      // The thread keeps its work, so that the discard can be tried again.
      let said = trf("discardWorkNotEverything", &[&failure]);
      super::remote_tasks::note_branch_problem(&chat.read(cx).conversation.id.clone(), said.clone(), cx);
      // Only the record is wanted here; the notification itself is made when it is shown.
      let _ = crate::failure(said.clone());
      let about = chat.read(cx).conversation.id.clone();
      self.tell_chat_with(&about, move || Notification::error(said.clone()).autohide(false), window, cx);
      let root = ws_git::repository_root(&chat.read(cx).conversation.folder).unwrap_or_default();
      let gone: Vec<PathBuf> = discarded.done.files.iter().map(|file| root.join(file)).collect();
      let parts: Vec<ws_git::Part> =
        chat.read(cx).turn_parts.pending().into_iter().filter(|part| discarded.done.files.contains(&part.file)).collect();
      chat.update(cx, |chat, cx| chat.place(&gone, &parts, cx));
      return;
    }
    // A branch that was there before stays, but the thread lets go of it just as well.
    let deleted = discarded.done.deleted_branch.is_some() || discarded.done.rewound_branch.is_some();
    chat.update(cx, |chat, cx| chat.discard(said, deleted, cx));
    self.tell_chat(
      &chat.read(cx).conversation.id.clone(),
      gpui_kit::component::notification::NotificationType::Success,
      tr("discardWorkWorkThreadDiscarded"),
      window,
      cx,
    );
  }

  /// Closes the pull request and deletes the branch on `origin`, as the user chose.
  fn discard_remote(
    &mut self,
    id: String,
    folder: PathBuf,
    branch: Option<String>,
    request: Option<u64>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let accounts = self.settings.read(cx).accounts.clone();
    let about = id.clone();
    self.run_branch_job(
      id,
      move || {
        // The request is closed first: deleting the branch closes it on some services, which then refuse to close it again.
        if let Some(number) = request {
          let (connection, repository) = repository_of(&accounts, &folder)?;
          ws_hosting::close_pull_request(&connection, &repository, number).map_err(|error| trf("discardWorkPullRequest", &[&number, &error]))?;
        }
        if let Some(branch) = branch {
          let credentials = credentials_for_repository(&accounts, &folder);
          ws_git::delete_remote_branch(&folder, "origin", &branch, credentials.as_ref(), |_| {})
            .map_err(|error| trf("discardWorkBranchStill", &[&branch, &error]))?;
        }
        Ok(())
      },
      move |this, (), window, cx| {
        this.tell_chat(&about, gpui_kit::component::notification::NotificationType::Success, tr("discardWorkRemoteUpdated"), window, cx)
      },
      window,
      cx,
    );
  }
}
