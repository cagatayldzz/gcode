//! What the search of the thread list finds a thread by: its title, project and branch, and what was said in it.

use super::activity::{Session, Target};
use super::*;
use std::cell::RefCell;

/// Tells that a transcript changed: the number of its entries, the length of the last one, which grows while an answer arrives,
/// and the time of the latest activity.
type Stamp = (usize, usize, u64);

/// The lowercased transcripts, by conversation id. The list is filtered on every frame, so each one is put together once and
/// again only after it changed; typing then only compares text.
#[derive(Default)]
pub(super) struct ThreadSearch(RefCell<HashMap<String, (Stamp, String)>>);

impl ThreadSearch {
  /// Lets the kept texts go.
  pub(super) fn clear(&self) {
    self.0.borrow_mut().clear();
  }

  /// Whether what was said in `conversation` has `wanted`, which is lowercased.
  fn said(&self, conversation: &ws_conversation::Conversation, wanted: &str) -> bool {
    let last = conversation.items.last().map_or(0, |item| match item {
      ws_conversation::Item::User { text, .. } | ws_conversation::Item::Reply { text, .. } => text.len(),
      _ => 0,
    });
    let stamp = (conversation.items.len(), last, conversation.updated);
    let mut texts = self.0.borrow_mut();
    let kept = texts.entry(conversation.id.clone()).or_default();
    // A new entry has the stamp of an empty conversation, whose text is empty too.
    if kept.0 != stamp {
      *kept = (stamp, conversation.search_text());
    }
    kept.1.contains(wanted)
  }
}

impl Workspace {
  /// Whether the thread of `session` is one the search for `wanted`, lowercased, lists.
  pub(super) fn thread_mentions(&self, session: &Session, wanted: &str, cx: &App) -> bool {
    let has = |text: &str| text.to_lowercase().contains(wanted);
    if has(&session.title) || has(&session.project) {
      return true;
    }
    match &session.target {
      Target::Chat(chat) => {
        let conversation = &chat.read(cx).conversation;
        conversation.own_branch().is_some_and(has) || self.thread_search.said(conversation, wanted)
      }
      // A draft is found by what is written in it, long pastes included.
      Target::Draft(id) => {
        self.thread_drafts.iter().any(|draft| &draft.id == id && (has(&draft.text) || draft.pasted.iter().any(|pasted| has(pasted))))
      }
      // A terminal keeps no record of what was said in it.
      Target::Terminal { .. } => false,
    }
  }
}
