//! A long conversation draws only the messages in sight, so a frame does not get slower with every turn.

use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext, TestAppContext};
use std::{fs, sync::MutexGuard, time::Instant};
use ws_storage::Profile;

/// How many frames the measurement times.
const FRAMES: usize = 30;

/// Draws every window after whatever is pending has run.
fn draw(cx: &mut TestAppContext) {
  cx.run_until_parked();
  for handle in cx.windows() {
    cx.update_window(handle, |_, window, cx| drop(window.draw(cx))).expect("draw the window");
  }
  cx.run_until_parked();
}

/// Opens the window on a saved conversation of `turns` turns, in a scratch data directory held until the guard is dropped.
fn open_conversation(turns: usize, cx: &mut TestAppContext) -> (AnyWindowHandle, tempfile::TempDir, MutexGuard<'static, ()>) {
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
fn open_items(items: Vec<serde_json::Value>, cx: &mut TestAppContext) -> (AnyWindowHandle, tempfile::TempDir, MutexGuard<'static, ()>) {
  open_items_with(items, |_| {}, cx)
}

/// As [`open_items`], with `prepare` writing into the data directory before the window opens.
fn open_items_with(
  items: Vec<serde_json::Value>,
  prepare: impl FnOnce(&std::path::Path),
  cx: &mut TestAppContext,
) -> (AnyWindowHandle, tempfile::TempDir, MutexGuard<'static, ()>) {
  // The data directory is named by a variable of the whole process, so the tests take turns.
  let turn = crate::turn();
  let data = tempfile::tempdir().unwrap();
  std::env::set_var(ws_product::env_name("DATA_DIR"), data.path());
  ws_storage::Preferences { welcome_shown: true, ..Default::default() }.save(&data.path().join("preferences.json")).unwrap();
  let project = data.path().join("project");
  fs::create_dir_all(&project).unwrap();
  prepare(data.path());
  fs::create_dir_all(data.path().join("conversations")).unwrap();
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  let saved = serde_json::json!({
    "id": "8", "project": project, "folder": project, "title": "A long one", "assistant": "claude", "status": "done", "items": items,
  });
  fs::write(data.path().join("conversations/8.json"), saved.to_string()).unwrap();
  cx.executor().allow_parking();
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw(cx);
  let handle = cx.windows()[0];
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
  cx.executor().advance_clock(std::time::Duration::from_millis(500));
  draw(cx);
  (handle, data, turn)
}

/// The conversation opens at its end, and the messages far above it are not built.
#[gpui_kit::test]
fn only_the_messages_in_sight_are_drawn(cx: &mut TestAppContext) {
  let (handle, _data, _turn) = open_conversation(200, cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("chat-copy-796").is_some(), "the last message is drawn");
    assert!(window.try_find("chat-copy-0").is_none(), "the first message is far out of sight");
  })
  .unwrap();
}

