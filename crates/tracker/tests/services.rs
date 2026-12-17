//! Runs the tracker against fake services and checks what it asks for on GitHub, GitLab and Azure Boards, and how it reads the answers.

use serde_json::{json, Value};
use std::sync::Mutex;
use ws_tracker::{matches, Edit, Issue, Label, NewIssue, Query, Reason, Requester, Service, State, Tracker};

/// How a fake service answers a method and a path; `None` is an error.
type Answer = Box<dyn Fn(&str, &str) -> Option<Value> + Send + Sync>;

/// A service that answers by request line and keeps what it was asked.
struct Fake {
  answer: Answer,
  log: Mutex<Vec<(String, Option<Value>)>>,
}

impl Fake {
  /// A service that answers with `answer(method, path)`; `None` is an error.
  fn new(answer: impl Fn(&str, &str) -> Option<Value> + Send + Sync + 'static) -> Self {
    Self { answer: Box::new(answer), log: Mutex::default() }
  }

  /// The requests so far, as `METHOD path`.
  fn requests(&self) -> Vec<String> {
    self.log.lock().unwrap().iter().map(|(line, _)| line.clone()).collect()
  }

  /// The body of the last request whose line starts with `prefix`.
  fn body(&self, prefix: &str) -> Value {
    self.log.lock().unwrap().iter().rev().find(|(line, _)| line.starts_with(prefix)).and_then(|(_, body)| body.clone()).unwrap_or(Value::Null)
  }
}

impl Requester for Fake {
  /// Records the request and answers it.
  fn request(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
    self.log.lock().unwrap().push((format!("{method} {path}"), body));
    (self.answer)(method, path).ok_or_else(|| format!("unexpected {method} {path}"))
  }
}

/// A GitHub issue as the service answers for it.
fn github_issue(number: u64, state: &str) -> Value {
  json!({"number": number, "title": format!("Issue {number}"), "body": "text", "user": {"login": "ada"}, "html_url": format!("https://x/{number}"),
    "state": state, "state_reason": if state == "closed" { "completed" } else { "" }, "locked": false, "labels": [{"name": "bug"}], "comments": 1,
    "created_at": "2026-12-01T09:30:00Z", "assignees": [{"login": "grace"}], "milestone": {"title": "v1"}})
}

/// A GitLab issue as the service answers for it.
fn gitlab_issue(iid: u64, state: &str) -> Value {
  json!({"iid": iid, "title": format!("Issue {iid}"), "description": "text", "state": state, "author": {"username": "ada"}, "web_url": "https://x",
    "labels": ["bug"], "assignees": [{"username": "grace", "id": 7}], "milestone": {"title": "v1"}, "user_notes_count": 2, "discussion_locked": true})
}

/// A work item of Azure Boards as the service answers for it.
fn work_item(id: u64, state: &str, tags: &str) -> Value {
  json!({"id": id, "fields": {"System.Title": format!("Item {id}"), "System.State": state, "System.WorkItemType": "Bug", "System.Tags": tags,
    "System.AssignedTo": {"displayName": "Grace"}, "System.IterationPath": "Shop\\Sprint 1"}, "_links": {"html": {"href": "https://x"}}})
}

