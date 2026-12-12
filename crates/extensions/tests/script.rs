//! Runs the Issues extension against a fake host to check provider behavior and sandbox limits.

use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use ws_extensions::{parse_manifest, Effect, Host, Node, Script};

/// A repository with canned answers; remembers what was asked.
struct Fake {
  repository: Option<Value>,
  asked: Mutex<Vec<(String, String, Option<Value>)>>,
}

impl Fake {
  fn github() -> Arc<Self> {
    Arc::new(Self {
      repository: Some(
        json!({"provider": "github", "owner": "octo", "name": "app", "url": "https://github.com/octo/app", "path": "/repos/octo/app"}),
      ),
      asked: Mutex::default(),
    })
  }
}

impl Host for Fake {
  fn repository(&self) -> Option<Value> {
    self.repository.clone()
  }

  fn request(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
    self.asked.lock().unwrap().push((method.into(), path.into(), body.clone()));
    match (method, path) {
      ("GET", p) if p.starts_with("/repos/octo/app/issues?state=open") => Ok(json!([
        {"number": 3, "title": "Crash", "body": "It crashes", "state": "open", "user": {"login": "octocat"}, "html_url": "https://github.com/octo/app/issues/3", "labels": [{"name": "bug"}], "comments": 2, "created_at": "2026-12-01T09:30:00Z"},
        {"number": 4, "title": "A pull request", "state": "open", "user": {"login": "octocat"}, "html_url": "https://github.com/octo/app/pull/4", "labels": [], "pull_request": {}}
      ])),
      ("POST", "/repos/octo/app/issues") => Ok(
        json!({"number": 5, "title": body.unwrap()["title"], "state": "open", "user": {"login": "me"}, "html_url": "https://github.com/octo/app/issues/5", "labels": [], "comments": 0}),
      ),
      _ => Err(format!("unexpected {method} {path}")),
    }
  }
}

fn issues_package() -> (ws_extensions::Manifest, String) {
  let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions/issues");
  let manifest = parse_manifest(&std::fs::read_to_string(root.join("manifest.json")).unwrap()).unwrap();
  (manifest, std::fs::read_to_string(root.join("main.rhai")).unwrap())
}

fn event(kind: &str, id: &str) -> Value {
  json!({"kind": kind, "id": id, "values": {}})
}

#[test]
fn the_issues_script_lists_issues_without_pull_requests_and_draws_them() {
  let (manifest, source) = issues_package();
  let host = Fake::github();
  let script = Script::load(&manifest, &source, host.clone()).unwrap();
  let state = script.init().unwrap();
  let update = script.update(&state, &event("init", "")).unwrap();
  assert_eq!(update.state["issues"].as_array().unwrap().len(), 1, "the pull request is not an issue");
  assert_eq!(update.state["issues"][0]["labels"], json!(["bug"]));

  let view = script.view(&update.state).unwrap();
  let Node::Column { children, .. } = &view.sidebar else { panic!("the sidebar is a column") };
  assert!(format!("{children:?}").contains("Crash"), "the issue's title is in the sidebar");
  assert!(view.page.is_none(), "no issue is chosen yet");

  // Choosing an issue shows its page; its buttons are there.
  let chosen = script.update(&update.state, &event("select", "issue-3")).unwrap().state;
  let page = script.view(&chosen).unwrap().page.expect("the page of the issue");
  let text = format!("{page:?}");
  assert!(text.contains("It crashes") && text.contains("Close issue") && text.contains("bug"));
  let opened = script.update(&chosen, &event("click", "browser")).unwrap();
  assert_eq!(opened.effects, [Effect::OpenUrl("https://github.com/octo/app/issues/3".into())]);
}

