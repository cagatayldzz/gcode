//! A paired phone works on the tool servers of a real window's projects: it may look without the switch, changes nothing until
//! the user switches it on, and never in a project the computer does not trust.

use gpui_kit::{AppContext, TestAppContext};
use serde_json::{json, Value};
use std::fs;
use ws_remote::{Identity, Method, ToolChange, ToolDraft, ToolSource};
use ws_storage::Profile;

/// Draws every window and lets the work that follows from it run.
fn draw(cx: &mut TestAppContext) {
  cx.run_until_parked();
  for handle in cx.windows() {
    cx.update_window(handle, |_, window, cx| drop(window.draw(cx))).expect("draw the window");
  }
  cx.run_until_parked();
}

/// Answers a request of the phone.
fn ask(cx: &mut TestAppContext, method: Method) -> Result<Value, String> {
  let answer = cx.update(|cx| ws_ui::answer_remote(method, cx));
  draw(cx);
  answer
}

/// Changes a server against the list as it is now.
fn change(cx: &mut TestAppContext, project: &str, change: ToolChange) -> Result<Value, String> {
  let revision = ask(cx, Method::ToolServers { project: project.into() }).unwrap()["revision"].as_str().unwrap().to_string();
  ask(cx, Method::ChangeToolServer { project: project.into(), revision, change })
}

#[gpui_kit::test]
fn a_phone_manages_tool_servers_only_where_allowed(cx: &mut TestAppContext) {
  let _turn = crate::turn();
  let dir = tempfile::tempdir().expect("create a data directory");
  let root = dir.path().canonicalize().unwrap();
  std::env::set_var(ws_product::env_name("DATA_DIR"), &root);
  let folder = root.join("work");
  let other = root.join("other");
  fs::create_dir(&folder).unwrap();
  fs::create_dir(&other).unwrap();
  let mut trust = ws_storage::Trust::default();
  trust.trust(&folder);
  trust.save(&root.join("trust.json")).unwrap();
  let projects = json!({ "projects": [{ "path": folder, "listed": true }, { "path": other, "listed": true }], "active": folder });
  fs::write(root.join("projects.json"), projects.to_string()).unwrap();
  ws_storage::Preferences { welcome_shown: true, ..Default::default() }.save(&root.join("preferences.json")).unwrap();
  cx.executor().allow_parking();
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
    ws_ui::enable_remote_access(cx);
  });
  draw(cx);
  let project = folder.to_string_lossy().into_owned();
  let draft = ToolDraft::Command { command: "npx".into(), args: vec!["-y".into(), "@modelcontextprotocol/server-memory".into()] };
  let add = ToolChange::Add { source: ToolSource::Project, name: "memory".into(), draft };

  // Off until the user switches it on.
  assert_eq!(ask(cx, Method::ToolServers { project: project.clone() }).unwrap()["manageable"], false);
  assert!(change(cx, &project, add.clone()).is_err());
  assert!(!folder.join(".mcp.json").exists());
  let mut identity = Identity::generate(0).unwrap();
  identity.tool_servers = true;
  let name = if cfg!(debug_assertions) { "remote-dev.json" } else { "remote.json" };
  identity.save(&root.join(name)).unwrap();
  cx.update(ws_ui::enable_remote_access);
  draw(cx);

  change(cx, &project, add.clone()).unwrap();
  let listed = ask(cx, Method::ToolServers { project: project.clone() }).unwrap();
  let server = listed["servers"][0].clone();
  assert_eq!((&listed["manageable"], &server["enabled"]), (&json!(true), &json!(false)));
  let id = server["id"].as_str().unwrap().to_string();
  change(cx, &project, ToolChange::Enable { server: id }).unwrap();
  assert_eq!(ask(cx, Method::ToolServers { project: project.clone() }).unwrap()["servers"][0]["enabled"], true);
  assert!(ws_storage::Trust::load(&root.join("trust.json")).tools.iter().any(|(_, name, _)| name == "memory"));

  // A project the computer does not trust is looked at only.
  let other_project = other.to_string_lossy().into_owned();
  assert!(change(cx, &other_project, add).is_err());
  assert!(!other.join(".mcp.json").exists());
}
