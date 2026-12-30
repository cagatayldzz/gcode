//! The note under the prompt of a run of an automation, and what is read back from its replies. It asks for a name for the
//! conversation, and keeps two conversations from working on the same issue: a run is told which issues are taken and to name the
//! ones it picks, in a line that the runs after it are read for. An issue stays open until its work is merged, so without this
//! each run would find the same ones again.

use std::collections::BTreeSet;

use ws_conversation::{named_issues, solved_issues, Item};

/// What is added under the prompt of every run.
const NOTE: &str = include_str!("automation_claims.md");

/// The start of the line in which a reply names the issues it takes, as the note asks for it, in lower case.
const CLAIM: &str = "claimed issues:";

/// The start of the line in which a reply names its conversation, as the note asks for it, in lower case.
const TITLE: &str = "title:";

/// The prompt of a run, followed by the issues that are `taken` and how to name its own.
pub fn prompt_with_claims(prompt: &str, taken: &BTreeSet<u64>) -> String {
  let listed = taken.iter().map(|number| format!("#{number}")).collect::<Vec<_>>().join(", ");
  let listed = if listed.is_empty() { "none".to_string() } else { listed };
  format!("{prompt}\n\n{}", NOTE.trim_end().replace("{taken}", &listed))
}

/// What follows `start` on a line of a reply that begins with it, whatever its case.
fn after<'a>(line: &'a str, start: &str) -> Option<&'a str> {
  // Assistants often set such a line in bold, in a list or as a heading.
  let line = line.trim_start_matches(|c: char| c.is_whitespace() || "*_-#>`".contains(c));
  line.get(..start.len())?.eq_ignore_ascii_case(start).then(|| &line[start.len()..])
}

/// The lines of the replies. The messages sent to a run are not read: they hold the note itself.
fn reply_lines(items: &[Item]) -> impl Iterator<Item = &str> {
  items
    .iter()
    .filter_map(|item| match item {
      Item::Reply { text, .. } => Some(text),
      _ => None,
    })
    .flat_map(|text| text.lines())
}

/// The name the latest reply that gives one gives its conversation.
pub fn given_title(items: &[Item]) -> Option<String> {
  let named = reply_lines(items).filter_map(|line| {
    // The marks around the words are dropped, but not the number sign of an issue they begin with.
    let title = after(line, TITLE)?.trim_start_matches(|c: char| c.is_whitespace() || "*_`\"'".contains(c));
    let title = title.trim_end_matches(|c: char| c.is_whitespace() || "*_`\"'.".contains(c));
    (!title.is_empty()).then(|| title.chars().take(80).collect())
  });
  named.last()
}

/// The issues named in the lines of the replies that begin with `start`.
fn listed_issues<'a>(items: &'a [Item], start: &'static str) -> impl Iterator<Item = u64> + 'a {
  reply_lines(items)
    .filter_map(move |line| after(line, start))
    .flat_map(|listed| listed.split('#').skip(1))
    .filter_map(|part| part.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok())
}

/// The issues the replies of a run name as taken.
pub fn claimed_issues(items: &[Item]) -> impl Iterator<Item = u64> + '_ {
  listed_issues(items, CLAIM)
}

/// The issues a run holds: those it claimed and those it solved. A reply may leave out the claim and only report what it solved,
/// and that work must not be done a second time either.
pub fn held_issues(items: &[Item]) -> BTreeSet<u64> {
  claimed_issues(items).chain(solved_issues(items)).collect()
}

/// What became of the issues of a run: those its replies name as solved, and those it took and has not named so.
pub fn run_issues(items: &[Item]) -> (BTreeSet<u64>, BTreeSet<u64>) {
  let solved = solved_issues(items);
  let unsolved = claimed_issues(items).filter(|number| !solved.contains(number)).collect();
  (solved, unsolved)
}

/// The issues the first message of a conversation started from an issue names.
pub fn started_from_issues(items: &[Item]) -> impl Iterator<Item = u64> + '_ {
  let first = items.iter().find_map(|item| match item {
    Item::User { text, .. } => Some(text.as_str()),
    _ => None,
  });
  first.into_iter().flat_map(named_issues).map(|issue| issue.number)
}
