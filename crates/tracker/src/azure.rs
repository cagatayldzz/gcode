//! Azure Boards: work items are found with WIQL and changed with JSON Patch, and are mapped to the same shape as GitHub's issues.

use crate::github::apply;
use crate::{matches, text, Comment, Edit, Issue, Label, Listing, Milestone, NewIssue, Query, State, Tracker, SCAN_LIMIT};
use serde_json::{json, Value};

/// The version of the Boards API every request asks for.
const API_VERSION: &str = "api-version=7.1";

/// The version of the comments of a work item, which the service still serves as a preview.
const COMMENTS_VERSION: &str = "api-version=7.1-preview.4";

/// The version of the tags of a project, which the service still serves as a preview.
const TAGS_VERSION: &str = "api-version=7.1-preview.1";

/// How many work items one read of the items themselves may name.
const BATCH: usize = 200;

/// The fields of a work item the panel shows; asking for these only keeps the answer small.
const FIELDS: &str = "System.Id,System.Title,System.State,System.WorkItemType,System.CreatedBy,System.CreatedDate,System.ChangedDate,\
Microsoft.VSTS.Common.ClosedDate,System.Description,System.Tags,System.CommentCount,System.AssignedTo,System.IterationPath";

/// The states that count as closed.
const CLOSED: [&str; 4] = ["Closed", "Done", "Removed", "Resolved"];

/// The states tried, in this order, to close a work item: the processes of Azure Boards name the end of the work differently.
const TO_CLOSE: [&str; 3] = ["Closed", "Done", "Resolved"];

/// The states tried, in this order, to open a work item again.
const TO_OPEN: [&str; 5] = ["Active", "To Do", "Committed", "Approved", "New"];

/// A string for a WIQL query, in single quotes.
fn quote(value: &str) -> String {
  format!("'{}'", value.replace('\'', "''"))
}

/// The work items that match `query`, newest first. Without search words the service cuts the list at the limit; with them it hands
/// over the newest [`SCAN_LIMIT`] items, which are filtered in batches until the limit is reached.
pub fn list(tracker: &Tracker, query: &Query) -> Result<Listing, String> {
  let mut conditions = vec!["[System.TeamProject] = @project".to_string()];
  let states = CLOSED.map(quote).join(", ");
  match query.state {
    State::Open => conditions.push(format!("[System.State] NOT IN ({states})")),
    State::Closed => conditions.push(format!("[System.State] IN ({states})")),
    State::All => {}
  }
  if let Some(assignee) = &query.assignee {
    conditions.push(match assignee.as_str() {
      "none" => "[System.AssignedTo] = ''".to_string(),
      "@me" | "me" => "[System.AssignedTo] = @Me".to_string(),
      name => format!("[System.AssignedTo] = {}", quote(name)),
    });
  }
  if let Some(author) = &query.author {
    conditions.push(if matches!(author.as_str(), "@me" | "me") {
      "[System.CreatedBy] = @Me".into()
    } else {
      format!("[System.CreatedBy] = {}", quote(author))
    });
  }
  conditions.extend(query.labels.iter().map(|label| format!("[System.Tags] CONTAINS {}", quote(label))));
  if let Some(milestone) = &query.milestone {
    conditions.push(if milestone == "none" {
      "[System.IterationPath] = @project".to_string()
    } else {
      format!("[System.IterationPath] = {}", quote(&tracker.find_milestone(milestone)?.id))
    });
  }
  let wiql = format!("SELECT [System.Id] FROM WorkItems WHERE {} ORDER BY [System.ChangedDate] DESC", conditions.join(" AND "));
  let limit = query.limit.clamp(1, 1000);
  let searching = !query.search.trim().is_empty();
  // One more than the scan covers shows whether the query had items beyond it.
  let top = if searching { SCAN_LIMIT + 1 } else { limit };
  let found = tracker.send("POST", &format!("/_apis/wit/wiql?{API_VERSION}&$top={top}"), Some(json!({ "query": wiql })))?;
  let mut ids: Vec<String> =
    found["workItems"].as_array().into_iter().flatten().filter_map(|item| item["id"].as_u64()).map(|id| id.to_string()).collect();
  let beyond_scan = searching && ids.len() > SCAN_LIMIT;
  ids.truncate(SCAN_LIMIT);
  let mut issues: Vec<Issue> = Vec::new();
  for chunk in ids.chunks(BATCH) {
    let items = tracker.get(&format!("/_apis/wit/workitems?ids={}&fields={FIELDS}&{API_VERSION}", chunk.join(",")))?;
    issues.extend(items["value"].as_array().into_iter().flatten().map(work_item).filter(|issue| !searching || matches(issue, &query.search)));
    // Enough matches: the rest of the scan is not needed.
    if issues.len() >= limit {
      break;
    }
  }
  issues.truncate(limit);
  // Older items were not looked at, and the limit did not stop the scan: the list may miss matches.
  let incomplete = beyond_scan && issues.len() < limit;
  issues.sort_by_key(|issue| std::cmp::Reverse(issue.number));
  Ok(Listing { issues, incomplete })
}

