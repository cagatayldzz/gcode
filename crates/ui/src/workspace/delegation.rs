//! Delegated tasks: each runs as a conversation of its own in a separate copy of the repository, at most a few at a time, and
//! hands its answer back to the conversation it came from.

use super::*;
use crate::chat::{checkpoint_prefix, Chat, TaskRow};
use crate::strings::{tr, trf};
use ws_conversation::{descendants, ready, task_report, Conversation, Item};

/// Where the copies the tasks work in are kept.
fn copies_dir() -> PathBuf {
  ws_storage::data_dir().join("worktrees")
}

impl Workspace {
  /// The conversation with this id.
  fn chat_by_id(&self, id: &str, cx: &App) -> Option<Entity<Chat>> {
    self.chats.iter().find(|chat| chat.read(cx).conversation.id == id).cloned()
  }

  /// Opens the box of a new conversation whose answer will come back to `parent`.
  pub(super) fn delegate_from(&mut self, parent: &Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    let conversation = &parent.read(cx).conversation;
    let (id, project) = (conversation.id.clone(), conversation.project.clone());
    self.open_composer(project, window, cx);
    if let Some(composer) = &mut self.composer {
      composer.parent = Some(id);
    }
    window.push_notification(
      gpui_kit::component::notification::Notification::info(tr("Write the task. It runs beside the thread, and its answer comes back to it.")),
      cx,
    );
  }

  /// Makes the copy a task works in, as the files of its parent are now, and then starts it or puts it in line.
  pub(super) fn delegate(&mut self, mut task: Conversation, parent: String, message: String, window: &mut Window, cx: &mut Context<Self>) {
    let Some(from) = self.chat_by_id(&parent, cx) else {
      window.push_notification(crate::failure(tr("The thread this task came from is gone.")), cx);
      return;
    };
    let folder = from.read(cx).conversation.folder.clone();
    let destination = copies_dir().join(&task.id);
    let reference = format!("{}start", checkpoint_prefix(&task.id));
    task.parent = Some(parent.clone());
    task.title = message.lines().next().unwrap_or_default().chars().take(80).collect();
    task.waiting_task = Some(message);
    self.show_chat(&from, window, cx);
    let work = cx.background_executor().spawn(async move {
      // Without a copy two writers would share the files, so a folder outside Git is not delegated from.
      let root = ws_git::repository_root(&folder)?;
      let inside = folder.canonicalize().ok().and_then(|folder| folder.strip_prefix(root.canonicalize().ok()?).ok().map(Path::to_owned));
      ws_git::take_checkpoint(&folder, &reference)?;
      std::fs::create_dir_all(copies_dir()).map_err(|error| error.to_string())?;
      ws_git::add_copy(&folder, &destination, &reference)?;
      Ok::<_, String>(inside.map_or_else(|| destination.clone(), |inside| destination.join(inside)))
    });
    cx.spawn_in(window, async move |this, cx| {
      let made = work.await;
      let _ = this.update_in(cx, |this, window, cx| match made {
        Ok(copy) => {
          task.folder = copy;
          let chat = this.add_chat(task, window, cx);
          chat.update(cx, |chat, cx| chat.changed(cx));
          this.start_waiting_tasks(cx);
        }
        Err(error) => window.push_notification(crate::failure(trf("The task was not delegated: {error}", &[&error])), cx),
      });
    })
    .detach();
  }

  /// Sends the waiting tasks for which there is room.
  pub(super) fn start_waiting_tasks(&mut self, cx: &mut Context<Self>) {
    let ids = ready(&self.chats.iter().map(|chat| &chat.read(cx).conversation).collect::<Vec<_>>());
    for id in ids {
      let Some(chat) = self.chat_by_id(&id, cx) else { continue };
      chat.update(cx, |chat, cx| {
        if let Some(message) = chat.conversation.waiting_task.take() {
          chat.send(message, cx);
        }
      });
    }
    self.sync_tasks(cx);
  }