/// A saved reply's file link opens the save dialog and copies the artifact to the chosen location.
#[gpui_kit::test]
fn a_reply_downloads_a_file_outside_the_project(cx: &mut TestAppContext) {
  let items = vec![
    serde_json::json!({ "kind": "user", "text": "Make a clip", "at": 1 }),
    serde_json::json!({ "kind": "reply", "text": "[Download the clip](<../Clip (04m25s-04m41s).mp3>)", "at": 2 }),
  ];
  let (handle, data, _turn) = open_items(items, cx);
  let source = data.path().join("Clip (04m25s-04m41s).mp3");
  let target = data.path().join("Saved clip.mp3");
  fs::write(&source, b"artifact bytes").unwrap();
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    // The link is the only line in the reply and starts at the left of its text area.
    let bounds = window.find("chat-reply-1-menu").bounds();
    let at = gpui_kit::point(bounds.left() + gpui_kit::px(16.), bounds.center().y);
    window.pointer_move(at, None, cx);
    window.pointer_down(at, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(at, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw(cx);
  assert!(cx.did_prompt_for_new_path());
  cx.simulate_new_path_selection(|_| Some(target.clone()));
  draw(cx);
  assert_eq!(fs::read(&target).unwrap(), b"artifact bytes");
  assert_eq!(fs::read(&source).unwrap(), b"artifact bytes");
}

/// A file named in a reply gets a card under the answer, whose button saves a copy; a file that is not there gets none.
#[gpui_kit::test]
fn a_reply_offers_its_files_as_cards(cx: &mut TestAppContext) {
  let items = vec![
    serde_json::json!({ "kind": "user", "text": "Make a clip", "at": 1 }),
    serde_json::json!({ "kind": "reply", "text": "Done: `../clip.mp3` and `../missing.mp3`", "at": 2 }),
  ];
  let (handle, data, _turn) = open_items_with(items, |data| fs::write(data.join("clip.mp3"), b"artifact bytes").unwrap(), cx);
  let project = data.path().join("project");
  let (source, missing) = (project.join("../clip.mp3"), project.join("../missing.mp3"));
  let target = data.path().join("Saved clip.mp3");
  let card = format!("chat-file-0-{}", source.display());
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find(format!("chat-file-0-{}", missing.display())).is_none());
    window.click(format!("{card}-download"), cx);
  })
  .unwrap();
  draw(cx);
  cx.simulate_new_path_selection(|_| Some(target.clone()));
  draw(cx);
  assert_eq!(fs::read(&target).unwrap(), b"artifact bytes");
}

/// Prints the time of a frame for short and long conversations. Run with
/// `cargo test --release -p ws-ui --test window chat_frames -- --ignored --nocapture`.
#[gpui_kit::test]
#[ignore = "a measurement, not a check"]
fn measure_the_time_of_a_frame(cx: &mut TestAppContext) {
  let turns = std::env::var("CHAT_TURNS").ok().and_then(|turns| turns.parse().ok()).unwrap_or(500);
  let (handle, _data, _turn) = open_conversation(turns, cx);
  let mut times: Vec<f64> = (0..FRAMES)
    .map(|_| {
      cx.update_window(handle, |_, window, cx| {
        window.refresh();
        let start = Instant::now();
        drop(window.draw(cx));
        start.elapsed().as_secs_f64() * 1_000.
      })
      .unwrap()
    })
    .collect();
  times.sort_by(f64::total_cmp);
  // The save made while a reply streams, which runs in the background.
  let folder = ws_storage::data_dir().join("conversations");
  let conversation = ws_conversation::load_all(&folder).remove(0);
  let start = Instant::now();
  ws_conversation::save(&folder, &conversation).unwrap();
  println!("{turns} turns: one save {:.2} ms", start.elapsed().as_secs_f64() * 1_000.);
  println!("{turns} turns: median {:.2} ms, slowest {:.2} ms", times[FRAMES / 2], times[FRAMES - 1]);
}

/// Scrolling up leaves the end and offers the way back, which arrives there again.
#[gpui_kit::test]
fn scrolling_up_stops_following_and_the_button_returns_to_the_end(cx: &mut TestAppContext) {
  let (handle, _data, _turn) = open_conversation(200, cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("chat-scroll-end").is_none(), "the view starts at the end");
    let position = window.find("chat-copy-796").bounds().center();
    let delta = gpui_kit::ScrollDelta::Pixels(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(3000.)));
    window.dispatch_event(gpui_kit::PlatformInput::Scroll(gpui_kit::ScrollEvent { position, delta, ..Default::default() }), cx);
  })
  .unwrap();
  draw(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("chat-copy-796").is_none(), "the last message is out of sight");
    window.click("chat-scroll-end", cx);
  })
  .unwrap();
  // One step of the glide at a time, as frames would pass.
  for _ in 0..30 {
    cx.executor().advance_clock(std::time::Duration::from_millis(16));
    draw(cx);
  }
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("chat-copy-796").is_some(), "back at the end");
    assert!(window.try_find("chat-scroll-end").is_none());
  })
  .unwrap();
}

