//! Adding up the memory of process trees.

use ws_process::tree_sizes;

/// A tree counts its root and every descendant, and nothing of its neighbours.
#[test]
fn a_tree_counts_everything_it_started() {
  let table = "  10 1 100\n  11 10 20\n  12 11 3\n  20 1 500\n";
  assert_eq!(tree_sizes(table, &[10, 20, 99]), [123 * 1024, 500 * 1024, 0]);
}