/// The path of one work item.
fn item_path(number: u64) -> String {
  format!("/_apis/wit/workitems/{number}")
}

/// One work item as the service answers for it.
fn read(tracker: &Tracker, number: u64) -> Result<Value, String> {
  tracker.get(&format!("{}?fields={FIELDS}&{API_VERSION}", item_path(number)))
}

/// One work item.
pub fn get(tracker: &Tracker, number: u64) -> Result<Issue, String> {
  read(tracker, number).map(|item| work_item(&item))
}

/// The name of a person field: an identity answers with a name and an address, older answers with a plain text.
fn person(value: &Value) -> String {
  value.as_str().map(str::to_string).unwrap_or_else(|| text(value, "displayName"))
}

/// What follows the project at the start of an iteration path (`Shop\Sprint 1` is `Sprint 1`); empty for the project itself.
fn relative(path: &str) -> String {
  path.split_once('\\').map(|(_, rest)| rest.to_string()).unwrap_or_default()
}

/// Maps the fields of a work item to an issue.
fn work_item(item: &Value) -> Issue {
  let fields = &item["fields"];
  let state = text(fields, "System.State");
  Issue {
    number: item["id"].as_u64().unwrap_or_default(),
    title: text(fields, "System.Title"),
    body: plain(&text(fields, "System.Description")),
    author: person(&fields["System.CreatedBy"]),
    url: text(&item["_links"]["html"], "href"),
    open: !CLOSED.contains(&state.as_str()),
    state_reason: state,
    locked: false,
    labels: text(fields, "System.Tags").split(';').map(str::trim).filter(|tag| !tag.is_empty()).map(str::to_string).collect(),
    comments: fields["System.CommentCount"].as_u64().unwrap_or_default(),
    created: text(fields, "System.CreatedDate"),
    updated: text(fields, "System.ChangedDate"),
    closed: text(fields, "Microsoft.VSTS.Common.ClosedDate"),
    assignees: Some(person(&fields["System.AssignedTo"])).filter(|name| !name.is_empty()).into_iter().collect(),
    milestone: relative(&text(fields, "System.IterationPath")),
    kind: text(fields, "System.WorkItemType"),
    pull: None,
  }
}

/// One JSON Patch operation that sets a field.
fn set(field: &str, value: impl Into<Value>) -> Value {
  json!({"op": "add", "path": format!("/fields/{field}"), "value": value.into()})
}

