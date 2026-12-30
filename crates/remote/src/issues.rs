//! The issues (work items on Azure DevOps) a phone lists and changes, and the repositories of the listed projects it can do that
//! in. The computer asks the service with its own account, so no token reaches the phone. A change of an issue's words names what
//! was seen, and a comment or a new issue is done once however often the phone sends it (`operations.rs`).

use crate::{review::fingerprint, Method};
use serde_json::{json, Value};
use std::path::PathBuf;
use ws_hosting::{repository_api_path, repository_request, write_access, Accounts, Connection, Provider, RepoRef, TokenStore};
use ws_tracker::{Comment, Edit, Issue, NewIssue, Query, Reason, Requester, Service, State, Tracker};

/// The issues of one page of the list.
const PAGE_SIZE: usize = 50;

/// The most pages a phone can ask for.
const PAGES: u32 = 20;

/// The most characters of an issue's text that are sent. A longer one cannot be changed from the phone, which would cut it.
const BODY_LIMIT: usize = 60_000;

/// The most comments sent, the newest ones, and the most characters of each.
const COMMENT_LIMIT: usize = 200;
const COMMENT_LENGTH: usize = 8_000;

/// The requests of the tracker for one repository, signed in with one account.
struct Signed<'a> {
  connection: &'a Connection,
  repository: &'a RepoRef,
}

// Asking the service.
impl Requester for Signed<'_> {
  /// A request that cannot leave the repository.
  fn request(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
    repository_request(self.connection, self.repository, method, path, body).map_err(|error| error.user_message().to_string())
  }
}

/// A project of the computer that a connected account can reach the repository of.
fn served(name: &str, path: &str, accounts: &Accounts, store: &dyn TokenStore) -> Option<Value> {
  let url = ws_git::remote_url(&PathBuf::from(path))?;
  let (connection, repository) = accounts.for_remote(&url, store)?;
  Some(json!({
    "project": path,
    "name": name,
    "service": connection.account.provider.label(),
    "repository": repository.full_name(),
  }))
}

/// The listed projects (`path`, `name`, the accounts of the window that lists it) whose repository an account serves, and the
/// services that are connected. Neither names a token or a login. It reads the disk and the Keychain, so it is not for the
/// interface thread.
pub fn repositories(projects: &[(String, String, Accounts)], store: impl Fn(&Accounts) -> Box<dyn TokenStore>) -> Value {
  let mut listed = Vec::new();
  let mut providers: Vec<(&str, String)> = Vec::new();
  for (path, name, accounts) in projects {
    let store = store(accounts);
    listed.extend(served(name, path, accounts, store.as_ref()));
    for account in &accounts.items {
      let provider = (account.provider.label(), account.hostname().to_string());
      if !providers.contains(&provider) && store.get(&account.key()).is_some() {
        providers.push(provider);
      }
    }
  }
  let providers: Vec<Value> = providers.iter().map(|(service, host)| json!({ "service": service, "host": host })).collect();
  json!({ "repositories": listed, "providers": providers })
}

