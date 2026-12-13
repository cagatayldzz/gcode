//! Runs the Issues panel against a host that answers like GitHub and Azure DevOps and records what was asked.

use serde_json::{json, Value};
use std::sync::Mutex;
use ws_extensions::{Effect, Event, Fields, Host, Node, Panel as _, Provider, Repository};
use ws_issues::{plain, IssuesPanel};

/// A host with a repository on a service, canned answers by request, and a log of the requests.
struct Service {
  provider: Provider,
  requests: Mutex<Vec<(String, String, Option<Value>)>>,
  /// Whether every request fails, as when the service cannot be reached.
  failing: std::sync::atomic::AtomicBool,
  /// Whether the project is untrusted, which denies the network.
  untrusted: bool,
}

impl Service {
  /// A repository on `provider`.
  fn new(provider: Provider) -> Self {
    Self { provider, requests: Mutex::default(), failing: Default::default(), untrusted: false }
  }

  /// A repository on `provider` in a project the user has not trusted.
  fn untrusted(provider: Provider) -> Self {
    Self { untrusted: true, ..Self::new(provider) }
  }

  /// Makes every later request fail.
  fn fail_from_now(&self) {
    self.failing.store(true, std::sync::atomic::Ordering::SeqCst);
  }

  /// The requests made so far, as `METHOD path`.
  fn log(&self) -> Vec<String> {
    self.requests.lock().unwrap().iter().map(|(method, path, _)| format!("{method} {path}")).collect()
  }
}

impl Host for Service {
  fn allows(&self, capability: ws_extensions::Capability) -> bool {
    !(self.untrusted && capability.needs_trust())
  }

  fn repository(&self) -> Option<Repository> {
    let path = match self.provider {
      Provider::AzureDevOps => "org/project/_git/repo".to_string(),
      _ => "repos/o/r".to_string(),
    };
    Some(Repository { provider: self.provider, owner: "o".into(), name: "r".into(), url: "https://example.com/o/r".into(), path })
  }

  fn request(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
    self.requests.lock().unwrap().push((method.into(), path.into(), body));
    if self.failing.load(std::sync::atomic::Ordering::SeqCst) {
      return Err("offline".into());
    }
    let github = |number: u64, state: &str| {
      json!({"number": number, "title": format!("Issue {number}"), "body": "text", "user": {"login": "ada"}, "html_url": format!("https://example.com/{number}"),
        "state": state, "labels": [{"name": "bug"}, "plain"], "comments": 2, "created_at": "2026-12-01T09:30:00Z",
        "assignees": [{"login": "grace"}], "milestone": {"title": "v1"}})
    };
    Ok(match (method, path) {
      ("GET", path) if path.contains("/issues?state=open") => {
        json!([github(2, "open"), github(1, "open"), {"number": 9, "pull_request": {}, "title": "A pull request"}])
      }
      ("GET", path) if path.contains("/issues?state=closed") => json!([github(3, "closed")]),
      ("GET", path) if path.contains("/issues/2/comments") => json!([
        {"user": {"login": "grace"}, "body": "First", "created_at": "2026-12-02T09:30:00Z"},
        {"user": {"login": "ada"}, "body": "Second", "created_at": "2026-12-03T09:30:00Z"}
      ]),
      ("POST", path) if path.ends_with("/issues") => github(7, "open"),
      ("PATCH", path) if path.ends_with("/issues/2") => github(2, "closed"),
      ("POST", path) if path.contains("/wiql") => json!({"workItems": [{"id": 4}, {"id": 5}]}),
      ("GET", path) if path.contains("/workitems?ids=4,5") => json!({"value": [
        {"id": 4, "fields": {"System.Title": "Four", "System.State": "Active", "System.WorkItemType": "Bug", "System.Tags": "a; b", "System.Description": "<div>one</div><p>two &amp; three</p>"}, "_links": {"html": {"href": "https://example.com/4"}}},
        {"id": 5, "fields": {"System.Title": "Five", "System.State": "Closed"}, "_links": {"html": {"href": "https://example.com/5"}}}
      ]}),
      _ => return Err(format!("unexpected request {method} {path}")),
    })
  }
}

