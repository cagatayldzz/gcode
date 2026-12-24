//! GitHub issues through the REST interface of the repository.

use crate::{
  encode, encode_all, matches, names, text, Comment, Edit, Issue, Label, Listing, Milestone, NewIssue, Pull, Query, Reason, State, Tracker, PAGE,
};
use serde_json::{json, Value};

/// Normalizes a GitHub issue.
fn issue(item: &Value) -> Issue {
  Issue {
    number: item["number"].as_u64().unwrap_or_default(),
    title: text(item, "title"),
    body: text(item, "body"),
    author: text(&item["user"], "login"),
    url: text(item, "html_url"),
    open: item["state"] == "open",
    state_reason: text(item, "state_reason"),
    locked: item["locked"].as_bool().unwrap_or_default(),
    labels: names(&item["labels"], "name"),
    comments: item["comments"].as_u64().unwrap_or_default(),
    created: text(item, "created_at"),
    updated: text(item, "updated_at"),
    closed: text(item, "closed_at"),
    assignees: names(&item["assignees"], "login"),
    milestone: text(&item["milestone"], "title"),
    kind: String::new(),
    pull: None,
  }
}

/// Normalizes a GitHub pull request, whose common fields are written like those of an issue.
fn pull(item: &Value) -> Issue {
  Issue {
    pull: Some(Pull {
      merged: !item["merged_at"].is_null(),
      draft: item["draft"].as_bool().unwrap_or_default(),
      reviewers: names(&item["requested_reviewers"], "login"),
      source: text(&item["head"], "ref"),
      target: text(&item["base"], "ref"),
    }),
    ..issue(item)
  }
}

/// The open or closed pull requests, newest first.
pub fn pulls(tracker: &Tracker, open: bool, limit: usize) -> Result<Vec<Issue>, String> {
  let state = if open { "open" } else { "closed" };
  let items = tracker.collect(&format!("/pulls?state={state}&sort=created&direction=desc&per_page={PAGE}"), limit, |_| true)?;
  Ok(items.iter().map(pull).collect())
}

/// One pull request.
pub fn get_pull(tracker: &Tracker, number: u64) -> Result<Issue, String> {
  tracker.get(&format!("/pulls/{number}")).map(|item| pull(&item))
}

/// Normalizes a GitHub comment.
fn comment(item: &Value) -> Comment {
  Comment {
    id: item["id"].as_u64().map(|id| id.to_string()).unwrap_or_default(),
    author: text(&item["user"], "login"),
    body: text(item, "body"),
    created: text(item, "created_at"),
  }
}

/// The issues that match `query`, without the pull requests GitHub lists among them. The search words are checked before the limit
/// is applied, so an older match is found while the scan lasts.
pub fn list(tracker: &Tracker, query: &Query) -> Result<Listing, String> {
  let state = match query.state {
    State::Open => "open",
    State::Closed => "closed",
    State::All => "all",
  };
  let mut path = format!("/issues?state={state}&sort=created&direction=desc&per_page={PAGE}");
  if let Some(assignee) = &query.assignee {
    path += &format!("&assignee={}", if assignee == "none" { "none".to_string() } else { encode(assignee) });
  }
  if let Some(author) = &query.author {
    path += &format!("&creator={}", encode(author));
  }
  if !query.labels.is_empty() {
    path += &format!("&labels={}", encode_all(&query.labels));
  }
  if let Some(milestone) = &query.milestone {
    // The list takes the number of a milestone, or `none` and `*`.
    let value = if milestone == "none" || milestone == "*" { milestone.clone() } else { tracker.find_milestone(milestone)?.id };
    path += &format!("&milestone={value}");
  }
  let searching = !query.search.trim().is_empty();
  let (items, incomplete) =
    tracker.scan(&path, query.limit, |item| item.get("pull_request").is_none() && (!searching || matches(&issue(item), &query.search)))?;
  Ok(Listing { issues: items.iter().map(issue).collect(), incomplete })
}

/// One issue; a pull request is refused, since GitHub numbers both the same way.
pub fn get(tracker: &Tracker, number: u64) -> Result<Issue, String> {
  let item = tracker.get(&format!("/issues/{number}"))?;
  if item.get("pull_request").is_some() {
    return Err(format!("#{number} is a pull request, not an issue."));
  }
  Ok(issue(&item))
}

