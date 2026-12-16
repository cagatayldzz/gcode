//! The order of the palette's commands for a typed query. No interface in here, so it is tested alone.

use ws_index::fuzzy::score;

/// What a match in the shown title adds over one in the English title or a keyword.
const IN_TITLE: i32 = 100;

/// What a title that starts with the query adds.
const AT_START: i32 = 200;

/// How well a command answers `query`, or `None` when nothing about it matches. An empty query matches everything alike.
/// The shown title counts most, then its English form, then the keywords.
pub(crate) fn rank(query: &str, title: &str, english: &str, keywords: &[&str]) -> Option<i32> {
  let query = query.trim();
  if query.is_empty() {
    return Some(0);
  }
  let lower = query.to_lowercase();
  let in_title = [title, english].into_iter().filter_map(|text| {
    let bonus = if text.to_lowercase().starts_with(&lower) { AT_START } else { 0 };
    score(query, text).map(|found| found + IN_TITLE + bonus)
  });
  // A keyword has to contain the query as written: scattered letters across keywords mean nothing.
  let keyword = keywords.iter().any(|keyword| keyword.contains(&lower)).then_some(IN_TITLE / 2);
  in_title.chain(keyword).max()
}

/// The positions of the items that match, best first; equal ones keep their order.
pub(crate) fn ranked<T>(items: &[T], rank_of: impl Fn(&T) -> Option<i32>) -> Vec<usize> {
  let mut found: Vec<(i32, usize)> = items.iter().enumerate().filter_map(|(index, item)| Some((rank_of(item)?, index))).collect();
  found.sort_by_key(|&(rank, index)| (std::cmp::Reverse(rank), index));
  found.into_iter().map(|(_, index)| index).collect()
}
