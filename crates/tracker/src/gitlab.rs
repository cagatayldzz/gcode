//! GitLab issues through the REST interface of the project.

use crate::{encode, encode_all, matches, names, text, Comment, Edit, Issue, Label, Listing, Milestone, NewIssue, Pull, Query, State, Tracker, PAGE};
use serde_json::{json, Map, Value};

/// Normalizes a GitLab issue (`iid` is the number the project shows).
fn issue(item: &Value) -> Issue {
  Issue {
    number: item["iid"].as_u64().unwrap_or_default(),
    title: text(item, "title"),
    body: text(item, "description"),
    author: text(&item["author"], "username"),
    url: text(item, "web_url"),
    open: item["state"] == "opened",
    state_reason: String::new(),
    locked: item["discussion_locked"].as_bool().unwrap_or_default(),
    labels: names(&item["labels"], "name"),
    comments: item["user_notes_count"].as_u64().unwrap_or_default(),
    created: text(item, "created_at"),
    updated: text(item, "updated_at"),
    closed: text(item, "closed_at"),
    assignees: names(&item["assignees"], "username"),
    milestone: text(&item["milestone"], "title"),
    kind: String::new(),
    pull: None,
  }
}

/// Normalizes a merge request, whose common fields are written like those of an issue.
fn pull(item: &Value) -> Issue {
  Issue {
    pull: Some(Pull {
      merged: item["state"] == "merged",
      draft: item["draft"].as_bool().unwrap_or_default(),
      reviewers: names(&item["reviewers"], "username"),
      source: text(item, "source_branch"),
      target: text(item, "target_branch"),
    }),
    ..issue(item)
  }
}

/// The open merge requests, or the closed and the merged ones (GitLab keeps those two apart), newest first.
pub fn pulls(tracker: &Tracker, open: bool, limit: usize) -> Result<Vec<Issue>, String> {
  let states: &[&str] = if open { &["opened"] } else { &["closed", "merged"] };
  let mut found = Vec::new();
  for state in states {
    let path = format!("/merge_requests?state={state}&order_by=created_at&sort=desc&per_page={PAGE}");
    found.extend(tracker.collect(&path, limit, |_| true)?.iter().map(pull));
  }
  Ok(found)
}

/// One merge request.
pub fn get_pull(tracker: &Tracker, number: u64) -> Result<Issue, String> {
  tracker.get(&format!("/merge_requests/{number}")).map(|item| pull(&item))
}

/// Normalizes a note, which is what GitLab calls a comment.
fn comment(item: &Value) -> Comment {
  Comment {
    id: item["id"].as_u64().map(|id| id.to_string()).unwrap_or_default(),
    author: text(&item["author"], "username"),
    body: text(item, "body"),
    created: text(item, "created_at"),
  }
}

/// The issues that match `query`. GitLab filters by state, labels, people and milestone itself; the search words are checked while the
/// pages are read, before the limit is applied.
pub fn list(tracker: &Tracker, query: &Query) -> Result<Listing, String> {
  let state = match query.state {
    State::Open => "opened",
    State::Closed => "closed",
    State::All => "all",
  };
  let mut path = format!("/issues?state={state}&order_by=created_at&sort=desc&per_page={PAGE}");
  if let Some(assignee) = &query.assignee {
    path += &if assignee == "none" { "&assignee_id=None".to_string() } else { format!("&assignee_username={}", encode(assignee)) };
  }
  if let Some(author) = &query.author {
    path += &format!("&author_username={}", encode(author));
  }
  if !query.labels.is_empty() {
    path += &format!("&labels={}", encode_all(&query.labels));
  }
  if let Some(milestone) = &query.milestone {
    path += &format!("&milestone={}", if milestone == "none" { "None".to_string() } else { encode(milestone) });
  }
  let searching = !query.search.trim().is_empty();
  let (items, incomplete) = tracker.scan(&path, query.limit, |item| !searching || matches(&issue(item), &query.search))?;
  Ok(Listing { issues: items.iter().map(issue).collect(), incomplete })
}

/// One issue.
pub fn get(tracker: &Tracker, number: u64) -> Result<Issue, String> {
  tracker.get(&format!("/issues/{number}")).map(|item| issue(&item))
}

/// The comments under an issue, without the notes GitLab writes about changes ("changed the description").
pub fn comments(tracker: &Tracker, number: u64) -> Result<Vec<Comment>, String> {
  let items =
    tracker.collect(&format!("/{}/{number}/notes?sort=asc&order_by=created_at&per_page={PAGE}", tracker.collection()), usize::MAX, |note| {
      !note["system"].as_bool().unwrap_or_default()
    })?;
  Ok(items.iter().map(comment).collect())
}

