//! Pinned branches come first in the branch pickers.

use ws_ui::branch_groups::split_pinned;

#[test]
fn pinned_branches_are_listed_once_in_the_order_they_were_pinned() {
  let branches = vec!["a", "release", "b", "staging"];
  let pinned = ["staging".to_string(), "gone".to_string(), "release".to_string()];
  let (first, rest) = split_pinned(branches, |name| name, &pinned);
  assert_eq!(first, ["staging", "release"]);
  assert_eq!(rest, ["a", "b"]);
}
