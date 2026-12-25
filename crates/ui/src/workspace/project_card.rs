//! What the card beside a conversation lists about its project, and what its rows do.

use super::git_panel::{LINE_COUNTS_INTERVAL, LINE_COUNTS_LIMIT};
use super::*;
use crate::{chat::Chat, components::CardRequest, side_diff::resolved};

/// How often the local servers are looked for while a card is on screen.
const LOOK_EVERY: Duration = Duration::from_secs(3);

/// The lines added and removed by work that left the folder, counted on its branch. `None` when it cannot be read or changed none.
fn branch_lines(folder: &Path, branch: &str, base: &str) -> Option<(usize, usize)> {
  let changes = ws_git::branch_changes(folder, branch, base).ok()?;
  changes.iter().map(|file| (file.added, file.removed)).reduce(|(added, removed), (more, less)| (added + more, removed + less))
}

/// The lines added and removed in the uncommitted ones of a conversation's own files. `None` when there are none, when the state
/// cannot be read, and when so many files changed that counting them again and again would be slow.
fn changed_lines(folder: &Path, own: &[PathBuf]) -> Option<(usize, usize)> {
  // A conversation that changed nothing has nothing to count, whatever others left in the folder.
  if own.is_empty() {
    return None;
  }
  let (files, _) = ws_git::quick_status(folder)?;
  if files == 0 || files > LINE_COUNTS_LIMIT {
    return None;
  }
  // The counts are read from the top of the repository, which a project may be a folder of.
  let root = ws_git::repository_root(folder).ok()?;
  let own: HashSet<PathBuf> = own.iter().map(|file| resolved(file)).collect();
  let counts = ws_git::line_counts(&root);
  counts
    .iter()
    .filter(|(file, _)| own.contains(&resolved(&root.join(file))))
    .map(|(_, lines)| *lines)
    .reduce(|(added, removed), (more, less)| (added + more, removed + less))
}

impl Workspace {
  /// The conversation whose card can be on screen.
  fn card_chat(&self) -> Option<Entity<Chat>> {
    self.shown_chat.clone()
  }

  /// The project of the card on screen: that of the conversation, or of the one being written.
  fn card_project(&self, cx: &App) -> Option<PathBuf> {
    match (self.card_chat(), &self.composer) {
      (Some(chat), _) => Some(chat.read(cx).conversation.project.clone()),
      (None, Some(composer)) => Some(composer.project.clone()),
      (None, None) => None,
    }
    .filter(|project| self.projects.projects.iter().any(|entry| entry.path == *project))
  }

  /// Hands the open conversation the actions and servers its card lists.
  pub(super) fn sync_card(&mut self, cx: &mut Context<Self>) {
    let Some(chat) = self.card_chat() else { return };
    let project = self.card_project(cx);
    // The file may have changed since the card was last filled.
    if let Some(project) = project.clone() {
      self.read_shared_actions(project, cx);
    }
    let (actions, saved) = project.map_or_else(Default::default, |project| self.actions_of(&project));
    let servers = self.servers.clone();
    let entry = self.card_project(cx).and_then(|path| self.projects.projects.iter().find(|entry| entry.path == path)).cloned();
    chat.update(cx, |chat, cx| {
      if chat.project != entry {
        chat.project = entry;
        cx.notify();
      }
      if chat.actions != actions || chat.saved_actions != saved || chat.servers != servers {
        (chat.actions, chat.saved_actions, chat.servers) = (actions, saved, servers);
        cx.notify();
      }
    });
  }

  /// Keeps looking for the local servers of the project whose card is on screen. The look itself is off the interface thread.
  pub(super) fn watch_servers(cx: &mut Context<Self>) -> Task<()> {
    cx.spawn(async move |this, cx| loop {
      cx.background_executor().timer(LOOK_EVERY).await;
      let Ok(project) = this.update(cx, |this, cx| this.card_project(cx)) else { return };
      // An edit of the project's `tasks.json` reaches the card without opening the conversation again.
      if let Some(project) = project.clone() {
        if this.update(cx, |this, cx| this.read_shared_actions(project, cx)).is_err() {
          return;
        }
      }
      let servers = match project {
        Some(project) => cx.background_executor().spawn(async move { ws_process::listening(&project) }).await,
        None => Vec::new(),
      };
      let shown = this.update(cx, |this, cx| this.show_servers(servers, cx));
      if shown.is_err() {
        return;
      }
    })
  }

  /// Reads the branch of the composer's project for its card, off the interface thread.
  pub(super) fn read_composer_branch(&mut self, cx: &mut Context<Self>) {
    let Some(project) = self.composer.as_ref().map(|composer| composer.project.clone()) else { return };
    let work = cx.background_executor().spawn({
      let project = project.clone();
      async move { Chat::branch(&project) }
    });
    cx.spawn(async move |this, cx| {
      let branch = work.await;
      let _ = this.update(cx, |this, cx| {
        let found = Some((project, branch));
        if this.composer_checked_out != found {
          this.composer_checked_out = found;
          cx.notify();
        }
      });
    })
    .detach();
  }

