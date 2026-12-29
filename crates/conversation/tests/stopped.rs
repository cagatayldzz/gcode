//! Telling a turn that was cut off from one that ended on its own.

use ws_conversation::{Conversation, Event, INTERRUPTED};

/// The end of a turn, with what went wrong if anything did.
fn finished(error: Option<&str>) -> Event {
  Event::Finished { milliseconds: 1, window: None, error: error.map(str::to_string), cost: None }
}

/// An interrupted turn offers to go on until a new message takes the work up; an ordinary failure does not.
#[test]
fn only_a_cut_off_turn_waits_to_be_taken_up() {
  let mut conversation = Conversation::default();
  conversation.said("work");
  conversation.apply(finished(Some(INTERRUPTED)));
  assert!(conversation.stopped_short());

  conversation.said("go on");
  assert!(!conversation.stopped_short());
  conversation.apply(finished(Some("Something else went wrong.")));
  assert!(!conversation.stopped_short());
}

/// A turn held for a limit is still offered after it is saved and read again, whatever words ended it.
#[test]
fn a_held_turn_is_remembered_in_the_saved_conversation() {
  let mut conversation = Conversation::default();
  conversation.said("work");
  conversation.held = true;
  conversation.apply(finished(Some("You've hit your limit.")));
  let saved = serde_json::to_string(&conversation).unwrap();
  let read: Conversation = serde_json::from_str(&saved).unwrap();
  assert!(read.stopped_short());

  conversation.said("go on");
  assert!(!conversation.held);
}
