//! Work of one or several threads put onto one branch, and the threads joined into one. The Git side (`ws_git::prepare_combination`)
//! computes everything before anything changes; conflicting files are written out and resolved, by the user or with the assistant,
//! and only then does the branch move, the old branches go and the threads become one.

use super::work_branches::settled;
use super::*;
use crate::strings::{tr, trf};
use crate::{chat::Chat, connections::credentials_for_repository, mentions::readable_title};
use gpui_kit::component::dialog::DialogFooter;
use ws_conversation::{Conversation, WorkBranch};
use ws_git::{Combination, Part, Source};

/// Which threads become one, and on which branch.
#[derive(Clone)]
pub(super) struct MoveRequest {
  /// The thread that remains.
  pub(super) keep: Entity<Chat>,
  /// The threads joined into it, which are archived.
  pub(super) others: Vec<Entity<Chat>>,
  /// The branch all the work goes to.
  pub(super) target: String,
  /// The branch it is merged into later.
  pub(super) base: String,
  /// Conflicts are handed to the assistant of the remaining thread at once, for the user to review.
  pub(super) ask_assistant: bool,
  /// The words of the button that agrees.
  pub(super) action: &'static str,
}

impl MoveRequest {
  /// Every thread the move is about, the remaining one first.
  fn chats(&self) -> impl Iterator<Item = &Entity<Chat>> {
    std::iter::once(&self.keep).chain(&self.others)
  }
}

/// A move that was computed and waits: for the user's agreement, or for its conflicts to be resolved.
#[derive(Clone)]
pub(super) struct PendingMove {
  request: MoveRequest,
  combination: Combination,
  folder: PathBuf,
  /// The top folder of the repository.
  root: PathBuf,
  /// The changes of each thread that go along.
  moved: Vec<(Entity<Chat>, Vec<Part>)>,
  /// Branches made for a chosen name that no work reached, which go with the move.
  empty_branches: Vec<String>,
  /// The commit the target was at, when it was there and no thread worked on it.
  adopted_at: Option<String>,
}

impl PendingMove {
  /// Whether the thread is part of this move.
  pub(super) fn involves(&self, chat: &Entity<Chat>) -> bool {
    self.request.chats().any(|other| other == chat)
  }
}

/// What publishing a move left to tell.
struct Published {
  warning: Option<String>,
  /// The target has commits its base lacks.
  ahead: bool,
  /// `origin` has the branch at the same commit.
  pushed: bool,
}

/// The dialog's content before a move: what goes where, and what it leaves.
struct MovePlanView {
  sections: Vec<(String, Vec<String>)>,
}

impl Render for MovePlanView {
  /// Each heading with its lines.
  fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
    v_flex().id("move-plan").max_h_80().overflow_y_scrollbar().gap_2().children(self.sections.iter().filter(|(_, lines)| !lines.is_empty()).map(
      |(title, lines)| {
        v_flex()
          .gap_0p5()
          .child(div().font_weight(FontWeight::SEMIBOLD).child(title.clone()))
          .children(lines.iter().map(|line| div().pl_2().child(line.clone())))
      },
    ))
  }
}

/// The title a thread is named by in the dialogs and messages.
pub(super) fn thread_title(conversation: &Conversation) -> String {
  let title = readable_title(&conversation.title);
  if title.is_empty() {
    tr("combineThreadsUntitledThread").to_string()
  } else {
    title
  }
}

/// The files of a list, for a dialog.
fn shown(files: &[PathBuf]) -> Vec<String> {
  files.iter().map(|file| file.display().to_string()).collect()
}

/// What the assistant is asked to do with the conflicting files.
fn request_to_resolve(pending: &PendingMove) -> String {
  let folder = pending.root.join(&pending.combination.folder);
  let list = |files: &[PathBuf]| files.iter().map(|file| format!("- {}", folder.join(file).display())).collect::<Vec<_>>().join("\n");
  let mut text = format!("Work that is moved onto `{}` conflicts with what is there. Resolve the conflicts.", pending.combination.target);
  if !pending.combination.conflicts.is_empty() {
    text.push_str(&format!(
      "\n\nThese copies hold conflict markers. Edit them so that the changes of all sides survive, and remove every marker:\n{}",
      list(&pending.combination.conflicts)
    ));
  }
  if !pending.combination.kept.is_empty() {
    text
      .push_str(&format!("\n\nOne side removed these files and another changed them. Check the kept version:\n{}", list(&pending.combination.kept)));
  }
  text.push_str("\n\nEdit only these copies, not the files of the project, and run no Git command. The user reviews the result and finishes.");
  text
}