  /// The branch last read for the composer's `project`.
  pub(super) fn composer_project_branch(&self, project: &Path) -> Option<SharedString> {
    self.composer_checked_out.as_ref().filter(|(read, _)| read == project).and_then(|(_, branch)| branch.clone())
  }

  /// Keeps the lines added and removed on the *Changes* row of this conversation's card up to date. Only its own work counts, so a
  /// new conversation starts without numbers in a folder that already has changes. They are counted off the
  /// interface thread, one count at a time, and only while the card is on screen. It ends when another conversation is shown; while the
  /// card is closed it waits, since another window can open it through the shared setting.
  pub(super) fn watch_card_changes(&mut self, chat: &Entity<Chat>, cx: &mut Context<Self>) {
    let chat = chat.downgrade();
    self.card_changes = Some(cx.spawn(async move |this, cx| {
      // The repository read and the conversation's files that the numbers on the card were counted after.
      let mut counted_after = None;
      loop {
        let folder = this.read_with(cx, |this, cx| {
          let chat = chat.upgrade()?;
          let shown = this.shown_chat.as_ref() == Some(&chat);
          let chat = chat.read(cx);
          if !shown {
            return None;
          }
          if !chat.summary_open(cx) {
            return Some(None);
          }
          let folder = chat.conversation.folder.clone();
          // Where file events report every change of the folder, nothing is read again until they led to a new read.
          let read = (this.watched && this.projects.active.as_ref() == Some(&folder)).then_some(this.refresh_shown);
          let aside = chat.conversation.open_branch().filter(|branch| branch.aside).map(|branch| (branch.name.clone(), branch.base.clone()));
          Some(Some((folder, read, chat.conversation.own_files(), aside)))
        });
        let Ok(Some(open)) = folder else { return };
        let Some((folder, read, own, aside)) = open else {
          cx.background_executor().timer(LINE_COUNTS_INTERVAL).await;
          continue;
        };
        // A file can become the conversation's after the read that saw it change, so the files are compared too.
        let counting = (read, own.clone(), aside.clone());
        if read.is_some() && counted_after.as_ref() == Some(&counting) {
          cx.background_executor().timer(LINE_COUNTS_INTERVAL).await;
          continue;
        }
        counted_after = Some(counting);
        // The branch is told first: counting the lines can take long.
        let place = folder.clone();
        let branch = cx.background_executor().spawn(async move { Chat::branch(&place) }).await;
        let told = chat.update(cx, |chat, cx| {
          if chat.checked_out != branch {
            chat.checked_out = branch;
            cx.notify();
          }
        });
        if told.is_err() {
          return;
        }
        let totals = cx.background_executor().spawn(async move {
          match aside {
            Some((branch, base)) => branch_lines(&folder, &branch, &base),
            None => changed_lines(&folder, &own),
          }
        });
        let totals = totals.await;
        let told = chat.update(cx, |chat, cx| {
          if chat.changed_lines != totals {
            chat.changed_lines = totals;
            cx.notify();
          }
        });
        if told.is_err() {
          return;
        }
        cx.background_executor().timer(LINE_COUNTS_INTERVAL).await;
      }
    }));
  }

  /// Does what a row of the card asked, for the project of that card.
  pub(super) fn card_request(&mut self, project: PathBuf, request: CardRequest, window: &mut Window, cx: &mut Context<Self>) {
    // Actions and their terminals belong to the open project, so the card's project is opened first; the page stays.
    self.open_chat_project(project.clone(), window, cx);
    match request {
      CardRequest::Run(index) => self.run_project_action(project, index, window, cx),
      CardRequest::Edit(index) => self.edit_project_action(Some(index), window, cx),
      CardRequest::Add => self.edit_project_action(None, window, cx),
      CardRequest::Delete(index) => self.change_actions(
        &project,
        |actions| {
          if index < actions.len() {
            actions.remove(index);
          }
        },
        cx,
      ),
      CardRequest::Open(port) => self.open_browser(format!("http://localhost:{port}/"), window, cx),
      CardRequest::Stop(port) => self.stop_listening(project, port, window, cx),
    }
  }

  /// Ends the server on a port off the interface thread; its row says so meanwhile and goes as soon as the server has.
  fn stop_listening(&mut self, project: PathBuf, port: u16, window: &mut Window, cx: &mut Context<Self>) {
    if !self.stopping_servers.insert(port) {
      return;
    }
    self.show_servers(self.servers.clone(), cx);
    let work = cx.background_executor().spawn(async move {
      let stopped = ws_process::stop_server(&project, port);
      (stopped, ws_process::listening(&project))
    });
    cx.spawn_in(window, async move |this, cx| {
      let (stopped, servers) = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.stopping_servers.remove(&port);
        this.show_servers(servers, cx);
        if let Err(error) = stopped {
          window.push_notification(crate::failure(error), cx);
        }
      });
    })
    .detach();
  }

  /// Shows these servers on the cards, marking those that are being stopped.
  fn show_servers(&mut self, mut servers: Vec<ws_process::Server>, cx: &mut Context<Self>) {
    for server in &mut servers {
      server.stopping = self.stopping_servers.contains(&server.port);
    }
    if self.servers != servers {
      self.servers = servers;
      self.sync_card(cx);
      cx.notify();
    }
  }
}
