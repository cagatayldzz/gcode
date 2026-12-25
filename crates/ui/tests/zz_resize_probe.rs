//! A long conversation draws only the messages in sight, so a frame does not get slower with every turn.

use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext, TestAppContext, HeadlessAppContext, HeadlessAppContext};
use std::{
  fs,
  sync::{Mutex, MutexGuard},
  time::Instant,
};
use ws_storage::Profile;

/// How many frames the measurement times.
const FRAMES: usize = 30;

/// Draws every window after whatever is pending has run.
fn draw(cx: &mut HeadlessAppContext) {
  cx.run_until_parked();
  for handle in cx.update(|cx| cx.windows()) {
    cx.update_window(handle, |_, window, cx| drop(window.draw(cx))).expect("draw the window");
  }
  cx.run_until_parked();
}

/// Opens the window on a saved conversation of `turns` turns, in a scratch data directory held until the guard is dropped.
fn open_conversation(turns: usize, cx: &mut HeadlessAppContext) -> (AnyWindowHandle, tempfile::TempDir, MutexGuard<'static, ()>) {
  let items: Vec<_> = (0..turns)
    .flat_map(|turn| {
      [
        serde_json::json!({ "kind": "user", "text": format!("Question {turn}"), "at": 1 }),
        serde_json::json!({ "kind": "tool", "id": format!("t{turn}"), "name": "Read", "summary": "a.rs", "output": "", "failed": false }),
        serde_json::json!({ "kind": "reply", "text": format!("## Answer {turn}\n\nSome **words** and `code`.\n\n- one\n- two\n\n```rust\nfn main() {{}}\n```"), "at": 2 }),
        serde_json::json!({ "kind": "worked", "milliseconds": 1000 }),
      ]
    })
    .collect();
  open_items(items, cx)
}

/// Opens the window on a saved conversation with these entries, as [`open_conversation`] does.
fn open_items(items: Vec<serde_json::Value>, cx: &mut HeadlessAppContext) -> (AnyWindowHandle, tempfile::TempDir, MutexGuard<'static, ()>) {
  // The data directory is named by a variable of the whole process, so the tests take turns.
  static TURN: Mutex<()> = Mutex::new(());
  let turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
  let data = tempfile::tempdir().unwrap();
  std::env::set_var(ws_product::env_name("DATA_DIR"), data.path());
  ws_storage::Preferences { welcome_shown: true, ..Default::default() }.save(&data.path().join("preferences.json")).unwrap();
  let project = data.path().join("project");
  fs::create_dir_all(&project).unwrap();
  fs::create_dir_all(data.path().join("conversations")).unwrap();
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  let saved = serde_json::json!({
    "id": "8", "project": project, "folder": project, "title": "A long one", "assistant": "claude", "status": "done", "items": items,
  });
  fs::write(data.path().join("conversations/8.json"), saved.to_string()).unwrap();
  cx.allow_parking();
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw(cx);
  let handle = cx.update(|cx| cx.windows())[0];
  cx.update_window(handle, |_, window, cx| window.click("activity-toggle", cx)).unwrap();
  draw(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let row = window
      .elements()
      .into_iter()
      .find(|element| format!("{:?}", element.path()).contains("nav-session-chat-"))
      .expect("the conversation is listed")
      .bounds()
      .center();
    window.pointer_move(row, None, cx);
    window.pointer_down(row, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(row, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw(cx);
  cx.advance_clock(std::time::Duration::from_millis(500));
  draw(cx);
  (handle, data, turn)
}


#[test]
fn resize_probe() {
  let mut cx = HeadlessAppContext::with_asset_source(gpui_kit::platform::current_text_system(), std::sync::Arc::new(gpui_kit::assets::Assets));
  let turns = std::env::var("CHAT_TURNS").ok().and_then(|t| t.parse().ok()).unwrap_or(100);
  let (handle, _data, _turn) = open_conversation(turns, &mut cx);
  let frames: usize = std::env::var("FRAMES").ok().and_then(|t| t.parse().ok()).unwrap_or(60);
  for (name, dw, dh) in [("same", 0., 0.), ("height", 0., 3.), ("width", 3., 0.)] {
    let mut times: Vec<f64> = (0..frames)
      .map(|at| {
        let step = (at % 100) as f32;
        let size = gpui_kit::size(gpui_kit::px(1400. + dw * step), gpui_kit::px(850. + dh * step));
        let time = cx.update_window(handle, |_, window, cx| {
          window.resize(size);
          window.bounds_changed(cx);
          let start = Instant::now();
          drop(window.draw(cx));
          start.elapsed().as_secs_f64() * 1000.
        }).unwrap();
        cx.run_until_parked();
        time
      })
      .collect();
    times.sort_by(f64::total_cmp);
    println!("{name}: median {:.2} ms, p90 {:.2} ms", times[frames / 2], times[frames * 9 / 10]);
  }
}
