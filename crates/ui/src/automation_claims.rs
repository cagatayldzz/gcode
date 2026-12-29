//! Keeps two conversations from working on the same issue. A run of an automation is told which issues are taken and to name the
//! ones it picks, in a line that the runs after it are read for. An issue stays open until its work is merged, so without this
//! each run would find the same ones again.

use std::collections::BTreeSet;

use ws_conversation::{named_issues, Item};

/// What is added under the prompt of every run.
const NOTE: &str = include_str!("automation_claims.md");

/// The start of the line in which a reply names the issues it takes, as the note asks for it, in lower case.
const CLAIM: &str = "claimed issues:";

/// The prompt of a run, followed by the issues that are `taken` and how to name its own.
pub fn prompt_with_claims(prompt: &str, taken: &BTreeSet<u64>) -> String {
  let listed = taken.iter().map(|number| format!("#{number}")).collect::<Vec<_>>().join(", ");
  let listed = if listed.is_empty() { "none".to_string() } else { listed };
  format!("{prompt}\n\n{}", NOTE.trim_end().replace("{taken}", &listed))
}

/// The issues the replies of a run name as taken. The messages sent to it are not read: they hold the note itself.
pub fn claimed_issues(items: &[Item]) -> impl Iterator<Item = u64> + '_ {
  items
    .iter()
    .filter_map(|item| match item {
      Item::Reply { text, .. } => Some(text),
      _ => None,
    })
    .flat_map(|text| text.lines())
    .filter_map(|line| {
      // Assistants often set such a line in bold, in a list or as a heading.
      let line = line.trim_start_matches(|c: char| c.is_whitespace() || "*_-#>`".contains(c));
      let start = line.get(..CLAIM.len())?;
      start.eq_ignore_ascii_case(CLAIM).then(|| &line[CLAIM.len()..])
    })
    .flat_map(|listed| listed.split('#').skip(1))
    .filter_map(|part| part.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok())
}

/// The issues the first message of a conversation started from an issue names.
pub fn started_from_issues(items: &[Item]) -> impl Iterator<Item = u64> + '_ {
  let first = items.iter().find_map(|item| match item {
    Item::User { text, .. } => Some(text.as_str()),
    _ => None,
  });
  first.into_iter().flat_map(named_issues).map(|issue| issue.number)
}
