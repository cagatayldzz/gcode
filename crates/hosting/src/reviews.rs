//! Reviewing a pull request on GitHub: who approved or asked for changes, how the checks ended, and submitting a review. A review
//! is only sent by an explicit call, with the commit it was written against, so a review of an outdated diff is refused by the service
//! instead of landing on the wrong lines.

use crate::{
  api::{listing_page, PAGE_SIZE},
  Connection, ErrorKind, HostingError, RepoRef,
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
  /// The page of the run, when the service gives one.
  pub url: Option<String>,
  /// The app that ran it (`GitHub Actions`); empty when not told.
  pub app: String,
}

/// The names of the checks that ended without passing. A skipped or neutral one did not fail, and a running one has not ended.
pub fn failed_checks(checks: &[Check]) -> Vec<&str> {
  checks
    .iter()
    .filter(|check| matches!(check.conclusion.as_deref(), Some("failure" | "timed_out" | "cancelled" | "action_required" | "startup_failure")))
    .map(|check| check.name.as_str())
    .collect()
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
  /// The line in the new version of the file, or in the old one for a removed line.
  pub line: u32,
  /// The comment is about a line the pull request removes.
  pub old_side: bool,
  pub body: String,
}

/// An inline comment already on the pull request.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PostedComment {
  pub author: String,
  pub path: String,
  /// The line it sits on now; `None` once the diff moved past it (the comment is outdated).
  pub line: Option<u32>,
  pub body: String,
}

/// The changes of a pull request and the comments on its lines.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PullRequestDiff {
  /// A unified patch of the files the service gave text for.
  pub patch: String,
  /// Files without text here: binary ones and those too large for the service to show.
  pub omitted: Vec<String>,
  pub comments: Vec<PostedComment>,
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
    Ok(Self { path: path.to_owned(), line, old_side: false, body: body.to_owned() })
  }
}

// Only GitHub is supported here; the other services say so.
fn require_github(connection: &Connection) -> Result<(), HostingError> {
  connection.account.provider.require(crate::Capability::Reviews)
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
        url: run["html_url"].as_str().map(str::to_owned),
        app: run["app"]["name"].as_str().unwrap_or_default().to_owned(),
      })
    })
    .collect();
  Ok(ReviewStatus { head, reviews: latest, checks })
}

/// Reads the diff of a pull request and its inline comments.
pub fn pull_request_diff(connection: &Connection, repository: &RepoRef, number: u64) -> Result<PullRequestDiff, HostingError> {
  require_github(connection)?;
  let base = format!("{}/repos/{}/{}/pulls/{number}", connection.api(), repository.namespace, repository.name);
  let mut diff = PullRequestDiff::default();
  let files = every_item(connection, format!("{base}/files?per_page={PAGE_SIZE}"), |item| {
    let name = item["filename"].as_str()?.to_owned();
    let old = item["previous_filename"].as_str().unwrap_or(&name).to_owned();
    let status = item["status"].as_str().unwrap_or_default().to_owned();
    Some((old, name, status, item["patch"].as_str().map(str::to_owned)))
  })?;
  for (old, name, status, patch) in files {
    let Some(patch) = patch else {
      diff.omitted.push(name);
      continue;
    };
    // The service gives only the hunks; the headers are what a diff viewer needs to tell the files apart.
    diff.patch.push_str(&format!("diff --git a/{old} b/{name}\n"));
    match status.as_str() {
      "added" => diff.patch.push_str(&format!("new file mode 100644\n--- /dev/null\n+++ b/{name}\n")),
      "removed" => diff.patch.push_str(&format!("deleted file mode 100644\n--- a/{old}\n+++ /dev/null\n")),
      "renamed" => diff.patch.push_str(&format!("rename from {old}\nrename to {name}\n--- a/{old}\n+++ b/{name}\n")),
      _ => diff.patch.push_str(&format!("--- a/{old}\n+++ b/{name}\n")),
    }
    diff.patch.push_str(&patch);
    if !patch.ends_with('\n') {
      diff.patch.push('\n');
    }
  }
  diff.comments = every_item(connection, format!("{base}/comments?per_page={PAGE_SIZE}"), |item| {
    Some(PostedComment {
      author: item["user"]["login"].as_str()?.to_owned(),
      path: item["path"].as_str()?.to_owned(),
      line: item["line"].as_u64().and_then(|line| u32::try_from(line).ok()),
      body: item["body"].as_str().unwrap_or_default().to_owned(),
    })
  })?;
  Ok(diff)
}

/// Every item of a paged list.
fn every_item<T>(connection: &Connection, url: String, read: impl Fn(&Value) -> Option<T> + Copy) -> Result<Vec<T>, HostingError> {
  let mut items = Vec::new();
  let mut cursor = None;
  loop {
    let page = listing_page(connection, url.clone(), cursor.as_ref(), false, None, read)?;
    items.extend(page.items);
    let Some(next) = page.next else { return Ok(items) };
    cursor = Some(next);
  }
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
  let lines: Vec<Value> = comments
    .iter()
    .map(
      |comment| json!({ "path": comment.path, "line": comment.line, "side": if comment.old_side { "LEFT" } else { "RIGHT" }, "body": comment.body }),
    )
    .collect();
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