/// Creates a work item of the kind asked for (a Task by default).
pub fn create(tracker: &Tracker, new: &NewIssue) -> Result<Issue, String> {
  let kind = if new.kind.is_empty() { "Task" } else { new.kind.as_str() };
  let mut operations = vec![set("System.Title", new.title.as_str())];
  if !new.body.is_empty() {
    operations.push(set("System.Description", new.body.as_str()));
  }
  if !new.labels.is_empty() {
    operations.push(set("System.Tags", new.labels.join("; ")));
  }
  if let Some(assignee) = new.assignees.first() {
    operations.push(set("System.AssignedTo", assignee.as_str()));
  }
  if !new.milestone.is_empty() {
    operations.push(set("System.IterationPath", tracker.find_milestone(&new.milestone)?.id));
  }
  tracker
    .send("POST", &format!("/_apis/wit/workitems/${}?{API_VERSION}", crate::encode(kind)), Some(Value::Array(operations)))
    .map(|item| work_item(&item))
}

/// Changes a work item: tags are the current ones with the changes applied, and the assignee is a single person.
pub fn edit(tracker: &Tracker, number: u64, edit: &Edit) -> Result<Issue, String> {
  let mut operations = Vec::new();
  if let Some(title) = &edit.title {
    operations.push(set("System.Title", title.as_str()));
  }
  if let Some(body) = &edit.body {
    operations.push(set("System.Description", body.as_str()));
  }
  let sets = !edit.add_labels.is_empty() || !edit.remove_labels.is_empty() || !edit.add_assignees.is_empty() || !edit.remove_assignees.is_empty();
  let current = if sets || edit.milestone.as_deref() == Some("") { Some(get(tracker, number)?) } else { None };
  if let Some(current) = &current {
    if !edit.add_labels.is_empty() || !edit.remove_labels.is_empty() {
      operations.push(set("System.Tags", apply(&current.labels, &edit.add_labels, &edit.remove_labels).join("; ")));
    }
    if !edit.add_assignees.is_empty() || !edit.remove_assignees.is_empty() {
      let wanted = apply(&current.assignees, &edit.add_assignees, &edit.remove_assignees);
      operations.push(set("System.AssignedTo", wanted.first().cloned().unwrap_or_default()));
    }
  }
  if let Some(milestone) = &edit.milestone {
    let path = if milestone.is_empty() {
      // The project itself is the iteration of a work item that is in none.
      let raw = read(tracker, number)?;
      text(&raw["fields"], "System.IterationPath").split('\\').next().unwrap_or_default().to_string()
    } else {
      tracker.find_milestone(milestone)?.id
    };
    operations.push(set("System.IterationPath", path));
  }
  tracker.send("PATCH", &format!("{}?{API_VERSION}", item_path(number)), Some(Value::Array(operations))).map(|item| work_item(&item))
}

/// Closes a work item, or makes it active again, trying the state names the processes of Azure Boards use.
pub fn set_state(tracker: &Tracker, number: u64, open: bool) -> Result<Issue, String> {
  let candidates: &[&str] = if open { &TO_OPEN } else { &TO_CLOSE };
  let mut first_error = String::new();
  for state in candidates {
    match tracker.send("PATCH", &format!("{}?{API_VERSION}", item_path(number)), Some(json!([set("System.State", *state)]))) {
      Ok(item) => return Ok(work_item(&item)),
      Err(message) if first_error.is_empty() => first_error = message,
      Err(_) => {}
    }
  }
  Err(format!("The process of this project accepts none of the states {}. {first_error}", candidates.join(", ")))
}

/// The path of the comments of a work item.
fn comments_path(number: u64) -> String {
  format!("/_apis/wit/workItems/{number}/comments")
}

/// Normalizes a comment; its text is HTML.
fn comment(item: &Value) -> Comment {
  Comment {
    id: item["id"].as_u64().map(|id| id.to_string()).unwrap_or_default(),
    author: person(&item["createdBy"]),
    body: plain(&text(item, "text")),
    created: text(item, "createdDate"),
  }
}

/// The comments of a work item, oldest first.
pub fn comments(tracker: &Tracker, number: u64) -> Result<Vec<Comment>, String> {
  let answer = tracker.get(&format!("{}?$top=200&order=asc&{COMMENTS_VERSION}", comments_path(number)))?;
  Ok(answer["comments"].as_array().into_iter().flatten().map(comment).collect())
}

