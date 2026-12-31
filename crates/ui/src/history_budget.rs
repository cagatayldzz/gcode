//! How much history the conversations that are not on screen may keep in memory. Those looked at most recently keep theirs, so
//! that going back and forth between them costs nothing; the others read it again when they are opened.

use gpui_kit::Global;

/// The most bytes of history the conversations off screen keep together.
pub const HISTORY_BUDGET: usize = 16 << 20;

/// Replaces [`HISTORY_BUDGET`] while it is set; tests set a small one, so that a few short conversations exceed it.
pub struct HistoryBudget(pub usize);

impl Global for HistoryBudget {}

/// Which to let go of, given the visit and the bytes of each conversation off screen: those never looked at, and then every one
/// older than the point where the recent ones fill the budget.
pub fn released(histories: &[(u64, usize)], budget: usize) -> Vec<usize> {
  let mut order: Vec<usize> = (0..histories.len()).collect();
  order.sort_by_key(|at| std::cmp::Reverse(histories[*at].0));
  let mut kept = 0_usize;
  order.retain(|at| {
    let (visited, bytes) = histories[*at];
    kept = kept.saturating_add(bytes);
    visited == 0 || kept > budget
  });
  order
}