/// The comments under an issue.
pub fn comments(tracker: &Tracker, number: u64) -> Result<Vec<Comment>, String> {
  let items = tracker.collect(&format!("/issues/{number}/comments?per_page={PAGE}"), usize::MAX, |_| true)?;
  Ok(items.iter().map(comment).collect())
}

/// Opens an issue; a milestone is looked up by its title.
pub fn create(tracker: &Tracker, new: &NewIssue) -> Result<Issue, String> {
  let mut body = json!({"title": new.title, "body": new.body});
  if !new.labels.is_empty() {
    body["labels"] = json!(new.labels);
  }
  if !new.assignees.is_empty() {
    body["assignees"] = json!(new.assignees);
  }
  if !new.milestone.is_empty() {
    body["milestone"] = json!(tracker.find_milestone(&new.milestone)?.id.parse::<u64>().unwrap_or_default());
  }
  tracker.send("POST", "/issues", Some(body)).map(|item| issue(&item))
}

/// Changes an issue with one request: the labels and assignees are the current ones with the changes applied.
pub fn edit(tracker: &Tracker, number: u64, edit: &Edit) -> Result<Issue, String> {
  let mut body = json!({});
  if let Some(title) = &edit.title {
    body["title"] = json!(title);
  }
  if let Some(text) = &edit.body {
    body["body"] = json!(text);
  }
  if let Some(milestone) = &edit.milestone {
    body["milestone"] =
      if milestone.is_empty() { Value::Null } else { json!(tracker.find_milestone(milestone)?.id.parse::<u64>().unwrap_or_default()) };
  }
  let changes_sets =
    !edit.add_labels.is_empty() || !edit.remove_labels.is_empty() || !edit.add_assignees.is_empty() || !edit.remove_assignees.is_empty();
  if changes_sets {
    let current = get(tracker, number)?;
    body["labels"] = json!(apply(&current.labels, &edit.add_labels, &edit.remove_labels));
    body["assignees"] = json!(apply(&current.assignees, &edit.add_assignees, &edit.remove_assignees));
  }
  tracker.send("PATCH", &format!("/issues/{number}"), Some(body)).map(|item| issue(&item))
}

/// `current` with `add` appended (when not there yet) and `remove` taken out, comparing without regard to case.
pub(crate) fn apply(current: &[String], add: &[String], remove: &[String]) -> Vec<String> {
  let mut result: Vec<String> = current.iter().filter(|name| !remove.iter().any(|gone| gone.eq_ignore_ascii_case(name))).cloned().collect();
  for name in add {
    if !result.iter().any(|have| have.eq_ignore_ascii_case(name)) {
      result.push(name.clone());
    }
  }
  result
}

/// Closes an issue with its reason, or opens it again.
pub fn set_state(tracker: &Tracker, number: u64, open: bool, reason: Option<Reason>) -> Result<Issue, String> {
  let body = if open {
    json!({"state": "open", "state_reason": "reopened"})
  } else {
    json!({"state": "closed", "state_reason": reason.unwrap_or(Reason::Completed).api()})
  };
  tracker.send("PATCH", &format!("/issues/{number}"), Some(body)).map(|item| issue(&item))
}

/// Adds a comment.
pub fn add_comment(tracker: &Tracker, number: u64, body: &str) -> Result<Comment, String> {
  tracker.send("POST", &format!("/issues/{number}/comments"), Some(json!({"body": body}))).map(|item| comment(&item))
}

/// Replaces the text of a comment; GitHub numbers comments across the repository.
pub fn edit_comment(tracker: &Tracker, id: &str, body: &str) -> Result<Comment, String> {
  tracker.send("PATCH", &format!("/issues/comments/{}", encode(id)), Some(json!({"body": body}))).map(|item| comment(&item))
}

/// Removes a comment.
pub fn delete_comment(tracker: &Tracker, id: &str) -> Result<(), String> {
  tracker.send("DELETE", &format!("/issues/comments/{}", encode(id)), None).map(|_| ())
}

