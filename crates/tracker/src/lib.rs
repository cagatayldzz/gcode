//! Issues of the three services the app knows: GitHub issues, GitLab issues and Azure Boards work items. A [`Tracker`] does what the
//! `gh issue` commands do (list, view, create, edit, close with a reason, reopen, comment, lock, delete, labels, milestones) with one
//! set of types for all of them, so the Issues panel and the command line tool, which agents use, behave the same way. It reaches a
//! service only through a [`Requester`], which signs in with the connected account and is limited to one repository.

mod azure;
mod github;
mod gitlab;
mod model;
mod report;

pub use azure::plain;
pub use model::matches;
pub use model::{Comment, Edit, Issue, Label, Listing, Milestone, NewIssue, Pull, Query, Reason, State};
pub use report::deliver;
use serde_json::Value;

/// The services whose issues can be handled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
  GitHub,
  GitLab,
  AzureDevOps,
}

impl Service {
  /// What the service calls an issue.
  pub fn noun(self) -> &'static str {
    if self == Service::AzureDevOps {
      "work item"
    } else {
      "issue"
    }
  }

  /// Whether an issue can be closed as "not planned" or "duplicate" (GitHub only).
  pub fn has_close_reasons(self) -> bool {
    self == Service::GitHub
  }

  /// Whether the conversation of an issue can be locked.
  pub fn can_lock(self) -> bool {
    self != Service::AzureDevOps
  }

  /// Whether an issue can be deleted through the service's REST interface; GitHub only deletes through GraphQL, which the app does not use.
  pub fn can_delete(self) -> bool {
    self != Service::GitHub
  }
}

/// How the tracker reaches the service: a request to the repository's API, whose path continues the repository's own path.
pub trait Requester {
  /// Sends the request signed in with the user's account and returns the JSON answer (`Null` for an empty one).
  fn request(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String>;
}

/// The issues of one repository (one project on Azure DevOps) on one service.
pub struct Tracker<'a> {
  service: Service,
  /// The start of every path: the repository's API path.
  prefix: String,
  io: &'a dyn Requester,
  /// Whether comments and state changes are about pull requests, which GitLab numbers and addresses apart from issues.
  pulls: bool,
}

/// How many items one request asks for: the most the services give.
const PAGE: usize = 100;

/// The most pages one list reads, so that a huge repository cannot keep the caller waiting.
const MAX_PAGES: usize = 10;

/// The most issues one list looks at: the newest [`MAX_PAGES`] pages.
pub const SCAN_LIMIT: usize = PAGE * MAX_PAGES;

impl<'a> Tracker<'a> {
  /// The tracker of the repository whose API paths start with `prefix`.
  pub fn new(service: Service, prefix: impl Into<String>, io: &'a dyn Requester) -> Self {
    Self { service, prefix: prefix.into(), io, pulls: false }
  }

  /// The service the tracker talks to.
  pub fn service(&self) -> Service {
    self.service
  }

  /// The same repository, with comments and state changes about its pull requests instead of its issues.
  pub fn on_pulls(mut self) -> Self {
    self.pulls = true;
    self
  }

