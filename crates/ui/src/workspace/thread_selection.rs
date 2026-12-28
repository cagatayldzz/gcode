//! Several threads picked in the sessions list with ⌘ and ⇧ clicks, and what can be done with all of them at once: merging them into
//! one (the operation is in `combine_threads`), archiving and deleting.

use super::activity::Target;
use super::combine_threads::{thread_title, MoveRequest};
use super::*;
use crate::strings::{tr, trf};
use crate::{chat::Chat, ClearThreadSelection};
use gpui_kit::component::{dialog::DialogFooter, menu::PopupMenuItem};

/// The threads picked together.
pub(super) struct Picked {
  /// In the order they were picked.
  pub(super) chats: Vec<Entity<Chat>>,
  /// Where a range picked with ⇧ starts.
  anchor: Option<Entity<Chat>>,
  /// Takes the keyboard while threads are picked, so that Escape clears them.
  pub(super) focus: FocusHandle,
}

impl Picked {
  /// Nothing picked.
  pub(super) fn new(cx: &mut Context<Workspace>) -> Self {
    Self { chats: Vec::new(), anchor: None, focus: cx.focus_handle() }
  }

  /// Lets go of every picked thread.
  pub(super) fn clear(&mut self) {
    self.chats.clear();
  }
}

/// The dialog that asks which thread remains.
struct MergeChoice {
  /// Each thread with its title, branch and changed files.
  threads: Vec<(Entity<Chat>, String, String, Vec<String>)>,
  keep: Entity<Chat>,
}

impl Render for MergeChoice {
  /// A row for each thread, which a click makes the one that remains, with its branch and files under it.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let rows = self.threads.iter().map(|(chat, title, branch, files)| {
      let chosen = chat.clone();
      v_flex()
        .gap_0p5()
        .child(
          Checkbox::new(SharedString::from(format!("merge-keep-{}", chat.entity_id()))).label(title.clone()).checked(*chat == self.keep).on_click(
            cx.listener(move |this, _: &bool, _, cx| {
              this.keep = chosen.clone();
              cx.notify();
            }),
          ),
        )
        .child(div().pl_6().text_xs().text_color(muted).child(branch.clone()))
        .children(files.iter().map(|file| div().pl_6().text_xs().child(file.clone())))
    });
    v_flex().id("merge-threads").max_h_80().overflow_y_scrollbar().gap_2().children(rows.collect::<Vec<_>>())
  }
}

/// Why these threads cannot be merged, if they cannot.
fn merge_problem(chats: &[Entity<Chat>], cx: &App) -> Option<&'static str> {
  let first = &chats.first()?.read(cx).conversation;
  if chats.iter().any(|chat| chat.read(cx).conversation.project != first.project) {
    Some(tr("threadsDifferentRepositories"))
  } else if ws_git::repository_root(&first.folder).is_err() {
    Some(tr("threadsNoRepository"))
  } else {
    None
  }
}

/// The menu of several picked threads; `clicked` is the one the menu was opened on.
pub(super) fn selection_menu(
  menu: crate::menu::Menu,
  workspace: &Entity<Workspace>,
  clicked: Entity<Chat>,
  chats: Vec<Entity<Chat>>,
  cx: &App,
) -> crate::menu::Menu {
  let count = chats.len();
  let problem = merge_problem(&chats, cx);
  let archived = chats.iter().all(|chat| chat.read(cx).conversation.archived);
  let label = problem.map_or_else(|| tr("threadsMergeThreads").to_string(), |problem| trf("threadsMergeThreadsProblem", &[&problem]));
  let (merging, merged) = (workspace.clone(), chats.clone());
  let (archiving, set_aside) = (workspace.clone(), chats.clone());
  let (removing, removed) = (workspace.clone(), chats);
  menu
    .item(
      PopupMenuItem::new(label)
        .icon(Icon::empty().path("icons/git-merge.svg"))
        .disabled(problem.is_some())
        .on_click(move |_, window, cx| merging.update(cx, |this, cx| this.ask_merge(merged.clone(), clicked.clone(), window, cx))),
    )
    .separator()
    .item(
      PopupMenuItem::new(trf(
        "threadsCountConversations",
        &[&(if archived { tr("threadsUnarchive") } else { tr("threadSelectionArchive") }), &count],
      ))
      .icon(Icon::empty().path(if archived { "icons/archive-restore.svg" } else { "icons/archive.svg" }))
      .on_click(move |_, _, cx| archiving.update(cx, |this, cx| this.archive_picked(&set_aside, !archived, cx))),
    )
    .item(
      PopupMenuItem::new(trf("threadsDeleteCount", &[&count]))
        .icon(Icon::empty().path("icons/trash.svg"))
        .danger()
        .on_click(move |_, window, cx| removing.update(cx, |this, cx| this.confirm_remove_picked(removed.clone(), window, cx))),
    )
}

