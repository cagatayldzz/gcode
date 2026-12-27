//! Which idle assistants are ended for the limits on their number and memory.

use ws_ui::warm_sessions::{excess, WARM_BUDGET, WARM_LIMIT};

/// Small assistants are bounded by their number alone.
#[test]
fn the_number_of_idle_assistants_stops_growing() {
  for count in [1, 5, 20] {
    assert_eq!(count - excess(&vec![1; count]), count.min(WARM_LIMIT));
  }
}

/// Large ones are ended from the oldest until the rest fit, and the most recently used always stays.
#[test]
fn large_idle_assistants_are_held_to_the_memory_budget() {
  assert_eq!(excess(&[WARM_BUDGET / 2, WARM_BUDGET / 2, WARM_BUDGET / 2]), 1);
  assert_eq!(excess(&[1, WARM_BUDGET * 2]), 1);
  assert_eq!(excess(&[WARM_BUDGET * 2]), 0);
}