#[test]
fn the_issues_script_only_publishes_reviewed_text() {
  let (manifest, source) = issues_package();
  let host = Fake::github();
  let script = Script::load(&manifest, &source, host.clone()).unwrap();
  let state = script.update(&script.init().unwrap(), &event("init", "")).unwrap().state;
  let composing = script.update(&state, &event("click", "new")).unwrap().state;
  assert!(format!("{:?}", script.view(&composing).unwrap().page).contains("Preview"));
  let publish = event("click", "publish");
  assert!(script.update(&composing, &publish).unwrap().effects.is_empty());

  let mut empty = event("click", "review");
  empty["values"] = json!({"title": "  ", "body": ""});
  let refused = script.update(&composing, &empty).unwrap().state;
  assert_eq!(refused["form_error"], "Enter a title for the issue.");
  assert!(host.asked.lock().unwrap().iter().all(|(method, _, _)| method == "GET"), "nothing was sent");

  let mut filled = event("click", "review");
  filled["values"] = json!({"title": "New bug", "body": "Details"});
  let preview = script.update(&composing, &filled).unwrap().state;
  let page = format!("{:?}", script.view(&preview).unwrap().page);
  for text in ["New bug", "Details", "https://github.com/octo/app", "Publish"] {
    assert!(page.contains(text), "{text} is missing from the preview");
  }
  let editing = script.update(&preview, &event("click", "edit")).unwrap().state;
  assert_eq!(editing["draft"]["body"], "Details");
  assert_eq!(editing["reviewing"], false);
  let cancelled = script.update(&preview, &event("click", "cancel")).unwrap().state;
  script.update(&cancelled, &publish).unwrap();
  assert!(host.asked.lock().unwrap().iter().all(|(method, _, _)| method == "GET"));

  let mut publish = publish;
  publish["values"] = json!({"title": "Unreviewed", "body": ""});
  let created = script.update(&preview, &publish).unwrap();
  assert_eq!(created.state["composing"], false);
  assert_eq!(created.effects, [Effect::Notify("Opened issue #5: New bug".into())]);
  script.update(&created.state, &publish).unwrap();
  let posts: Vec<_> = host.asked.lock().unwrap().iter().filter(|(method, _, _)| method == "POST").cloned().collect();
  assert_eq!(posts.len(), 1);
  assert_eq!(posts[0].2, Some(json!({"title": "New bug", "body": "Details"})));
}

#[test]
fn a_repository_without_an_account_says_what_to_do() {
  let (manifest, source) = issues_package();
  let host = Arc::new(Fake { repository: None, asked: Mutex::default() });
  let script = Script::load(&manifest, &source, host).unwrap();
  let state = script.update(&script.init().unwrap(), &event("init", "")).unwrap().state;
  assert!(state["error"].as_str().unwrap().contains("Settings → Accounts"));
}

/// A host that refuses every request the way GitHub refuses a token that cannot read a private repository.
struct Refusing;

impl Host for Refusing {
  fn repository(&self) -> Option<Value> {
    Fake::github().repository.clone()
  }

  fn request(&self, _: &str, _: &str, _: Option<Value>) -> Result<Value, String> {
    Err("GitHub refused the request: the token lacks a permission. It needs Issues. Resource not accessible by personal access token".into())
  }
}

#[test]
fn a_refused_token_offers_the_accounts_page() {
  let (manifest, source) = issues_package();
  let script = Script::load(&manifest, &source, Arc::new(Refusing)).unwrap();
  let state = script.update(&script.init().unwrap(), &event("init", "")).unwrap().state;
  let view = script.view(&state).unwrap();
  let mut buttons = Vec::new();
  view.sidebar.walk(&mut |node| {
    if let Node::Button { id, .. } = node {
      buttons.push(id.clone());
    }
  });
  assert!(buttons.contains(&"accounts".to_string()), "the permission screen has a button to the accounts");
  let clicked = script.update(&state, &event("click", "accounts")).unwrap();
  assert_eq!(clicked.effects, [Effect::OpenAccounts]);
}

#[test]
fn a_script_can_only_use_what_its_manifest_permits_and_cannot_run_forever() {
  let (mut manifest, source) = issues_package();
  manifest.permissions.clear();
  let host = Fake::github();
  // Without the permission the functions do not exist, so the call fails instead of reaching the repository.
  let script = Script::load(&manifest, &source, host.clone()).unwrap();
  let error = script.update(&script.init().unwrap(), &event("init", "")).err().expect("the script has no `repository`");
  assert!(error.contains("repository"), "{error}");
  assert!(host.asked.lock().unwrap().is_empty());

  let endless =
    Script::load(&manifest, "fn update(state, event) { loop { } }\nfn view(state) { #{ sidebar: #{ kind: \"divider\" } } }", host).unwrap();
  assert!(endless.update(&json!({}), &json!({})).err().unwrap().contains("too long"));
  assert!(Script::load(&manifest, "fn update(", Fake::github()).is_err());
}

#[test]
fn a_view_with_unknown_elements_is_drawn_as_a_note_and_a_deep_one_is_cut() {
  let (manifest, _) = issues_package();
  let source = "fn update(state, event) { state }\nfn view(state) { #{ sidebar: #{ kind: \"hologram\" } } }";
  let script = Script::load(&manifest, source, Fake::github()).unwrap();
  assert!(format!("{:?}", script.view(&json!({})).unwrap().sidebar).contains("unknown element: hologram"));
  let broken = Script::load(&manifest, "fn update(state, event) { state }\nfn view(state) { #{ page: () } }", Fake::github()).unwrap();
  assert!(broken.view(&json!({})).is_err(), "a view without a sidebar is refused");
}