// Preparing, asking about, and carrying out a move.
impl Workspace {
  /// Says why the threads of a move cannot be touched now, when one of them is busy.
  pub(super) fn busy_thread(&self, chats: &[&Entity<Chat>], cx: &App) -> Option<String> {
    chats.iter().find_map(|chat| {
      let conversation = &chat.read(cx).conversation;
      (conversation.working || !conversation.waiting.is_empty() || self.branch_jobs.contains_key(&conversation.id))
        .then(|| trf("combineThreadsStillWorking", &[&thread_title(conversation)]))
    })
  }

  /// Offers to move the work of a thread onto a branch that is there already, joining the thread that works on it, if any.
  pub(super) fn ask_move(&mut self, chat: Entity<Chat>, target: String, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
    let conversation = &chat.read(cx).conversation;
    let (folder, project) = (conversation.folder.clone(), conversation.project.clone());
    let mut there: Vec<Entity<Chat>> = self
      .chats
      .iter()
      .filter(|other| **other != chat)
      .filter(|other| {
        let other = &other.read(cx).conversation;
        !other.archived && other.project == project && other.own_branch() == Some(target.as_str())
      })
      .cloned()
      .collect();
    let checked_out = ws_git::checked_out_branch(&folder);
    let open_base = std::iter::once(&chat).chain(&there).find_map(|chat| chat.read(cx).conversation.open_branch().map(|branch| branch.base.clone()));
    let base = open_base.or_else(|| checked_out.clone()).ok_or(tr("commonOpenGit"))?;
    if target == base || checked_out.as_deref() == Some(target.as_str()) {
      return Err(trf("combineThreadsTargetBranch", &[&target]));
    }
    // The thread that worked on the branch last is the one that stays.
    there.sort_by_key(|other| std::cmp::Reverse(other.read(cx).conversation.updated));
    let keep = if there.is_empty() { chat.clone() } else { there.remove(0) };
    let mut others = there;
    if keep != chat {
      others.push(chat.clone());
    }
    let request = MoveRequest { keep, others, target, base, ask_assistant: false, action: tr("combineThreadsMoveWork") };
    let involved: Vec<&Entity<Chat>> = request.chats().collect();
    if let Some(problem) = self.busy_thread(&involved, cx) {
      return Err(problem);
    }
    if self.combining.is_some() {
      return Err(tr("commonFinishOrCancel").into());
    }
    self.prepare_move(request, window, cx);
    Ok(())
  }

  /// Computes a move in the background, then asks about it. Nothing changes but what a fetch brings in.
  pub(super) fn prepare_move(&mut self, request: MoveRequest, window: &mut Window, cx: &mut Context<Self>) {
    let conversation = &request.keep.read(cx).conversation;
    let (id, folder) = (conversation.id.clone(), conversation.folder.clone());
    let target = request.target.clone();
    let (mut sources, mut moved, mut empty) = (Vec::new(), Vec::new(), Vec::new());
    for chat in request.chats() {
      let shown = chat.read(cx);
      let conversation = &shown.conversation;
      // Work that is on the target already stays as it is, committed or not.
      let open = conversation.open_branch();
      if open.map(|branch| branch.name.as_str()).or(conversation.own_branch()) == Some(target.as_str()) {
        continue;
      }
      let parts = shown.turn_parts.pending();
      let made = conversation.branch_named && conversation.branch.is_none() && conversation.adopted_at.is_none();
      empty.extend(conversation.branch_name.clone().filter(|_| made));
      sources.push(Source {
        branch: open.map(|branch| (branch.name.clone(), branch.base.clone())),
        parts: parts.clone(),
        remove: conversation.adopted_at.is_none(),
      });
      moved.push((chat.clone(), parts));
    }
    // Whether a thread worked on the target already: then it was not "there before" for the remaining one.
    let taken = request.chats().any(|chat| chat.read(cx).conversation.own_branch() == Some(target.as_str()));
    let accounts = self.settings.read(cx).accounts.clone();
    window.push_notification(Notification::info(trf("combineThreadsReadingTarget", &[&target])), cx);
    self.run_branch_job(
      id,
      move || {
        // The branch on the remote may be ahead of what is here.
        if ws_git::remote_url(&folder).is_some() {
          let credentials = credentials_for_repository(&accounts, &folder);
          if let Err(error) = ws_git::fetch(&folder, credentials.as_ref(), |_| {}) {
            ws_activity::error("git", || format!("the branch was not fetched before the move: {error}"));
          }
        }
        let root = settled(&ws_git::repository_root(&folder)?);
        let existed = ws_git::branch_tip(&folder, &target);
        let combination = ws_git::prepare_combination(&folder, &target, &sources)?;
        let adopted_at = (!taken).then(|| existed.or_else(|| ws_git::remote_branch_tip(&folder, &target))).flatten();
        empty.retain(|name| name != &target && ws_git::is_empty_branch(&folder, name));
        Ok((combination, folder, root, empty, adopted_at))
      },
      move |this, (combination, folder, root, empty_branches, adopted_at), window, cx| {
        let pending = PendingMove { request, combination, folder, root, moved, empty_branches, adopted_at };
        this.confirm_move(pending, window, cx);
      },
      window,
      cx,
    );
  }

