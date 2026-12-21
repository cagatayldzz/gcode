//! The column beside the rail, in the Activity views: a search field with the project filter and the new thread button, and
//! below them the sessions of every project as cards (see `navigator_sessions`). A linked worktree of a listed project is not a
//! project of its own.

use super::*;

/// The folder threads run in: an empty one in the data directory, so that an assistant there starts with no project's files.
pub(super) fn threads_dir() -> PathBuf {
  ws_storage::data_dir().join("threads")
}

/// What a change of a conversation's place was, and how to take it back.
pub(super) struct Undo {
  /// What the foot of the column says, such as "Archived".
  message: SharedString,
  changes: Vec<(Entity<crate::chat::Chat>, UndoChange)>,
}

/// The state a conversation had before the change.
enum UndoChange {
  /// Whether it was archived.
  Archived(bool),
  /// The column the user had chosen, if any.
  Status(Option<ws_conversation::Status>),
}

/// How long the offer to take a change back stays.
const UNDO_SECONDS: u64 = 8;

impl Workspace {
  /// Archives or restores a conversation and offers to take that back.
  pub(super) fn archive_chat(&mut self, chat: Entity<crate::chat::Chat>, archived: bool, cx: &mut Context<Self>) {
    let before = chat.read(cx).conversation.archived;
    chat.update(cx, |chat, cx| chat.set_archived(archived, cx));
    let message = if archived { "Archived" } else { "Restored" };
    self.offer_undo(Undo { message: message.into(), changes: vec![(chat, UndoChange::Archived(before))] }, cx);
  }

  /// Puts a conversation in a column the user chose and offers to take that back.
  pub(super) fn set_chat_status(&mut self, chat: Entity<crate::chat::Chat>, status: ws_conversation::Status, cx: &mut Context<Self>) {
    let before = chat.read(cx).chosen_status();
    chat.update(cx, |chat, cx| chat.set_status(status, cx));
    self.offer_undo(Undo { message: format!("Moved to {}", status.title()).into(), changes: vec![(chat, UndoChange::Status(before))] }, cx);
  }

  /// Approves several conversations at once; one offer takes all of them back.
  pub(super) fn approve_chats(&mut self, chats: Vec<Entity<crate::chat::Chat>>, cx: &mut Context<Self>) {
    let changes: Vec<_> = chats
      .into_iter()
      .map(|chat| {
        let before = chat.read(cx).chosen_status();
        chat.update(cx, |chat, cx| chat.set_status(ws_conversation::Status::Done, cx));
        (chat, UndoChange::Status(before))
      })
      .collect();
    self.offer_undo(Undo { message: format!("Approved {}", changes.len()).into(), changes }, cx);
  }

  /// Shows the offer at the foot of the column; it goes by itself after a few seconds, or when another change replaces it.
  fn offer_undo(&mut self, undo: Undo, cx: &mut Context<Self>) {
    self.navigator_undo = Some(undo);
    self._navigator_undo_expiry = Some(cx.spawn(async move |this, cx| {
      cx.background_executor().timer(std::time::Duration::from_secs(UNDO_SECONDS)).await;
      let _ = this.update(cx, |this, cx| {
        this.navigator_undo = None;
        cx.notify();
      });
    }));
    cx.notify();
  }

  /// Takes back the change on offer.
  pub(super) fn undo_navigator_change(&mut self, cx: &mut Context<Self>) {
    self._navigator_undo_expiry = None;
    let Some(Undo { changes, .. }) = self.navigator_undo.take() else { return };
    for (chat, change) in changes {
      chat.update(cx, |chat, cx| match change {
        UndoChange::Archived(archived) => chat.set_archived(archived, cx),
        UndoChange::Status(status) => chat.restore_status(status, cx),
      });
    }
    cx.notify();
  }

  /// The line at the foot of the column that says what changed and offers to take it back.
  pub(super) fn render_undo_offer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let undo = self.navigator_undo.as_ref()?;
    Some(
      h_flex()
        .flex_none()
        .mx_2()
        .mb_2()
        .px_3()
        .h_8()
        .gap_2()
        .items_center()
        .rounded_md()
        .bg(crate::theme::raised(colors(cx).surface_alt, cx))
        .text_xs()
        .child(div().flex_1().min_w_0().truncate().text_color(cx.theme().muted_foreground).child(undo.message.clone()))
        .child(Button::new("navigator-undo").ghost().xsmall().label("Undo").on_click(cx.listener(|this, _, _, cx| this.undo_navigator_change(cx))))
        .into_any_element(),
    )
  }

  /// The rest of the window with the column of projects at its left, at the width the user dragged it to.
  pub(super) fn beside_navigator(&self, rest: AnyElement, cx: &mut Context<Self>) -> AnyElement {
    // Settings and Zen mode have the window to themselves. The column of projects and threads belongs to the activity views (the
    // list and the conversations opened from it); every other view has no use for it, since the projects are in the title band.
    let in_activity = self.activity_open || self.shown_chat.is_some() || self.composer.is_some();
    if self.zen || !in_activity {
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
  /// all it belongs to none, and so it does when "No project" is the one chosen.
  pub(super) fn new_thread(&mut self, _: &crate::NewThread, window: &mut Window, cx: &mut Context<Self>) {
    // A single chosen project is the one; with several chosen, or none, the open project is.
    let chosen = match self.navigator_project_filter.as_slice() {
      [only] => Some(only.clone()),
      _ => None,
    };
    match chosen.or_else(|| self.projects.active.clone()) {
      Some(project) if project != threads_dir() => self.open_composer(project, window, cx),
      _ => self.new_thread_without_project(window, cx),
    }
  }

  /// Opens the window for a new conversation that belongs to no project: it works in a folder of its own.
  pub(super) fn new_thread_without_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let folder = threads_dir();
    if let Err(error) = std::fs::create_dir_all(&folder) {
      window.push_notification(crate::failure(format!("Could not create the folder for threads: {error}")), cx);
      return;
    }
    self.open_composer(folder, window, cx);
  }

  /// Reads which listed projects are linked worktrees of others: one small file each, when the list changes.
  pub(super) fn refresh_worktree_parents(&mut self) {
    self.worktree_parents = self
      .projects
      .projects
      .iter()
      .filter_map(|project| ws_git::worktree_parent(&project.path).map(|parent| (project.path.clone(), parent)))
      .collect();
  }

  /// The project a folder is shown under: itself, or the listed project it is a worktree of.
  pub(super) fn shown_as<'a>(&'a self, path: &'a Path) -> &'a Path {
    match self.worktree_parents.get(path) {
      Some(parent) if self.projects.projects.iter().any(|project| &project.path == parent) => parent,
      _ => path,
    }
  }

  /// The listed projects, favorites first.
  pub(super) fn navigator_projects(&self) -> Vec<&Project> {
    let mut projects: Vec<&Project> = self.open_projects().filter(|project| self.shown_as(&project.path) == project.path).collect();
    projects.sort_by_key(|project| !project.favorite);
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