// Picking threads and acting on all of them.
impl Workspace {
  /// The picked threads when `chat` is one of them, else none.
  pub(super) fn picked_with(&self, chat: &Entity<Chat>) -> Vec<Entity<Chat>> {
    if self.picked.chats.contains(chat) {
      self.picked.chats.clone()
    } else {
      Vec::new()
    }
  }

  /// Takes a click on a thread's card. ⌘ adds or removes it and ⇧ picks the range from the last one; returns false for a plain
  /// click, which clears the selection and opens the thread.
  pub(super) fn pick_thread(&mut self, chat: &Entity<Chat>, modifiers: Modifiers, window: &mut Window, cx: &mut Context<Self>) -> bool {
    if modifiers.shift {
      let (now, zone) = (jiff::Timestamp::now(), jiff::tz::TimeZone::system());
      let listed: Vec<Entity<Chat>> = self
        .listed_sessions(cx)
        .into_iter()
        // A range covers the rows on screen, not those of a folded group.
        .filter(|session| !self.thread_group_folded(super::navigator_sessions::group_of(session, now, &zone), cx))
        .filter_map(|session| match session.target {
          Target::Chat(chat) => Some(chat),
          _ => None,
        })
        .collect();
      // Without an earlier pick the range starts at the thread on screen.
      let anchor = self.picked.anchor.clone().or_else(|| self.shown_chat.clone()).unwrap_or_else(|| chat.clone());
      let at = |wanted: &Entity<Chat>| listed.iter().position(|listed| listed == wanted);
      if let (Some(from), Some(to)) = (at(&anchor), at(chat)) {
        self.picked.chats = listed[from.min(to)..=from.max(to)].to_vec();
        self.picked.anchor = Some(anchor);
      }
    } else if modifiers.platform {
      // The thread on screen is what was chosen before the first ⌘ click.
      if self.picked.chats.is_empty() {
        self.picked.chats.extend(self.shown_chat.clone().filter(|shown| shown != chat));
      }
      match self.picked.chats.iter().position(|picked| picked == chat) {
        Some(at) => {
          self.picked.chats.remove(at);
        }
        None => self.picked.chats.push(chat.clone()),
      }
      self.picked.anchor = Some(chat.clone());
    } else {
      self.picked.clear();
      self.picked.anchor = Some(chat.clone());
      cx.notify();
      return false;
    }
    self.picked.focus.focus(window, cx);
    cx.notify();
    true
  }

  /// Escape lets go of the picked threads.
  pub(super) fn clear_thread_selection(&mut self, _: &ClearThreadSelection, _: &mut Window, cx: &mut Context<Self>) {
    self.picked.clear();
    cx.notify();
  }

  /// Sets all of them aside, or brings them all back.
  fn archive_picked(&mut self, chats: &[Entity<Chat>], archived: bool, cx: &mut Context<Self>) {
    for chat in chats {
      chat.update(cx, |chat, cx| chat.set_archived(archived, cx));
    }
    self.picked.clear();
    cx.notify();
  }

