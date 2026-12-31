//! What the card beside a conversation lists about its project, and what its rows do.

use super::git_panel::{LINE_COUNTS_INTERVAL, LINE_COUNTS_LIMIT};
use super::*;
use crate::{chat::Chat, components::CardRequest, side_diff::resolved};
use ws_conversation::TurnChanges;

/// How often the local servers are looked for while a card is on screen.
const LOOK_EVERY: Duration = Duration::from_secs(3);

/// The lines added and removed by work that left the folder, counted on its branch. `None` when it cannot be read or changed none.
fn branch_lines(folder: &Path, branch: &str, base: &str) -> Option<(usize, usize)> {
  let changes = ws_git::branch_changes(folder, branch, base).ok()?;
  changes.iter().map(|file| (file.added, file.removed)).reduce(|(added, removed), (more, less)| (added + more, removed + less))
}

/// The uncommitted lines of a folder's repository: its top, and what each file below it gained and lost.
type FolderLines = (PathBuf, HashMap<PathBuf, (usize, usize)>);

/// Reads the uncommitted lines of `folder`. `None` when there are none, when the state cannot be read, and when so many files
/// changed that counting them again and again would be slow.
fn folder_lines(folder: &Path) -> Option<FolderLines> {
  let (files, _) = ws_git::quick_status(folder)?;
  if files == 0 || files > LINE_COUNTS_LIMIT {
    return None;
  }
  // The counts are read from the top of the repository, which a project may be a folder of.
  let root = ws_git::repository_root(folder).ok()?;
  let counts = ws_git::line_counts(&root).into_iter().collect();
  Some((root, counts))
}

/// What of a folder's uncommitted lines a conversation made itself; `None` when nothing is. Several conversations can change one
/// file, so what was recorded of its own changes is counted, and the whole file only where nothing was recorded.
fn own_lines((root, counts): &FolderLines, own: &[PathBuf], recorded: &[TurnChanges]) -> Option<(usize, usize)> {
  let own: HashSet<PathBuf> = own.iter().map(|file| resolved(file)).collect();
  let dirty: HashMap<&PathBuf, (usize, usize)> =
    counts.iter().filter(|(file, _)| own.contains(&resolved(&root.join(file)))).map(|(file, lines)| (file, *lines)).collect();
  let place = resolved(root);
  // The turns are in the order they ran, which is the order their changes build on each other.
  let (mut parts, mut turns) = (Vec::new(), HashMap::<&PathBuf, (usize, usize)>::new());
  for record in recorded.iter().filter(|record| resolved(&record.root) == place) {
    for file in record.files.iter().filter(|file| dirty.contains_key(&file.path)) {
      let version = |id: &Option<String>| id.as_deref().and_then(|id| id.parse().ok()).map(|id| (id, 0o100644));
      parts.push(ws_git::Part { file: file.path.clone(), before: version(&file.before), after: version(&file.after) });
      let sum = turns.entry(&file.path).or_default();
      *sum = (sum.0 + file.added, sum.1 + file.removed);
    }
  }
  let net = ws_git::part_line_counts(root, &parts).unwrap_or_default();
  dirty
    .into_iter()
    .map(|(file, whole)| match turns.get(file) {
      // Changes that build on another conversation's lines cannot be taken out alone; its turns still say how much it did.
      Some(sum) => net.get(file).copied().flatten().unwrap_or(*sum),
      None => whole,
    })
    .reduce(|(added, removed), (more, less)| (added + more, removed + less))
    .filter(|lines| *lines != (0, 0))
}

/// The lines added and removed in the uncommitted ones of a conversation's own files.
fn changed_lines(folder: &Path, own: &[PathBuf], recorded: &[TurnChanges]) -> Option<(usize, usize)> {
  // A conversation that changed nothing has nothing to count, whatever others left in the folder.
  if own.is_empty() {
    return None;
  }
  own_lines(&folder_lines(folder)?, own, recorded)
}

/// What the lines of one conversation are counted from.
struct Counting {
  chat: WeakEntity<Chat>,
  folder: PathBuf,
  own: Vec<PathBuf>,
  /// What its turns changed, oldest first.
  recorded: Vec<TurnChanges>,
  /// Its branch and base, while its work is out of the folder.
  aside: Option<(String, String)>,
  /// The repository read this is counted after, where file events report every change of the folder.
  read: Option<u64>,
}

/// A conversation and the lines added and removed by its work; `None` when there are none to show.
type Counted = (WeakEntity<Chat>, Option<(usize, usize)>);

/// Counts the lines of several conversations, reading each folder once however many of them work in it.
fn count_lines(waiting: Vec<Counting>) -> Vec<Counted> {
  let mut folders: HashMap<PathBuf, Option<FolderLines>> = HashMap::new();
  waiting
    .into_iter()
    .map(|Counting { chat, folder, own, recorded, aside, .. }| {
      let totals = match aside {
        Some((branch, base)) => branch_lines(&folder, &branch, &base),
        None if own.is_empty() => None,
        None => folders.entry(folder).or_insert_with_key(|folder| folder_lines(folder)).as_ref().and_then(|lines| own_lines(lines, &own, &recorded)),
      };
      (chat, totals)
    })
    .collect()
}

impl Workspace {
  /// The conversation whose card can be on screen.
  pub(super) fn card_chat(&self) -> Option<Entity<Chat>> {
    self.shown_chat.clone()
  }