/// A GitHub list asks for the state and every filter, skips pull requests, and keeps reading while pages are full.
#[test]
fn github_lists_with_filters_and_reads_every_full_page() {
  let full: Vec<Value> = (1..=100).map(|number| github_issue(number, "open")).collect();
  let fake = Fake::new(move |method, path| match (method, path) {
    ("GET", "/r/milestones?state=all&per_page=100") => Some(json!([{"number": 3, "title": "v1", "state": "open"}])),
    ("GET", path) if path.contains("&page=2") => Some(json!([github_issue(101, "open"), {"number": 102, "pull_request": {}}])),
    ("GET", path) if path.starts_with("/r/issues?") => Some(Value::Array(full.clone())),
    _ => None,
  });
  let tracker = Tracker::new(Service::GitHub, "/r", &fake);
  let query = Query {
    state: State::All,
    assignee: Some("grace".into()),
    author: Some("ada".into()),
    labels: vec!["good first issue".into(), "bug".into()],
    milestone: Some("v1".into()),
    limit: 150,
    ..Query::default()
  };
  let issues = tracker.list(&query).unwrap();
  assert_eq!(issues.len(), 101, "the pull request is left out");
  let requests = fake.requests();
  assert!(
    requests.contains(
      &"GET /r/issues?state=all&sort=created&direction=desc&per_page=100&assignee=grace&creator=ada&labels=good%20first%20issue,bug&milestone=3"
        .to_string()
    ),
    "{requests:?}"
  );
  assert!(requests.iter().any(|line| line.ends_with("&page=2")));
}

/// GitHub changes: create with labels, close with a reason, reopen, lock with a reason, comments and labels.
#[test]
fn github_changes_issues_labels_and_comments() {
  let fake = Fake::new(|method, path| match (method, path) {
    ("GET", "/r/milestones?state=all&per_page=100") => Some(json!([{"number": 3, "title": "v1", "state": "open"}])),
    ("GET", "/r/issues/5") => Some(github_issue(5, "open")),
    ("POST", "/r/issues") | ("PATCH", "/r/issues/5") => Some(github_issue(5, "open")),
    ("PUT", "/r/issues/5/lock") | ("DELETE", "/r/issues/5/lock") => Some(Value::Null),
    ("POST", "/r/issues/5/comments") | ("PATCH", "/r/issues/comments/9") => Some(json!({"id": 9, "user": {"login": "me"}, "body": "hi"})),
    ("DELETE", "/r/issues/comments/9") | ("DELETE", "/r/labels/good%20first") => Some(Value::Null),
    ("POST", "/r/labels") => Some(json!({"name": "new", "color": "ff0000", "description": ""})),
    _ => None,
  });
  let tracker = Tracker::new(Service::GitHub, "/r", &fake);
  tracker
    .create(&NewIssue {
      title: "T".into(),
      body: "B".into(),
      labels: vec!["bug".into()],
      assignees: vec!["ada".into()],
      milestone: "v1".into(),
      ..NewIssue::default()
    })
    .unwrap();
  assert_eq!(fake.body("POST /r/issues"), json!({"title": "T", "body": "B", "labels": ["bug"], "assignees": ["ada"], "milestone": 3}));
  assert!(tracker.create(&NewIssue::default()).is_err(), "an issue needs a title");

  tracker.close(5, Some(Reason::NotPlanned)).unwrap();
  assert_eq!(fake.body("PATCH /r/issues/5"), json!({"state": "closed", "state_reason": "not_planned"}));
  tracker.reopen(5).unwrap();
  assert_eq!(fake.body("PATCH /r/issues/5"), json!({"state": "open", "state_reason": "reopened"}));

  // Labels and assignees are the current ones with the changes applied, in one request; an empty milestone takes it away.
  let edit = Edit {
    add_labels: vec!["urgent".into()],
    remove_labels: vec!["BUG".into()],
    remove_assignees: vec!["grace".into()],
    milestone: Some(String::new()),
    ..Edit::default()
  };
  tracker.edit(5, &edit).unwrap();
  assert_eq!(fake.body("PATCH /r/issues/5"), json!({"labels": ["urgent"], "assignees": [], "milestone": null}));

  tracker.lock(5, true, Some("too heated")).unwrap();
  assert_eq!(fake.body("PUT /r/issues/5/lock"), json!({"lock_reason": "too heated"}));
  assert!(tracker.lock(5, true, Some("because")).is_err());
  tracker.lock(5, false, None).unwrap();

  assert_eq!(tracker.comment(5, "hi").unwrap().id, "9");
  assert!(tracker.comment(5, "  ").is_err());
  tracker.edit_comment(5, "9", "changed").unwrap();
  tracker.delete_comment(5, "9").unwrap();
  tracker.create_label(&Label { name: "new".into(), color: "#ff0000".into(), description: String::new() }).unwrap();
  assert_eq!(fake.body("POST /r/labels")["color"], "ff0000", "the color goes without #");
  tracker.delete_label("good first").unwrap();
  assert!(tracker.delete(5).is_err(), "GitHub issues cannot be deleted over REST");
  assert!(fake.requests().iter().all(|line| !line.contains("DELETE /r/issues/5 ")));
}

