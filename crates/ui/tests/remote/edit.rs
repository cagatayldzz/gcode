//! A file a paired phone saves, against a real window: text typed on the computer and not saved there is never passed over, and
//! what the phone saves reaches the computer's editor.

use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext, TestAppContext};
use serde_json::{json, Value};
use std::{fs, path::Path};
use ws_remote::{Edit, Encoding, Eol, Method, Place};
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
fn ask(cx: &mut TestAppContext, method: Method) -> Value {
  let answer = cx.update(|cx| ws_ui::answer_remote(method, cx)).unwrap();
  draw(cx);
  answer
}

/// Opens `file` from the Explorer and types into its editor, without saving.
fn type_in_editor(cx: &mut TestAppContext, handle: AnyWindowHandle, file: &Path, text: &str) {
  let row = gpui_kit::ElementId::from(gpui_kit::SharedString::from(format!("entry-{}", file.display())));
  let listed = |cx: &mut TestAppContext| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.elements().into_iter().find(|element| element.path().contains(&row)).map(|element| element.bounds().center())
    })
    .unwrap()
  };
  if listed(cx).is_none() {
    click(cx, handle, "code-view");
  }
  let point = listed(cx).expect("the file in the Explorer");
  cx.update_window(handle, |_, window, cx| {
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw(cx);
  click(cx, handle, "active-panel");
  cx.simulate_input(handle, text);
  draw(cx);
}

/// Clicks the element with this id, after drawing it.
fn click(cx: &mut TestAppContext, handle: AnyWindowHandle, id: &str) {
  let id = gpui_kit::SharedString::from(id.to_string());
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click(id, cx);
  })
  .unwrap();
  draw(cx);
}

/// A phone reads a listed project's file, saves over what it saw, and is turned away once the file has moved on.
#[gpui_kit::test]
fn a_phone_saves_through_the_window(cx: &mut TestAppContext) {
  let _turn = crate::turn();
  let dir = tempfile::tempdir().expect("create a data directory");
  let root = dir.path();
  std::env::set_var(ws_product::env_name("DATA_DIR"), root);
  let project = root.join("project");
  fs::create_dir(&project).unwrap();
  fs::write(project.join("a.txt"), "one\r\n").unwrap();
  let projects = json!({ "projects": [{ "path": project, "listed": true }], "active": project });
  fs::write(root.join("projects.json"), projects.to_string()).unwrap();
  ws_storage::Preferences { welcome_shown: true, ..Default::default() }.save(&root.join("preferences.json")).unwrap();
  cx.executor().allow_parking();
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw(cx);
  let place = || Place { project: Some(project.to_string_lossy().into_owned()), thread: None };

  let read = ask(cx, Method::Buffer { place: place(), path: "a.txt".into(), page: 0 });
  assert_eq!((&read["text"], &read["eol"]), (&json!("one\n"), &json!("crlf")));
  let edit =
    Edit { base: read["revision"].as_str().map(str::to_string), unsaved: None, encoding: Encoding::Utf8, eol: Eol::Crlf, text: "two\n".into() };
  let save = |edit: &Edit| Method::Save { place: place(), path: "a.txt".into(), edit: edit.clone() };
  assert_eq!(ask(cx, save(&edit))["saved"], true);
  assert_eq!(fs::read(project.join("a.txt")).unwrap(), b"two\r\n");

  // The same base is stale now, and other words do not go over what is there.
  let stale = ask(cx, save(&Edit { text: "three\n".into(), ..edit }));
  assert_eq!((&stale["saved"], &stale["current"]["text"]), (&json!(false), &json!("two\n")));

  // Text typed on the computer and not saved is told to the phone, and a save that has not seen it is refused.
  let handle = cx.windows()[0];
  type_in_editor(cx, handle, &project.join("a.txt"), "typed ");
  let read = ask(cx, Method::Buffer { place: place(), path: "a.txt".into(), page: 0 });
  let unsaved = read["unsaved"]["text"].as_str().expect("the desktop's unsaved text");
  assert!(unsaved.contains("typed "), "{unsaved:?}");
  let phone =
    Edit { base: read["revision"].as_str().map(str::to_string), unsaved: None, encoding: Encoding::Utf8, eol: Eol::Crlf, text: "phone\n".into() };
  assert_eq!(ask(cx, save(&phone))["saved"], false);
  assert_eq!(fs::read(project.join("a.txt")).unwrap(), b"two\r\n");
  let seen = Edit { unsaved: read["unsaved"]["revision"].as_str().map(str::to_string), ..phone };
  assert_eq!(ask(cx, save(&seen))["saved"], true);

  let history = ask(cx, Method::History { place: place(), path: "a.txt".into() });
  let saved = history["versions"][0]["saved"].as_u64().expect("the replaced version");
  assert_eq!(ask(cx, Method::Version { place: place(), path: "a.txt".into(), saved })["text"], "two\n");
}
