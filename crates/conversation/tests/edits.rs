//! Conversations that change one file take turns on it.

use ws_conversation::{parse, reread_line, EditLocks, Event, Turn};

/// The locks of one conversation in the shared folder.
fn locks(folder: &std::path::Path, owner: &str) -> EditLocks {
  EditLocks::new(folder.join("edits"), owner.to_string())
}

#[test]
fn a_file_is_taken_in_the_order_it_was_asked_for() {
  let folder = tempfile::tempdir().unwrap();
  let file = folder.path().join("shared.rs");
  let (mut first, mut second, mut third) = (locks(folder.path(), "a"), locks(folder.path(), "b"), locks(folder.path(), "c"));
  assert_eq!(first.claim(&file, "First"), Turn::Granted);
  assert_eq!(second.claim(&file, "Second"), Turn::Waiting("First".into()));
  assert_eq!(third.claim(&file, "Third"), Turn::Waiting("First".into()));
  assert_eq!(third.claim(&folder.path().join("other.rs"), "Third"), Turn::Granted);
  first.release();
  // The one that came later does not overtake, however it asks.
  assert!(matches!(third.claim(&file, "Third"), Turn::Waiting(_)));
  assert!(matches!(first.claim(&file, "First"), Turn::Waiting(_)));
  assert_eq!(second.claim(&file, "Second"), Turn::Granted);
  assert_eq!(third.claim(&file, "Third"), Turn::Waiting("Second".into()));
  drop(second);
  assert_eq!(third.claim(&file, "Third"), Turn::Granted);
}

#[test]
fn a_conversation_that_leaves_the_line_holds_nobody_up() {
  let folder = tempfile::tempdir().unwrap();
  let file = folder.path().join("shared.rs");
  let (mut first, mut second, mut third) = (locks(folder.path(), "a"), locks(folder.path(), "b"), locks(folder.path(), "c"));
  first.claim(&file, "First");
  second.claim(&file, "Second");
  third.claim(&file, "Third");
  second.forget(&file);
  first.release();
  assert_eq!(third.claim(&file, "Third"), Turn::Granted);
}

#[test]
fn conversations_waiting_for_each_other_are_not_left_waiting() {
  let folder = tempfile::tempdir().unwrap();
  let (one, two, three) = (folder.path().join("1"), folder.path().join("2"), folder.path().join("3"));
  let (mut first, mut second, mut third) = (locks(folder.path(), "a"), locks(folder.path(), "b"), locks(folder.path(), "c"));
  first.claim(&one, "First");
  second.claim(&two, "Second");
  third.claim(&three, "Third");
  assert!(matches!(first.claim(&two, "First"), Turn::Waiting(_)));
  assert!(matches!(second.claim(&three, "Second"), Turn::Waiting(_)));
  assert_eq!(third.claim(&one, "Third"), Turn::Circle);
}

#[test]
fn a_change_is_held_for_an_answer_and_told_to_read_again_after_a_wait() {
  let line = r#"{"type":"control_request","request_id":"r1","request":{"subtype":"hook_callback","callback_id":"edit-gate","input":{"tool_name":"Edit","tool_input":{"file_path":"/p/a.rs"}}}}"#;
  assert_eq!(parse(line), vec![Event::EditRequest { id: "r1".into(), file: "/p/a.rs".into() }]);
  let answer: serde_json::Value = serde_json::from_str(&reread_line("r1", std::path::Path::new("/p/a.rs"))).unwrap();
  assert_eq!(answer["response"]["request_id"], "r1");
  assert_eq!(answer["response"]["response"]["hookSpecificOutput"]["permissionDecision"], "deny");
}
