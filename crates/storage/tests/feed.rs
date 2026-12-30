//! The log of the notification center: what it keeps, counts as unread and brings back from its file.

use ws_storage::{Feed, FeedEntry, FeedKind, KEPT_FEED};

/// An entry about the conversation `id`.
fn entry(id: &str) -> FeedEntry {
  FeedEntry { time: 1, kind: FeedKind::ChatFinished, title: "Fix the build".into(), source: "app".into(), provider: String::new(), target: id.into() }
}

#[test]
fn the_log_survives_its_file_and_keeps_the_newest() {
  let dir = tempfile::tempdir().unwrap();
  let file = dir.path().join("feed.json");
  assert_eq!(Feed::load(&file), Feed::default());
  let mut feed = Feed::default();
  feed.logged.meet("host/owner/name", [("host/owner/name#1", "2026-01-01")].into_iter());
  for index in 0..KEPT_FEED + 3 {
    feed.push(entry(&index.to_string()));
  }
  assert_eq!((feed.entries.len(), feed.unread), (KEPT_FEED, KEPT_FEED));
  assert_eq!(feed.entries[0].target, (KEPT_FEED + 2).to_string());
  feed.save(&file).unwrap();
  assert_eq!(Feed::load(&file), feed);
}

#[test]
fn clearing_keeps_what_was_logged() {
  let mut feed = Feed::default();
  feed.logged.mark("key", "2026-01-01");
  feed.push(entry("a"));
  assert!(feed.mark_read());
  assert!(!feed.mark_read());
  feed.clear();
  assert!(feed.entries.is_empty());
  assert!(!feed.logged.unread("key", "2026-01-01"));
}

#[test]
fn a_later_entry_about_the_same_conversation_replaces_the_earlier_one() {
  let mut feed = Feed::default();
  feed.push(entry("a"));
  feed.push(entry("b"));
  feed.mark_read();
  feed.push(entry("c"));
  // A read entry comes back as new.
  feed.push(FeedEntry { time: 2, kind: FeedKind::ChatStopped, ..entry("a") });
  assert_eq!(feed.entries.iter().map(|entry| entry.target.as_str()).collect::<Vec<_>>(), ["a", "c", "b"]);
  assert_eq!((feed.entries[0].time, feed.unread), (2, 2));
  // An unread one is not counted twice.
  feed.push(entry("c"));
  assert_eq!((feed.entries.len(), feed.unread), (3, 2));
}
