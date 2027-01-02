//! The settings a paired phone changes, against a real window: nothing changes until the user switches that on, and only the
//! listed settings are taken.

use gpui_kit::{AppContext, TestAppContext};
use serde_json::{json, Value};
use ws_remote::{Identity, Method};
use ws_storage::Profile;

/// Draws every window and lets the work that follows from it run.
fn draw(cx: &mut TestAppContext) {
  cx.run_until_parked();
  for handle in cx.windows() {
    cx.update_window(handle, |_, window, cx| drop(window.draw(cx))).expect("draw the window");
  }
  cx.run_until_parked();
}

/// Asks to change one setting.
fn change(cx: &mut TestAppContext, setting: &str, value: Value) -> Result<Value, String> {
  let method = Method::ChangeSetting { profile: None, setting: setting.into(), value };
  let answer = cx.update(|cx| ws_ui::answer_remote(method, cx));
  draw(cx);
  answer
}

/// Without the switch under Settings → Mobile, a phone changes nothing.
#[gpui_kit::test]
fn a_phone_changes_no_setting_until_allowed(cx: &mut TestAppContext) {
  let _turn = crate::turn();
  let dir = tempfile::tempdir().expect("create a data directory");
  let root = dir.path();
  std::env::set_var(ws_product::env_name("DATA_DIR"), root);
  ws_storage::Preferences { welcome_shown: true, ..Default::default() }.save(&root.join("preferences.json")).unwrap();
  cx.executor().allow_parking();
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw(cx);

  assert!(change(cx, "auto_save", json!(true)).is_err());
  assert!(change(cx, "cap_turn", json!(50_000)).is_err());
  let saved = ws_storage::Preferences::load(&root.join("preferences.json"));
  assert!(!saved.auto_save);
  assert_eq!(saved.cap_turn, 0);
}