  /// The dialog before a move: the files, the threads, the branches and what is on the remote. Cancel is what Enter presses.
  fn confirm_move(&mut self, pending: PendingMove, window: &mut Window, cx: &mut Context<Self>) {
    let PendingMove { request, combination, empty_branches, .. } = &pending;
    let keep = thread_title(&request.keep.read(cx).conversation);
    let joined: Vec<String> =
      request.others.iter().map(|chat| trf("combineThreadsJoinsKeep", &[&(thread_title(&chat.read(cx).conversation)), &keep])).collect();
    let pushed: Vec<String> = request
      .chats()
      .filter_map(|chat| chat.read(cx).conversation.open_branch())
      .filter(|branch| branch.name != request.target && (branch.pushed || branch.pull_request.is_some()))
      .map(|branch| match branch.pull_request {
        Some(number) => trf("combineThreadsPullRequest", &[&branch.name, &number]),
        None => trf("combineThreadsStaysOrigin", &[&branch.name]),
      })
      .collect();
    let mut removed = combination.removed.clone();
    removed.extend(empty_branches.iter().cloned());
    let sections = vec![
      (trf("combineThreadsFilesGo", &[&request.target]), shown(&combination.files)),
      (tr("combineThreadsThreads").to_string(), joined),
      (tr("combineThreadsBranchesDeleted").to_string(), removed),
      (tr("combineThreadsRemote").to_string(), pushed),
      (tr("combineThreadsConflictsResolve").to_string(), shown(&combination.to_resolve())),
      (tr("combineThreadsLeftUncommitted").to_string(), shown(&combination.left)),
    ];
    let view = cx.new(|_| MovePlanView { sections });
    let title: SharedString = trf("combineThreadsMoveWork2", &[&request.target]).into();
    let action = request.action;
    let workspace = cx.entity();
    window.open_dialog(cx, move |dialog, _, _| {
      let (workspace, pending) = (workspace.clone(), pending.clone());
      let cancel = Button::new("move-cancel").label(tr("commonCancel")).primary().on_click(|_, window, cx| window.close_dialog(cx));
      let agree = Button::new("move-confirm").label(action).on_click(move |_, window, cx| {
        window.close_dialog(cx);
        workspace.update(cx, |this, cx| this.start_move(pending.clone(), window, cx));
      });
      dialog
        .text_size(crate::theme::FONT_SIZE)
        .centered_modal()
        .title(title.clone())
        .p_5()
        .child(view.clone())
        .footer(DialogFooter::new().child(cancel).child(agree))
    });
  }

  /// Finishes a move at once, or writes out its conflicts and waits for them.
  fn start_move(&mut self, pending: PendingMove, window: &mut Window, cx: &mut Context<Self>) {
    let involved: Vec<&Entity<Chat>> = pending.request.chats().collect();
    if let Some(problem) = self.busy_thread(&involved, cx) {
      window.push_notification(Notification::info(problem), cx);
      return;
    }
    if self.combining.is_some() {
      window.push_notification(Notification::info(tr("commonFinishOrCancel")), cx);
      return;
    }
    if pending.combination.to_resolve().is_empty() {
      self.publish_move(pending, window, cx);
      return;
    }
    if let Err(error) = pending.combination.write_conflicts(&pending.folder) {
      window.push_notification(crate::failure(error), cx);
      return;
    }
    let keep = pending.request.keep.clone();
    keep.update(cx, |chat, cx| chat.set_move_waits(true, cx));
    let ask = pending.request.ask_assistant;
    self.combining = Some(pending);
    self.show_chat(&keep, window, cx);
    if ask {
      self.resolve_with_assistant(window, cx);
    } else {
      self.review_move(window, cx);
    }
  }