/// Adds a comment.
pub fn add_comment(tracker: &Tracker, number: u64, body: &str) -> Result<Comment, String> {
  tracker.send("POST", &format!("{}?{COMMENTS_VERSION}", comments_path(number)), Some(json!({"text": body}))).map(|item| comment(&item))
}

/// Replaces the text of a comment.
pub fn edit_comment(tracker: &Tracker, number: u64, id: &str, body: &str) -> Result<Comment, String> {
  tracker
    .send("PATCH", &format!("{}/{}?{COMMENTS_VERSION}", comments_path(number), crate::encode(id)), Some(json!({"text": body})))
    .map(|item| comment(&item))
}

/// Removes a comment.
pub fn delete_comment(tracker: &Tracker, number: u64, id: &str) -> Result<(), String> {
  tracker.send("DELETE", &format!("{}/{}?{COMMENTS_VERSION}", comments_path(number), crate::encode(id)), None).map(|_| ())
}

/// Moves a work item to the recycle bin of the project.
pub fn delete(tracker: &Tracker, number: u64) -> Result<(), String> {
  tracker.send("DELETE", &format!("{}?{API_VERSION}", item_path(number)), None).map(|_| ())
}

/// The tags of the project, which are what Azure Boards has in place of labels.
pub fn labels(tracker: &Tracker) -> Result<Vec<Label>, String> {
  let answer = tracker.get(&format!("/_apis/wit/tags?{TAGS_VERSION}"))?;
  Ok(answer["value"].as_array().into_iter().flatten().map(|tag| Label { name: text(tag, "name"), ..Label::default() }).collect())
}

/// Deletes a tag from the project, and so from every work item.
pub fn delete_label(tracker: &Tracker, name: &str) -> Result<(), String> {
  tracker.send("DELETE", &format!("/_apis/wit/tags/{}?{TAGS_VERSION}", crate::encode(name)), None).map(|_| ())
}

/// The iterations of the project, with their path as the identity.
pub fn milestones(tracker: &Tracker) -> Result<Vec<Milestone>, String> {
  let root = tracker.get(&format!("/_apis/wit/classificationnodes/Iterations?$depth=6&{API_VERSION}"))?;
  let mut found = Vec::new();
  walk(&root, &text(&root, "name"), &mut found);
  Ok(found)
}

/// Collects an iteration and those below it; the project's own root is not offered as a milestone.
fn walk(node: &Value, path: &str, found: &mut Vec<Milestone>) {
  if path.contains('\\') {
    let attributes = &node["attributes"];
    found.push(Milestone {
      id: path.to_string(),
      title: relative(path),
      description: String::new(),
      open: true,
      due: text(attributes, "finishDate"),
    });
  }
  for child in node["children"].as_array().into_iter().flatten() {
    walk(child, &format!("{path}\\{}", text(child, "name")), found);
  }
}

/// Work item descriptions are HTML: keeps the text, with a new line where a block ends.
pub fn plain(html: &str) -> String {
  let mut text = String::new();
  let mut tag = String::new();
  let mut inside = false;
  for ch in html.chars() {
    match ch {
      '<' => {
        inside = true;
        tag.clear();
      }
      '>' if inside => {
        inside = false;
        let lower = tag.to_lowercase();
        let name = lower.strip_prefix('/').unwrap_or(&lower);
        // Line breaks and the ends of blocks start a new line; inline tags (bold, links) do not.
        let block = ["br", "div", "p", "li", "h1", "h2", "h3", "tr"]
          .iter()
          .any(|block| name == *block || name.starts_with(&format!("{block} ")) || name.starts_with(&format!("{block}/")));
        if block && !text.is_empty() && !text.ends_with('\n') {
          text.push('\n');
        }
      }
      _ if inside => tag.push(ch),
      _ => text.push(ch),
    }
  }
  [("&nbsp;", " "), ("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#39;", "'"), ("&amp;", "&")]
    .iter()
    .fold(text, |text, (entity, replacement)| text.replace(entity, replacement))
    .trim()
    .to_string()
}
