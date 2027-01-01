//! History is in memory only for conversations that were looked at, and only as much of it as the budget holds.

use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext, TestAppContext};
use std::{fs, path::Path};
use ws_conversation::{save, Conversation, Event};
use ws_storage::Profile;
use ws_ui::history_budget::{released, HistoryBudget};

/// The conversations the window starts with.
const CONVERSATIONS: usize = 8;

/// The bytes of the one long answer of each conversation.
const ANSWER: usize = 40_000;

#[test]
fn the_recently_read_histories_are_kept_up_to_the_budget() {
  let histories = [(1, 40), (3, 40), (0, 1), (2, 40)];
  // The one never looked at goes, and then the oldest.
  assert_eq!(released(&histories, 80), [0, 2]);
  assert_eq!(released(&histories, 1000), [2]);
  assert_eq!(released(&histories, 0), [1, 3, 0, 2]);
}

/// Draws every window after whatever is pending has run.
fn draw(cx: &mut TestAppContext) {
  cx.run_until_parked();
  for handle in cx.windows() {
    cx.update_window(handle, |_, window, cx| drop(window.draw(cx))).expect("draw the window");
  }
  cx.run_until_parked();
}

/// The rows of the conversations in the thread list, by their element names, which hold the views' ids.
fn rows(cx: &mut TestAppContext, handle: AnyWindowHandle) -> Vec<String> {
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let mut rows: Vec<String> = Vec::new();
    for element in window.elements() {
      let path = format!("{:?}", element.path());
      let Some((_, rest)) = path.split_once("nav-session-chat-") else { continue };
      let name = format!("nav-session-chat-{}", rest.chars().take_while(char::is_ascii_digit).collect::<String>());
      if !rows.contains(&name) {
        rows.push(name);
      }
    }
    rows
  })
  .unwrap()
}

/// Clicks a row of the thread list.
fn open(cx: &mut TestAppContext, handle: AnyWindowHandle, row: &str) {
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let at = window.elements().into_iter().find(|element| format!("{:?}", element.path()).contains(row)).expect("listed").bounds().center();
    window.pointer_move(at, None, cx);
    window.pointer_down(at, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(at, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw(cx);
}

/// How many listed conversations have their history in memory.
fn loaded(cx: &mut TestAppContext, handle: AnyWindowHandle) -> usize {
  cx.update(|cx| ws_ui::resource_census(handle, cx)).expect("a workspace window").loaded_histories
}

/// Saves the conversations of the project.
fn history(data: &Path, project: &Path) {
  for number in 0..CONVERSATIONS {
    let mut conversation = Conversation::new(project.to_path_buf(), project.to_path_buf(), "claude");
    conversation.id = format!("chat{number}");
    conversation.said(&format!("Question {number}"));
    conversation.apply(Event::Reply("word ".repeat(ANSWER / 5)));
    conversation.working = false;
    save(&data.join("conversations"), &conversation).unwrap();
  }
}

#[gpui_kit::test]
fn opening_the_app_reads_no_history_and_going_through_it_stays_bounded(cx: &mut TestAppContext) {
  let _turn = crate::turn();
  let data = tempfile::tempdir().unwrap();
  std::env::set_var(ws_product::env_name("DATA_DIR"), data.path());
  let preferences = ws_storage::Preferences { welcome_shown: true, check_updates: false, check_usage: false, ..Default::default() };
  preferences.save(&data.path().join("preferences.json")).unwrap();
  let project = data.path().join("project");
  fs::create_dir_all(&project).unwrap();
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  history(data.path(), &project);

  cx.executor().allow_parking();
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    // Room for the history of two conversations off screen, and not for a third.
    cx.set_global(HistoryBudget(ANSWER * 5 / 2));
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw(cx);
  let handle = cx.windows()[0];
  cx.update_window(handle, |_, window, cx| window.click("activity-toggle", cx)).unwrap();
  draw(cx);
  // At most the one the window shows.
  assert!(loaded(cx, handle) <= 1, "{} histories were read at the start", loaded(cx, handle));

  let rows = rows(cx, handle);
  assert_eq!(rows.len(), CONVERSATIONS);
  for round in 0..2 {
    for row in &rows {
      open(cx, handle, row);
      // The one on screen and the two the budget holds.
      assert!(loaded(cx, handle) <= 3, "round {round}: {} histories after opening {row}", loaded(cx, handle));
    }
  }
  assert_eq!(loaded(cx, handle), 3);

  // One that was let go of is read again when it is opened, and shows what it holds.
  open(cx, handle, &rows[0]);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let shown = window.elements().into_iter().any(|element| format!("{:?}", element.path()).contains("copy"));
    assert!(shown, "the messages of the reopened conversation are drawn");
  })
  .unwrap();
  assert!(loaded(cx, handle) <= 3);
}