/// A pull request is not an issue, and a milestone that does not exist is named with the ones that do.
#[test]
fn github_refuses_a_pull_request_and_an_unknown_milestone() {
  let fake = Fake::new(|method, path| match (method, path) {
    ("GET", "/r/issues/8") => Some(json!({"number": 8, "pull_request": {}})),
    ("GET", "/r/milestones?state=all&per_page=100") => Some(json!([{"number": 3, "title": "v1", "state": "open"}])),
    _ => None,
  });
  let tracker = Tracker::new(Service::GitHub, "/r", &fake);
  assert!(tracker.get_issue(8).unwrap_err().contains("pull request"));
  let error = tracker.create(&NewIssue { title: "T".into(), milestone: "v9".into(), ..NewIssue::default() }).unwrap_err();
  assert!(error.contains("v9") && error.contains("v1"), "{error}");
}

/// GitLab speaks of `opened`, filters by every field itself, hides its system notes, and needs user ids to assign.
#[test]
fn gitlab_lists_comments_and_assigns_by_user_id() {
  let fake = Fake::new(|method, path| match (method, path) {
    ("GET", path) if path.starts_with("/p/issues?") => Some(json!([gitlab_issue(4, "opened")])),
    ("GET", "/p/issues/4") => Some(gitlab_issue(4, "opened")),
    ("GET", path) if path.starts_with("/p/issues/4/notes?") => Some(json!([
      {"id": 1, "system": true, "body": "changed the description", "author": {"username": "ada"}},
      {"id": 2, "system": false, "body": "A real comment", "author": {"username": "grace"}}
    ])),
    ("GET", path) if path.starts_with("/p/members/all?query=ada") => Some(json!([{"id": 3, "username": "ada2"}, {"id": 5, "username": "Ada"}])),
    ("GET", path) if path.starts_with("/p/members/all?query=nobody") => Some(json!([])),
    ("GET", path) if path.starts_with("/p/milestones?") => Some(json!([{"id": 42, "title": "v1", "state": "active"}])),
    ("PUT", "/p/issues/4") | ("POST", "/p/issues") => Some(gitlab_issue(4, "closed")),
    _ => None,
  });
  let tracker = Tracker::new(Service::GitLab, "/p", &fake);
  let issues = tracker
    .list(&Query {
      state: State::Closed,
      assignee: Some("grace".into()),
      milestone: Some("v 1".into()),
      labels: vec!["bug".into()],
      ..Query::default()
    })
    .unwrap();
  assert!(fake.requests()[0]
    .starts_with("GET /p/issues?state=closed&order_by=created_at&sort=desc&per_page=100&assignee_username=grace&labels=bug&milestone=v%201"));
  assert_eq!((issues[0].number, issues[0].open, issues[0].locked, issues[0].comments), (4, true, true, 2));
  assert_eq!(tracker.comments(4).unwrap().iter().map(|comment| comment.body.as_str()).collect::<Vec<_>>(), ["A real comment"]);

  tracker.close(4, Some(Reason::Duplicate)).unwrap();
  assert_eq!(fake.body("PUT /p/issues/4"), json!({"state_event": "close"}));
  tracker.reopen(4).unwrap();
  assert_eq!(fake.body("PUT /p/issues/4"), json!({"state_event": "reopen"}));
  tracker.lock(4, false, None).unwrap();
  assert_eq!(fake.body("PUT /p/issues/4"), json!({"discussion_locked": false}));

  // Assigning looks the member up by exact name; the current assignee (id 7) stays.
  let edit = Edit { add_assignees: vec!["ada".into()], add_labels: vec!["x".into(), "y".into()], milestone: Some("v1".into()), ..Edit::default() };
  tracker.edit(4, &edit).unwrap();
  assert_eq!(fake.body("PUT /p/issues/4"), json!({"add_labels": "x,y", "milestone_id": 42, "assignee_ids": [7, 5]}));
  let missing = Edit { add_assignees: vec!["nobody".into()], ..Edit::default() };
  assert!(tracker.edit(4, &missing).unwrap_err().contains("not a member"));
}

