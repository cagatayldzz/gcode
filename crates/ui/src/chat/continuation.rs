//! What a conversation knows about going on in a terminal instead of the chat.

use super::*;
use crate::strings::tr;
use ws_conversation::{Item, NoticeEvent};

// Handing a conversation to a terminal.
impl Chat {
  /// Whether something of this conversation is under way or waiting, which ending its process would lose.
  pub(crate) fn continuation_busy(&self) -> bool {
    let conversation = &self.conversation;
    conversation.working
      || conversation.pushing
      || !conversation.waiting.is_empty()
      || !self.queued.is_empty()
      || !self.later.texts().is_empty()
      || self.checkpoint.is_some()
      || !self.background_tasks().is_empty()
  }

  /// Ends the chat's process, so that the terminal that resumes the session is its only writer, and says in the transcript
  /// that what follows is not shown here. The draft and everything said stay.
  pub(crate) fn leave_for_terminal(&mut self, cx: &mut Context<Self>) {
    self.end_process();
    self.conversation.items.push(Item::event(NoticeEvent::Continued, tr("continuationNotice")));
    self.changed(cx);
  }
}
