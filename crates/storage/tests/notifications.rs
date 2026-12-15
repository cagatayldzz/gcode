//! Checks the bounds, persistence and dismissal of the notification history.

use ws_storage::{NotificationHistory, KEPT_NOTIFICATIONS, LONGEST_MESSAGE};

#[test]
fn the_history_is_bounded_newest_first_and_survives_a_restart() {
  let dir = tempfile::tempdir().unwrap();
  let file = dir.path().join("notifications.json");
  let mut history = NotificationHistory::default();
  for number in 0..KEPT_NOTIFICATIONS + 10 {
    history.push(number as u64, &format!("failure {number}"));
  }
  assert_eq!(history.notices.len(), KEPT_NOTIFICATIONS);
  assert_eq!(history.notices[0].message, format!("failure {}", KEPT_NOTIFICATIONS + 9));
  history.save(&file).unwrap();
  assert_eq!(NotificationHistory::load(&file), history);
}

#[test]
fn messages_are_cut_and_notifications_can_be_dismissed() {
  let mut history = NotificationHistory::default();
  history.push(1, &"x".repeat(LONGEST_MESSAGE + 50));
  history.push(2, "second");
  assert_eq!(history.notices[1].message.chars().count(), LONGEST_MESSAGE);
  assert!(history.dismiss(0));
  assert!(!history.dismiss(5));
  assert_eq!(history.notices.len(), 1);
  history.clear();
  assert!(history.notices.is_empty());
}

#[test]
fn a_damaged_file_gives_an_empty_history() {
  let dir = tempfile::tempdir().unwrap();
  let file = dir.path().join("notifications.json");
  std::fs::write(&file, "{ torn").unwrap();
  assert!(NotificationHistory::load(&file).notices.is_empty());
}
