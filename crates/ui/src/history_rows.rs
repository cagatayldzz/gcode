//! Which commits the History list shows, and under which headings. Computed when the history or the search changes, so that
//! drawing only reads it.

use crate::{strings::tr, time_periods::row_heading};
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

/// The rows for `query` (matched against message, author and id, ignoring case), narrowed to the commits that are not pushed
/// with `only_unpushed`. After what still has to be pushed come the newest commits, then the rest by the calendar days of `zone`
/// as seen at `now`.
pub fn history_rows(commits: &[CommitInfo], query: &str, only_unpushed: bool, now: jiff::Timestamp, zone: &jiff::tz::TimeZone) -> Vec<HistoryRow> {
  let query = query.trim().to_lowercase();
  let mut section = "";
  let mut pushed = 0;
  commits
    .iter()
    .enumerate()
    .filter(|(_, commit)| {
      (!only_unpushed || commit.unpushed)
        && (query.is_empty() || [&commit.summary, &commit.author, &commit.id].iter().any(|text| text.to_lowercase().contains(&query)))
    })
    .map(|(index, commit)| {
      // What is not pushed does not take a place among the recent ones: it already has its own heading.
      let next = if commit.unpushed {
        tr(NOT_PUSHED)
      } else {
        let place = pushed;
        pushed += 1;
        row_heading(place, Some(commit.time), now, zone)
      };
      let heading = (next != section).then_some(next);
      section = next;
      HistoryRow { index, heading }
    })
    .collect()
}