/// A click on the control `id`.
fn click(id: &str) -> Event {
  Event::Click(id.into())
}

/// The ids of the buttons and the titles of the rows in both regions.
fn shown(panel: &IssuesPanel) -> (Vec<String>, Vec<String>) {
  let view = panel.view();
  let (mut buttons, mut titles) = (Vec::new(), Vec::new());
  for root in [Some(&view.sidebar), view.page.as_ref()].into_iter().flatten() {
    root.walk(&mut |node| match node {
      Node::Button { id, .. } => buttons.push(id.clone()),
      Node::Item { title, .. } => titles.push(title.clone()),
      _ => {}
    });
  }
  (buttons, titles)
}

/// Fields with these texts.
fn fields(pairs: &[(&str, &str)]) -> Fields {
  Fields(pairs.iter().map(|(id, text)| (id.to_string(), text.to_string())).collect())
}

/// The open issues of a GitHub repository are listed without its pull requests, and counted on the activity button.
#[test]
fn github_lists_open_issues_without_pull_requests() {
  let (host, mut panel) = (Service::new(Provider::GitHub), IssuesPanel::default());
  panel.update(&Event::Init, &Fields::default(), &host);
  assert_eq!(shown(&panel).1, ["Issue 2", "Issue 1"]);
  assert_eq!(panel.badge(), Some(2));
  // The closed list does not change the count on the button.
  panel.update(&Event::Tab { id: "filter".into(), value: "closed".into() }, &Fields::default(), &host);
  assert_eq!(shown(&panel).1, ["Issue 3"]);
  assert_eq!(panel.badge(), Some(2));
}

/// Reopening an issue while the closed list is shown, and a quiet refresh, both keep the count of open issues right.
#[test]
fn the_count_follows_the_service_on_both_lists_and_on_refresh() {
  let (host, mut panel) = (Service::new(Provider::GitHub), IssuesPanel::default());
  // A refresh before the panel started does nothing.
  panel.update(&Event::Refresh, &Fields::default(), &host);
  assert!(host.log().is_empty());
  panel.update(&Event::Init, &Fields::default(), &host);
  panel.update(&Event::Tab { id: "filter".into(), value: "closed".into() }, &Fields::default(), &host);
  // The open issues are read again for the number while the closed list is shown.
  let reads = host.log().iter().filter(|line| line.contains("issues?state=open")).count();
  assert_eq!(reads, 2);
  assert_eq!(panel.badge(), Some(2));
  // A refresh keeps the chosen issue and re-reads the shown list.
  panel.update(&Event::Select("issue-3".into()), &Fields::default(), &host);
  panel.update(&Event::Refresh, &Fields::default(), &host);
  assert_eq!(panel.selected().map(|issue| issue.number), Some(3));
  assert_eq!(shown(&panel).1, ["Issue 3"]);
  assert_eq!(panel.badge(), Some(2));
  // A form in progress is not interrupted.
  panel.update(&click("new"), &Fields::default(), &host);
  let before = host.log().len();
  panel.update(&Event::Refresh, &Fields::default(), &host);
  assert_eq!(host.log().len(), before);
}

/// In a project that is not trusted nothing is asked of the service; the panel says why and offers the trust dialog.
#[test]
fn an_untrusted_project_makes_no_request_and_asks_for_trust() {
  let (host, mut panel) = (Service::untrusted(Provider::GitHub), IssuesPanel::default());
  panel.update(&Event::Init, &Fields::default(), &host);
  panel.update(&Event::Refresh, &Fields::default(), &host);
  assert!(host.log().is_empty(), "no request may leave an untrusted project");
  assert_eq!(panel.badge(), Some(0));
  assert!(shown(&panel).0.contains(&"trust".to_string()));
  let effects = panel.update(&click("trust"), &Fields::default(), &host);
  assert!(matches!(effects.as_slice(), [Effect::AskTrust]));
}

/// A failed quiet refresh keeps the list and the count that were known.
#[test]
fn a_failed_refresh_keeps_what_was_known() {
  let (host, mut panel) = (Service::new(Provider::GitHub), IssuesPanel::default());
  panel.update(&Event::Init, &Fields::default(), &host);
  host.fail_from_now();
  panel.update(&Event::Refresh, &Fields::default(), &host);
  assert_eq!(shown(&panel).1, ["Issue 2", "Issue 1"]);
  assert_eq!(panel.badge(), Some(2));
}