/// The work of a turn unfolds in place: the list builds the turn again with what was folded.
#[gpui_kit::test]
fn a_turn_in_the_list_unfolds(cx: &mut TestAppContext) {
  let (handle, _data, _turn) = open_conversation(3, cx);
  let height = |window: &mut gpui_kit::Window| window.find("chat-copy-10").bounds().top() - window.find("chat-work-8").bounds().bottom();
  let folded = cx
    .update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      let folded = height(window);
      window.click("chat-work-8", cx);
      folded
    })
    .unwrap();
  draw(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert_ne!(height(window), folded, "what was folded takes its room");
  })
  .unwrap();
}

/// Prints how long a key press takes until the frame with it is drawn. Run it as the frame measurement above, also without
/// `--release` to see what a development build does.
#[gpui_kit::test]
#[ignore = "a measurement, not a check"]
fn measure_the_time_of_a_key_press(cx: &mut TestAppContext) {
  let turns = std::env::var("CHAT_TURNS").ok().and_then(|turns| turns.parse().ok()).unwrap_or(500);
  let (handle, _data, _turn) = open_conversation(turns, cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("message-box", cx);
  })
  .unwrap();
  draw(cx);
  let mut times: Vec<std::time::Duration> = (0..60)
    .map(|at| {
      let started = std::time::Instant::now();
      cx.simulate_input(handle, if at % 6 == 5 { " " } else { "a" });
      draw(cx);
      started.elapsed()
    })
    .collect();
  times.sort();
  println!(
    "{turns} turns: a key press median {:.2?}, p95 {:.2?}, slowest {:.2?}",
    times[times.len() / 2],
    times[(times.len() * 95).div_ceil(100) - 1],
    times[times.len() - 1]
  );
}

/// One turn in which the assistant did `steps` things: each a thought, a tool call and a few words.
fn long_turn(steps: usize) -> Vec<serde_json::Value> {
  let mut items = vec![serde_json::json!({ "kind": "user", "text": "Do a long task", "at": 1 })];
  for step in 0..steps {
    items.push(serde_json::json!({ "kind": "thought", "text": "Looking at the next part." }));
    items.push(serde_json::json!({ "kind": "tool", "id": format!("t{step}"), "name": "Read", "summary": "a.rs", "output": "", "failed": false }));
    items.push(serde_json::json!({ "kind": "reply", "text": format!("Step {step} has **words**, `code` and a list.\n\n- one\n- two"), "at": 2 }));
  }
  items.push(serde_json::json!({ "kind": "worked", "milliseconds": 1000 }));
  items
}

/// A turn of hundreds of steps is not built whole: unfolded, only the steps in sight are.
#[gpui_kit::test]
fn only_the_steps_in_sight_of_a_long_turn_are_drawn(cx: &mut TestAppContext) {
  let (handle, _data, _turn) = open_items(long_turn(200), cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("chat-work-0", cx);
  })
  .unwrap();
  draw(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("chat-reply-3-menu").is_some(), "the first step is drawn");
    assert!(window.try_find("chat-reply-300-menu").is_none(), "a step far below is not");
  })
  .unwrap();
}

/// Prints the time of a frame while the work of one long turn is unfolded. Run as the frame measurement above, with `CHAT_STEPS`.
#[gpui_kit::test]
#[ignore = "a measurement, not a check"]
fn measure_the_time_of_a_frame_in_a_long_turn(cx: &mut TestAppContext) {
  let steps = std::env::var("CHAT_STEPS").ok().and_then(|steps| steps.parse().ok()).unwrap_or(200);
  let (handle, _data, _turn) = open_items(long_turn(steps), cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("chat-work-0", cx);
  })
  .unwrap();
  draw(cx);
  let mut times: Vec<f64> = (0..FRAMES)
    .map(|_| {
      cx.update_window(handle, |_, window, cx| {
        window.refresh();
        let start = Instant::now();
        drop(window.draw(cx));
        start.elapsed().as_secs_f64() * 1_000.
      })
      .unwrap()
    })
    .collect();
  times.sort_by(f64::total_cmp);
  println!("{steps} steps: median {:.2} ms, slowest {:.2} ms", times[FRAMES / 2], times[FRAMES - 1]);
}

