//! Messages that were written but not sent, from the first letter to the saved file.

use ws_conversation::{load_drafts, remove, save_draft, TaskContext, ThreadDraft};

/// A draft comes back from its file as it was left, and is gone once it is removed.
#[test]
fn a_draft_is_kept_until_it_is_removed() {
  let folder = tempfile::tempdir().unwrap();
  let mut draft = ThreadDraft::new();
  assert!(draft.is_empty());
  assert!(draft.revise(ThreadDraft {
    project: "project".into(),
    text: "Fix the build".into(),
    attachments: vec!["shot.png".into()],
    assistant: "helper".into(),
    account: Some(String::new()),
    ..ThreadDraft::default()
  }));
  save_draft(folder.path(), &draft).unwrap();
  assert_eq!(load_drafts(folder.path()), vec![draft.clone()]);
  remove(folder.path(), &draft.id).unwrap();
  assert!(load_drafts(folder.path()).is_empty());
}

/// Taking over the same content changes nothing, so an opened draft keeps its id and its place in the list.
#[test]
fn only_a_real_change_moves_a_draft() {
  let mut draft = ThreadDraft { updated: 5, text: "Hello".into(), ..ThreadDraft::new() };
  let id = draft.id.clone();
  assert!(!draft.revise(ThreadDraft { text: "Hello".into(), ..ThreadDraft::default() }));
  assert_eq!((draft.updated, &draft.id), (5, &id));
  assert!(draft.revise(ThreadDraft { text: "Hello there".into(), ..ThreadDraft::default() }));
  assert!(draft.updated > 5 && draft.id == id);
}

/// The first written line names a draft; one with pictures alone gets a general name.
#[test]
fn a_draft_is_named_by_its_first_line() {
  let named = |text: &str| ThreadDraft { text: text.into(), ..ThreadDraft::default() }.title();
  assert_eq!(named("\n  Fix the build\nplease"), "Fix the build");
  assert_eq!(named("\n \nFix \t the   build "), "Fix the build");
  assert_eq!(named("  "), "New thread");
}

/// An unsent message can hold sensitive text, so only its owner may read the file.
#[cfg(unix)]
#[test]
fn a_saved_draft_is_readable_by_its_owner_alone() {
  use std::os::unix::fs::PermissionsExt as _;
  let folder = tempfile::tempdir().unwrap();
  let draft = ThreadDraft { text: "Fix the build".into(), ..ThreadDraft::new() };
  save_draft(folder.path(), &draft).unwrap();
  let file = folder.path().join(format!("{}.json", draft.id));
  assert_eq!(std::fs::metadata(file).unwrap().permissions().mode() & 0o777, 0o600);
}

#[test]
fn writing_on_in_a_draft_keeps_when_it_was_begun() {
  let mut draft = ThreadDraft { created: 3, updated: 5, ..ThreadDraft::new() };
  assert!(draft.revise(ThreadDraft { text: "Hello".into(), ..ThreadDraft::default() }));
  assert_eq!(draft.started(), 3);

  // A draft saved before the beginning was kept settles on its last change.
  let mut older = ThreadDraft { created: 0, updated: 5, ..ThreadDraft::new() };
  assert!(older.revise(ThreadDraft { text: "Hello".into(), ..ThreadDraft::default() }));
  assert_eq!(older.started(), 5);
}

#[test]
fn an_added_issue_leads_the_message_and_keeps_the_draft() {
  let context =
    TaskContext { number: 7, title: "A crash".into(), text: "Issue #7: https://example.com/o/n/issues/7".into(), ..TaskContext::default() };
  assert_eq!(context.message("  "), context.text);
  assert_eq!(context.message("Only the parser"), format!("{}\n\nOnly the parser", context.text));
  let draft = ThreadDraft { context: Some(context), ..ThreadDraft::default() };
  assert!(!draft.is_empty());
  assert_eq!(draft.title(), "A crash");
}
