//! The issue as the panel shows it, read from what GitHub and Azure DevOps answer.

use crate::text;
use serde_json::Value;

/// An issue of GitHub or a work item of Azure DevOps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
  pub number: u64,
  pub title: String,
  pub body: String,
  pub author: String,
  /// Where the service shows it.
  pub url: String,
  pub open: bool,
  pub labels: Vec<String>,
  pub comments: u64,
  /// When it was created, as the service words it.
  pub created: String,
  /// The people it is assigned to.
  pub assignees: Vec<String>,
  /// The milestone it belongs to; empty for none.
  pub milestone: String,
}

/// A comment under an issue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comment {
  pub author: String,
  pub body: String,
  /// When it was written, as the service words it.
  pub created: String,
}

/// Normalizes a GitHub comment.
pub fn comment_from_github(item: &Value) -> Comment {
  Comment { author: text(&item["user"], "login"), body: text(item, "body"), created: text(item, "created_at") }
}

/// Normalizes a GitHub issue.
pub fn from_github(item: &Value) -> Issue {
  let labels =
    item["labels"].as_array().into_iter().flatten().filter_map(|tag| tag.as_str().or_else(|| tag["name"].as_str())).map(str::to_string).collect();
  Issue {
    number: item["number"].as_u64().unwrap_or_default(),
    title: text(item, "title"),
    body: text(item, "body"),
    author: text(&item["user"], "login"),
    url: text(item, "html_url"),
    open: item["state"] == "open",
    labels,
    comments: item["comments"].as_u64().unwrap_or_default(),
    created: text(item, "created_at"),
    assignees: item["assignees"].as_array().into_iter().flatten().map(|person| text(person, "login")).filter(|name| !name.is_empty()).collect(),
    milestone: text(&item["milestone"], "title"),
  }
}