/// An Azure Boards list is a WIQL query with every filter in it, read back in batches and newest first.
#[test]
fn azure_lists_with_a_query_and_maps_work_items() {
  let fake = Fake::new(|method, path| match (method, path) {
    ("POST", path) if path.starts_with("/P/_apis/wit/wiql?") => Some(json!({"workItems": [{"id": 4}, {"id": 5}]})),
    ("GET", path) if path.starts_with("/P/_apis/wit/workitems?ids=4,5&") => {
      Some(json!({"value": [work_item(4, "Active", "a; b"), work_item(5, "Closed", "")]}))
    }
    ("GET", path) if path.starts_with("/P/_apis/wit/classificationnodes/Iterations") => {
      Some(json!({"name": "Shop", "children": [{"name": "Sprint 1", "attributes": {"finishDate": "2026-12-31T00:00:00Z"}}]}))
    }
    _ => None,
  });
  let tracker = Tracker::new(Service::AzureDevOps, "/P", &fake);
  let query = Query { assignee: Some("O'Brien".into()), labels: vec!["a".into()], milestone: Some("Sprint 1".into()), ..Query::default() };
  let issues = tracker.list(&query).unwrap();
  let wiql = fake.body("POST /P/_apis/wit/wiql")["query"].as_str().unwrap().to_string();
  assert!(wiql.contains("[System.State] NOT IN ('Closed', 'Done', 'Removed', 'Resolved')"), "{wiql}");
  assert!(wiql.contains("[System.AssignedTo] = 'O''Brien'") && wiql.contains("[System.Tags] CONTAINS 'a'"), "{wiql}");
  assert!(wiql.contains("[System.IterationPath] = 'Shop\\Sprint 1'"), "{wiql}");
  assert_eq!(issues.iter().map(|issue| issue.number).collect::<Vec<_>>(), [5, 4]);
  let four = &issues[1];
  assert_eq!(
    (four.kind.as_str(), four.milestone.as_str(), four.assignees.clone(), four.labels.clone()),
    ("Bug", "Sprint 1", vec!["Grace".to_string()], vec!["a".to_string(), "b".to_string()])
  );
  let milestones = tracker.milestones().unwrap();
  assert_eq!((milestones[0].id.as_str(), milestones[0].title.as_str()), ("Shop\\Sprint 1", "Sprint 1"));
}

