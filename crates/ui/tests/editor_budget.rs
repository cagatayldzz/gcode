//! Checks the budget of inactive editor state.

use ws_ui::editor_budget::{may_evict, over_budget, MAX_READY_BYTES, MAX_READY_FILES};

#[test]
fn either_the_count_or_the_text_can_exceed_the_budget() {
  assert!(!over_budget(MAX_READY_FILES, MAX_READY_BYTES));
  assert!(over_budget(MAX_READY_FILES + 1, 0));
  assert!(over_budget(2, MAX_READY_BYTES + 1));
}

/// Unsaved text and what is on screen are never dropped.
#[test]
fn only_inactive_saved_files_are_evicted() {
  assert!(may_evict(false, false, false));
  assert!(!may_evict(true, false, false) && !may_evict(false, true, false) && !may_evict(false, false, true));
}
