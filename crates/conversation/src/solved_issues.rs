//! The issues the replies of a conversation name as solved, and what was done about each on the hosting service. Nothing here
//! asks an assistant or a model: the numbers are read from the replies and the app itself comments and closes.

use crate::Item;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The start of the line in which a reply names the issues it solved, in lower case.
const SOLVED: &str = "solved issues:";

/// Where the report of one solved issue stands. An issue without one still waits for a push.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum IssueReport {
  /// The work was pushed in `commit`; the issue is to be commented and closed.
  Due { commit: String },
  /// The issue is closed.
  Closed { commit: String },
  /// The issue could not be closed; the user can try again.
  Failed {
    commit: String,
    error: String,
    /// The service was not reached or could not answer, so the app tries again by itself, also after a restart.
    #[serde(default)]
    unreached: bool,
  },
}

/// What is saved with the conversation about its solved issues.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SolvedIssues {
  /// The commit of the pushed default branch at the last look, so that only a push made since closes anything by itself. Empty
  /// after a push of the app's own, which any commit differs from.
  pub seen: Option<String>,
  /// The issues a push has reached, by number.
  pub reports: BTreeMap<u64, IssueReport>,
}

// The steps of a report: noting a push, handing out what is due and taking the answer.
impl SolvedIssues {
  /// Whether there is nothing to save.
  pub fn is_empty(&self) -> bool {
    *self == Self::default()
  }

  /// Marks `numbers` as due with `commit`. Failed ones are tried again only with `retry`, and closed ones never.
  pub fn arm(&mut self, numbers: impl IntoIterator<Item = u64>, commit: &str, retry: bool) {
    for number in numbers {
      let open = match self.reports.get(&number) {
        None => true,
        Some(IssueReport::Failed { .. }) => retry,
        Some(IssueReport::Due { .. } | IssueReport::Closed { .. }) => false,
      };
      if open {
        self.reports.insert(number, IssueReport::Due { commit: commit.to_string() });
      }
    }
  }

  /// The issues to report now, each with its commit.
  pub fn due(&self) -> Vec<(u64, String)> {
    let due = self.reports.iter().filter_map(|(number, report)| match report {
      IssueReport::Due { commit } => Some((*number, commit.clone())),
      _ => None,
    });
    due.collect()
  }

  /// Takes in how the report of an issue went.
  pub fn record(&mut self, number: u64, commit: String, error: Option<String>) {
    let report = match error {
      Some(error) => IssueReport::Failed { commit, error, unreached: false },
      None => IssueReport::Closed { commit },
    };
    self.reports.insert(number, report);
  }

  /// Takes in a report that did not get through and is worth making again by itself.
  pub fn record_unreached(&mut self, number: u64, commit: String, error: String) {
    self.reports.insert(number, IssueReport::Failed { commit, error, unreached: true });
  }

  /// Makes failed reports due again and says whether any was. With `refused` also those the service turned down, as when the
  /// account was connected anew.
  pub fn retry_failed(&mut self, refused: bool) -> bool {
    let mut any = false;
    for report in self.reports.values_mut() {
      if let IssueReport::Failed { commit, unreached, .. } = report {
        if *unreached || refused {
          *report = IssueReport::Due { commit: std::mem::take(commit) };
          any = true;
        }
      }
    }
    any
  }
}

/// The issues named on the lines `Solved issues: #2, #82` of the replies. Messages sent to the assistant, quotes and code blocks
/// are not read, and a line with anything but numbers after the colon is prose about the format rather than a report: a wrong
/// number would close someone's issue.
pub fn solved_issues(items: &[Item]) -> BTreeSet<u64> {
  let mut solved = BTreeSet::new();
  for item in items {
    let Item::Reply { text, .. } = item else { continue };
    let mut fenced = false;
    for line in text.lines() {
      if line.trim_start().starts_with("```") {
        fenced = !fenced;
      } else if !fenced && !line.trim_start().starts_with('>') {
        solved.extend(listed(line).unwrap_or_default());
      }
    }
  }
  solved
}

/// The numbers of a report line; `None` for any other line.
fn listed(line: &str) -> Option<Vec<u64>> {
  // Assistants often set such a line in bold, in a list or as a heading.
  let line = line.trim_start_matches(|c: char| c.is_whitespace() || "*_-#".contains(c));
  let rest = line.get(..SOLVED.len()).filter(|start| start.eq_ignore_ascii_case(SOLVED)).map(|_| &line[SOLVED.len()..])?;
  // A remark in parentheses may follow a number.
  let mut depth = 0_usize;
  let plain: String = rest
    .chars()
    .filter(|c| match c {
      '(' => {
        depth += 1;
        false
      }
      ')' => {
        depth = depth.saturating_sub(1);
        false
      }
      _ => depth == 0,
    })
    .collect();
  plain
    .split(|c: char| c.is_whitespace() || c == ',')
    .map(|word| word.trim_matches(['*', '_', '.', ';']))
    .filter(|word| !word.is_empty() && !word.eq_ignore_ascii_case("and"))
    .map(|word| word.strip_prefix('#')?.parse().ok())
    .collect()
}