  /// The project of the card on screen: that of the conversation, or of the one being written.
  pub(super) fn card_project(&self, cx: &App) -> Option<PathBuf> {
    match (self.card_chat(), &self.composer) {
      (Some(chat), _) => Some(chat.read(cx).conversation.project.clone()),
      (None, Some(composer)) => Some(composer.project.clone()),
      (None, None) => None,
    }
    .filter(|project| self.projects.projects.iter().any(|entry| entry.path == *project))
  }

  /// Reads the actions of the project the footer is about, hands the open conversation its project, and draws the footer again.
  pub(super) fn sync_card(&mut self, cx: &mut Context<Self>) {
    // The file may have changed since the actions were last read.
    if let Some(project) = self.card_project(cx) {
      self.read_shared_actions(project, cx);
    }
    // The header leads its title with the project, which the conversation only knows as a folder; the list has its name and mark.
    // Nothing else sets it, so without this the header shows the title alone.
    if let Some(chat) = self.card_chat() {
      let entry = self.card_project(cx).and_then(|path| self.projects.projects.iter().find(|entry| entry.path == path)).cloned();
      chat.update(cx, |chat, cx| {
        if chat.project != entry {
          chat.project = entry;
          cx.notify();
        }
      });
    }
    cx.notify();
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

  /// Keeps the branch and the lines added and removed on the *Changes* button of this conversation's header up to date. Only its own
  /// work counts, so a new conversation starts without numbers in a folder that already has changes. They are counted off the
  /// interface thread, one count at a time. It ends when another conversation is shown.
  pub(super) fn watch_card_changes(&mut self, chat: &Entity<Chat>, cx: &mut Context<Self>) {
    let chat = chat.downgrade();
    self.card_changes = Some(cx.spawn(async move |this, cx| {
      // The repository read and the conversation's files that the numbers on the card were counted after.
      let mut counted_after = None;
      loop {
        let folder = this.read_with(cx, |this, cx| {
          let chat = chat.upgrade()?;
          if this.shown_chat.as_ref() != Some(&chat) {
            return None;
          }
          let chat = chat.read(cx);
          let folder = chat.conversation.folder.clone();
          // Where file events report every change of the folder, nothing is read again until they led to a new read.
          let read = (this.watched && this.projects.active.as_ref() == Some(&folder)).then_some(this.refresh_shown);
          let aside = chat.conversation.open_branch().filter(|branch| branch.aside).map(|branch| (branch.name.clone(), branch.base.clone()));
          let recorded: Vec<TurnChanges> = chat.conversation.turn_changes.values().cloned().collect();
          Some((folder, read, chat.conversation.own_files(), recorded, aside))
        });
        let Ok(Some((folder, read, own, recorded, aside))) = folder else { return };
        // A change can become the conversation's after the read that saw it, so its files and records are compared too.
        let counting = (read, own.clone(), recorded.clone(), aside.clone());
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
            None => changed_lines(&folder, &own, &recorded),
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

  /// Keeps the lines added and removed on the rows of the sessions list up to date, for the conversations that have work which
  /// was not merged. The one on screen is left to [`Workspace::watch_card_changes`]. The folders are read off the interface thread.
  pub(super) fn watch_list_changes(cx: &mut Context<Self>) -> Task<()> {
    cx.spawn(async move |this, cx| {
      // What each row's numbers were last counted from, so that an unchanged folder is not walked again every few seconds.
      let mut counted_after = HashMap::new();
      loop {
        cx.background_executor().timer(LINE_COUNTS_INTERVAL).await;
        let waiting = this.read_with(cx, |this, cx| {
          let listed = this.chats.iter().filter(|chat| this.shown_chat.as_ref() != Some(*chat));
          listed
            .filter_map(|entity| {
              let chat = entity.read(cx);
              let conversation = &chat.conversation;
              // One that still shows numbers is counted once more, so that they go when its work is gone.
              if conversation.archived || !(conversation.unmerged() || chat.changed_lines.is_some()) {
                return None;
              }
              let aside = conversation.open_branch().filter(|branch| branch.aside).map(|branch| (branch.name.clone(), branch.base.clone()));
              let (folder, own) = (conversation.folder.clone(), conversation.own_files());
              let recorded = conversation.turn_changes.values().cloned().collect();
              let read = (this.watched && this.projects.active.as_ref() == Some(&folder)).then_some(this.refresh_shown);
              Some(Counting { chat: entity.downgrade(), folder, own, recorded, aside, read })
            })
            .collect::<Vec<_>>()
        });
        let Ok(mut waiting) = waiting else { return };
        // The same rule as for the card: a watched folder is counted again only after a new read or a change of the conversation.
        waiting.retain(|row| {
          let counting = (row.read, row.own.clone(), row.recorded.clone(), row.aside.clone());
          row.read.is_none() || counted_after.insert(row.chat.entity_id(), counting.clone()) != Some(counting)
        });
        if waiting.is_empty() {
          continue;
        }
        let counted = cx.background_executor().spawn(async move { count_lines(waiting) }).await;
        let told = this.update(cx, |_, cx| {
          for (chat, totals) in counted {
            let _ = chat.update(cx, |chat, cx| {
              if chat.changed_lines != totals {
                chat.changed_lines = totals;
                cx.notify();
                // The list is drawn by the window, which a conversation off screen does not draw again by itself.
                cx.emit(crate::chat::ChatEvent::Changed);
              }
            });
          }
        });
        if told.is_err() {
          return;
        }
      }
    })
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
