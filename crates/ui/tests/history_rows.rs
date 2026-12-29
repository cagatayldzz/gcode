//! The History list's rows: what a search and the "not pushed" filter keep, the headings, and the cost for a long history.

use std::time::Instant;
use ws_git::CommitInfo;
use ws_ui::history_rows::{history_rows, HistoryRow, NOT_PUSHED};

/// The time the ages are measured from.
const NOW: i64 = 1000 * 24 * 60 * 60;

/// A commit with the given number, message, age in seconds and push state.
fn commit(id: usize, summary: &str, age: i64, unpushed: bool) -> CommitInfo {
  CommitInfo {
    id: format!("{id:040x}"),
    short: format!("{id:07x}"),
    summary: summary.into(),
    parents: vec![format!("{:040x}", id + 1)],
    author: "Test User".into(),
    co_authors: Vec::new(),
    time: NOW - age,
    unpushed,
    tags: Vec::new(),
  }
}

/// The rows as seen at `NOW`, with the days told in UTC.
fn rows(commits: &[CommitInfo], query: &str, only_unpushed: bool) -> Vec<HistoryRow> {
  history_rows(commits, query, only_unpushed, jiff::Timestamp::from_second(NOW).unwrap(), &jiff::tz::TimeZone::UTC)
}

#[test]
fn headings_start_each_stretch_of_the_list() {
  // One local commit, five that fill "Recent", then one of yesterday and one far older.
  let mut commits = vec![commit(1, "local", 10, true)];
  commits.extend((2..7).map(|id| commit(id, "recent", id as i64 * 100, false)));
  commits.extend([commit(7, "yesterday", 24 * 60 * 60, false), commit(8, "old", NOW, false)]);
  let headings: Vec<_> = rows(&commits, "", false).into_iter().map(|row| row.heading).collect();
  assert_eq!(headings, [Some(NOT_PUSHED), Some("Recent"), None, None, None, None, Some("Yesterday"), Some("Older")]);
}

#[test]
fn search_and_filter_keep_the_places_in_the_history() {
  let commits = [commit(1, "Fix the parser", 10, true), commit(2, "Add docs", 20, false), commit(3, "fix docs", 30, false)];
  let found: Vec<_> = rows(&commits, " FIX ", false).into_iter().map(|row| row.index).collect();
  assert_eq!(found, [0, 2]);
  let local: Vec<_> = rows(&commits, "", true).into_iter().map(|row| row.index).collect();
  assert_eq!(local, [0]);
}

/// The work done when the history or the search changes, for 5,000 commits. Run with `--ignored --nocapture`.
#[test]
#[ignore]
fn five_thousand_commits_benchmark() {
  let commits: Vec<_> = (0..5000).map(|index| commit(index, "Change something in the project", index as i64 * 600, false)).collect();
  let start = Instant::now();
  let links: Vec<(&str, Vec<&str>)> =
    commits.iter().map(|commit| (commit.id.as_str(), commit.parents.iter().map(String::as_str).collect())).collect();
  let placed = ws_git::lay_out(&links);
  println!("lay out {} commits: {:?}", placed.len(), start.elapsed());
  for query in ["", "something", "nothing matches this"] {
    let start = Instant::now();
    let found = rows(&commits, query, false);
    println!("rows for {query:?}: {} in {:?}", found.len(), start.elapsed());
  }
}
