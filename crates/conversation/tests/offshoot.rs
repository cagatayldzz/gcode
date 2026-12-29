//! A conversation an assistant opens from its own.

use std::path::PathBuf;
use ws_conversation::{Conversation, Item};

#[test]
fn an_offshoot_keeps_the_choices_of_its_parent_and_names_it() {
  let mut parent = Conversation::new(PathBuf::from("/project"), PathBuf::from("/project/tree"), "claude");
  (parent.model, parent.mode, parent.account) = (Some("large".into()), Some("plan".into()), Some("work".into()));
  parent.allowed_tools.insert("Bash".into());

  let offshoot = parent.offshoot();

  assert_ne!(offshoot.id, parent.id);
  assert_eq!((&offshoot.project, &offshoot.folder), (&parent.project, &parent.folder));
  assert_eq!((offshoot.model, offshoot.mode, offshoot.account), (parent.model, parent.mode, parent.account));
  assert_eq!(offshoot.started_by, Some(parent.id));
  // What the user allowed in one conversation is not allowed in another.
  assert!(offshoot.allowed_tools.is_empty());
}

#[test]
fn the_latest_answer_holds_only_the_replies_to_the_last_message() {
  let mut conversation = Conversation::default();
  conversation.said("first");
  conversation.items.push(Item::Reply { text: "old".into(), at: 1 });
  conversation.said("second");
  assert_eq!(conversation.latest_answer(), "");
  conversation.items.push(Item::Reply { text: "one".into(), at: 2 });
  conversation.items.push(Item::Reply { text: "two".into(), at: 3 });
  assert_eq!(conversation.latest_answer(), "one\n\ntwo");
}
