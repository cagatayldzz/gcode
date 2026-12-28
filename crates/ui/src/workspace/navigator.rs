//! The column beside the rail, in the Activity views: a search field with the project filter and the new thread button, and
//! below them the sessions of every project as cards (see `navigator_sessions`). A linked worktree of a listed project is not a
//! project of its own.

use super::*;
use crate::strings::{tr, trf};

/// The folder threads run in: an empty one in the data directory, so that an assistant there starts with no project's files.
pub(crate) fn threads_dir() -> PathBuf {
  ws_storage::data_dir().join("threads")
}

/// The conversation the last change touched, and whether it was archived before.
pub(super) type Undo = Vec<(Entity<crate::chat::Chat>, bool)>;

/// Identifies the notification that offers the undo, so that a newer change replaces the offer of the one before it.
struct UndoOffer;

/// How long the offer to take a change back stays.
const UNDO_SECONDS: u64 = 8;

impl Workspace {
  /// Archives or restores a conversation and offers to take that back.
  pub(super) fn archive_chat(&mut self, chat: Entity<crate::chat::Chat>, archived: bool, window: &mut Window, cx: &mut Context<Self>) {
    let before = chat.read(cx).conversation.archived;
    chat.update(cx, |chat, cx| chat.set_archived(archived, cx));
    let message = if archived { tr("commonArchived") } else { tr("navigatorRestored") };
    self.offer_undo(message.into(), vec![(chat, before)], window, cx);
  }

  /// Archives or restores several conversations at once; one Undo takes all of them back.
  pub(super) fn archive_chats(&mut self, chats: &[Entity<crate::chat::Chat>], archived: bool, window: &mut Window, cx: &mut Context<Self>) {
    let mut undo = Vec::new();
    for chat in chats {
      undo.push((chat.clone(), chat.read(cx).conversation.archived));
      chat.update(cx, |chat, cx| chat.set_archived(archived, cx));
    }
    // Threads that left the list are no longer picked.
    self.picked.clear();
    let message = trf(if archived { "threadGroupsArchived" } else { "threadGroupsRestored" }, &[&chats.len()]);
    self.offer_undo(message.into(), undo, window, cx);
    cx.notify();
  }

  /// Moves a conversation that was started in the wrong project to another one. It is refused while the assistant is busy, and
  /// while work waits in the old project, which the conversation could no longer commit or discard from the new one.
  pub(super) fn move_chat_to_project(&mut self, chat: Entity<crate::chat::Chat>, project: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    let shown = chat.read(cx);
    let title = super::combine_threads::thread_title(&shown.conversation);
    let conversation = &shown.conversation;
    let from = conversation.project.clone();
    // Work left running beside an idle conversation would be ended with its process, and a waiting move of work still needs it.
    let busy = self.busy_thread(&[&chat], cx).or_else(|| {
      let held = !shown.background_tasks().is_empty() || self.combining.as_ref().is_some_and(|pending| pending.involves(&chat));
      held.then(|| trf("combineThreadsStillWorking", &[&title]))
    });
    let waiting = conversation.unmerged() || !conversation.loose_files().is_empty() || !shown.turn_parts.pending().is_empty();
    if let Some(problem) = busy.or_else(|| waiting.then(|| trf("navMoveWorkWaits", &[&title]))) {
      window.push_notification(Notification::info(problem), cx);
      return;
    }
    // The folder may have gone since the menu was built.
    if !project.is_dir() {
      window.push_notification(crate::failure(trf("commonNotAnyMore", &[&project.display()])), cx);
      return;
    }
    let name = self.projects.projects.iter().find(|entry| entry.path == project).map(ws_storage::Project::name).unwrap_or_default();
    let notice = trf("navMovedToProject", &[&name]).to_string();
    chat.update(cx, |chat, cx| chat.move_to_project(project.clone(), notice.clone(), cx));
    // The one on screen takes its new project along, so that the header, the panel and the drawer show it.
    if self.shown_chat.as_ref() == Some(&chat) {
      self.show_chat(&chat, window, cx);
      self.open_chat_project(project.clone(), window, cx);
    }
    self.refresh_job_status(&from, cx);
    self.refresh_job_status(&project, cx);
    window.push_notification(Notification::success(notice), cx);
    cx.notify();
  }

