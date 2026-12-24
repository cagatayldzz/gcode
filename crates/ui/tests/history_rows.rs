//! The History list's rows: what a search and the "not pushed" filter keep, the headings, and the cost for a long history.

use std::time::Instant;
use ws_git::CommitInfo;
use ws_ui::history_rows::{history_rows, NOT_PUSHED};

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

#[test]
fn headings_start_each_stretch_of_the_list() {
  let commits = [commit(1, "local", 10, true), commit(2, "today", 100, false), commit(3, "also today", 200, false), commit(4, "old", NOW, false)];
  let headings: Vec<_> = history_rows(&commits, "", false, NOW).into_iter().map(|row| row.heading).collect();
  assert_eq!(headings, [Some(NOT_PUSHED), Some("Last 24 hours"), None, Some("Older")]);
}

#[test]
fn search_and_filter_keep_the_places_in_the_history() {
  let commits = [commit(1, "Fix the parser", 10, true), commit(2, "Add docs", 20, false), commit(3, "fix docs", 30, false)];
  let found: Vec<_> = history_rows(&commits, " FIX ", false, NOW).into_iter().map(|row| row.index).collect();
  assert_eq!(found, [0, 2]);
  let local: Vec<_> = history_rows(&commits, "", true, NOW).into_iter().map(|row| row.index).collect();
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
    let rows = history_rows(&commits, query, false, NOW);
    println!("rows for {query:?}: {} in {:?}", rows.len(), start.elapsed());
  }
}