/// A group of many commands lists the newest five until the earlier ones are asked for.
#[gpui_kit::test]
fn a_long_group_lists_its_newest_calls(cx: &mut TestAppContext) {
  let mut items = vec![serde_json::json!({ "kind": "user", "text": "Run them", "at": 1 })];
  for step in 0..8 {
    items.push(serde_json::json!({ "kind": "tool", "id": format!("t{step}"), "name": "Bash", "summary": "ls", "output": "", "failed": false }));
  }
  items.push(serde_json::json!({ "kind": "worked", "milliseconds": 1000 }));
  let (handle, _data, _turn) = open_items(items, cx);
  for id in ["chat-work-0", "chat-group-1"] {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.click(id, cx);
    })
    .unwrap();
    draw(cx);
  }
  // The calls are at the positions 1 to 8, so the first three are left out.
  for (click, first_shown) in [(false, false), (true, true), (true, false)] {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      if click {
        window.click("chat-earlier-1", cx);
        window.render_frame(cx);
      }
      assert_eq!(window.try_find("chat-call-1").is_some(), first_shown);
      assert!(window.try_find("chat-call-4").is_some() && window.try_find("chat-call-8").is_some());
    })
    .unwrap();
    draw(cx);
  }
}

/// The outline has a line for each message; the one under the pointer says what was asked and answered.
#[gpui_kit::test]
fn the_outline_previews_a_message(cx: &mut TestAppContext) {
  let mut items = Vec::new();
  for turn in 0..3 {
    items.push(serde_json::json!({ "kind": "user", "text": format!("Question {turn}"), "at": 1 }));
    items.push(serde_json::json!({ "kind": "reply", "text": format!("Answer {turn}"), "at": 2 }));
  }
  let (handle, _data, _turn) = open_items(items, cx);
  cx.simulate_window_resize(handle, gpui_kit::size(gpui_kit::px(1600.), gpui_kit::px(900.)));
  draw(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("chat-outline-0").is_some() && window.try_find("chat-outline-4").is_some());
    assert!(window.try_find("chat-outline-card").is_none(), "no card until the pointer is on a line");
    let point = window.find("chat-outline-2").bounds().center();
    window.pointer_move(point, None, cx);
  })
  .unwrap();
  draw(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("chat-outline-card").is_some());
    window.click("chat-outline-2", cx);
  })
  .unwrap();
  draw(cx);
}

/// The outline needs room beside the messages: a narrow window takes it away and a wide one brings it back.
#[gpui_kit::test]
fn the_outline_leaves_a_narrow_view(cx: &mut TestAppContext) {
  let mut items = Vec::new();
  for turn in 0..2 {
    items.push(serde_json::json!({ "kind": "user", "text": format!("Question {turn}"), "at": 1 }));
    items.push(serde_json::json!({ "kind": "reply", "text": format!("Answer {turn}"), "at": 2 }));
  }
  let (handle, _data, _turn) = open_items(items, cx);
  for (width, shown) in [(1600., true), (900., false), (1600., true)] {
    cx.simulate_window_resize(handle, gpui_kit::size(gpui_kit::px(width), gpui_kit::px(900.)));
    draw(cx);
    // Long enough for it to fade out.
    cx.executor().advance_clock(std::time::Duration::from_secs(1));
    draw(cx);
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      assert_eq!(window.try_find("chat-outline-0").is_some(), shown, "at {width} pixels");
    })
    .unwrap();
  }
}

