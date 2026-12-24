//! The types every service's issues are turned into, and the filter of the list.

/// Which issues a list holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
  #[default]
  Open,
  Closed,
  All,
}

impl State {
  /// The state named as the command line and the panel word it; `None` for another word.
  pub fn parse(word: &str) -> Option<State> {
    match word {
      "open" => Some(State::Open),
      "closed" => Some(State::Closed),
      "all" => Some(State::All),
      _ => None,
    }
  }

  /// The word for the state.
  pub fn word(self) -> &'static str {
    match self {
      State::Open => "open",
      State::Closed => "closed",
      State::All => "all",
    }
  }
}

/// Why an issue is closed. Only GitHub keeps it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
  Completed,
  NotPlanned,
  Duplicate,
}

impl Reason {
  /// The reason named as `gh issue close --reason` words it.
  pub fn parse(word: &str) -> Option<Reason> {
    match word.to_lowercase().replace(['-', '_', ' '], "").as_str() {
      "completed" => Some(Reason::Completed),
      "notplanned" => Some(Reason::NotPlanned),
      "duplicate" => Some(Reason::Duplicate),
      _ => None,
    }
  }

  /// The word GitHub's interface takes.
  pub(crate) fn api(self) -> &'static str {
    match self {
      Reason::Completed => "completed",
      Reason::NotPlanned => "not_planned",
      Reason::Duplicate => "duplicate",
    }
  }
}

/// An issue of GitHub or GitLab, or a work item of Azure Boards.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Issue {
  /// The number in the repository (`#50`); the id of a work item.
  pub number: u64,
  pub title: String,
  pub body: String,
  pub author: String,
  /// Where the service shows it.
  pub url: String,
  pub open: bool,
  /// Why it was closed (`completed`, `not_planned`, `duplicate`), or the state a work item is in; empty when not known.
  pub state_reason: String,
  /// Whether its conversation is locked.
  pub locked: bool,
  pub labels: Vec<String>,
  pub comments: u64,
  /// When it was created, updated and closed, as the service words it.
  pub created: String,
  pub updated: String,
  pub closed: String,
  /// The people it is assigned to.
  pub assignees: Vec<String>,
  /// The milestone it belongs to; empty for none.
  pub milestone: String,
  /// The kind of a work item (`Bug`, `Task`); empty on GitHub and GitLab.
  pub kind: String,
  /// What only a pull request (a merge request on GitLab) has; `None` for an issue.
  pub pull: Option<Pull>,
}

/// The part of a pull request that an issue does not have. The rest (number, title, text, people, labels) is in [`Issue`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pull {
  pub merged: bool,
  pub draft: bool,
  /// The people asked to review it.
  pub reviewers: Vec<String>,
  /// The branch that is offered and the branch it goes into.
  pub source: String,
  pub target: String,
}

/// A comment under an issue.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Comment {
  /// What the service numbers it with, which the commands that change a comment take.
  pub id: String,
  pub author: String,
  pub body: String,
  /// When it was written, as the service words it.
  pub created: String,
}

/// A label of a repository.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Label {
  pub name: String,
  /// Six hexadecimal digits; empty when the service has none.
  pub color: String,
  pub description: String,
}

/// A milestone of a repository, or an iteration of an Azure Boards project.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Milestone {
  /// What the service identifies it with: the number on GitHub, the id on GitLab, the iteration path on Azure Boards.
  pub id: String,
  pub title: String,
  pub description: String,
  pub open: bool,
  /// The due date as the service words it; empty for none.
  pub due: String,
}

/// The issues a list found, and whether the service was read to its end.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
  pub issues: Vec<Issue>,
  /// The scan stopped at its cap (the newest 1000 issues) before the limit was reached and while the service still had more, so older
  /// issues were not looked at. An empty or short list with this set is not proof that nothing else matches.
  pub incomplete: bool,
}

/// What a list asks for. Every filter is optional.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
  pub state: State,
  pub assignee: Option<String>,
  pub author: Option<String>,
  pub labels: Vec<String>,
  /// The title of a milestone, or `none` for issues without one.
  pub milestone: Option<String>,
  /// Words that the title, the number, the author or the text must contain, and `label:`, `assignee:`, `author:` or `milestone:` filters.
  pub search: String,
  /// The most issues to return.
  pub limit: usize,
}

impl Default for Query {
  /// The open issues, up to 100.
  fn default() -> Self {
    Self { state: State::Open, assignee: None, author: None, labels: Vec::new(), milestone: None, search: String::new(), limit: 100 }
  }
}

/// A new issue.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NewIssue {
  pub title: String,
  pub body: String,
  pub labels: Vec<String>,
  pub assignees: Vec<String>,
  /// The title of an existing milestone; empty for none.
  pub milestone: String,
  /// The kind of work item (Azure Boards only); empty means a Task.
  pub kind: String,
}

/// What to change in an issue; what is `None` or empty stays as it is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Edit {
  pub title: Option<String>,
  pub body: Option<String>,
  pub add_labels: Vec<String>,
  pub remove_labels: Vec<String>,
  pub add_assignees: Vec<String>,
  pub remove_assignees: Vec<String>,
  /// The title of an existing milestone; an empty text takes the issue out of its milestone.
  pub milestone: Option<String>,
}

impl Edit {
  /// Whether there is nothing to change.
  pub fn is_empty(&self) -> bool {
    *self == Edit::default()
  }
}

/// The words of `search`, where a word may be `key:value` and a value may be in quotes (`label:"good first issue"`).
fn words(search: &str) -> Vec<String> {
  let (mut words, mut word, mut quoted) = (Vec::new(), String::new(), false);
  for ch in search.chars() {
    match ch {
      '"' => quoted = !quoted,
      ch if ch.is_whitespace() && !quoted => {
        if !word.is_empty() {
          words.push(std::mem::take(&mut word));
        }
      }
      ch => word.push(ch),
    }
  }
  if !word.is_empty() {
    words.push(word);
  }
  words
}

/// Whether `issue` passes `search`: every `label:`, `assignee:`, `author:` and `milestone:` word must match, and every other word must
/// be in the title, the number (`#12` or `12`), the author or the text. An empty search passes everything.
pub fn matches(issue: &Issue, search: &str) -> bool {
  words(search).iter().all(|word| {
    let lower = word.to_lowercase();
    let has = |list: &[String], wanted: &str| list.iter().any(|name| name.to_lowercase() == wanted);
    match lower.split_once(':') {
      Some(("label", wanted)) => has(&issue.labels, wanted),
      Some(("assignee", wanted)) => has(&issue.assignees, wanted) || (wanted == "none" && issue.assignees.is_empty()),
      Some(("author", wanted)) => issue.author.to_lowercase() == wanted,
      Some(("milestone", wanted)) => issue.milestone.to_lowercase() == wanted || (wanted == "none" && issue.milestone.is_empty()),
      Some(("state", wanted)) => State::parse(wanted).is_none_or(|state| state == State::All || (state == State::Open) == issue.open),
      _ => {
        let number = format!("#{}", issue.number);
        issue.title.to_lowercase().contains(&lower)
          || number == lower
          || number == format!("#{lower}")
          || issue.author.to_lowercase().contains(&lower)
          || issue.body.to_lowercase().contains(&lower)
      }
    }
  })
}