  /// The files that wait to be resolved, each with a button that opens it, and what can be done with the move.
  pub(super) fn review_move(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(pending) = &self.combining else { return };
    let project = pending.request.keep.read(cx).conversation.project.clone();
    let folder = pending.root.join(&pending.combination.folder);
    let files = pending.combination.to_resolve();
    let workspace = cx.entity();
    window.open_dialog(cx, move |dialog, _, _| {
      let rows = files.iter().map(|file| {
        let (workspace, path, project) = (workspace.clone(), folder.join(file), project.clone());
        let open =
          Button::new(SharedString::from(format!("move-open-{}", file.display()))).small().label(tr("commonOpen")).on_click(move |_, window, cx| {
            window.close_dialog(cx);
            workspace.update(cx, |this, cx| {
              this.open_chat_project(project.clone(), window, cx);
              this.show_code(window, cx);
              this.open_file(path.clone(), window, cx);
            });
          });
        h_flex().gap_2().items_center().child(div().flex_1().min_w_0().child(file.display().to_string())).child(open)
      });
      let cancel = Button::new("move-abort").label(tr("combineThreadsCancelMove")).on_click({
        let workspace = workspace.clone();
        move |_, window, cx| {
          window.close_dialog(cx);
          workspace.update(cx, |this, cx| this.cancel_move(window, cx));
        }
      });
      let ask = Button::new("move-ask").label(tr("combineThreadsAskAssistant")).on_click({
        let workspace = workspace.clone();
        move |_, window, cx| {
          window.close_dialog(cx);
          workspace.update(cx, |this, cx| this.resolve_with_assistant(window, cx));
        }
      });
      let finish = Button::new("move-finish").label(tr("combineThreadsFinishMove")).on_click({
        let workspace = workspace.clone();
        move |_, window, cx| {
          window.close_dialog(cx);
          workspace.update(cx, |this, cx| this.finish_move(window, cx));
        }
      });
      let close = Button::new("move-close").label(tr("commonClose")).primary().on_click(|_, window, cx| window.close_dialog(cx));
      dialog
        .text_size(crate::theme::FONT_SIZE)
        .centered_modal()
        .title(tr("combineThreadsResolveConflicts"))
        .p_5()
        .child(
          v_flex()
            .gap_2()
            .child(tr("combineThreadsEditCopies"))
            .child(v_flex().id("move-conflicts").max_h_64().gap_1().children(rows).overflow_y_scrollbar()),
        )
        .footer(DialogFooter::new().child(close).child(cancel).child(ask).child(finish))
    });
  }

  /// Sends the remaining thread's assistant the request to combine the conflicting files.
  fn resolve_with_assistant(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(pending) = &self.combining else { return };
    let message = request_to_resolve(pending);
    let keep = pending.request.keep.clone();
    self.show_chat(&keep, window, cx);
    keep.update(cx, |chat, cx| chat.send(message, cx));
  }

  /// Publishes the move that waited, once its conflicts are resolved.
  pub(super) fn finish_move(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(pending) = self.combining.clone() else { return };
    let involved: Vec<&Entity<Chat>> = pending.request.chats().collect();
    if let Some(problem) = self.busy_thread(&involved, cx) {
      window.push_notification(Notification::info(problem), cx);
      return;
    }
    self.publish_move(pending, window, cx);
  }

  /// Gives up the move that waits. Branches, files and threads are as before it.
  pub(super) fn cancel_move(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(pending) = self.combining.take() else { return };
    if let Err(error) = pending.combination.cancel(&pending.folder) {
      window.push_notification(crate::failure(error), cx);
    }
    let folder = pending.root.join(&pending.combination.folder);
    pending.request.keep.update(cx, |chat, cx| {
      chat.set_move_waits(false, cx);
      chat.forget_files(&folder, cx);
    });
    cx.notify();
  }

