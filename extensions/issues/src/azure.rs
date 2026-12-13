//! Azure DevOps Boards: work items are read with WIQL and mapped to the same shape as the issues of GitHub.

use crate::{issue::Issue, text, Draft, Filter};
use serde_json::{json, Value};
use ws_extensions::{Host, Repository};

/// The version of the Boards API every request asks for.
const API_VERSION: &str = "api-version=7.1";

/// The fields of a work item the panel shows; asking for these only keeps the answer small.
const FIELDS: &str =
  "System.Id,System.Title,System.State,System.WorkItemType,System.CreatedBy,System.CreatedDate,System.Description,System.Tags,System.CommentCount,System.AssignedTo";

/// The states that count as closed.
const CLOSED: [&str; 4] = ["Closed", "Done", "Removed", "Resolved"];

/// The work items of the project that are open or closed, newest first.
pub fn load(host: &dyn Host, repository: &Repository, filter: Filter) -> Result<Vec<Issue>, String> {
  let test = if filter == Filter::Open { "NOT IN" } else { "IN" };
  let states = CLOSED.map(|state| format!("'{state}'")).join(", ");
  let query = format!(
    "SELECT [System.Id] FROM WorkItems WHERE [System.TeamProject] = @project AND [System.State] {test} ({states}) ORDER BY [System.ChangedDate] DESC"
  );
  let found = host.request("POST", &format!("{}/_apis/wit/wiql?{API_VERSION}&$top=100", repository.path), Some(json!({ "query": query })))?;
  let ids: Vec<String> =
    found["workItems"].as_array().into_iter().flatten().filter_map(|item| item["id"].as_u64()).map(|id| id.to_string()).collect();
  if ids.is_empty() {
    return Ok(Vec::new());
  }
  // Azure DevOps answers for at most 200 items at a time; the query above asks for at most 100.
  let items = host.request("GET", &format!("{}/_apis/wit/workitems?ids={}&fields={FIELDS}&{API_VERSION}", repository.path, ids.join(",")), None)?;
  let mut issues: Vec<Issue> = items["value"].as_array().into_iter().flatten().map(work_item).collect();
  issues.sort_by_key(|issue| std::cmp::Reverse(issue.number));
  Ok(issues)
}

/// Creates a work item with the JSON Patch body the service requires.
pub fn create(host: &dyn Host, repository: &Repository, draft: &Draft) -> Result<Issue, String> {
  let mut operations = vec![json!({"op": "add", "path": "/fields/System.Title", "value": draft.title})];
  if !draft.body.is_empty() {
    operations.push(json!({"op": "add", "path": "/fields/System.Description", "value": draft.body}));
  }
  let path = format!("{}/_apis/wit/workitems/${}?{API_VERSION}", repository.path, draft.kind);
  host.request("POST", &path, Some(Value::Array(operations))).map(|item| work_item(&item))
}

/// Closes an open work item, or makes a closed one active again.
pub fn toggle(host: &dyn Host, repository: &Repository, current: &Issue) -> Result<Issue, String> {
  let next = if current.open { "Closed" } else { "Active" };
  let path = format!("{}/_apis/wit/workitems/{}?{API_VERSION}", repository.path, current.number);
  host.request("PATCH", &path, Some(json!([{"op": "add", "path": "/fields/System.State", "value": next}]))).map(|item| work_item(&item))
}

/// Maps the fields of a work item to an issue.
fn work_item(item: &Value) -> Issue {
  let fields = &item["fields"];
  let state = text(fields, "System.State");
  let mut labels: Vec<String> = text(fields, "System.Tags").split(';').map(str::trim).filter(|tag| !tag.is_empty()).map(str::to_string).collect();
  let kind = text(fields, "System.WorkItemType");
  if !kind.is_empty() {
    labels.insert(0, kind);
  }
  Issue {
    number: item["id"].as_u64().unwrap_or_default(),
    title: text(fields, "System.Title"),
    body: plain(&text(fields, "System.Description")),
    author: text(&fields["System.CreatedBy"], "displayName"),
    url: text(&item["_links"]["html"], "href"),
    open: !CLOSED.contains(&state.as_str()),
    labels,
    comments: fields["System.CommentCount"].as_u64().unwrap_or_default(),
    created: text(fields, "System.CreatedDate"),
    assignees: Some(text(&fields["System.AssignedTo"], "displayName")).filter(|name| !name.is_empty()).into_iter().collect(),
    milestone: String::new(),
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
