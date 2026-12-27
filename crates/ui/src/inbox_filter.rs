//! Which items of the inbox are listed: the choices of its filter menu and search field, apart from the interface that shows them.

use ws_tracker::Issue;

/// Where an item of the inbox stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemState {
  Open,
  /// An open pull request that is not ready for review.
  Draft,
  /// Closed without being merged.
  Closed,
  Merged,
}

impl ItemState {
  /// The state of an issue or pull request.
  pub fn of(issue: &Issue) -> Self {
    match &issue.pull {
      Some(pull) if pull.merged => Self::Merged,
      Some(pull) if issue.open && pull.draft => Self::Draft,
      _ if issue.open => Self::Open,
      _ => Self::Closed,
    }
  }
}

/// How recently an item has to have changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Since {
  #[default]
  Any,
  Day,
  Week,
  Month,
}

impl Since {
  /// The longest ago an item may have changed, in seconds.
  fn limit(self) -> Option<u64> {
    const DAY: u64 = 24 * 60 * 60;
    match self {
      Self::Any => None,
      Self::Day => Some(DAY),
      Self::Week => Some(7 * DAY),
      Self::Month => Some(30 * DAY),
    }
  }
}

/// The choices of the filter menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filter {
  pub assigned_to_me: bool,
  pub since: Since,
  /// The states that are listed.
  pub states: Vec<ItemState>,
  pub issues: bool,
  pub pulls: bool,
  /// The projects that are listed, by name; empty lists all of them.
  pub projects: Vec<String>,
}

impl Default for Filter {
  /// Open issues and pull requests, drafts included, of every project.
  fn default() -> Self {
    Self {
      assigned_to_me: false,
      since: Since::Any,
      states: vec![ItemState::Open, ItemState::Draft],
      issues: true,
      pulls: true,
      projects: Vec::new(),
    }
  }
}

/// What the filter is asked about one item.
pub struct Subject<'a> {
  pub issue: &'a Issue,
  pub project: &'a str,
  /// The connected account's name in the item's service.
  pub me: &'a str,
  /// Seconds since the item changed; `None` when the service's date could not be read.
  pub age: Option<u64>,
}

// The choices the menu makes, and what they let through.
impl Filter {
  /// Adds the state to the listed ones, or takes it out.
  pub fn toggle_state(&mut self, state: ItemState) {
    match self.states.iter().position(|listed| *listed == state) {
      Some(at) => {
        self.states.remove(at);
      }
      None => self.states.push(state),
    }
  }

  /// Adds the project to the listed ones, or takes it out.
  pub fn toggle_project(&mut self, project: &str) {
    match self.projects.iter().position(|listed| listed == project) {
      Some(at) => {
        self.projects.remove(at);
      }
      None => self.projects.push(project.to_owned()),
    }
  }

  /// Whether closed items have to be asked of the service too.
  pub fn wants_closed(&self) -> bool {
    self.states.iter().any(|state| matches!(state, ItemState::Closed | ItemState::Merged))
  }

  /// Whether the item is listed with these choices and these words typed in the search field.
  pub fn matches(&self, subject: &Subject, search: &str) -> bool {
    let issue = subject.issue;
    let kind = if issue.pull.is_some() { self.pulls } else { self.issues };
    let recent = self.since.limit().is_none_or(|limit| subject.age.is_some_and(|age| age <= limit));
    let mine = !self.assigned_to_me || issue.assignees.iter().any(|assignee| assignee.eq_ignore_ascii_case(subject.me));
    let project = self.projects.is_empty() || self.projects.iter().any(|name| name == subject.project);
    kind && recent && mine && project && self.states.contains(&ItemState::of(issue)) && ws_tracker::matches(issue, search)
  }
}

/// The text a conversation starts with for an item. The line `Issue #N: <address>` is what links the conversation to the issue.
pub fn task_text(issue: &Issue) -> String {
  /// The most of the item's text that goes into the message, in characters.
  const LIMIT: usize = 4_000;
  let (ask, noun) = if issue.pull.is_some() { (ws_conversation::PULL_REQUEST_ASK, "Pull request") } else { (ws_conversation::ISSUE_ASK, "Issue") };
  let body: String = issue.body.chars().take(LIMIT).collect();
  format!("{ask}\n\n{noun} #{}: {}\n{}\n\n{}", issue.number, issue.url, issue.title, body.trim()).trim_end().to_string()
}
