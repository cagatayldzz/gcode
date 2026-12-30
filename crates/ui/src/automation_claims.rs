//! The note under the prompt of a run of an automation, and what is read back from its replies. It asks for a name for the
//! conversation, and keeps two conversations from working on the same issue: a run is told which issues are taken and to name the
//! ones it picks, in a line that the runs after it are read for. An issue stays open until its work is merged, so without this
//! each run would find the same ones again.

use std::collections::BTreeSet;

use ws_conversation::{named_issues, solved_issues, Item};

/// What is added under the prompt of every run.
const NOTE: &str = include_str!("automation_claims.md");

/// The first message of a conversation that solves one group of a run.
const GROUP_PROMPT: &str = include_str!("automation_group.md");

/// The start of the line that names a group of issues, in lower case.
const GROUP: &str = "issue group:";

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
  reply_lines(items).filter_map(move |line| after(line, start)).flat_map(numbers)
}

/// The issues the replies of a run name as taken.
pub fn claimed_issues(items: &[Item]) -> impl Iterator<Item = u64> + '_ {
  listed_issues(items, CLAIM)
}

/// Issues that a run found to belong together.
#[derive(Debug, PartialEq, Eq)]
pub struct IssueGroup {
  /// The numbers of the issues.
  pub numbers: Vec<u64>,
  /// What they have in common, which names the conversation that solves them.
  pub title: String,
}

/// How many conversations one run may open: one for each issue, where duplicates count as one.
const GROUPS: usize = 5;

/// How many duplicates of one issue a conversation may take.
const GROUP_SIZE: usize = 5;

/// The numbers written as `#N` in `listed`.
fn numbers(listed: &str) -> impl Iterator<Item = u64> + '_ {
  listed.split('#').skip(1).filter_map(|part| part.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok())
}

/// The groups the latest answer names, held to the limits whatever the reply says.
pub fn issue_groups(items: &[Item]) -> Vec<IssueGroup> {
  // Only the turn after the last message counts, so that a follow-up does not bring back the groups of an earlier answer.
  let start = items.iter().rposition(|item| matches!(item, Item::User { .. })).map_or(0, |at| at + 1);
  let groups = reply_lines(&items[start..]).filter_map(|line| {
    let listed = after(line, GROUP)?;
    let (listed, title) = listed.split_once('—').or_else(|| listed.split_once(" - ")).unwrap_or((listed, ""));
    let numbers: Vec<u64> = numbers(listed).take(GROUP_SIZE).collect();
    let title = title.trim_matches(|c: char| c.is_whitespace() || "*_`\"'.".contains(c));
    let title = match title {
      "" => numbers.iter().map(|number| format!("#{number}")).collect::<Vec<_>>().join(", "),
      title => title.chars().take(80).collect(),
    };
    (!numbers.is_empty()).then_some(IssueGroup { numbers, title })
  });
  groups.take(GROUPS).collect()
}

/// The first message of the conversation that solves the issues `group`.
pub fn group_prompt(group: &[u64], title: &str) -> String {
  let listed = group.iter().map(|number| format!("#{number}")).collect::<Vec<_>>().join(", ");
  GROUP_PROMPT.trim_end().replace("{issues}", &listed).replace("{title}", title)
}

/// The issues a conversation was opened for by a run, read from the first line of its first message.
fn group_of(items: &[Item]) -> impl Iterator<Item = u64> + '_ {
  let first = items.iter().find_map(|item| match item {
    Item::User { text, .. } => text.lines().next(),
    _ => None,
  });
  first.and_then(|line| after(line, GROUP)).into_iter().flat_map(numbers)
}

/// The issues a run holds: those it was opened for, those it claimed and those it solved. A reply may leave out the claim and only report what it solved,
/// and that work must not be done a second time either.
pub fn held_issues(items: &[Item]) -> BTreeSet<u64> {
  group_of(items).chain(claimed_issues(items)).chain(solved_issues(items)).collect()
}

/// What became of the issues of a run: those its replies name as solved, and those it took and has not named so.
pub fn run_issues(items: &[Item]) -> (BTreeSet<u64>, BTreeSet<u64>) {
  let solved = solved_issues(items);
  let unsolved = group_of(items).chain(claimed_issues(items)).filter(|number| !solved.contains(number)).collect();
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
