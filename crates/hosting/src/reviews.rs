//! Reviewing a pull request on GitHub: who approved or asked for changes, how the checks ended, and submitting a review. A review
//! is only sent by an explicit call, with the commit it was written against, so a review of an outdated diff is refused by the service
//! instead of landing on the wrong lines.

use crate::{
  api::{listing_page, PAGE_SIZE},
  Connection, ErrorKind, HostingError, Provider, RepoRef,
};
use serde_json::{json, Value};

/// One reviewer's latest verdict.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Review {
  pub author: String,
  /// `APPROVED`, `CHANGES_REQUESTED`, `COMMENTED` or `DISMISSED`.
  pub state: String,
}

/// One check of the pull request's latest commit.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Check {
  pub name: String,
  /// `queued`, `in_progress` or `completed`.
  pub status: String,
  /// How a completed check ended; `None` while it runs.
  pub conclusion: Option<String>,
}

/// Where a pull request stands.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReviewStatus {
  /// The commit the pull request ends at; a review sent with it is about exactly this diff.
  pub head: String,
  pub reviews: Vec<Review>,
  pub checks: Vec<Check>,
}

/// What a submitted review says.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Verdict {
  Approve,
  RequestChanges,
  Comment,
}

/// A comment on one line of the diff.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LineComment {
  /// The file, relative to the repository root.
  pub path: String,
  /// The line in the new version of the file.
  pub line: u32,
  pub body: String,
}

impl LineComment {
  /// Reads `path:line text` (for example `src/a.rs:12 Why is this needed?`). The path is relative to the repository root and may not
  /// climb out of it; the line counts from 1 in the new version of the file.
  pub fn parse(text: &str) -> Result<Self, String> {
    let (place, body) = text.trim().split_once(char::is_whitespace).ok_or("Write the place and the comment: src/a.rs:12 your comment")?;
    let (path, line) = place.rsplit_once(':').ok_or("The place is a file and a line: src/a.rs:12")?;
    let line: u32 = line.parse().ok().filter(|line| *line > 0).ok_or("The line is a number from 1.")?;
    if path.is_empty() || path.starts_with('/') || path.split('/').any(|part| part == "..") {
      return Err("The file is a path inside the repository.".into());
    }
    let body = body.trim();
    if body.is_empty() {
      return Err("The comment is empty.".into());
    }
    Ok(Self { path: path.to_owned(), line, body: body.to_owned() })
  }
}

// Only GitHub is supported here; the other services say so.
fn require_github(connection: &Connection) -> Result<(), HostingError> {
  match connection.account.provider {
    Provider::GitHub => Ok(()),
    provider => Err(HostingError::new(ErrorKind::Other, format!("Reviews are not available for {} yet.", provider.label()))),
  }
}

/// The reviews and checks of a pull request. Of each reviewer only the latest verdict that says something is kept.
pub fn review_status(connection: &Connection, repository: &RepoRef, number: u64) -> Result<ReviewStatus, HostingError> {
  require_github(connection)?;
  let base = format!("{}/repos/{}/{}", connection.api(), repository.namespace, repository.name);
  let pull = connection.get(&format!("{base}/pulls/{number}"))?;
  let head = pull["head"]["sha"].as_str().ok_or("The hosting service did not say which commit the pull request ends at.")?.to_owned();

  let mut latest: Vec<Review> = Vec::new();
  let mut cursor = None;
  loop {
    let page = listing_page(connection, format!("{base}/pulls/{number}/reviews?per_page={PAGE_SIZE}"), cursor.as_ref(), false, None, |item| {
      Some(Review { author: item["user"]["login"].as_str()?.to_owned(), state: item["state"].as_str()?.to_owned() })
    })?;
    for review in page.items {
      // A plain comment does not take back an approval or a request for changes.
      if review.state == "COMMENTED" && latest.iter().any(|kept| kept.author == review.author) {
        continue;
      }
      latest.retain(|kept| kept.author != review.author);
      latest.push(review);
    }
    let Some(next) = page.next else { break };
    cursor = Some(next);
  }

  let runs = connection.get(&format!("{base}/commits/{head}/check-runs?per_page={PAGE_SIZE}"))?;
  let checks = runs["check_runs"]
    .as_array()
    .into_iter()
    .flatten()
    .filter_map(|run| {
      Some(Check {
        name: run["name"].as_str()?.to_owned(),
        status: run["status"].as_str()?.to_owned(),
        conclusion: run["conclusion"].as_str().map(str::to_owned),
      })
    })
    .collect();
  Ok(ReviewStatus { head, reviews: latest, checks })
}

/// Sends a review written against the commit `head`. The caller asks the user first: this is visible to everyone on the pull request.
/// Asking for changes needs a message, because a bare "changes requested" tells the author nothing.
pub fn submit_review(
  connection: &Connection,
  repository: &RepoRef,
  number: u64,
  head: &str,
  verdict: Verdict,
  body: &str,
  comments: &[LineComment],
) -> Result<(), HostingError> {
  require_github(connection)?;
  if verdict == Verdict::RequestChanges && body.trim().is_empty() {
    return Err(HostingError::new(ErrorKind::Invalid, "Say what should change before asking for changes."));
  }
  if verdict == Verdict::Comment && body.trim().is_empty() && comments.is_empty() {
    return Err(HostingError::new(ErrorKind::Invalid, "A comment review needs a message or at least one line comment."));
  }
  let event = match verdict {
    Verdict::Approve => "APPROVE",
    Verdict::RequestChanges => "REQUEST_CHANGES",
    Verdict::Comment => "COMMENT",
  };
  let lines: Vec<Value> =
    comments.iter().map(|comment| json!({ "path": comment.path, "line": comment.line, "side": "RIGHT", "body": comment.body })).collect();
  let url = format!("{}/repos/{}/{}/pulls/{number}/reviews", connection.api(), repository.namespace, repository.name);
  connection.request("POST", &url, Some(json!({ "commit_id": head, "event": event, "body": body, "comments": lines }))).map(|_| ()).map_err(|error| {
    match error.kind {
      // The service refuses lines that are not in the diff of that commit, which is what a review of an outdated diff looks like.
      ErrorKind::Invalid => HostingError::new(
        ErrorKind::Invalid,
        format!("{} The pull request may have changed since it was read: refresh it and review again.", error.message),
      ),
      _ => error,
    }
  })
}
