//! Keeping the conversations the same in every running app, such as the installed one beside a development build: what one of them
//! saves, the others take in. The windows of an app share one look at what was saved.

use super::{chats::conversations_dir, *};
use std::{
  collections::{HashMap, HashSet},
  sync::Arc,
  time::Duration,
};
use ws_conversation::{background_elsewhere, busy_elsewhere, BackgroundTask, Changes, Conversation, Observer};

/// How often the saved conversations are looked at.
const INTERVAL: Duration = Duration::from_secs(1);

/// What one look found, handed to every window.
struct Look {
  changes: Changes,
  /// Those a running app is at work in.
  busy: HashSet<String>,
  /// What running apps' assistants run in the background, which goes on between turns, when nothing is busy.
  background: HashMap<String, Vec<BackgroundTask>>,
}

/// The one look at the saved conversations that all windows of the app share.
struct Feed {
  task: Option<Task<()>>,
}

impl EventEmitter<Arc<Look>> for Feed {}

/// Where the windows find the feed.
struct SharedFeed(Entity<Feed>);

impl Global for SharedFeed {}

/// The conversations with a run that another app is at work in. Only those that ran have a folder, so this does not grow with the
/// number of saved conversations.
fn busy(relays: &Path) -> HashSet<String> {
  let runs = std::fs::read_dir(relays).into_iter().flatten().filter_map(Result::ok);
  runs.filter(|run| busy_elsewhere(&run.path())).filter_map(|run| run.file_name().into_string().ok()).collect()
}

/// The background work of each conversation that has some, as recorded by the app that drives it.
fn background_work(relays: &Path) -> HashMap<String, Vec<BackgroundTask>> {
  let runs = std::fs::read_dir(relays).into_iter().flatten().filter_map(Result::ok);
  runs
    .filter_map(|run| {
      let tasks = background_elsewhere(&run.path());
      Some((run.file_name().into_string().ok()?, tasks)).filter(|(_, tasks)| !tasks.is_empty())
    })
    .collect()
}

/// What a window has of the feed, and what it still has to apply.
#[derive(Default)]
pub(super) struct ChatSync {
  subscription: Option<Subscription>,
  /// The saved conversations are listed, so that what arrives can be applied.
  listed: bool,
  /// New copies that arrived before the list did.
  early: HashMap<String, Conversation>,
  /// Copies a listed conversation could not take yet, offered again at the next look.
  deferred: HashMap<String, Conversation>,
  /// Deleted elsewhere but still on screen or at work here.
  gone: HashSet<String>,
}