/// Locks the conversation, with one of the reasons GitHub knows, or unlocks it.
pub fn lock(tracker: &Tracker, number: u64, locked: bool, reason: Option<&str>) -> Result<Issue, String> {
  let path = format!("/issues/{number}/lock");
  if locked {
    let body = match reason {
      Some(reason) if ["off-topic", "too heated", "resolved", "spam"].contains(&reason) => json!({"lock_reason": reason}),
      Some(_) => return Err("The reason to lock is off-topic, too heated, resolved or spam.".into()),
      None => json!({}),
    };
    tracker.send("PUT", &path, Some(body))?;
  } else {
    tracker.send("DELETE", &path, None)?;
  }
  get(tracker, number)
}

/// The labels of the repository.
pub fn labels(tracker: &Tracker) -> Result<Vec<Label>, String> {
  let items = tracker.collect(&format!("/labels?per_page={PAGE}"), usize::MAX, |_| true)?;
  Ok(items.iter().map(label).collect())
}

/// Normalizes a label.
fn label(item: &Value) -> Label {
  Label { name: text(item, "name"), color: text(item, "color"), description: text(item, "description") }
}

/// Creates a label; GitHub wants the color without `#`.
pub fn create_label(tracker: &Tracker, new: &Label) -> Result<Label, String> {
  let mut body = json!({"name": new.name, "description": new.description});
  if !new.color.is_empty() {
    body["color"] = json!(new.color.trim_start_matches('#'));
  }
  tracker.send("POST", "/labels", Some(body)).map(|item| label(&item))
}

/// Deletes a label from the repository.
pub fn delete_label(tracker: &Tracker, name: &str) -> Result<(), String> {
  tracker.send("DELETE", &format!("/labels/{}", encode(name)), None).map(|_| ())
}

/// The milestones, open and closed.
pub fn milestones(tracker: &Tracker) -> Result<Vec<Milestone>, String> {
  let items = tracker.collect(&format!("/milestones?state=all&per_page={PAGE}"), usize::MAX, |_| true)?;
  Ok(items.iter().map(milestone).collect())
}

/// Normalizes a milestone.
fn milestone(item: &Value) -> Milestone {
  Milestone {
    id: item["number"].as_u64().map(|number| number.to_string()).unwrap_or_default(),
    title: text(item, "title"),
    description: text(item, "description"),
    open: item["state"] == "open",
    due: text(item, "due_on"),
  }
}

/// Creates a milestone; the due date becomes the end of that day, as GitHub's own form does.
pub fn create_milestone(tracker: &Tracker, title: &str, description: &str, due: &str) -> Result<Milestone, String> {
  let mut body = json!({"title": title, "description": description});
  if !due.is_empty() {
    body["due_on"] = json!(if due.contains('T') { due.to_string() } else { format!("{due}T23:59:59Z") });
  }
  tracker.send("POST", "/milestones", Some(body)).map(|item| milestone(&item))
}

/// Changes a milestone by its number; a due date given empty is removed, otherwise it becomes the end of that day like on creation.
pub fn edit_milestone(tracker: &Tracker, id: &str, title: Option<&str>, description: Option<&str>, due: Option<&str>) -> Result<Milestone, String> {
  let mut body = serde_json::Map::new();
  if let Some(title) = title {
    body.insert("title".into(), json!(title));
  }
  if let Some(description) = description {
    body.insert("description".into(), json!(description));
  }
  if let Some(due) = due {
    body.insert(
      "due_on".into(),
      if due.is_empty() { Value::Null } else { json!(if due.contains('T') { due.to_string() } else { format!("{due}T23:59:59Z") }) },
    );
  }
  tracker.send("PATCH", &format!("/milestones/{}", encode(id)), Some(Value::Object(body))).map(|item| milestone(&item))
}

/// Deletes a milestone by its number.
pub fn delete_milestone(tracker: &Tracker, id: &str) -> Result<(), String> {
  tracker.send("DELETE", &format!("/milestones/{}", encode(id)), None).map(|_| ())
}

/// The people an issue can be assigned to.
pub fn assignable(tracker: &Tracker) -> Result<Vec<String>, String> {
  let items = tracker.collect(&format!("/assignees?per_page={PAGE}"), usize::MAX, |_| true)?;
  Ok(items.iter().map(|person| text(person, "login")).filter(|name| !name.is_empty()).collect())
}