/// Azure Boards changes work items with patch operations, tries the state names of the process, and has its own comments.
#[test]
fn azure_changes_work_items_with_patches() {
  let fake = Fake::new(|method, path| match (method, path) {
    ("GET", path) if path.starts_with("/P/_apis/wit/workitems/4?") => Some(work_item(4, "Active", "a; b")),
    ("PATCH", path) if path.starts_with("/P/_apis/wit/workitems/4?") => Some(work_item(4, "Active", "a")),
    ("POST", path) if path.starts_with("/P/_apis/wit/workitems/$User%20Story?") => Some(work_item(9, "New", "")),
    ("GET", path) if path.starts_with("/P/_apis/wit/workItems/4/comments?") => Some(
      json!({"comments": [{"id": 1, "text": "<div>Hello &amp; bye</div>", "createdBy": {"displayName": "Ada"}, "createdDate": "2026-12-01T09:30:00Z"}]}),
    ),
    ("POST", path) if path.starts_with("/P/_apis/wit/workItems/4/comments?") => {
      Some(json!({"id": 2, "text": "x", "createdBy": {"displayName": "Me"}}))
    }
    ("DELETE", path) if path.starts_with("/P/_apis/wit/workitems/4?") => Some(Value::Null),
    _ => None,
  });
  let tracker = Tracker::new(Service::AzureDevOps, "/P", &fake);
  tracker
    .create(&NewIssue {
      title: "T".into(),
      labels: vec!["a".into(), "b".into()],
      assignees: vec!["Grace".into()],
      kind: "User Story".into(),
      ..NewIssue::default()
    })
    .unwrap();
  assert_eq!(
    fake.body("POST /P/_apis/wit/workitems/$User%20Story"),
    json!([
      {"op": "add", "path": "/fields/System.Title", "value": "T"},
      {"op": "add", "path": "/fields/System.Tags", "value": "a; b"},
      {"op": "add", "path": "/fields/System.AssignedTo", "value": "Grace"}
    ])
  );
  let edit = Edit { title: Some("New".into()), remove_labels: vec!["b".into()], remove_assignees: vec!["grace".into()], ..Edit::default() };
  tracker.edit(4, &edit).unwrap();
  assert_eq!(
    fake.body("PATCH /P/_apis/wit/workitems/4"),
    json!([
      {"op": "add", "path": "/fields/System.Title", "value": "New"},
      {"op": "add", "path": "/fields/System.Tags", "value": "a"},
      {"op": "add", "path": "/fields/System.AssignedTo", "value": ""}
    ])
  );
  assert_eq!(tracker.comments(4).unwrap()[0].body, "Hello & bye");
  tracker.comment(4, "x").unwrap();
  assert_eq!(fake.body("POST /P/_apis/wit/workItems/4/comments"), json!({"text": "x"}));
  tracker.delete(4).unwrap();
  assert!(tracker.lock(4, true, None).is_err());
  assert!(tracker.create_milestone("S", "", "").is_err());
}

/// A process whose end state is not `Closed` is closed with the next name that it accepts.
#[test]
fn azure_closing_falls_back_to_the_next_state_name() {
  let fake = Fake::new(|method, path| match (method, path) {
    ("PATCH", path) if path.starts_with("/P/_apis/wit/workitems/4?") => Some(work_item(4, "Done", "")),
    _ => None,
  });
  let tracker = Tracker::new(Service::AzureDevOps, "/P", &fake);
  assert!(!tracker.close(4, None).unwrap().open);
  // The first name that the service takes ends the search.
  assert_eq!(fake.body("PATCH /P/_apis/wit/workitems/4")[0]["value"], "Closed");
  // When it takes none, the error lists the names that were tried.
  let refusing = Fake::new(|_, _| None);
  let error = Tracker::new(Service::AzureDevOps, "/P", &refusing).close(4, None).unwrap_err();
  assert!(error.contains("Closed, Done, Resolved"), "{error}");
  assert_eq!(refusing.requests().len(), 3);
}

/// The search words of the filter: plain words look in the title, number, author and text; `key:value` words look at the fields.
#[test]
fn the_search_words_filter_issues() {
  let issue = Issue {
    number: 12,
    title: "Crash on start".into(),
    body: "Stack trace".into(),
    author: "Ada".into(),
    labels: vec!["good first issue".into()],
    assignees: vec!["grace".into()],
    open: true,
    ..Issue::default()
  };
  for yes in ["", "crash", "#12", "12", "ada", "trace", "label:\"good first issue\"", "assignee:GRACE crash", "milestone:none", "state:open"] {
    assert!(matches(&issue, yes), "{yes:?} should match");
  }
  for no in ["label:bug", "assignee:none", "author:grace", "milestone:v1", "missing", "state:closed"] {
    assert!(!matches(&issue, no), "{no:?} should not match");
  }
}

