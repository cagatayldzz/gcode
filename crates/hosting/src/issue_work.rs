//! What the app tells GitHub about its work on an issue: the status the issue is at and the branch the work is on. Other services
//! have neither, so their callers are answered without a request.

use crate::{
  accounts::{Connection, Provider},
  error::{ErrorKind, HostingError},
  remote::RepoRef,
};
use serde_json::{json, Value};

/// Finds the id by which GraphQL names an issue.
const ISSUE_ID: &str = include_str!("queries/issue_id.graphql");

/// Creates a branch on the remote that is linked to an issue.
const LINK_BRANCH: &str = include_str!("queries/link_issue_branch.graphql");

/// The statuses of a GitHub issue that the app moves it to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IssueStatus {
  InProgress,
  InReview,
  Done,
}

impl IssueStatus {
  /// The name GitHub's interface takes.
  pub fn name(self) -> &'static str {
    match self {
      Self::InProgress => "In progress",
      Self::InReview => "In review",
      Self::Done => "Done",
    }
  }
}

/// Moves an issue to `status`, which also closes or reopens it as the status calls for. GitHub ignores the status in a repository
/// that has no issue statuses (they are a preview).
pub fn set_issue_status(connection: &Connection, repository: &RepoRef, issue: u64, status: IssueStatus) -> Result<(), HostingError> {
  if connection.account.provider != Provider::GitHub {
    return Ok(());
  }
  let url = format!("{}/repos/{}/{}/issues/{issue}", connection.api(), repository.namespace, repository.name);
  connection.request("PATCH", &url, Some(json!({"status": status.name()}))).map(drop)
}

/// Whether a GitHub pull request was merged, as opposed to closed without it. Other services are taken at their word.
pub fn pull_request_merged(connection: &Connection, repository: &RepoRef, number: u64) -> Result<bool, HostingError> {
  if connection.account.provider != Provider::GitHub {
    return Ok(true);
  }
  let url = format!("{}/repos/{}/{}/pulls/{number}", connection.api(), repository.namespace, repository.name);
  Ok(connection.request("GET", &url, None)?["merged"].as_bool().unwrap_or(false))
}

/// Creates `branch` on GitHub at `commit`, linked to the issue. The branch must not be there yet, so this comes before its first
/// push, and `commit` must be one the remote has and the push goes on from.
pub fn link_issue_branch(connection: &Connection, repository: &RepoRef, issue: u64, branch: &str, commit: &str) -> Result<(), HostingError> {
  if connection.account.provider != Provider::GitHub {
    return Ok(());
  }
  let account = &connection.account;
  // github.com serves GraphQL beside its REST API; an Enterprise server under `/api`.
  let url = if account.hostname().eq_ignore_ascii_case("github.com") {
    "https://api.github.com/graphql".to_string()
  } else {
    format!("{}/api/graphql", account.base_url())
  };
  let ask = |query: &str, variables: Value| {
    let answer = connection.request("POST", &url, Some(json!({"query": query, "variables": variables})))?;
    // GraphQL reports a refusal inside a successful response.
    match answer["errors"][0]["message"].as_str() {
      Some(message) => Err(HostingError::new(ErrorKind::Other, message)),
      None => Ok(answer),
    }
  };
  let found = ask(ISSUE_ID, json!({"owner": repository.namespace, "name": repository.name, "issue": issue}))?;
  let id =
    found["data"]["repository"]["issue"]["id"].as_str().ok_or_else(|| HostingError::new(ErrorKind::Other, "GitHub did not find the issue."))?;
  ask(LINK_BRANCH, json!({"issue": id, "branch": branch, "commit": commit})).map(drop)
}