  /// Says what changed in a notification with an Undo button; it goes by itself after a few seconds, or when another change replaces it.
  fn offer_undo(&mut self, message: SharedString, undo: Undo, window: &mut Window, cx: &mut Context<Self>) {
    self.navigator_undo = Some(undo);
    let workspace = cx.weak_entity();
    let notification = Notification::success(message).id::<UndoOffer>().action(move |_, _, _| {
      let workspace = workspace.clone();
      Button::new("navigator-undo").label(tr("commonUndo")).on_click(move |_, window, cx| {
        let _ = workspace.update(cx, |this, cx| this.undo_navigator_change(window, cx));
      })
    });
    window.push_notification(notification, cx);
    // The Kit keeps a notification with an action until it is closed, so the offer is timed here. A newer offer replaces this task
    // and with it the time that was left.
    self._navigator_undo_expiry = Some(cx.spawn_in(window, async move |this, cx| {
      cx.background_executor().timer(std::time::Duration::from_secs(UNDO_SECONDS)).await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.navigator_undo = None;
        window.remove_notification::<UndoOffer>(cx);
      });
    }));
  }

  /// Takes back the change on offer and puts its notification away.
  fn undo_navigator_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self._navigator_undo_expiry = None;
    window.remove_notification::<UndoOffer>(cx);
    let Some(undo) = self.navigator_undo.take() else { return };
    for (chat, archived) in undo {
      chat.update(cx, |chat, cx| chat.set_archived(archived, cx));
    }
    cx.notify();
  }

  /// Whether the column of sessions is on screen. Settings and Zen mode have the window to themselves, and the column belongs to
  /// the activity views (the list and the conversations opened from it).
  pub(super) fn navigator_shown(&self) -> bool {
    !self.zen && (self.shown_chat.is_some() || self.composer.is_some())
  }

  /// The rest of the window with the column of projects at its left, at the width the user dragged it to.
  pub(super) fn beside_navigator(&self, rest: AnyElement, cx: &mut Context<Self>) -> AnyElement {
    // Every other view has no use for the column, since the projects are in the title band.
    if !self.navigator_shown() {
      return rest;
    }
    let settings = self.settings.clone();
    let split = h_resizable("navigator-split")
      // The width is saved when the drag ends, so that it comes back at the next start.
      .on_resize(move |state, _, cx| {
        let Some(width) = state.read(cx).sizes().first().map(|width| f32::from(*width).round() as u32) else { return };
        if settings.read(cx).preferences.sidebar_width != Some(width) {
          settings.update(cx, |model, cx| {
            model.preferences.sidebar_width = Some(width);
            cx.notify();
          });
        }
      })
      .child(
        resizable_panel()
          .size(crate::settings::sidebar_width(&self.settings, cx))
          .size_range(crate::settings::SIDEBAR_MIN_WIDTH..crate::settings::SIDEBAR_MAX_WIDTH)
          .fixed()
          .child(div().relative().size_full().child(self.render_navigator(cx)).child(self.edge_probe(cx))),
      )
      .child(resizable_panel().child(h_flex().size_full().min_w_0().child(rest)));
    div().flex_1().min_w_0().h_full().overflow_hidden().child(split).into_any_element()
  }

  /// What the column's search field asks for, lowercased.
  pub(super) fn navigator_query(&self, cx: &App) -> String {
    self.navigator_search.read(cx).value().trim().to_lowercase()
  }

  /// Opens the window for a new conversation in the project chosen in the project menu, else in the open project. With no project at
  /// all it belongs to none, and so it does when "No project" is the one chosen. The project is put on its main branch. A message that
  /// is being written stays in the list as a draft, and the window starts empty.
  pub(super) fn new_thread(&mut self, _: &crate::NewThread, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(project) = self.show_new_thread(window, cx) {
      self.switch_to_main(project, window, cx);
    }
  }

  /// Puts the window of a new conversation on screen, in the project `new_thread` describes, without touching its branch. Returns
  /// that project, or `None` when the conversation belongs to none.
  pub(super) fn show_new_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<PathBuf> {
    self.set_draft_aside(window, cx);
    self.reset_unwritten_side(cx);
    // The column of threads comes with the window, so what it says about the projects is read again.
    self.load_project_status(cx);
    // A single chosen project is the one; with several chosen, or none, the open project is.
    let chosen = match self.navigator_project_filter.as_slice() {
      [only] => Some(only.clone()),
      _ => None,
    };
    match chosen.or_else(|| self.projects.active.clone()) {
      Some(project) if project != threads_dir() => {
        self.open_composer(project.clone(), window, cx);
        Some(project)
      }
      _ => {
        self.new_thread_without_project(window, cx);
        None
      }
    }
  }

  /// Opens the window for a new conversation that belongs to no project: it works in a folder of its own.
  pub(super) fn new_thread_without_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let folder = threads_dir();
    if let Err(error) = std::fs::create_dir_all(&folder) {
      window.push_notification(crate::failure(trf("navigatorCreateFolderFailed", &[&error])), cx);
      return;
    }
    self.open_composer(folder, window, cx);
  }

  /// The listed projects, favorites first.
  pub(super) fn navigator_projects(&self) -> Vec<&Project> {
    let mut projects: Vec<&Project> = self.open_projects().collect();
    projects.sort_by_key(|project| (!project.pinned, !project.favorite));
    projects
  }

  /// The projects the user added or opened, with the one shown and every one that has a terminal.
  pub(super) fn open_projects(&self) -> impl Iterator<Item = &Project> {
    // The folder of the threads is no project, even when a terminal was opened in it.
    let threads = threads_dir();
    self.projects.projects.iter().filter(move |project| project.path != threads).filter(|project| {
      project.listed
        || self.projects.active.as_ref() == Some(&project.path)
        || self.terminal_tabs.get(&project.path).is_some_and(|tabs| !tabs.is_empty())
    })
  }

  /// Opens a project chosen from a list. What had the keyboard may belong to the project being left and not be drawn any more; the
  /// window takes it, so that the shortcuts and the palette go on working in the next project.
  pub(super) fn open_listed_project(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    self.focus_handle.focus(window, cx);
    self.leave_settings();
    self.system_terminal = false;
    self.select_project(path, window, cx);
    cx.notify();
  }

  /// Goes to one terminal of a project: the project opens, the terminals show and the keyboard goes to that pane.
  pub(super) fn open_listed_terminal(&mut self, root: PathBuf, tab: usize, pane: &Entity<Terminal>, window: &mut Window, cx: &mut Context<Self>) {
    self.open_listed_project(root.clone(), window, cx);
    if let Some(tabs) = self.terminal_tabs.get_mut(&root) {
      tabs.select(tab);
    }
    self.show_terminal(window, cx);
    // After `show_terminal`, which gives the keyboard to the first pane of the tab.
    self.focus_pane(pane, window, cx);
  }
}