#[test]
fn a_manifest_lists_its_files_and_refuses_paths_outside_the_package() {
  let hash = "a".repeat(64);
  let manifest = |files: &str, main: &str| {
    format!(
      r#"{{"id":"x","name":"X","version":"0.1.0","main":"{main}","files":{files},"permissions":["repository"],"contributes":{{"activity_bar":[{{"id":"x","title":"X","icon":"icons/x.svg"}},{{"id":"Bad Id","title":"Y"}}]}}}}"#
    )
  };
  let good = parse_manifest(&manifest(&format!(r#"[{{"path":"main.rhai","sha256":"{hash}"}}]"#), "main.rhai")).unwrap();
  assert_eq!((good.main.as_deref(), good.files.len(), good.activity_bar.len()), (Some("main.rhai"), 1, 1));
  assert!(good.allows("repository") && !good.allows("files"));
  assert!(parse_manifest(&manifest(&format!(r#"[{{"path":"../main.rhai","sha256":"{hash}"}}]"#), "../main.rhai")).is_err());
  assert!(parse_manifest(&manifest(r#"[{"path":"main.rhai","sha256":"short"}]"#, "main.rhai")).is_err());
  assert!(parse_manifest(&manifest("[]", "main.rhai")).is_err(), "the script must be one of the files");
}

/// An Azure DevOps project with canned answers for the work item requests.
struct Boards {
  asked: Mutex<Vec<(String, String, Option<Value>)>>,
}

impl Host for Boards {
  fn repository(&self) -> Option<Value> {
    Some(json!({"provider": "azure-devops", "owner": "org", "name": "app", "url": "https://dev.azure.com/org/Proj/_git/app", "path": "/Proj"}))
  }

  fn request(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
    self.asked.lock().unwrap().push((method.into(), path.into(), body.clone()));
    let item = |id: u64, state: &str| {
      json!({"id": id, "_links": {"html": {"href": format!("https://dev.azure.com/org/Proj/_workitems/edit/{id}")}}, "fields": {
        "System.Title": "Sockets", "System.State": state, "System.WorkItemType": "Task", "System.Tags": "Frontend; Web",
        "System.Description": "<div>Wait for <b>the socket</b>&nbsp;message</div>", "System.CreatedBy": {"displayName": "Ada"},
        "System.CreatedDate": "2026-12-01T09:30:00Z", "System.CommentCount": 1}})
    };
    match (method, path) {
      ("POST", p) if p.starts_with("/Proj/_apis/wit/wiql?api-version=7.1") => {
        assert!(body.unwrap()["query"].as_str().unwrap().contains("NOT IN"), "the open items are asked for");
        Ok(json!({"workItems": [{"id": 11252}, {"id": 11250}]}))
      }
      ("GET", p) if p.starts_with("/Proj/_apis/wit/workitems?ids=11252,11250&") => {
        Ok(json!({"value": [item(11250, "Active"), item(11252, "Active")]}))
      }
      ("POST", "/Proj/_apis/wit/workitems/$Bug?api-version=7.1") => Ok(item(11300, "New")),
      ("PATCH", "/Proj/_apis/wit/workitems/11252?api-version=7.1") => Ok(item(11252, "Closed")),
      _ => Err(format!("unexpected {method} {path}")),
    }
  }
}

#[test]
fn the_issues_script_lists_creates_and_closes_azure_work_items() {
  let (manifest, source) = issues_package();
  let host = Arc::new(Boards { asked: Mutex::default() });
  let script = Script::load(&manifest, &source, host.clone()).unwrap();
  let state = script.init().unwrap();
  let state = script.update(&state, &event("init", "")).unwrap().state;
  assert_eq!(state["error"], "");
  assert_eq!(state["issues"][0]["number"], 11252, "newest first");
  assert_eq!(state["issues"][0]["body"], "Wait for the socket message", "the HTML of the description is turned into text");
  assert_eq!(state["issues"][0]["labels"], json!(["Task", "Frontend", "Web"]));
  assert_eq!(state["issues"][0]["author"], "Ada");

  let chosen = script.update(&state, &event("select", "issue-11252")).unwrap().state;
  let closed = script.update(&chosen, &event("click", "toggle")).unwrap().state;
  let patch = host.asked.lock().unwrap().iter().find(|(method, ..)| method == "PATCH").cloned().unwrap();
  assert_eq!(patch.2.unwrap(), json!([{"op": "add", "path": "/fields/System.State", "value": "Closed"}]));
  assert_eq!(closed["selected"]["open"], false);

  let mut form = event("tab", "kind");
  form["value"] = json!("Bug");
  let state = script.update(&state, &form).unwrap().state;
  let state = script.update(&state, &event("click", "new")).unwrap().state;
  let mut create = event("click", "review");
  create["values"] = json!({"title": "Broken", "body": "Details"});
  let preview = script.update(&state, &create).unwrap().state;
  assert_eq!(preview["draft"]["kind"], "Bug");
  let created = script.update(&preview, &event("click", "publish")).unwrap().state;
  assert_eq!(created["form_error"], "");
  assert!(host.asked.lock().unwrap().iter().any(|(method, path, _)| method == "POST" && path.contains("workitems/$Bug")));
}