/// The id of the member of the project named `username`, which GitLab wants where the name would do on GitHub.
fn user_id(tracker: &Tracker, username: &str) -> Result<u64, String> {
  let members = tracker.get(&format!("/members/all?query={}&per_page={PAGE}", encode(username)))?;
  members
    .as_array()
    .into_iter()
    .flatten()
    .find(|member| text(member, "username").eq_ignore_ascii_case(username))
    .and_then(|member| member["id"].as_u64())
    .ok_or_else(|| format!("{username} is not a member of this project, so the issue cannot be assigned to them."))
}

/// The ids of the people named, in the order of the names.
fn user_ids(tracker: &Tracker, usernames: &[String]) -> Result<Vec<u64>, String> {
  usernames.iter().map(|name| user_id(tracker, name)).collect()
}

/// Opens an issue.
pub fn create(tracker: &Tracker, new: &NewIssue) -> Result<Issue, String> {
  let mut body = json!({"title": new.title, "description": new.body});
  if !new.labels.is_empty() {
    body["labels"] = json!(new.labels.join(","));
  }
  if !new.assignees.is_empty() {
    body["assignee_ids"] = json!(user_ids(tracker, &new.assignees)?);
  }
  if !new.milestone.is_empty() {
    body["milestone_id"] = json!(tracker.find_milestone(&new.milestone)?.id.parse::<u64>().unwrap_or_default());
  }
  tracker.send("POST", "/issues", Some(body)).map(|item| issue(&item))
}

/// Changes an issue with one request: labels are added and removed by name, assignees are the current ones with the changes applied.
pub fn edit(tracker: &Tracker, number: u64, edit: &Edit) -> Result<Issue, String> {
  let mut body = Map::new();
  if let Some(title) = &edit.title {
    body.insert("title".into(), json!(title));
  }
  if let Some(text) = &edit.body {
    body.insert("description".into(), json!(text));
  }
  if !edit.add_labels.is_empty() {
    body.insert("add_labels".into(), json!(edit.add_labels.join(",")));
  }
  if !edit.remove_labels.is_empty() {
    body.insert("remove_labels".into(), json!(edit.remove_labels.join(",")));
  }
  if let Some(milestone) = &edit.milestone {
    // Zero takes the issue out of its milestone.
    let id = if milestone.is_empty() { 0 } else { tracker.find_milestone(milestone)?.id.parse::<u64>().unwrap_or_default() };
    body.insert("milestone_id".into(), json!(id));
  }
  if !edit.add_assignees.is_empty() || !edit.remove_assignees.is_empty() {
    // The people already assigned keep the ids the issue holds; only the people added are looked up.
    let raw = tracker.get(&format!("/issues/{number}"))?;
    let mut people: Vec<(String, u64)> = raw["assignees"]
      .as_array()
      .into_iter()
      .flatten()
      .filter_map(|person| Some((text(person, "username"), person["id"].as_u64()?)))
      .filter(|(name, _)| !edit.remove_assignees.iter().any(|gone| gone.eq_ignore_ascii_case(name)))
      .collect();
    for name in &edit.add_assignees {
      if !people.iter().any(|(have, _)| have.eq_ignore_ascii_case(name)) {
        people.push((name.clone(), user_id(tracker, name)?));
      }
    }
    body.insert("assignee_ids".into(), json!(people.iter().map(|(_, id)| *id).collect::<Vec<_>>()));
  }
  tracker.send("PUT", &format!("/issues/{number}"), Some(Value::Object(body))).map(|item| issue(&item))
}

/// Closes an issue, or opens it again; GitLab keeps no reason.
pub fn set_state(tracker: &Tracker, number: u64, open: bool) -> Result<Issue, String> {
  tracker
    .send("PUT", &format!("/{}/{number}", tracker.collection()), Some(json!({"state_event": if open { "reopen" } else { "close" }})))
    .map(|item| issue(&item))
}

/// Adds a comment.
pub fn add_comment(tracker: &Tracker, number: u64, body: &str) -> Result<Comment, String> {
  tracker.send("POST", &format!("/{}/{number}/notes", tracker.collection()), Some(json!({"body": body}))).map(|item| comment(&item))
}

