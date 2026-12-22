//! When the message list of a conversation stays at its end.

#[path = "../src/chat/follow.rs"]
mod follow;

use follow::follows_end;

/// A reply that lays out late makes the list longer without moving it, so the end is still followed.
#[test]
fn growing_content_is_followed() {
  assert!(follows_end(true, -100., -100., 900.));
}

/// Scrolling back stops the following, and returning to the end starts it again.
#[test]
fn reading_back_stops_following_until_the_end_is_reached() {
  assert!(!follows_end(true, -500., -460., 500.));
  assert!(!follows_end(false, -460., -460., 500.));
  assert!(follows_end(false, -460., -500., 500.));
}

/// Folding something away moves the offset back but leaves the list at its end.
#[test]
fn shrinking_content_keeps_following() {
  assert!(follows_end(true, -500., -300., 300.));
}
