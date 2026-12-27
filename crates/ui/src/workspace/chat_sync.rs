//! Keeping the conversations the same in every running app, such as the installed one beside a development build: what one of them
//! saves, the others take in.

use super::{chats::conversations_dir, *};
use std::{
  collections::{HashMap, HashSet},
  time::Duration,
};
use ws_conversation::{busy_elsewhere, load, revisions_of, Conversation};

/// How often the saved conversations are looked at.
const INTERVAL: Duration = Duration::from_secs(1);

/// What one look at the saved conversations found.
struct Look {
  /// When each was last saved, by conversation.
  revisions: HashMap<String, u64>,
  /// The conversations that are new or were saved again.
  changed: Vec<Conversation>,
  /// Those that are gone.
  removed: Vec<String>,
  /// Those a running app is at work in.
  busy: HashSet<String>,
}

/// Compares the saved conversations with `seen`, the revisions of the last look. `relays` is where running turns are marked.
fn look(folder: &Path, relays: &Path, seen: HashMap<String, u64>) -> Look {
  // A database that cannot be read says nothing, so nothing counts as removed.
  let Ok(revisions) = revisions_of(folder) else {
    return Look { revisions: seen, changed: Vec::new(), removed: Vec::new(), busy: HashSet::new() };
  };
  let changed = revisions.iter().filter(|(id, saved)| seen.get(*id) != Some(saved)).filter_map(|(id, _)| load(folder, id)).collect();
  let removed = seen.keys().filter(|id| !revisions.contains_key(*id)).cloned().collect();
  let busy = revisions.keys().filter(|id| busy_elsewhere(&relays.join(id))).cloned().collect();
  Look { revisions, changed, removed, busy }
}

// Following the saved conversations.
impl Workspace {
  /// Starts looking for what other running apps save; called once the conversations are listed.
  pub(super) fn watch_chats(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    // Without background chats there is only this app, as in tests.
    let Some(background) = cx.try_global::<crate::background_chats::BackgroundChats>() else { return };
    let relays = background.folder("");
    self._chat_sync = Some(cx.spawn_in(window, async move |this, cx| {
      let mut seen = HashMap::new();
      loop {
        cx.background_executor().timer(INTERVAL).await;
        let (relays, last) = (relays.clone(), std::mem::take(&mut seen));
        // Reading stays off the interface thread.
        let found = cx.background_executor().spawn(async move { look(&conversations_dir(), &relays, last) }).await;
        seen = found.revisions.clone();
        if this.update_in(cx, |this, window, cx| this.take_in_chats(found, window, cx)).is_err() {
          break;
        }
      }
    }));
  }

  /// Applies one look to the listed conversations.
  fn take_in_chats(&mut self, found: Look, window: &mut Window, cx: &mut Context<Self>) {
    for conversation in found.changed {
      match self.chats.iter().find(|chat| chat.read(cx).conversation.id == conversation.id).cloned() {
        Some(chat) => chat.update(cx, |chat, cx| chat.refresh(conversation, cx)),
        None => {
          self.add_chat(conversation, window, cx);
          cx.notify();
        }
      }
    }
    for chat in self.chats.clone() {
      let id = chat.read(cx).conversation.id.clone();
      // One that is on screen stays until the user leaves it, so that nothing vanishes while it is read.
      if found.removed.contains(&id) && !chat.read(cx).conversation.working && self.shown_chat.as_ref() != Some(&chat) {
        self.chats.retain(|other| *other != chat);
        self.chat_listeners.remove(&chat.entity_id());
        self.drop_side(&super::side_panel::SideOwner::Chat(id.clone()), cx);
        cx.notify();
      }
      chat.update(cx, |chat, cx| chat.set_elsewhere(found.busy.contains(&id), cx));
    }
  }
}
