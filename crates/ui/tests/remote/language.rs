//! A phone's language requests against a real window: a project that is not trusted runs no server, and trust alone does not
//! switch one on.

use gpui_kit::{AppContext, TestAppContext};
use serde_json::json;
use std::fs;
use ws_remote::{LanguageAction, Method, Place};
use ws_storage::{Profile, Trust};

/// Draws every window and lets the work that follows from it run.
fn draw(cx: &mut TestAppContext) {
  cx.run_until_parked();
  for handle in cx.windows() {
    cx.update_window(handle, |_, window, cx| drop(window.draw(cx))).expect("draw the window");
  }
  cx.run_until_parked();
}

/// Why the computer refuses to look at the project's file.
fn refusal(cx: &mut TestAppContext, project: &str) -> String {
  let place = Place { project: Some(project.into()), thread: None };
  let method = Method::Language { place, path: "a.ts".into(), version: "v".into(), action: LanguageAction::Diagnostics };
  let answer = cx.update(|cx| ws_ui::answer_remote(method, cx));
  draw(cx);
  answer.expect_err("a refusal")
}

/// Trust is asked first, then the switched-on language; an unknown preview is refused.
#[gpui_kit::test]
fn a_phone_gets_no_server_without_trust_or_a_switched_on_language(cx: &mut TestAppContext) {
  let _turn = crate::turn();
  let dir = tempfile::tempdir().expect("create a data directory");
  let root = dir.path().canonicalize().unwrap();
  std::env::set_var(ws_product::env_name("DATA_DIR"), &root);
  let (trusted, other) = (root.join("trusted"), root.join("other"));
  for project in [&trusted, &other] {
    fs::create_dir(project).unwrap();
    fs::write(project.join("a.ts"), "const a = 1;\n").unwrap();
  }
  let projects = json!({ "projects": [{ "path": trusted, "listed": true }, { "path": other, "listed": true }], "active": trusted });
  fs::write(root.join("projects.json"), projects.to_string()).unwrap();
  ws_storage::Preferences { welcome_shown: true, ..Default::default() }.save(&root.join("preferences.json")).unwrap();
  let mut trust = Trust::default();
  trust.trust(&trusted);
  trust.save(&Profile::default_profile().trust_path()).unwrap();
  cx.executor().allow_parking();
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw(cx);

  assert!(refusal(cx, &other.to_string_lossy()).contains("Trust this project"));
  // Servers are off until the user switches them on.
  let why = refusal(cx, &trusted.to_string_lossy());
  assert!(why.contains("switched off"), "{why}");
  // A preview that was never made cannot be applied.
  let applied = cx.update(|cx| ws_ui::answer_remote(Method::ApplyEdit { plan: "none".into() }, cx));
  assert!(applied.expect_err("no preview").contains("no longer current"));
}