/// Replaces the text of a comment.
pub fn edit_comment(tracker: &Tracker, number: u64, id: &str, body: &str) -> Result<Comment, String> {
  tracker.send("PUT", &format!("/{}/{number}/notes/{}", tracker.collection(), encode(id)), Some(json!({"body": body}))).map(|item| comment(&item))
}

/// Removes a comment.
pub fn delete_comment(tracker: &Tracker, number: u64, id: &str) -> Result<(), String> {
  tracker.send("DELETE", &format!("/{}/{number}/notes/{}", tracker.collection(), encode(id)), None).map(|_| ())
}

/// Locks or unlocks the conversation.
pub fn lock(tracker: &Tracker, number: u64, locked: bool) -> Result<Issue, String> {
  tracker.send("PUT", &format!("/issues/{number}"), Some(json!({"discussion_locked": locked}))).map(|item| issue(&item))
}

/// Deletes an issue for good.
pub fn delete(tracker: &Tracker, number: u64) -> Result<(), String> {
  tracker.send("DELETE", &format!("/issues/{number}"), None).map(|_| ())
}

/// The labels of the project.
pub fn labels(tracker: &Tracker) -> Result<Vec<Label>, String> {
  let items = tracker.collect(&format!("/labels?per_page={PAGE}"), usize::MAX, |_| true)?;
  Ok(items.iter().map(label).collect())
}

/// Normalizes a label; GitLab writes the color with `#`.
fn label(item: &Value) -> Label {
  Label { name: text(item, "name"), color: text(item, "color").trim_start_matches('#').to_string(), description: text(item, "description") }
}

/// Creates a label; GitLab insists on a color, so a missing one gets a neutral grey.
pub fn create_label(tracker: &Tracker, new: &Label) -> Result<Label, String> {
  let color = if new.color.is_empty() { "6c757d" } else { new.color.trim_start_matches('#') };
  let body = json!({"name": new.name, "color": format!("#{color}"), "description": new.description});
  tracker.send("POST", "/labels", Some(body)).map(|item| label(&item))
}

/// Deletes a label of the project.
pub fn delete_label(tracker: &Tracker, name: &str) -> Result<(), String> {
  tracker.send("DELETE", &format!("/labels/{}", encode(name)), None).map(|_| ())
}

/// The milestones of the project, open and closed.
pub fn milestones(tracker: &Tracker) -> Result<Vec<Milestone>, String> {
  let items = tracker.collect(&format!("/milestones?per_page={PAGE}"), usize::MAX, |_| true)?;
  Ok(items.iter().map(milestone).collect())
}

/// Normalizes a milestone.
fn milestone(item: &Value) -> Milestone {
  Milestone {
    id: item["id"].as_u64().map(|id| id.to_string()).unwrap_or_default(),
    title: text(item, "title"),
    description: text(item, "description"),
    open: item["state"] == "active",
    due: text(item, "due_date"),
  }
}

/// Creates a milestone.
pub fn create_milestone(tracker: &Tracker, title: &str, description: &str, due: &str) -> Result<Milestone, String> {
  let mut body = json!({"title": title, "description": description});
  if !due.is_empty() {
    body["due_date"] = json!(due.split('T').next().unwrap_or(due));
  }
  tracker.send("POST", "/milestones", Some(body)).map(|item| milestone(&item))
}

/// Changes a milestone by its identifier; a due date given empty is removed.
pub fn edit_milestone(tracker: &Tracker, id: &str, title: Option<&str>, description: Option<&str>, due: Option<&str>) -> Result<Milestone, String> {
  let mut body = serde_json::Map::new();
  if let Some(title) = title {
    body.insert("title".into(), json!(title));
  }
  if let Some(description) = description {
    body.insert("description".into(), json!(description));
  }
  if let Some(due) = due {
    body.insert("due_date".into(), json!(due.split('T').next().unwrap_or(due)));
  }
  tracker.send("PUT", &format!("/milestones/{}", encode(id)), Some(Value::Object(body))).map(|item| milestone(&item))
}

/// Deletes a milestone by its identifier.
pub fn delete_milestone(tracker: &Tracker, id: &str) -> Result<(), String> {
  tracker.send("DELETE", &format!("/milestones/{}", encode(id)), None).map(|_| ())
}

/// The members of the project, who can be assigned.
pub fn assignable(tracker: &Tracker) -> Result<Vec<String>, String> {
  let items = tracker.collect(&format!("/members/all?per_page={PAGE}"), usize::MAX, |_| true)?;
  Ok(items.iter().map(|member| text(member, "username")).filter(|name| !name.is_empty()).collect())
}
