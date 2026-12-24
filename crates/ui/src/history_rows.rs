//! Which commits the History list shows, and under which headings. Computed when the history or the search changes, so that
//! drawing only reads it.

use crate::strings::tr;
use ws_git::CommitInfo;

/// One listed commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryRow {
  /// The place of the commit in the history.
  pub index: usize,
  /// The heading over the row, where a new stretch of the list starts.
  pub heading: Option<&'static str>,
}

/// The heading of the commits that still have to be pushed.
pub const NOT_PUSHED: &str = "Not pushed";

/// The stretch of time a commit of this age in seconds is listed under.
fn period_of(age: i64) -> &'static str {
  const DAY: i64 = 24 * 60 * 60;
  match age {
    ..DAY => tr("historyRowsLast24Hours"),
    age if age < 7 * DAY => tr("historyRowsThisWeek"),
    age if age < 30 * DAY => tr("historyRowsThisMonth"),
    _ => tr("commonOlder"),
  }
}

/// The rows for `query` (matched against message, author and id, ignoring case), narrowed to the commits that are not pushed
/// with `only_unpushed`. `now` is the time in seconds since 1970 that ages are measured from.
pub fn history_rows(commits: &[CommitInfo], query: &str, only_unpushed: bool, now: i64) -> Vec<HistoryRow> {
  let query = query.trim().to_lowercase();
  let mut period = "";
  commits
    .iter()
    .enumerate()
    .filter(|(_, commit)| {
      (!only_unpushed || commit.unpushed)
        && (query.is_empty() || [&commit.summary, &commit.author, &commit.id].iter().any(|text| text.to_lowercase().contains(&query)))
    })
    .map(|(index, commit)| {
      let age = if commit.unpushed { tr(NOT_PUSHED) } else { period_of(now - commit.time) };
      let heading = (age != period).then_some(age);
      period = age;
      HistoryRow { index, heading }
    })
    .collect()
}