  /// A turn of a task is over: the first one is its result, which goes to the parent, and the next in line starts.
  pub(super) fn task_ended(&mut self, chat: &Entity<Chat>, cx: &mut Context<Self>) {
    let conversation = &chat.read(cx).conversation;
    let parent = conversation.parent.clone().filter(|_| !conversation.reported);
    if let Some(parent) = parent.and_then(|parent| self.chat_by_id(&parent, cx)) {
      let copy = conversation.folder.starts_with(copies_dir()).then(|| conversation.folder.clone());
      let told = task_report(conversation, copy.as_deref());
      chat.update(cx, |chat, cx| {
        // Its changes are handed over with the report, so nothing of them waits here for an approval.
        (chat.conversation.reported, chat.conversation.changed) = (true, false);
        chat.changed(cx);
      });
      parent.update(cx, |parent, cx| parent.deliver(told, cx));
    }
    self.start_waiting_tasks(cx);
  }

  /// Stops every task below the conversation `id`: the running ones are interrupted and the waiting ones never start.
  pub(super) fn stop_tasks(&mut self, id: &str, cx: &mut Context<Self>) {
    let conversations: Vec<&Conversation> = self.chats.iter().map(|chat| &chat.read(cx).conversation).collect();
    let ids: Vec<String> = descendants(&conversations, id).iter().map(|task| task.id.clone()).collect();
    for id in ids {
      let Some(chat) = self.chat_by_id(&id, cx) else { continue };
      chat.update(cx, |chat, cx| {
        let waiting = chat.conversation.waiting_task.take().is_some();
        // A stopped task has no result for its parent.
        let unfinished = waiting || chat.conversation.working;
        chat.conversation.reported |= unfinished;
        if waiting {
          chat.conversation.items.push(Item::Notice { text: tr("Stopped before it started.").into() });
          chat.changed(cx);
        } else if chat.conversation.working {
          chat.stop(cx);
        }
      });
    }
    self.sync_tasks(cx);
  }

  /// Gives every conversation the rows of its tasks, and every task the row of its parent.
  pub(super) fn sync_tasks(&mut self, cx: &mut Context<Self>) {
    let row = |conversation: &Conversation, logo: Option<String>| TaskRow {
      logo,
      id: conversation.id.clone(),
      title: conversation.title.clone().into(),
      status: conversation.board_status(),
      unfinished: conversation.working || conversation.waiting_task.is_some(),
    };
    let rows: Vec<(Option<String>, TaskRow)> = self
      .chats
      .iter()
      .map(|chat| {
        let chat = chat.read(cx);
        let logo = chat.assistant(cx).and_then(|assistant| assistant.icon);
        (chat.conversation.parent.clone(), row(&chat.conversation, logo))
      })
      .collect();
    for chat in self.chats.clone() {
      chat.update(cx, |chat, cx| {
        let id = &chat.conversation.id;
        let tasks = rows.iter().filter(|(parent, _)| parent.as_ref() == Some(id)).map(|(_, row)| row.clone()).collect();
        let parent = chat.conversation.parent.as_ref().and_then(|parent| rows.iter().find(|(_, row)| &row.id == parent));
        let parent = parent.map(|(_, row)| row.clone());
        chat.set_tasks(tasks, parent, cx);
      });
    }
  }

  /// Shows the related conversation with this id.
  pub(super) fn open_task(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(chat) = self.chat_by_id(id, cx) {
      self.show_chat(&chat, window, cx);
    }
  }

  /// Removes the copy of a deleted task off the interface thread. One with changes stays, so that nothing is lost.
  pub(super) fn remove_task_copy(&self, task: &Conversation, cx: &mut Context<Self>) {
    if !task.folder.starts_with(copies_dir()) {
      return;
    }
    let (project, copy) = (task.project.clone(), copies_dir().join(&task.id));
    cx.background_executor()
      .spawn(async move {
        if let Err(error) = ws_git::remove_copy(&project, &copy) {
          ws_activity::record("git", || format!("the copy of a deleted task was kept: {error}"));
        }
      })
      .detach();
  }
}