// Following the saved conversations.
impl Workspace {
  /// Subscribes to the shared feed, before the window reads its list. Returns the folder to observe when the feed has no observer
  /// yet, for the caller to make one along with that read.
  pub(super) fn follow_chats(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<PathBuf> {
    // Without background chats there is only this app, as in tests.
    cx.try_global::<crate::background_chats::BackgroundChats>()?;
    let feed = match cx.try_global::<SharedFeed>() {
      Some(shared) => shared.0.clone(),
      None => {
        let feed = cx.new(|_| Feed { task: None });
        cx.set_global(SharedFeed(feed.clone()));
        feed
      }
    };
    self.chat_sync.subscription = Some(cx.subscribe_in(&feed, window, |this, _, look: &Arc<Look>, window, cx| this.take_in_chats(look, window, cx)));
    feed.read(cx).task.is_none().then(conversations_dir)
  }

  /// Called once the conversations are listed: applies what arrived meanwhile and starts the shared look if nothing has.
  pub(super) fn watch_chats(&mut self, observer: Option<Observer>, window: &mut Window, cx: &mut Context<Self>) {
    self.chat_sync.listed = true;
    for (_, conversation) in std::mem::take(&mut self.chat_sync.early) {
      self.take_in_chat(conversation, window, cx);
    }
    let (Some(mut observer), Some(shared), Some(background)) =
      (observer, cx.try_global::<SharedFeed>(), cx.try_global::<crate::background_chats::BackgroundChats>())
    else {
      return;
    };
    let (feed, relays) = (shared.0.clone(), background.folder(""));
    feed.update(cx, |feed, cx| {
      if feed.task.is_some() {
        return;
      }
      feed.task = Some(cx.spawn(async move |feed, cx| loop {
        cx.background_executor().timer(INTERVAL).await;
        let relays = relays.clone();
        // Reading stays off the interface thread.
        let (returned, look) = cx
          .background_executor()
          .spawn(async move {
            let look = Look { changes: observer.look(), busy: busy(&relays), background: background_work(&relays) };
            (observer, look)
          })
          .await;
        observer = returned;
        if feed.update(cx, |_, cx| cx.emit(Arc::new(look))).is_err() {
          break;
        }
      }));
    });
  }

  /// Gives a saved copy to its conversation, listing it when it is new here.
  fn take_in_chat(&mut self, conversation: Conversation, window: &mut Window, cx: &mut Context<Self>) {
    match self.chats.iter().find(|chat| chat.read(cx).conversation.id == conversation.id).cloned() {
      Some(chat) => {
        let id = conversation.id.clone();
        let later = conversation.clone();
        if !chat.update(cx, |chat, cx| chat.refresh(conversation, cx)) {
          self.chat_sync.deferred.insert(id, later);
        }
      }
      None => {
        self.add_chat(conversation, window, cx);
        cx.notify();
      }
    }
  }

  /// Applies one look to the listed conversations.
  fn take_in_chats(&mut self, look: &Look, window: &mut Window, cx: &mut Context<Self>) {
    for id in &look.changes.removed {
      self.chat_sync.early.remove(id);
      self.chat_sync.deferred.remove(id);
      self.chat_sync.gone.insert(id.clone());
    }
    for conversation in &look.changes.changed {
      self.chat_sync.gone.remove(&conversation.id);
      self.chat_sync.deferred.remove(&conversation.id);
    }
    if !self.chat_sync.listed {
      let changed = look.changes.changed.iter().map(|conversation| (conversation.id.clone(), conversation.clone()));
      self.chat_sync.early.extend(changed);
      return;
    }
    // Only a conversation that is still listed takes a deferred copy: one deleted here must not come back.
    for (id, conversation) in std::mem::take(&mut self.chat_sync.deferred) {
      if self.chats.iter().any(|chat| chat.read(cx).conversation.id == id) {
        self.take_in_chat(conversation, window, cx);
      }
    }
    for conversation in &look.changes.changed {
      self.take_in_chat(conversation.clone(), window, cx);
    }
    for chat in self.chats.clone() {
      let id = chat.read(cx).conversation.id.clone();
      // One that is on screen stays until the user leaves it, so that nothing vanishes while it is read.
      if self.chat_sync.gone.contains(&id) && !chat.read(cx).conversation.working && self.shown_chat.as_ref() != Some(&chat) {
        self.chats.retain(|other| *other != chat);
        // A save still waiting must not bring the deleted conversation back.
        chat.update(cx, |chat, _| chat.deleted_elsewhere());
        self.chat_listeners.remove(&chat.entity_id());
        self.drop_side(&super::side_panel::SideOwner::Chat(id.clone()), cx);
        cx.notify();
      }
      chat.update(cx, |chat, cx| {
        chat.set_elsewhere(look.busy.contains(&id), cx);
        chat.set_background_elsewhere(look.background.get(&id).cloned().unwrap_or_default(), cx);
      });
    }
    // What is no longer listed has nothing left to remove.
    let chats = &self.chats;
    self.chat_sync.gone.retain(|id| chats.iter().any(|chat| chat.read(cx).conversation.id == *id));
    // What arrived whole is not kept for conversations nobody is looking at.
    if !look.changes.changed.is_empty() {
      self.bound_histories(cx);
    }
  }
}
