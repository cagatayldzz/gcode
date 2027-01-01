//! Measures the work of an idle headless window on an unchanged project.
//!
//! `WS_PERF_PROJECT` names a repository to open; it must hold `idle.txt` at its root and is not changed. The test compares the
//! slow fallback with the two-second reading (`WS_PERF_PERIODIC`), without and with a file open in the editor.

use super::*;
use std::time::{Duration, Instant};

/// How much of the window's own time one measurement covers.
const IDLE: Duration = Duration::from_secs(60);

/// The step the test clock moves in: shorter than every timer of the window.
const STEP: Duration = Duration::from_millis(100);

/// Lets one idle minute of the test clock pass and prints the time spent working in it and the repository reads it made. Every
/// task of the window runs on the test's own thread, so the time inside the steps is the work the window does.
fn measure(cx: &mut TestAppContext, what: &str) {
  let first = ws_activity::version();
  let mut busy = Duration::ZERO;
  for _ in 0..IDLE.as_millis() / STEP.as_millis() {
    let began = Instant::now();
    cx.executor().advance_clock(STEP);
    cx.run_until_parked();
    busy += began.elapsed();
  }
  let reads: Vec<_> = ws_activity::entries()
    .into_iter()
    .filter(|entry| entry.id >= first && entry.message.contains("(git status + folder tree)"))
    .map(|entry| entry.message.rsplit_once('(').map_or(String::new(), |(_, time)| time.trim_end_matches(')').to_owned()))
    .collect();
  eprintln!("IDLE {what}: busy_ms={} per {}s, refreshes={} {reads:?}", busy.as_millis(), IDLE.as_secs(), reads.len());
}

/// Gives the background reads and the file watcher, which work in real time, a moment to start and to finish.
fn settle(cx: &mut TestAppContext) {
  for _ in 0..100 {
    cx.executor().advance_clock(STEP);
    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(20));
  }
  draw_every_window(cx);
}

/// Compares the idle work of both refresh schedules.
#[gpui_kit::test]
#[ignore = "requires a prepared repository"]
fn measure_idle_workspace(cx: &mut TestAppContext) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

  let data = scratch_data_dir();
  // Keep update probes out of the measurement.
  ws_storage::Preferences { welcome_shown: true, check_updates: false, check_usage: false, ..Default::default() }
    .save(&data.path().join("preferences.json"))
    .unwrap();
  let project = std::path::PathBuf::from(std::env::var_os("WS_PERF_PROJECT").expect("a repository to measure"));
  let mut projects = ws_storage::ProjectList::default();
  projects.add(project.clone());
  projects.save(&data.path().join("projects.json")).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  settle(cx);

  for file in [false, true] {
    if file {
      let row = gpui_kit::ElementId::from(SharedString::from(format!("entry-{}", project.join("idle.txt").display())));
      cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let point = window.elements().into_iter().find(|element| element.path().contains(&row)).expect("idle.txt in the explorer").bounds().center();
        window.pointer_move(point, None, cx);
        window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
        window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
      })
      .unwrap();
      settle(cx);
    }
    let open = if file { "file open" } else { "no file" };
    std::env::set_var("WS_PERF_PERIODIC", "1");
    measure(cx, &format!("every 2s, {open}"));
    std::env::remove_var("WS_PERF_PERIODIC");
    measure(cx, &format!("on events, {open}"));
  }
}
