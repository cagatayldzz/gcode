//! The notes as a paired phone changes them, against a real window: projects with notes of the same name stay apart, a change made
//! from an old look at a note is turned away, and nothing is read or written while Notes is off.

use gpui_kit::{AppContext, TestAppContext};
use serde_json::{json, Value};
use std::{fs, path::Path, sync::Arc};
use ws_remote::Method;
use ws_storage::Profile;

/// Stands in for the Notes extension, which the interface only knows by its id.
struct NotesSwitch;

impl ws_extensions::Extension for NotesSwitch {
  fn info(&self) -> &ws_extensions::Info {
    const INFO: ws_extensions::Info = ws_extensions::Info::new("notes", "Notes", "", "", "0.1.0", "icons/notebook-pen.svg");
    &INFO
  }
}

/// Switches the extension on or off, as the Extensions view would.
fn switch_extension(cx: &mut TestAppContext, data: &Path, on: bool) {
  let ids: &[&str] = if on { &["notes"] } else { &[] };
  fs::write(data.join("extensions.json"), json!({ "enabled": ids }).to_string()).unwrap();
  cx.update(|cx| ws_ui::use_extensions(ws_extensions::Registry::new([Arc::new(NotesSwitch) as Arc<dyn ws_extensions::Extension>]), cx));
}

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

/// The note `n1` of a project, as the phone is told about it.
fn note(cx: &mut TestAppContext, project: &str) -> Value {
  ask(cx, Method::Note { project: project.into(), note: "n1".into() }).unwrap()["note"].clone()
}

/// New words for the note `n1`, from a phone that last saw it at `revision`.
fn edit(project: &str, revision: &Value, text: &str) -> Method {
  let revision = revision.as_str().expect("a revision").to_string();
  Method::EditNote { project: project.into(), note: "n1".into(), revision, title: "Plan".into(), text: text.into() }
}

/// Two projects with a note of the same id and title never touch each other, the second of two edits of one note and a deletion
/// from an old look are answered with the note as it is, and switching Notes off stops every request.
#[gpui_kit::test]
fn a_phone_cannot_overwrite_or_cross_projects(cx: &mut TestAppContext) {
  let _turn = crate::turn();
  let dir = tempfile::tempdir().expect("create a data directory");
  let root = dir.path();
  std::env::set_var(ws_product::env_name("DATA_DIR"), root);
  let (first, second) = (root.join("first"), root.join("second"));
  fs::create_dir(&first).unwrap();
  fs::create_dir(&second).unwrap();
  let projects = json!({ "projects": [{ "path": first, "listed": true }, { "path": second, "listed": true }], "active": first });
  fs::write(root.join("projects.json"), projects.to_string()).unwrap();
  ws_storage::Preferences { welcome_shown: true, ..Default::default() }.save(&root.join("preferences.json")).unwrap();
  cx.executor().allow_parking();
  switch_extension(cx, root, true);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw(cx);
  let (first, second) = (first.to_string_lossy().into_owned(), second.to_string_lossy().into_owned());

  let create = |project: &str, text: &str| Method::CreateNote { project: project.into(), note: "n1".into(), title: "Plan".into(), text: text.into() };
  ask(cx, create(&first, "one")).unwrap();
  ask(cx, create(&second, "two")).unwrap();
  // A request sent again after a lost answer makes no second note.
  ask(cx, create(&first, "one")).unwrap();
  let listed = ask(cx, Method::Notes { project: first.clone(), query: String::new() }).unwrap();
  assert_eq!(listed["notes"].as_array().unwrap().len(), 1);

  let seen = note(cx, &first)["revision"].clone();
  ask(cx, edit(&first, &seen, "changed")).unwrap();
  let late = ask(cx, edit(&first, &seen, "late")).unwrap();
  assert_eq!((&late["conflict"], &late["note"]["text"]), (&json!(true), &json!("changed")));
  let kept = seen.as_str().unwrap().to_string();
  let gone = ask(cx, Method::DeleteNote { project: first.clone(), note: "n1".into(), revision: kept }).unwrap();
  assert_eq!(gone["conflict"], true);
  assert_eq!(note(cx, &first)["text"], "changed");
  assert_eq!(note(cx, &second)["text"], "two");

  assert!(ask(cx, create("/somewhere/else", "three")).is_err());

  let before = note(cx, &first);
  switch_extension(cx, root, false);
  draw(cx);
  let requests = [
    Method::Notes { project: first.clone(), query: String::new() },
    Method::Note { project: first.clone(), note: "n1".into() },
    create(&first, "four"),
    edit(&first, &before["revision"], "off"),
    Method::PinNote { project: first.clone(), note: "n1".into(), pinned: true },
  ];
  for request in requests {
    assert!(ask(cx, request).is_err());
  }
  switch_extension(cx, root, true);
  draw(cx);
  assert_eq!(note(cx, &first), before);
}
