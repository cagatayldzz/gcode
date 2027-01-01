//! Drives the headless workspace with a build running against the fixture.
//!
//! The runner supplies the project path as `WS_PERF_PROJECT` and a signal path as `WS_PERF_SIGNAL`. It starts the build when
//! the signal appears, ends sampling when the extension becomes `sampled`, and writes the `finished` signal when the build exits.

use super::*;
use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};
use gpui_kit::{point, px, InputEvent, ScrollDelta, ScrollEvent};
use std::time::{Duration, Instant};

/// Measures input through the following headless draw and counts full project reads.
#[gpui_kit::test]
#[ignore = "requires a prepared build fixture"]
fn measure_workspace_during_build(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  // Keep update and usage probes out of the fixture without using any user accounts.
  ws_storage::Preferences { welcome_shown: true, check_updates: false, check_usage: false, ..Default::default() }
    .save(&data.path().join("preferences.json"))
    .unwrap();
  let project = std::path::PathBuf::from(std::env::var_os("WS_PERF_PROJECT").unwrap());
  let signal = std::path::PathBuf::from(std::env::var_os("WS_PERF_SIGNAL").unwrap());
  let entry = SharedString::from(format!("entry-{}", project.join("settled.txt").display()));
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
  cx.dispatch_action(handle, ws_ui::ShowChangesPane);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    // The graph is the third segment of the Git view switch; its place in pixels depends on the label widths.
    window.within("git-view-switch").click(2usize, cx);
  })
  .unwrap();
  draw_every_window(cx);
  // A commit row supplies a point inside the virtualized list's viewport.
  let history = cx
    .update_window(handle, |_, window, _| {
      let row = window
        .elements()
        .into_iter()
        .find(|element| element.path().iter().any(|id| matches!(id, gpui_kit::ElementId::Name(name) if name == "history-list")))
        .expect("visible history rows");
      let center = row.bounds().center();
      point(center.x, center.y + px(60.))
    })
    .unwrap();

  // Give startup work and filesystem observation time to settle before recording.
  for _ in 0..15 {
    cx.executor().advance_clock(Duration::from_millis(25));
    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(25));
  }
  // Let the startup editor language warmups finish before driving steady interactions.
  cx.executor().advance_clock(Duration::from_secs(6));
  draw_every_window(cx);
  let start_id = ws_activity::version();
  fs::write(&signal, "").unwrap();
  let started = Instant::now();
  let mut scroll = Vec::new();
  let mut typing = Vec::new();
  let mut switch = Duration::ZERO;
  let mut slow = Vec::new();
  let mut missed = 0;
  let mut worst_lateness = 0;
  for step in 0..480 {
    let deadline = started + Duration::from_millis(25 * step);
    std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
    let began = Instant::now();
    let late = began.saturating_duration_since(deadline).as_micros();
    worst_lateness = worst_lateness.max(late);
    missed += usize::from(late >= 25_000);
    cx.executor().advance_clock(Duration::from_millis(25));
    cx.run_until_parked();
    let drained = began.elapsed().as_micros();
    if step == 320 {
      // Move to the real message composer and focus its text area.
      cx.update_window(handle, |_, window, cx| window.click("activity-toggle", cx)).unwrap();
      draw_every_window(cx);
      cx.update_window(handle, |_, window, cx| window.click("threads-add", cx)).unwrap();
      draw_every_window(cx);
      cx.update_window(handle, |_, window, cx| {
        window.click_at("message-box", point(px(28.), px(16.)), cx);
      })
      .unwrap();
      switch = began.elapsed();
    } else if step < 320 {
      cx.update_window(handle, |_, window, cx| {
        let delta = if step % 60 < 30 { -32. } else { 32. };
        window.dispatch_event(
          ScrollEvent { position: history, delta: ScrollDelta::Pixels(point(px(0.), px(delta))), ..Default::default() }.to_platform_input(),
          cx,
        );
        window.render_frame(cx);
      })
      .unwrap();
      scroll.push(began.elapsed().as_micros());
    } else {
      cx.update_window(handle, |_, window, cx| {
        window.input("x", cx);
        window.render_frame(cx);
      })
      .unwrap();
      typing.push(began.elapsed().as_micros());
    }
    let elapsed = began.elapsed().as_micros();
    if elapsed >= 25_000 {
      slow.push((elapsed, step, drained));
    }
  }
  // Verify that the timed key events produced text in the composer.
  cx.update_window(handle, |_, window, _| {
    let values: Vec<_> = window.elements().into_iter().filter_map(|element| element.value().map(str::len)).collect();
    assert!(values.contains(&159), "all keystrokes reached the composer");
    let _ = window.find("composer-send");
  })
  .unwrap();
  slow.sort_unstable_by(|left, right| right.cmp(left));
  eprintln!("SLOW total_us,step,drain_us={:?}", &slow[..slow.len().min(10)]);
  scroll.sort_unstable();
  typing.sort_unstable();
  let reads: Vec<_> = ws_activity::entries()
    .into_iter()
    .filter(|entry| entry.id >= start_id && entry.message.starts_with("refresh ") && entry.message.contains("(git status + folder tree)"))
    .collect();
  eprintln!(
    "WINDOW scroll_median_us={} scroll_p95_us={} scroll_max_us={} typing_median_us={} typing_p95_us={} typing_max_us={} switch_us={} missed={} max_lateness_us={} refreshes={} active_ms={}",
    scroll[159], scroll[303], scroll[319], typing[79], typing[151], typing[158], switch.as_micros(), missed, worst_lateness, reads.len(), started.elapsed().as_millis()
  );

  // Wait until the build runner has completed the compiler processes.
  fs::write(signal.with_extension("sampled"), "").unwrap();
  let build_finished = signal.with_extension("finished");
  let limit = Instant::now() + Duration::from_secs(90);
  while !build_finished.exists() {
    assert!(Instant::now() < limit, "build runner did not signal completion");
    cx.executor().advance_clock(Duration::from_millis(25));
    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(25));
  }
  let settle_id = ws_activity::version();
  // Exercise the normal watcher path for a visible file created after the build finishes.
  fs::write(project.join("settled.txt"), "visible\n").unwrap();
  cx.update_window(handle, |_, window, cx| window.click("code-view", cx)).unwrap();
  let settling = Instant::now();
  let mut shown = false;
  for _ in 0..100 {
    cx.executor().advance_clock(Duration::from_millis(25));
    draw_every_window(cx);
    shown = cx
      .update_window(handle, |_, window, _| window.elements().iter().any(|el| el.path().contains(&gpui_kit::ElementId::Name(entry.clone()))))
      .unwrap();
    if shown {
      break;
    }
    std::thread::sleep(Duration::from_millis(25));
  }
  let refreshes = ws_activity::entries()
    .iter()
    .filter(|entry| entry.id >= settle_id && entry.message.starts_with("refresh ") && entry.message.contains("(git status + folder tree)"))
    .count();
  eprintln!("SETTLED explorer_ms={} shown={shown} settle_refreshes={refreshes}", settling.elapsed().as_millis());
  assert!(shown, "list the new file in Explorer");
  // Check the same file in Git status, then time choosing its row through the diff draw.
  cx.dispatch_action(handle, ws_ui::ShowChangesPane);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.click_at("git-view-header", point(px(25.), px(16.)), cx);
  })
  .unwrap();
  draw_every_window(cx);
  let diff_started = Instant::now();
  cx.update_window(handle, |_, window, cx| {
    let row = gpui_kit::ElementId::from("change-row-settled.txt");
    let file = window.elements().into_iter().find(|el| el.path().contains(&row)).expect("new file in Changes");
    let position = file.bounds().center();
    window.pointer_move(position, None, cx);
    window.pointer_down(position, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(position, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);
  assert!(
    cx.update_window(handle, |_, window, _| {
      let line = gpui_kit::ElementId::from(("diff-code", 0usize));
      window.elements().iter().any(|el| el.path().contains(&line))
    })
    .unwrap(),
    "show the new file's diff"
  );
  eprintln!("DIFF open_ms={}", diff_started.elapsed().as_millis());
}