/// Choosing a row shows the issue; closing it asks the service and keeps it chosen.
#[test]
fn an_issue_is_chosen_and_closed_through_the_service() {
  let (host, mut panel) = (Service::new(Provider::GitHub), IssuesPanel::default());
  panel.update(&Event::Init, &Fields::default(), &host);
  panel.update(&Event::Select("issue-2".into()), &Fields::default(), &host);
  assert_eq!(panel.selected().map(|issue| issue.labels.clone()), Some(vec!["bug".to_string(), "plain".to_string()]));
  // The page carries the assignees and milestone, and the comments are read when the issue is chosen.
  let issue = panel.selected().unwrap();
  assert_eq!((issue.assignees.clone(), issue.milestone.as_str()), (vec!["grace".to_string()], "v1"));
  assert_eq!(panel.comments().iter().map(|comment| comment.body.as_str()).collect::<Vec<_>>(), ["First", "Second"]);
  assert!(host.log().contains(&"GET repos/o/r/issues/2/comments?per_page=100".to_string()));
  panel.update(&click("toggle"), &Fields::default(), &host);
  assert!(host.log().contains(&"PATCH repos/o/r/issues/2".to_string()));
  assert!(panel.selected().is_some_and(|issue| !issue.open));
  let effects = panel.update(&click("browser"), &Fields::default(), &host);
  assert!(matches!(effects.as_slice(), [Effect::OpenUrl(url)] if url == "https://example.com/2"));
}

/// A new issue needs a title, is previewed with its destination, and is published only after the preview.
#[test]
fn a_new_issue_is_reviewed_before_it_is_published() {
  let (host, mut panel) = (Service::new(Provider::GitHub), IssuesPanel::default());
  panel.update(&Event::Init, &Fields::default(), &host);
  panel.update(&click("new"), &Fields::default(), &host);
  // Without a title nothing goes to the preview, and nothing is sent.
  panel.update(&click("review"), &fields(&[("title", "  ")]), &host);
  assert!(shown(&panel).0.contains(&"review".to_string()));
  panel.update(&click("publish"), &Fields::default(), &host);
  assert!(!host.log().iter().any(|line| line.starts_with("POST")));
  panel.update(&click("review"), &fields(&[("title", "Broken"), ("body", "Steps")]), &host);
  assert!(shown(&panel).0.contains(&"publish".to_string()));
  let effects = panel.update(&click("publish"), &Fields::default(), &host);
  assert!(host.log().contains(&"POST repos/o/r/issues".to_string()));
  assert!(matches!(effects.as_slice(), [Effect::Notify(message)] if message.contains("#7")));
  assert_eq!(panel.selected().map(|issue| issue.number), Some(7));
}

/// Azure DevOps work items are found with a query, sorted newest first, with their text read from HTML.
#[test]
fn azure_devops_work_items_are_read_with_a_query() {
  let (host, mut panel) = (Service::new(Provider::AzureDevOps), IssuesPanel::default());
  panel.update(&Event::Init, &Fields::default(), &host);
  assert_eq!(shown(&panel).1, ["Five", "Four"]);
  panel.update(&Event::Select("issue-4".into()), &Fields::default(), &host);
  let issue = panel.selected().unwrap();
  assert_eq!(issue.labels, ["Bug", "a", "b"]);
  assert_eq!(issue.body, "one\ntwo & three");
  assert!(issue.open);
}

/// A service without issues in the app says so instead of listing anything.
#[test]
fn an_unsupported_service_explains_itself() {
  let (host, mut panel) = (Service::new(Provider::GitLab), IssuesPanel::default());
  panel.update(&Event::Init, &Fields::default(), &host);
  assert!(shown(&panel).1.is_empty());
  assert_eq!(panel.badge(), Some(0));
}

/// Markup in a description becomes lines of text.
#[test]
fn html_becomes_plain_text() {
  assert_eq!(plain("<div>a</div><br/>b &lt;c&gt;"), "a\nb <c>");
  assert_eq!(plain("plain"), "plain");
}