/// Once allowed, the listed settings are changed and saved, and nothing else is taken.
#[gpui_kit::test]
fn an_allowed_phone_changes_only_the_listed_settings(cx: &mut TestAppContext) {
  let _turn = crate::turn();
  let dir = tempfile::tempdir().expect("create a data directory");
  let root = dir.path();
  std::env::set_var(ws_product::env_name("DATA_DIR"), root);
  ws_storage::Preferences { welcome_shown: true, ..Default::default() }.save(&root.join("preferences.json")).unwrap();
  let mut identity = Identity::generate(0).unwrap();
  identity.settings = true;
  let name = if cfg!(debug_assertions) { "remote-dev.json" } else { "remote.json" };
  identity.save(&root.join(name)).unwrap();
  cx.executor().allow_parking();
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::enable_remote_access(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw(cx);

  change(cx, "auto_save", json!(true)).unwrap();
  change(cx, "cap_turn", json!(50_000)).unwrap();
  change(cx, "language:rust", json!(true)).unwrap();
  // Not offered, of the wrong kind, an account that is not there, and merging without its own switch.
  for (setting, value) in [
    ("full_access", json!(true)),
    ("auto_save", json!("yes")),
    ("cap_turn", json!(-1)),
    ("language:cobol", json!(true)),
    ("account", json!("claude/gone")),
    ("merge_after_turn", json!(true)),
  ] {
    assert!(change(cx, setting, value).is_err(), "{setting}");
  }
  // The backups are looked at and one is asked for, with no path of the computer in the answer.
  let look = |method, cx: &mut TestAppContext| cx.update(|cx| ws_ui::answer_remote(method, cx));
  assert!(look(Method::BackupStatus, cx).unwrap()["health"].is_string());
  look(Method::BackUpNow, cx).unwrap();
  draw(cx);
  let saved = ws_storage::Preferences::load(&root.join("preferences.json"));
  assert!(saved.auto_save && !saved.merge_after_turn);
  assert_eq!(saved.cap_turn, 50_000);
  assert!(saved.enabled_language_servers.iter().any(|family| family == "rust"));
}

/// Trusting a project and full access are a trusted phone's alone, whatever the other switches say.
#[gpui_kit::test]
fn only_a_trusted_phone_trusts_a_project(cx: &mut TestAppContext) {
  let _turn = crate::turn();
  let dir = tempfile::tempdir().expect("create a data directory");
  let root = dir.path().canonicalize().unwrap();
  std::env::set_var(ws_product::env_name("DATA_DIR"), &root);
  let project = root.join("project");
  std::fs::create_dir_all(&project).unwrap();
  let listed = json!({ "projects": [{ "path": project, "listed": true }], "active": project });
  std::fs::write(root.join("projects.json"), listed.to_string()).unwrap();
  ws_storage::Preferences { welcome_shown: true, ..Default::default() }.save(&root.join("preferences.json")).unwrap();
  let name = if cfg!(debug_assertions) { "remote-dev.json" } else { "remote.json" };
  let mut identity = Identity::generate(0).unwrap();
  identity.settings = true;
  identity.save(&root.join(name)).unwrap();
  cx.executor().allow_parking();
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::enable_remote_access(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw(cx);

  let path = project.to_string_lossy().into_owned();
  let trust = |cx: &mut TestAppContext| {
    let method = Method::TrustProject { project: path.clone(), full_access: true };
    let answer = cx.update(|cx| ws_ui::answer_remote(method, cx));
    draw(cx);
    answer
  };
  assert!(trust(cx).is_err());
  assert!(!ws_storage::Trust::load(&root.join("trust.json")).is_trusted(&project));

  identity.trusted = true;
  identity.save(&root.join(name)).unwrap();
  cx.update(ws_ui::enable_remote_access);
  trust(cx).unwrap();
  assert!(ws_storage::Trust::load(&root.join("trust.json")).is_trusted(&project));
}

/// The settings pages are read by any paired phone, and what changes them is a trusted phone's alone.
#[gpui_kit::test]
fn the_computers_pages_are_changed_by_a_trusted_phone_only(cx: &mut TestAppContext) {
  let _turn = crate::turn();
  let dir = tempfile::tempdir().expect("create a data directory");
  let root = dir.path().canonicalize().unwrap();
  std::env::set_var(ws_product::env_name("DATA_DIR"), &root);
  let project = root.join("project");
  std::fs::create_dir_all(&project).unwrap();
  let listed = json!({ "projects": [{ "path": project, "listed": true }], "active": project });
  std::fs::write(root.join("projects.json"), listed.to_string()).unwrap();
  ws_storage::Preferences { welcome_shown: true, ..Default::default() }.save(&root.join("preferences.json")).unwrap();
  let name = if cfg!(debug_assertions) { "remote-dev.json" } else { "remote.json" };
  let mut identity = Identity::generate(0).unwrap();
  identity.save(&root.join(name)).unwrap();
  cx.executor().allow_parking();
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::enable_remote_access(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw(cx);

  let project = project.to_string_lossy().into_owned();
  let ask = |method: Value, cx: &mut TestAppContext| {
    let method: Method = serde_json::from_value(method).unwrap();
    let answer = cx.update(|cx| ws_ui::answer_remote(method, cx));
    draw(cx);
    answer
  };
  let set = json!({ "method": "environment", "project": project, "action": "set", "profile": "dev", "name": "PORT", "value": "80" });
  let add = json!({ "method": "profiles", "action": "add", "name": "Work" });
  assert!(ask(json!({ "method": "profiles", "action": "list" }), cx).is_ok());
  assert!(ask(set.clone(), cx).is_err());
  assert!(ask(add.clone(), cx).is_err());

  identity.trusted = true;
  identity.save(&root.join(name)).unwrap();
  cx.update(ws_ui::enable_remote_access);
  let environment = ask(set, cx).unwrap();
  // The names are answered, never the values.
  assert!(environment.to_string().contains("PORT") && !environment.to_string().contains("80"), "{environment}");
  let profiles = ask(add, cx).unwrap();
  assert_eq!(profiles["profiles"].as_array().unwrap().len(), 2);
  let removed = ask(json!({ "method": "profiles", "action": "delete", "profile": "work" }), cx).unwrap();
  assert_eq!(removed["profiles"].as_array().unwrap().len(), 1);
  // The project list goes out and comes back without a second copy.
  let exported = ask(json!({ "method": "workspace_export" }), cx).unwrap();
  let imported = ask(json!({ "method": "workspace_import", "text": exported["text"] }), cx).unwrap();
  assert_eq!(imported["added"], 0);
}