/// Answers a request about the issues of one repository. It reads the network, so it is not for the interface thread.
pub(crate) fn answer(method: &Method, connection: &Connection, repository: &RepoRef) -> Result<Value, String> {
  let provider = connection.account.provider;
  let service = match provider {
    Provider::GitHub => Service::GitHub,
    Provider::GitLab => Service::GitLab,
    Provider::AzureDevOps => Service::AzureDevOps,
  };
  let prefix = repository_api_path(provider, repository).ok_or("This repository has no issues the app can reach.")?;
  let signed = Signed { connection, repository };
  let tracker = Tracker::new(service, prefix, &signed);
  // Only a refusal the service is sure to give counts; what cannot be told is tried, and the service answers.
  let may_write = || write_access(connection, repository).issues;
  let writable = || match may_write() {
    Some(false) => Err(format!("The account connected on your computer may not change {}s in this repository.", service.noun())),
    _ => Ok(()),
  };
  match method {
    Method::Issues { state, search, pages, .. } => {
      let state = State::parse(state).ok_or("The list is of open, closed or all issues.")?;
      let limit = PAGE_SIZE * (*pages).clamp(1, PAGES) as usize;
      // One more than is shown says whether there is another page.
      let found = tracker.search(&Query { state, search: search.clone(), limit: limit + 1, ..Query::default() })?;
      let more = found.issues.len() > limit && *pages < PAGES;
      let issues: Vec<Value> = found.issues.iter().take(limit).map(line).collect();
      Ok(json!({
        "repository": repository.full_name(),
        "service": provider.label(),
        "noun": service.noun(),
        "write": may_write(),
        "issues": issues,
        "more": more,
        "incomplete": found.incomplete,
      }))
    }
    Method::Issue { number, .. } => {
      let issue = tracker.get_issue(*number)?;
      let mut comments = tracker.comments(*number)?;
      let truncated = comments.len() > COMMENT_LIMIT;
      comments.drain(..comments.len().saturating_sub(COMMENT_LIMIT));
      let comments: Vec<Value> = comments.iter().map(comment).collect();
      let mut told = line(&issue);
      told["body"] = cut(&issue.body, BODY_LIMIT).into();
      told["bodyTruncated"] = (issue.body.chars().count() > BODY_LIMIT).into();
      told["reason"] = issue.state_reason.clone().into();
      told["locked"] = issue.locked.into();
      told["milestone"] = issue.milestone.clone().into();
      told["kind"] = issue.kind.clone().into();
      Ok(json!({
        "issue": told,
        "comments": comments,
        "truncated": truncated,
        "revision": revision(&issue),
        "noun": service.noun(),
        "write": may_write(),
        "closeReasons": service.has_close_reasons(),
        // What an assistant is started with, which also links its conversation to the issue.
        "task": ws_conversation::item_task(false, issue.number, &issue.url, &issue.title, &issue.body),
      }))
    }
    Method::CreateIssue { title, body, labels, .. } => {
      writable()?;
      let new = NewIssue { title: title.trim().to_string(), body: body.clone(), labels: trimmed(labels), ..NewIssue::default() };
      let made = tracker.create(&new)?;
      Ok(json!({ "number": made.number, "url": made.url }))
    }
    Method::EditIssue { number, seen, title, body, labels, .. } => {
      writable()?;
      let current = tracker.get_issue(*number)?;
      if *seen != revision(&current) {
        return Err(format!("This {} changed since it was read, so nothing was saved. Look at it again.", service.noun()));
      }
      if body.is_some() && current.body.chars().count() > BODY_LIMIT {
        return Err("The text is too long to be changed from the phone.".into());
      }
      if title.as_ref().is_some_and(|title| title.trim().is_empty()) {
        return Err("An issue needs a title.".into());
      }
      let mut edit = Edit { title: title.as_ref().map(|title| title.trim().to_string()), body: body.clone(), ..Edit::default() };
      if let Some(labels) = labels {
        let wanted = trimmed(labels);
        edit.add_labels = wanted.iter().filter(|label| !current.labels.contains(label)).cloned().collect();
        edit.remove_labels = current.labels.iter().filter(|label| !wanted.contains(label)).cloned().collect();
      }
      tracker.edit(*number, &edit)?;
      Ok(json!({ "number": number }))
    }
    Method::CommentIssue { number, text, .. } => {
      writable()?;
      tracker.comment(*number, text)?;
      Ok(json!({ "number": number }))
    }
    Method::SetIssueState { number, open, reason, .. } => {
      writable()?;
      let reason = match reason.as_deref() {
        Some(word) => Some(Reason::parse(word).ok_or("The reason is completed, not planned or duplicate.")?),
        None => None,
      };
      // Someone else may have done it already, which is what was asked for.
      if tracker.get_issue(*number)?.open != *open {
        if *open {
          tracker.reopen(*number)?;
        } else {
          tracker.close(*number, reason)?;
        }
      }
      Ok(json!({ "number": number }))
    }
    _ => Err("The request is not about a hosting service.".into()),
  }
}

/// One issue as a line of the list.
fn line(issue: &Issue) -> Value {
  json!({
    "number": issue.number,
    "title": issue.title,
    "author": issue.author,
    "open": issue.open,
    "labels": issue.labels,
    "assignees": issue.assignees,
    "comments": issue.comments,
    "updated": issue.updated,
    "url": issue.url,
  })
}

/// One comment, cut when it is very long.
fn comment(comment: &Comment) -> Value {
  json!({ "id": comment.id, "author": comment.author, "created": comment.created, "body": cut(&comment.body, COMMENT_LENGTH) })
}

/// The name of the words of an issue a phone saw: its title, text and labels, which are what it can change.
fn revision(issue: &Issue) -> String {
  fingerprint(&json!([issue.title, issue.body, issue.labels]).to_string())
}

/// The first `limit` characters.
fn cut(text: &str, limit: usize) -> String {
  text.chars().take(limit).collect()
}

/// The labels without surrounding spaces and empty ones.
fn trimmed(labels: &[String]) -> Vec<String> {
  labels.iter().map(|label| label.trim()).filter(|label| !label.is_empty()).map(str::to_string).collect()
}
