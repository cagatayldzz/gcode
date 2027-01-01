//! A phone's message with attached files against a real window: what is refused keeps its upload, so that nothing is lost.

use base64::{engine::general_purpose::STANDARD, Engine as _};
use gpui_kit::{AppContext, TestAppContext};
use serde_json::json;
use std::fs;
use ws_remote::{Method, Place};
use ws_storage::Profile;

/// Draws every window and lets the work that follows from it run.
fn draw(cx: &mut TestAppContext) {
  cx.run_until_parked();
  for handle in cx.windows() {
    cx.update_window(handle, |_, window, cx| drop(window.draw(cx))).expect("draw the window");
  }
  cx.run_until_parked();
}

/// A message with these files for a new conversation in the project.
fn submit(project: &str, uploads: &[&str], references: &[&str]) -> Method {
  Method::Submit {
    place: Place { project: Some(project.into()), thread: None },
    text: "Look at this".into(),
    uploads: uploads.iter().map(|upload| upload.to_string()).collect(),
    references: references.iter().map(|path| path.to_string()).collect(),
    choice: None,
  }
}

/// A project that is not trusted starts nothing; the upload waits on and no copy is left among the attachments.
#[gpui_kit::test]
fn a_refused_message_keeps_its_upload(cx: &mut TestAppContext) {
  let _turn = crate::turn();
  let dir = tempfile::tempdir().expect("create a data directory");
  let root = dir.path().canonicalize().unwrap();
  std::env::set_var(ws_product::env_name("DATA_DIR"), &root);
  let project = root.join("project");
  fs::create_dir(&project).unwrap();
  fs::write(project.join("a.txt"), "a\n").unwrap();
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
  let project = project.to_string_lossy().into_owned();
  let begin = Method::UploadBegin { upload: "one".into(), name: "b.txt".into(), size: 2 };
  cx.update(|cx| ws_ui::answer_remote(begin.clone(), cx)).expect("begin");
  let chunk = Method::UploadChunk { upload: "one".into(), offset: 0, data: STANDARD.encode("hi") };
  cx.update(|cx| ws_ui::answer_remote(chunk, cx)).expect("send the bytes");

  // A file outside the project is refused before anything is moved.
  assert!(cx.update(|cx| ws_ui::answer_remote(submit(&project, &["one"], &["../preferences.json"]), cx)).is_err());
  assert!(cx.update(|cx| ws_ui::answer_remote(submit(&project, &["one"], &["a.txt"]), cx)).is_err());
  draw(cx);

  let waiting = cx.update(|cx| ws_ui::answer_remote(begin, cx)).expect("still there");
  assert_eq!(waiting["offset"], 2);
  let kept = fs::read_dir(root.join("attachments")).map_or(0, |entries| entries.count());
  assert_eq!(kept, 0);
  cx.update(|cx| ws_ui::answer_remote(Method::UploadCancel { upload: "one".into() }, cx)).expect("cancel");
}