/// A milestone is found by its title and changed in one request that holds only what was given; Azure Boards says it cannot.
#[test]
fn milestones_are_renamed_on_github_and_gitlab() {
  let github = Fake::new(|method, path| match (method, path) {
    ("GET", "/r/milestones?state=all&per_page=100") => Some(json!([{"number": 3, "title": "v1", "state": "open"}])),
    ("PATCH", "/r/milestones/3") => Some(json!({"number": 3, "title": "Stable", "state": "open"})),
    _ => None,
  });
  let tracker = Tracker::new(Service::GitHub, "/r", &github);
  assert_eq!(tracker.edit_milestone("v1", Some("Stable"), None, Some("")).unwrap().title, "Stable");
  assert_eq!(github.body("PATCH /r/milestones/3"), json!({"title": "Stable", "due_on": null}));
  assert!(tracker.edit_milestone("v1", None, None, None).is_err(), "an edit with nothing to change is refused");
  assert!(tracker.edit_milestone("v1", Some(" "), None, None).is_err(), "an empty title is refused");

  let gitlab = Fake::new(|method, path| match (method, path) {
    ("GET", path) if path.starts_with("/p/milestones?") => Some(json!([{"id": 42, "title": "v1", "state": "active"}])),
    ("PUT", "/p/milestones/42") => Some(json!({"id": 42, "title": "Stable", "state": "active"})),
    _ => None,
  });
  let tracker = Tracker::new(Service::GitLab, "/p", &gitlab);
  tracker.edit_milestone("v1", Some("Stable"), Some("Notes"), None).unwrap();
  assert_eq!(gitlab.body("PUT /p/milestones/42"), json!({"title": "Stable", "description": "Notes"}));

  let azure = Fake::new(|_, _| None);
  assert!(Tracker::new(Service::AzureDevOps, "/P", &azure).edit_milestone("v1", Some("x"), None, None).is_err());
  assert!(azure.requests().is_empty(), "Azure Boards is refused before any request");
}

/// A milestone is deleted by its identifier after it is found by title; Azure Boards is refused before any request.
#[test]
fn milestones_are_deleted_on_github_and_gitlab() {
  let github = Fake::new(|method, path| match (method, path) {
    ("GET", "/r/milestones?state=all&per_page=100") => Some(json!([{"number": 3, "title": "v1", "state": "open"}])),
    ("DELETE", "/r/milestones/3") => Some(Value::Null),
    _ => None,
  });
  Tracker::new(Service::GitHub, "/r", &github).delete_milestone("v1").unwrap();
  assert!(github.requests().contains(&"DELETE /r/milestones/3".to_string()));

  let gitlab = Fake::new(|method, path| match (method, path) {
    ("GET", path) if path.starts_with("/p/milestones?") => Some(json!([{"id": 42, "title": "v1", "state": "active"}])),
    ("DELETE", "/p/milestones/42") => Some(Value::Null),
    _ => None,
  });
  Tracker::new(Service::GitLab, "/p", &gitlab).delete_milestone("v1").unwrap();
  assert!(gitlab.requests().contains(&"DELETE /p/milestones/42".to_string()));

  let azure = Fake::new(|_, _| None);
  assert!(Tracker::new(Service::AzureDevOps, "/P", &azure).delete_milestone("v1").is_err());
  assert!(azure.requests().is_empty());
}

/// A GitHub issue whose title is `title`.
fn titled_github_issue(number: u64, title: &str) -> Value {
  let mut item = github_issue(number, "open");
  item["title"] = json!(title);
  item["body"] = json!("");
  item
}