  /// Commits the work to the target, deletes the old branches and then joins the threads.
  fn publish_move(&mut self, pending: PendingMove, window: &mut Window, cx: &mut Context<Self>) {
    let id = pending.request.keep.read(cx).conversation.id.clone();
    let (folder, combination) = (pending.folder.clone(), pending.combination.clone());
    let (base, empty) = (pending.request.base.clone(), pending.empty_branches.clone());
    let about = id.clone();
    // Commits that move bring their own message; only work without one needs a message written.
    let writer = combination.message.is_empty().then(|| {
      let project = pending.request.keep.read(cx).conversation.project.clone();
      (super::work_branches::MessageWriter::new(self.commit_generator(&project, cx)), super::commit_box::commit_key_store(cx))
    });
    self.run_branch_job(
      id,
      move || {
        // A refusal leaves everything as it was, so it is told and the move goes on waiting. A message that could not be written
        // is such a refusal: nothing is committed under a stand-in.
        let written = writer.map_or(Ok(String::new()), |(writer, store)| {
          let diff = ws_git::diff_files(&folder, &combination.files)?;
          writer.write(&store, &diff).map(|(summary, description)| format!("{summary}\n\n{description}").trim_end().to_owned())
        });
        let warning = match written.and_then(|written| combination.publish(&folder, &written)) {
          Ok(warning) => warning,
          Err(error) => return Ok(Err(error)),
        };
        for name in &empty {
          if let Err(error) = ws_git::delete_branch(&folder, name) {
            ws_activity::error("git", || format!("the empty branch {name} was kept: {error}"));
          }
        }
        let target = &combination.target;
        let ahead = ws_git::review_branch(&folder, target, &base).is_ok_and(|review| review.commits > 0);
        let pushed = ws_git::branch_tip(&folder, target) == ws_git::remote_branch_tip(&folder, target);
        Ok(Ok(Published { warning, ahead, pushed }))
      },
      move |this, published, window, cx| match published {
        Ok(published) => this.join_threads(pending, published, window, cx),
        Err(error) => this.tell_chat(&about, gpui_kit::component::notification::NotificationType::Error, error, window, cx),
      },
      window,
      cx,
    );
  }

  /// After the work is on the target: the changes leave their threads, the threads join the remaining one, and it works on the target.
  fn join_threads(&mut self, pending: PendingMove, published: Published, window: &mut Window, cx: &mut Context<Self>) {
    let PendingMove { request, combination, root, moved, adopted_at, .. } = pending;
    self.picked.clear();
    self.combining = None;
    let MoveRequest { keep, mut others, target, base, .. } = request;
    for (chat, parts) in &moved {
      let parts: Vec<Part> = parts.iter().filter(|part| !combination.left.contains(&part.file)).cloned().collect();
      let files: Vec<PathBuf> = parts.iter().map(|part| root.join(&part.file)).collect();
      chat.update(cx, |chat, cx| chat.place(&files, &parts, cx));
    }
    // Whether any of them left its work out of the folder, which is then brought back before the next turn.
    let aside = std::iter::once(&keep).chain(&others).any(|chat| chat.read(cx).conversation.open_branch().is_some_and(|branch| branch.aside));
    // The oldest first, so that the histories are joined in the order they began.
    others.sort_by_key(|chat| chat.read(cx).conversation.updated);
    for other in &others {
      let (parts, unclear) = (other.read(cx).turn_parts.pending(), other.read(cx).unclear.clone());
      keep.update(cx, |keep, cx| {
        other.update(cx, |other, _| {
          keep.conversation.absorb(&mut other.conversation);
          other.turn_parts = Default::default();
          other.unclear.clear();
        });
        keep.turn_parts.add(parts);
        keep.unclear.extend(unclear);
      });
      other.update(cx, |other, cx| {
        other.end_process();
        other.changed(cx);
      });
    }
    let folder = root.join(&combination.folder);
    keep.update(cx, |chat, cx| {
      chat.set_move_waits(false, cx);
      let conversation = &mut chat.conversation;
      let pushed = published.pushed;
      let request = conversation.open_branch().filter(|branch| branch.name == target && pushed).and_then(|branch| branch.pull_request);
      if conversation.own_branch() != Some(target.as_str()) {
        conversation.name_branch(&target);
        // What it had on its old branch is on the target now; a branch without commits of its own is only named.
        conversation.branch = None;
        conversation.adopted_at = adopted_at;
      }
      (conversation.branch_name, conversation.branch_named) = (Some(target.clone()), true);
      if published.ahead {
        conversation.branch = Some(WorkBranch { name: target.clone(), base, merged: false, pushed, pull_request: request, aside });
      }
      chat.stick_to_end();
      chat.forget_files(&folder, cx);
    });
    if self.shown_chat.as_ref().is_some_and(|shown| others.contains(shown)) {
      self.show_chat(&keep, window, cx);
    }
    let project = keep.read(cx).conversation.project.clone();
    self.refresh_job_status(&project, cx);
    if let Some(warning) = published.warning {
      self.tell_chat(&keep.read(cx).conversation.id.clone(), gpui_kit::component::notification::NotificationType::Error, warning, window, cx);
    }
    self.tell_chat(
      &keep.read(cx).conversation.id.clone(),
      gpui_kit::component::notification::NotificationType::Success,
      trf("combineThreadsWorkTarget", &[&target]),
      window,
      cx,
    );
    cx.notify();
  }
}
