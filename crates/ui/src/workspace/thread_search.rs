//! What the search of the thread list finds a thread by: its title, project and branch, and what was said in it.

use super::activity::{Session, Target};
use super::*;
use std::{cell::RefCell, rc::Rc};
use ws_conversation::Conversation;

/// Tells that a transcript changed: the number of its entries, the length of the last one, which grows while an answer arrives,
/// and the time of the latest activity.
type Stamp = (usize, usize, u64);

/// The lowercased transcripts, by conversation id. The list is filtered on every frame, so each one is put together once and
/// again only after it changed; typing then only compares text.
#[derive(Default)]
struct Texts {
  kept: HashMap<String, (Stamp, String)>,
  /// Conversations whose history is not in memory and has to be read for the search.
  queued: Vec<(Stamp, Conversation)>,
}

/// The texts of the search, and the task that reads those whose history is on disk.
#[derive(Default)]
pub(super) struct ThreadSearch {
  texts: Rc<RefCell<Texts>>,
  /// The running read; `None` once everything queued was read or the search was closed.
  reading: RefCell<Option<Task<()>>>,
}

impl ThreadSearch {
  /// Lets the kept texts go, and stops reading for them.
  pub(super) fn clear(&self) {
    *self.texts.borrow_mut() = Texts::default();
    self.reading.borrow_mut().take();
  }

  /// Whether what was said in `conversation` has `wanted`, which is lowercased. A history that is not in memory is read in the
  /// background, and the list is drawn again once it is there.
  fn said(&self, conversation: &Conversation, wanted: &str, cx: &App) -> bool {
    let last = conversation.items.last().map_or(0, |item| match item {
      ws_conversation::Item::User { text, .. } | ws_conversation::Item::Reply { text, .. } => text.len(),
      _ => 0,
    });
    let stamp = (conversation.items.len(), last, conversation.updated);
    let mut texts = self.texts.borrow_mut();
    let kept = texts.kept.entry(conversation.id.clone()).or_default();
    // A new entry has the stamp of an empty conversation, whose text is empty too.
    if kept.0 == stamp {
      return kept.1.contains(wanted);
    }
    if conversation.items.is_loaded() {
      *kept = (stamp, conversation.search_text());
      return kept.1.contains(wanted);
    }
    // The stamp is taken at once, so that the next frame does not queue it again; the text before it still matches meanwhile.
    kept.0 = stamp;
    let found = kept.1.contains(wanted);
    // The copy of an unread history shares nothing with it, so what is read for it is dropped with the copy.
    texts.queued.push((stamp, conversation.clone()));
    drop(texts);
    self.read_queued(cx);
    found
  }

  /// Reads what is queued, off the interface thread, unless that is under way already.
  fn read_queued(&self, cx: &App) {
    let mut reading = self.reading.borrow_mut();
    if reading.as_ref().is_some_and(|task| !task.is_ready()) {
      return;
    }
    let texts = self.texts.clone();
    *reading = Some(cx.spawn(async move |cx| loop {
      // Taken when the task runs, so that everything queued by one filtering of the list is read in one go.
      let queued = std::mem::take(&mut texts.borrow_mut().queued);
      if queued.is_empty() {
        break;
      }
      let read = cx
        .background_executor()
        .spawn(async move {
          queued.into_iter().map(|(stamp, conversation)| (conversation.id.clone(), (stamp, conversation.search_text()))).collect::<Vec<_>>()
        })
        .await;
      texts.borrow_mut().kept.extend(read);
      cx.update(|cx| cx.refresh_windows());
    }));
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
        conversation.own_branch().is_some_and(has) || self.thread_search.said(conversation, wanted, cx)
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