/// A click on a line of the outline scrolls to its message over a few frames.
#[gpui_kit::test]
fn a_line_of_the_outline_scrolls_to_its_message(cx: &mut TestAppContext) {
  let mut items = Vec::new();
  for turn in 0..30 {
    items.push(serde_json::json!({ "kind": "user", "text": format!("Question {turn}"), "at": 1 }));
    items.push(serde_json::json!({ "kind": "reply", "text": format!("Answer {turn}"), "at": 2 }));
  }
  let (handle, _data, _turn) = open_items(items, cx);
  cx.simulate_window_resize(handle, gpui_kit::size(gpui_kit::px(1600.), gpui_kit::px(900.)));
  draw(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("chat-copy-0").is_none(), "the conversation opens at its end");
    // The messages of the user are at the even positions.
    let shown: Vec<usize> =
      (0..30).map(|turn| turn * 2).filter(|at| window.try_find(gpui_kit::SharedString::from(format!("chat-outline-{at}"))).is_some()).collect();
    assert_eq!(shown.len(), 10, "ten lines, those around what is read");
    assert!(shown[0] > 0);
    // Resting on the top line moves the lines toward the first message.
    let point = window.find(gpui_kit::SharedString::from(format!("chat-outline-{}", shown[0]))).bounds().center();
    window.pointer_move(point, None, cx);
  })
  .unwrap();
  for _ in 0..30 {
    draw(cx);
    cx.executor().advance_clock(std::time::Duration::from_millis(120));
  }
  draw(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("chat-outline-58").is_none(), "the last lines have made room");
    window.click("chat-outline-0", cx);
  })
  .unwrap();
  for _ in 0..30 {
    cx.executor().advance_clock(std::time::Duration::from_millis(16));
    draw(cx);
  }
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("chat-copy-0").is_some(), "the first message is in sight");
  })
  .unwrap();
}

/// The actions of an answer take their text when pressed: copying yields every reply of the turn as saved, code and accents too.
#[gpui_kit::test]
fn copying_an_answer_takes_every_reply_of_its_turn(cx: &mut TestAppContext) {
  let first = "Başlık 🚀\n\n```rust\nfn main() {}\n```";
  let second = "| a | b |\n|---|---|\n| 1 | 2 |";
  let items = vec![
    serde_json::json!({ "kind": "user", "text": "Question", "at": 1 }),
    serde_json::json!({ "kind": "reply", "text": first, "at": 2 }),
    serde_json::json!({ "kind": "tool", "id": "t", "name": "Read", "summary": "a.rs", "output": "", "failed": false }),
    serde_json::json!({ "kind": "reply", "text": format!("{second}\n"), "at": 3 }),
  ];
  let (handle, _data, _turn) = open_items(items, cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("chat-copy-3", cx);
  })
  .unwrap();
  assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()), Some(format!("{first}\n\n{second}")));
}

/// Prints the time of a frame with one very long sent message and one very long reply in sight.
#[gpui_kit::test]
#[ignore = "a measurement, not a check"]
fn measure_the_time_of_a_frame_with_a_long_message(cx: &mut TestAppContext) {
  let log: String = (0..2100).map(|line| format!("2026-01-01T00:00:00.000Z test a_line_of_a_runner_log_number_{line} ... ok\n")).collect();
  let kind = std::env::var("CHAT_KIND").unwrap_or_else(|_| "user".into());
  let (handle, _data, _turn) = open_items(vec![serde_json::json!({ "kind": kind, "text": log, "at": 1 })], cx);
  let mut times: Vec<f64> = (0..FRAMES)
    .map(|_| {
      cx.update_window(handle, |_, window, cx| {
        window.refresh();
        let start = Instant::now();
        drop(window.draw(cx));
        start.elapsed().as_secs_f64() * 1_000.
      })
      .unwrap()
    })
    .collect();
  times.sort_by(f64::total_cmp);
  println!("{kind}: median {:.2} ms, slowest {:.2} ms", times[FRAMES / 2], times[FRAMES - 1]);
}

/// A very long sent message shows its start, and all of it only in pieces of which those in sight are drawn.
#[gpui_kit::test]
fn a_long_sent_message_is_folded(cx: &mut TestAppContext) {
  let log: String = (0..500).map(|line| format!("line {line} of a log\n")).collect();
  let (handle, _data, _turn) = open_items(vec![serde_json::json!({ "kind": "user", "text": log, "at": 1 })], cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("chat-message-text-0").is_none(), "only the start is shown");
    window.click("chat-message-all-0", cx);
  })
  .unwrap();
  draw(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("chat-message-text-0").is_some(), "the whole message has a box of its own");
    window.click("chat-message-all-0", cx);
  })
  .unwrap();
  draw(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("chat-message-text-0").is_none(), "folded again");
  })
  .unwrap();
}
