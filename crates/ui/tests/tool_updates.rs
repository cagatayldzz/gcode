//! The line of the card that offers newer assistant programs.

use ws_ui::update_summary;

/// The card counts what waits, what installs and what is done.
#[test]
fn update_card_summary_follows_the_installation() {
  assert_eq!(update_summary(0, 0, 1), "1 update available");
  assert_eq!(update_summary(0, 0, 2), "2 updates available");
  assert_eq!(update_summary(1, 0, 1), "Updating 1 of 1…");
  assert_eq!(update_summary(1, 1, 2), "Updating 2 of 2…");
  assert_eq!(update_summary(0, 1, 2), "1 update available");
  assert_eq!(update_summary(0, 2, 2), "All updated");
}