/// A page of `count` GitHub issues numbered down from `first`, none of them matching "needle".
fn plain_github_page(first: u64, count: u64) -> Vec<Value> {
  (0..count).map(|offset| titled_github_issue(first - offset, "plain")).collect()
}

/// The only match is on the second page, outside the first `limit` unfiltered issues: the search is applied before the limit.
#[test]
fn github_search_finds_a_match_beyond_the_first_page_and_the_limit() {
  let fake = Fake::new(|method, path| match (method, path) {
    // The service has nothing after the second page.
    ("GET", path) if path.contains("&page=3") => Some(json!([])),
    ("GET", path) if path.contains("&page=2") => {
      let mut page = plain_github_page(100, 99);
      page.push(titled_github_issue(1, "the needle"));
      Some(Value::Array(page))
    }
    ("GET", path) if path.starts_with("/r/issues?") => Some(Value::Array(plain_github_page(200, 100))),
    _ => None,
  });
  let tracker = Tracker::new(Service::GitHub, "/r", &fake);
  let query = Query { search: "needle".into(), limit: 10, ..Query::default() };
  let listing = tracker.search(&query).unwrap();
  assert_eq!(listing.issues.iter().map(|issue| issue.number).collect::<Vec<_>>(), [1]);
  assert!(!listing.incomplete, "the service ran out of issues on a short page");
  assert_eq!(tracker.list(&query).unwrap().len(), 1);
}

/// With no match on a short list the answer is a complete "nothing"; with ten full pages it says that older issues were not read.
#[test]
fn github_search_says_when_the_scan_was_cut_before_the_end() {
  let short = Fake::new(|method, path| match (method, path) {
    ("GET", path) if path.starts_with("/r/issues?") => Some(Value::Array(plain_github_page(50, 50))),
    _ => None,
  });
  let none = Tracker::new(Service::GitHub, "/r", &short).search(&Query { search: "needle".into(), ..Query::default() }).unwrap();
  assert!(none.issues.is_empty() && !none.incomplete);

  let endless = Fake::new(|method, path| match (method, path) {
    ("GET", path) if path.starts_with("/r/issues?") => Some(Value::Array(plain_github_page(5000, 100))),
    _ => None,
  });
  let tracker = Tracker::new(Service::GitHub, "/r", &endless);
  let cut = tracker.search(&Query { search: "needle".into(), ..Query::default() }).unwrap();
  assert!(cut.issues.is_empty() && cut.incomplete);
  assert_eq!(endless.requests().len(), 10, "the scan is bounded");
  // Without search words the limit ends the read, and nothing was skipped.
  let limited = tracker.search(&Query { limit: 5, ..Query::default() }).unwrap();
  assert!(limited.issues.len() == 5 && !limited.incomplete);
}

/// The search combines with the filters that are sent to the service, and pull requests never count as matches.
#[test]
fn github_search_keeps_the_other_filters_and_skips_pull_requests() {
  let fake = Fake::new(|method, path| match (method, path) {
    ("GET", path) if path.starts_with("/r/issues?") => {
      let mut pull = titled_github_issue(7, "needle in a pull request");
      pull["pull_request"] = json!({});
      Some(json!([pull, titled_github_issue(6, "needle"), titled_github_issue(5, "other")]))
    }
    _ => None,
  });
  let tracker = Tracker::new(Service::GitHub, "/r", &fake);
  let query = Query { search: "needle label:bug".into(), labels: vec!["bug".into()], state: State::All, ..Query::default() };
  let issues = tracker.list(&query).unwrap();
  assert_eq!(issues.iter().map(|issue| issue.number).collect::<Vec<_>>(), [6]);
  let request = &fake.requests()[0];
  assert!(request.contains("state=all") && request.contains("labels=bug"), "{request}");
}