  /// The path segment of what comments and state changes are about on GitLab.
  fn collection(&self) -> &'static str {
    if self.pulls {
      "merge_requests"
    } else {
      "issues"
    }
  }

  /// The open or the closed (merged ones included) pull requests, newest first. Azure DevOps has none here: its pull requests are
  /// outside the paths an extension may reach, so the list is empty.
  pub fn pulls(&self, open: bool, limit: usize) -> Result<Vec<Issue>, String> {
    match self.service {
      Service::GitHub => github::pulls(self, open, limit),
      Service::GitLab => gitlab::pulls(self, open, limit),
      Service::AzureDevOps => Ok(Vec::new()),
    }
  }

  /// One pull request by its number.
  pub fn get_pull(&self, number: u64) -> Result<Issue, String> {
    match self.service {
      Service::GitHub => github::get_pull(self, number),
      Service::GitLab => gitlab::get_pull(self, number),
      Service::AzureDevOps => Err("Pull requests of Azure DevOps are not shown here yet.".into()),
    }
  }

  /// A request to `path` below the repository's own.
  fn send(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
    self.io.request(method, &format!("{}{path}", self.prefix), body)
  }

  /// A read of `path` below the repository's own.
  fn get(&self, path: &str) -> Result<Value, String> {
    self.send("GET", path, None)
  }

  /// Reads a list page after page (`path` already asks for [`PAGE`] items) until `limit` items passed `keep` or the service has no more.
  fn collect(&self, path: &str, limit: usize, keep: impl Fn(&Value) -> bool) -> Result<Vec<Value>, String> {
    self.scan(path, limit, keep).map(|(found, _)| found)
  }

  /// Like [`Tracker::collect`], and also tells whether the page cap ended the read while the service still had more and `limit` was
  /// not reached: the items that passed `keep` are then only those among the newest pages.
  fn scan(&self, path: &str, limit: usize, keep: impl Fn(&Value) -> bool) -> Result<(Vec<Value>, bool), String> {
    let mut found = Vec::new();
    let mut incomplete = false;
    for page in 1..=MAX_PAGES {
      let separator = if path.contains('?') { '&' } else { '?' };
      let url = if page == 1 { path.to_string() } else { format!("{path}{separator}page={page}") };
      let answer = self.get(&url)?;
      let items = answer.as_array().cloned().unwrap_or_default();
      let count = items.len();
      found.extend(items.into_iter().filter(&keep));
      // A short page is the last one.
      if count < PAGE || found.len() >= limit {
        break;
      }
      // A full page at the last allowed page: the service has more that was not read.
      incomplete = page == MAX_PAGES;
    }
    found.truncate(limit);
    Ok((found, incomplete))
  }

  /// The issues that match `query`, newest first. The search words are applied while the pages are read, so `query.limit` counts
  /// matches and not the newest issues before filtering.
  pub fn list(&self, query: &Query) -> Result<Vec<Issue>, String> {
    self.search(query).map(|listing| listing.issues)
  }

  /// Like [`Tracker::list`], and also says when the scan stopped at its cap before the service ran out of issues.
  pub fn search(&self, query: &Query) -> Result<Listing, String> {
    match self.service {
      Service::GitHub => github::list(self, query),
      Service::GitLab => gitlab::list(self, query),
      Service::AzureDevOps => azure::list(self, query),
    }
  }

  /// One issue by its number.
  pub fn get_issue(&self, number: u64) -> Result<Issue, String> {
    match self.service {
      Service::GitHub => github::get(self, number),
      Service::GitLab => gitlab::get(self, number),
      Service::AzureDevOps => azure::get(self, number),
    }
  }

  /// The comments under an issue, oldest first.
  pub fn comments(&self, number: u64) -> Result<Vec<Comment>, String> {
    match self.service {
      Service::GitHub => github::comments(self, number),
      Service::GitLab => gitlab::comments(self, number),
      Service::AzureDevOps => azure::comments(self, number),
    }
  }

  /// Opens an issue.
  pub fn create(&self, new: &NewIssue) -> Result<Issue, String> {
    if new.title.trim().is_empty() {
      return Err("An issue needs a title.".into());
    }
    match self.service {
      Service::GitHub => github::create(self, new),
      Service::GitLab => gitlab::create(self, new),
      Service::AzureDevOps => azure::create(self, new),
    }
  }

  /// Changes the title, text, labels, assignees or milestone of an issue and returns it as it is now.
  pub fn edit(&self, number: u64, edit: &Edit) -> Result<Issue, String> {
    if edit.is_empty() {
      return self.get_issue(number);
    }
    match self.service {
      Service::GitHub => github::edit(self, number, edit),
      Service::GitLab => gitlab::edit(self, number, edit),
      Service::AzureDevOps => azure::edit(self, number, edit),
    }
  }

  /// Closes an issue; a reason is kept only by the services that have one.
  pub fn close(&self, number: u64, reason: Option<Reason>) -> Result<Issue, String> {
    match self.service {
      Service::GitHub => github::set_state(self, number, false, reason),
      Service::GitLab => gitlab::set_state(self, number, false),
      Service::AzureDevOps => azure::set_state(self, number, false),
    }
  }

  /// Opens a closed issue again.
  pub fn reopen(&self, number: u64) -> Result<Issue, String> {
    match self.service {
      Service::GitHub => github::set_state(self, number, true, None),
      Service::GitLab => gitlab::set_state(self, number, true),
      Service::AzureDevOps => azure::set_state(self, number, true),
    }
  }

  /// Adds a comment.
  pub fn comment(&self, number: u64, body: &str) -> Result<Comment, String> {
    if body.trim().is_empty() {
      return Err("A comment needs a text.".into());
    }
    match self.service {
      Service::GitHub => github::add_comment(self, number, body),
      Service::GitLab => gitlab::add_comment(self, number, body),
      Service::AzureDevOps => azure::add_comment(self, number, body),
    }
  }

  /// Replaces the text of a comment.
  pub fn edit_comment(&self, number: u64, id: &str, body: &str) -> Result<Comment, String> {
    if body.trim().is_empty() {
      return Err("A comment needs a text.".into());
    }
    match self.service {
      Service::GitHub => github::edit_comment(self, id, body),
      Service::GitLab => gitlab::edit_comment(self, number, id, body),
      Service::AzureDevOps => azure::edit_comment(self, number, id, body),
    }
  }

  /// Removes a comment.
  pub fn delete_comment(&self, number: u64, id: &str) -> Result<(), String> {
    match self.service {
      Service::GitHub => github::delete_comment(self, id),
      Service::GitLab => gitlab::delete_comment(self, number, id),
      Service::AzureDevOps => azure::delete_comment(self, number, id),
    }
  }

  /// Locks the conversation of an issue (`reason`: `off-topic`, `too heated`, `resolved` or `spam`, GitHub only) or opens it again.
  pub fn lock(&self, number: u64, locked: bool, reason: Option<&str>) -> Result<Issue, String> {
    match self.service {
      Service::GitHub => github::lock(self, number, locked, reason),
      Service::GitLab => gitlab::lock(self, number, locked),
      Service::AzureDevOps => Err("Azure Boards cannot lock a work item.".into()),
    }
  }

  /// Deletes an issue for good (Azure Boards moves a work item to its recycle bin).
  pub fn delete(&self, number: u64) -> Result<(), String> {
    match self.service {
      Service::GitHub => Err("GitHub deletes issues only through GraphQL, which this app does not use. Close the issue instead.".into()),
      Service::GitLab => gitlab::delete(self, number),
      Service::AzureDevOps => azure::delete(self, number),
    }
  }

  /// The labels of the repository (the tags of the project on Azure Boards).
  pub fn labels(&self) -> Result<Vec<Label>, String> {
    match self.service {
      Service::GitHub => github::labels(self),
      Service::GitLab => gitlab::labels(self),
      Service::AzureDevOps => azure::labels(self),
    }
  }

  /// Creates a label; `color` is six hexadecimal digits, with or without `#`.
  pub fn create_label(&self, label: &Label) -> Result<Label, String> {
    if label.name.trim().is_empty() {
      return Err("A label needs a name.".into());
    }
    match self.service {
      Service::GitHub => github::create_label(self, label),
      Service::GitLab => gitlab::create_label(self, label),
      Service::AzureDevOps => Err("Azure Boards creates a tag when it is added to a work item.".into()),
    }
  }

  /// Deletes a label from the repository.
  pub fn delete_label(&self, name: &str) -> Result<(), String> {
    match self.service {
      Service::GitHub => github::delete_label(self, name),
      Service::GitLab => gitlab::delete_label(self, name),
      Service::AzureDevOps => azure::delete_label(self, name),
    }
  }

  /// The milestones of the repository (the iterations of the project on Azure Boards), open and closed.
  pub fn milestones(&self) -> Result<Vec<Milestone>, String> {
    match self.service {
      Service::GitHub => github::milestones(self),
      Service::GitLab => gitlab::milestones(self),
      Service::AzureDevOps => azure::milestones(self),
    }
  }

  /// Creates a milestone; `due` is a date (`2026-12-31`) or empty.
  pub fn create_milestone(&self, title: &str, description: &str, due: &str) -> Result<Milestone, String> {
    if title.trim().is_empty() {
      return Err("A milestone needs a title.".into());
    }
    match self.service {
      Service::GitHub => github::create_milestone(self, title, description, due),
      Service::GitLab => gitlab::create_milestone(self, title, description, due),
      Service::AzureDevOps => Err("Azure Boards iterations are created in the project settings on the web.".into()),
    }
  }

  /// Changes the milestone named `name` (its title or identifier): only the given parts change. An empty `due` removes the due date.
  pub fn edit_milestone(&self, name: &str, title: Option<&str>, description: Option<&str>, due: Option<&str>) -> Result<Milestone, String> {
    if title.is_some_and(|title| title.trim().is_empty()) {
      return Err("A milestone needs a title.".into());
    }
    if title.is_none() && description.is_none() && due.is_none() {
      return Err("There is nothing to change: give a title, a description or a due date.".into());
    }
    // Azure Boards has no such call, so it answers before the milestone is looked up.
    if self.service == Service::AzureDevOps {
      return Err("Azure Boards iterations are renamed in the project settings on the web.".into());
    }
    let current = self.find_milestone(name)?;
    match self.service {
      Service::GitHub => github::edit_milestone(self, &current.id, title, description, due),
      Service::GitLab => gitlab::edit_milestone(self, &current.id, title, description, due),
      Service::AzureDevOps => unreachable!("answered above"),
    }
  }

  /// Deletes the milestone named `name` (its title or identifier); its issues stay, without a milestone.
  pub fn delete_milestone(&self, name: &str) -> Result<(), String> {
    if self.service == Service::AzureDevOps {
      return Err("Azure Boards iterations are removed in the project settings on the web.".into());
    }
    let current = self.find_milestone(name)?;
    match self.service {
      Service::GitHub => github::delete_milestone(self, &current.id),
      Service::GitLab => gitlab::delete_milestone(self, &current.id),
      Service::AzureDevOps => unreachable!("answered above"),
    }
  }

  /// The people an issue can be assigned to.
  pub fn assignable(&self) -> Result<Vec<String>, String> {
    match self.service {
      Service::GitHub => github::assignable(self),
      Service::GitLab => gitlab::assignable(self),
      Service::AzureDevOps => Err("Azure Boards takes any name or email of the organization as the assignee.".into()),
    }
  }

  /// The milestone of the repository named by `name` (its title or its identifier).
  fn find_milestone(&self, name: &str) -> Result<Milestone, String> {
    let all = self.milestones()?;
    all.iter().find(|milestone| milestone.title.eq_ignore_ascii_case(name) || milestone.id == name).cloned().ok_or_else(|| {
      format!("There is no milestone named \"{name}\". Existing ones: {}.", list_or_none(all.iter().map(|milestone| milestone.title.as_str())))
    })
  }
}