  /// Asks once before deleting all of them.
  fn confirm_remove_picked(&mut self, chats: Vec<Entity<Chat>>, window: &mut Window, cx: &mut Context<Self>) {
    let workspace = cx.entity();
    let title: SharedString = trf("threadsDeleteConversations", &[&chats.len()]).into();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (workspace, chats) = (workspace.clone(), chats.clone());
      alert
        .centered_modal()
        .title(title.clone())
        .description(tr("threadsMessagesRemoved"))
        .confirm()
        .ok_text(tr("commonDelete"))
        .ok_variant(ButtonVariant::Danger)
        .on_ok(move |_, window, cx| {
          workspace.update(cx, |this, cx| {
            this.picked.clear();
            for chat in &chats {
              this.remove_chat(chat, window, cx);
            }
          });
          true
        })
    });
  }

  /// Lists the chosen threads and asks which one, with its branch, remains. The one the menu was opened on is preselected.
  fn ask_merge(&mut self, chats: Vec<Entity<Chat>>, clicked: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(problem) = self.busy_thread(&chats.iter().collect::<Vec<_>>(), cx) {
      window.push_notification(Notification::info(problem), cx);
      return;
    }
    let threads = chats
      .iter()
      .map(|chat| {
        let conversation = &chat.read(cx).conversation;
        let branch = conversation.open_branch().map_or_else(
          || tr("threadsNoBranchYet").to_string(),
          |branch| match branch.pull_request {
            Some(number) => trf("threadsPullRequest", &[&branch.name, &number]),
            None if branch.pushed => trf("threadSelectionPushed", &[&branch.name]),
            None => branch.name.clone(),
          },
        );
        let folder = &conversation.folder;
        let files = conversation.own_files().iter().map(|file| file.strip_prefix(folder).unwrap_or(file).display().to_string()).collect();
        (chat.clone(), thread_title(conversation), branch, files)
      })
      .collect();
    let choice = cx.new(|_| MergeChoice { threads, keep: clicked });
    let workspace = cx.entity();
    window.open_dialog(cx, move |dialog, _, _| {
      let (workspace, chats, chosen) = (workspace.clone(), chats.clone(), choice.clone());
      let cancel = Button::new("merge-cancel").label(tr("commonCancel")).primary().on_click(|_, window, cx| window.close_dialog(cx));
      let next = Button::new("merge-continue").label(tr("commonContinue")).on_click(move |_, window, cx| {
        window.close_dialog(cx);
        let keep = chosen.read(cx).keep.clone();
        workspace.update(cx, |this, cx| this.merge_threads(chats.clone(), keep, window, cx));
      });
      dialog
        .text_size(crate::theme::FONT_SIZE)
        .centered_modal()
        .title(tr("threadsMergeThreadsOne"))
        .p_5()
        .child(choice.clone())
        .footer(DialogFooter::new().child(cancel).child(next))
    });
  }

  /// Starts the move of every other thread's work onto the branch of the remaining one.
  fn merge_threads(&mut self, mut chats: Vec<Entity<Chat>>, keep: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(problem) = self.busy_thread(&chats.iter().collect::<Vec<_>>(), cx) {
      window.push_notification(Notification::info(problem), cx);
      return;
    }
    chats.retain(|chat| *chat != keep);
    let conversation = &keep.read(cx).conversation;
    let folder = conversation.folder.clone();
    let open = conversation.open_branch().cloned();
    // A merged branch is done with, so its name is not used again.
    let merged = conversation.branch.as_ref().filter(|branch| branch.merged).map(|branch| branch.name.as_str());
    let kept = conversation.branch_name.clone().filter(|name| conversation.branch_named && Some(name.as_str()) != merged);
    let target = match open.as_ref().map(|branch| branch.name.clone()).or(kept) {
      Some(name) => name,
      None => {
        // Names that are kept but not shown are taken too.
        match ws_git::next_work_branch(&folder, &self.branch_code(&keep.read(cx).conversation.project), &self.taken_branches(cx)) {
          Ok(name) => name,
          Err(error) => return window.push_notification(crate::failure(error), cx),
        }
      }
    };
    let base = open
      .map(|branch| branch.base)
      .or_else(|| chats.iter().find_map(|chat| chat.read(cx).conversation.open_branch().map(|branch| branch.base.clone())))
      .or_else(|| ws_git::checked_out_branch(&folder));
    let Some(base) = base else {
      return window.push_notification(crate::failure(tr("commonOpenGit")), cx);
    };
    if self.combining.is_some() {
      return window.push_notification(Notification::info(tr("commonFinishOrCancel")), cx);
    }
    self.prepare_move(MoveRequest { keep, others: chats, target, base, ask_assistant: true, action: tr("threadsMergeThreads2") }, window, cx);
  }
}