/// GitLab applies the search words before the limit too.
#[test]
fn gitlab_search_finds_a_match_beyond_the_first_page() {
  let plain = |from: u64, count: u64| -> Vec<Value> {
    (0..count)
      .map(|offset| {
        let mut item = gitlab_issue(from - offset, "opened");
        item["title"] = json!("plain");
        item["description"] = json!("");
        item
      })
      .collect()
  };
  let fake = Fake::new(move |method, path| match (method, path) {
    ("GET", path) if path.contains("&page=2") => {
      let mut page = plain(100, 9);
      let mut hit = gitlab_issue(1, "opened");
      hit["title"] = json!("needle");
      page.push(hit);
      Some(Value::Array(page))
    }
    ("GET", path) if path.starts_with("/p/issues?") => Some(Value::Array(plain(200, 100))),
    _ => None,
  });
  let listing = Tracker::new(Service::GitLab, "/p", &fake).search(&Query { search: "needle".into(), limit: 3, ..Query::default() }).unwrap();
  assert_eq!(listing.issues.iter().map(|issue| issue.number).collect::<Vec<_>>(), [1]);
  assert!(!listing.incomplete);
}

/// Azure asks for the whole scan when searching, filters the work items batch by batch, and reports items beyond the scan.
#[test]
fn azure_search_filters_batches_and_reports_a_scan_cut() {
  let many = |count: u64| -> Value { Value::Array((1..=count).map(|id| json!({"id": id})).collect()) };
  let item = |id: u64| {
    let mut item = work_item(id, "Active", "");
    item["fields"]["System.Title"] = json!(if id == 250 { "the needle".to_string() } else { format!("Item {id}") });
    item
  };
  let fake = Fake::new(move |method, path| match (method, path) {
    ("POST", path) if path.starts_with("/P/_apis/wit/wiql?") => Some(json!({"workItems": many(300)})),
    ("GET", path) if path.starts_with("/P/_apis/wit/workitems?ids=") => {
      let ids = path.split("ids=").nth(1).and_then(|rest| rest.split('&').next()).unwrap();
      Some(json!({"value": ids.split(',').map(|id| item(id.parse().unwrap())).collect::<Vec<_>>()}))
    }
    _ => None,
  });
  let tracker = Tracker::new(Service::AzureDevOps, "/P", &fake);
  let listing = tracker.search(&Query { search: "needle".into(), limit: 5, ..Query::default() }).unwrap();
  assert_eq!(listing.issues.iter().map(|issue| issue.number).collect::<Vec<_>>(), [250]);
  assert!(!listing.incomplete);
  assert!(fake.requests()[0].contains("$top=1001"), "{:?}", fake.requests());
  // Two batches of work items were read, since the match is in the second.
  assert_eq!(fake.requests().iter().filter(|line| line.starts_with("GET /P/_apis/wit/workitems?ids=")).count(), 2);

  let beyond = Fake::new(move |method, path| match (method, path) {
    ("POST", path) if path.starts_with("/P/_apis/wit/wiql?") => Some(json!({"workItems": many(1001)})),
    ("GET", path) if path.starts_with("/P/_apis/wit/workitems?ids=") => {
      let ids = path.split("ids=").nth(1).and_then(|rest| rest.split('&').next()).unwrap();
      Some(json!({"value": ids.split(',').map(|id| work_item(id.parse().unwrap(), "Active", "")).collect::<Vec<_>>()}))
    }
    _ => None,
  });
  let cut = Tracker::new(Service::AzureDevOps, "/P", &beyond).search(&Query { search: "needle".into(), ..Query::default() }).unwrap();
  assert!(cut.issues.is_empty() && cut.incomplete);
  // Without a search the limit alone goes to the service, as before.
  let plain = Fake::new(|_, _| Some(json!({"workItems": []})));
  Tracker::new(Service::AzureDevOps, "/P", &plain).list(&Query { limit: 7, ..Query::default() }).unwrap();
  assert!(plain.requests()[0].contains("$top=7"), "{:?}", plain.requests());
}