/// The words of a list joined with commas, or "none".
fn list_or_none<'a>(words: impl Iterator<Item = &'a str>) -> String {
  let joined = words.collect::<Vec<_>>().join(", ");
  if joined.is_empty() {
    "none".into()
  } else {
    joined
  }
}

/// A text field of a service's answer; empty when it is missing or not text.
pub(crate) fn text(value: &Value, key: &str) -> String {
  value[key].as_str().unwrap_or_default().to_string()
}

/// The text of every entry of an array that is a string, or has a string under `key`.
pub(crate) fn names(value: &Value, key: &str) -> Vec<String> {
  value
    .as_array()
    .into_iter()
    .flatten()
    .filter_map(|item| item.as_str().or_else(|| item[key].as_str()))
    .filter(|name| !name.is_empty())
    .map(str::to_string)
    .collect()
}

/// Escapes a value for a path or a query: everything but letters, digits and `-._~` becomes `%XX`.
pub fn encode(text: &str) -> String {
  text.bytes().fold(String::new(), |mut out, byte| {
    if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
      out.push(byte as char);
    } else {
      out.push_str(&format!("%{byte:02X}"));
    }
    out
  })
}

/// The names joined for a query (`a,b`), each escaped.
pub(crate) fn encode_all(names: &[String]) -> String {
  names.iter().map(|name| encode(name)).collect::<Vec<_>>().join(",")
}
