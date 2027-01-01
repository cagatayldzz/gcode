//! The headless baseline: what one workload costs while idle and while a reply streams into it.
//!
//! One process measures one workload, so that its memory and counters belong to it alone. `scripts/dev/measure-baseline.sh` runs
//! every workload several times, in a debug and in a release build, and summarizes the rows; see `docs/performance-baseline.md`.
//! `BASELINE_TURNS` is the length of the saved conversation of each window, `BASELINE_WINDOWS` how many windows are open, and
//! `BASELINE_IDLE_SECONDS` how long the idle part lasts.

#![cfg(unix)]

use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext, TestAppContext};
use rustix::time::{clock_gettime, ClockId};
use std::{
  fs,
  path::Path,
  time::{Duration, Instant},
};
use ws_process::{Invocation, Output};
use ws_storage::Profile;

/// The step the test clock and the real one move in while streaming: a frame of a 60 Hz screen.
const FRAME: Duration = Duration::from_millis(16);

/// The step of the idle part, shorter than every timer of the window.
const IDLE_STEP: Duration = Duration::from_millis(100);

/// The time the window is left alone before anything is measured, so that start-up work has ended.
const WARMUP: Duration = Duration::from_secs(8);

/// The longest a reply may take before the run gives up.
const TURN_LIMIT: Duration = Duration::from_secs(120);

/// A whole number from the environment, or `fallback`.
fn setting(name: &str, fallback: usize) -> usize {
  std::env::var(name).ok().and_then(|value| value.parse().ok()).unwrap_or(fallback)
}

/// Prints one figure. The script picks these lines out of the test's output.
fn report(metric: &str, value: impl std::fmt::Display, unit: &str) {
  println!("BASELINE,{metric},{value},{unit}");
}

/// Prints that a figure cannot be taken here, which is not the same as zero.
fn unavailable(metric: &str, unit: &str) {
  report(metric, "unavailable", unit);
}

/// Draws every window after whatever is pending has run.
fn draw(cx: &mut TestAppContext) {
  cx.run_until_parked();
  for handle in cx.windows() {
    cx.update_window(handle, |_, window, cx| drop(window.draw(cx))).expect("draw the window");
  }
  cx.run_until_parked();
}

/// Lets `time` pass on the test clock and on the real one together, in steps of `step`.
fn pass(cx: &mut TestAppContext, time: Duration, step: Duration) {
  let started = Instant::now();
  while started.elapsed() < time {
    std::thread::sleep(step);
    cx.executor().advance_clock(step);
    cx.run_until_parked();
  }
}

/// The processor time this process has used, on all of its threads.
fn processor_time() -> Duration {
  let time = clock_gettime(ClockId::ProcessCPUTime);
  Duration::new(time.tv_sec.unsigned_abs(), u32::try_from(time.tv_nsec).unwrap_or(0))
}

/// The resident memory of this process and, apart from it, of everything it started. `None` where `ps` cannot be read. The `ps`
/// that is asked is itself a child and is left out.
fn memory() -> Option<(u64, u64)> {
  let invocation = Invocation::new("ps").args(["-axo", "pid=,ppid=,rss=,comm="]).timeout(Duration::from_secs(10)).label("Measure memory use");
  let Output { stdout, .. } = ws_process::run(&invocation.routine(), None).ok()?;
  let table: String = stdout.lines().filter(|line| !line.trim_end().ends_with("ps")).map(|line| format!("{line}\n")).collect();
  let own = std::process::id();
  let parent = table.lines().find_map(|line| {
    let mut words = line.split_whitespace();
    (words.next()?.parse::<u32>().ok()? == own).then(|| words.nth(1)?.parse::<u64>().ok())?
  })?
    * 1024;
  let tree = ws_process::tree_sizes(&table, &[own]).first().copied()?;
  Some((parent, tree.saturating_sub(parent)))
}

/// Reports the memory at one moment of the run.
fn report_memory(moment: &str) {
  match memory() {
    Some((parent, children)) => {
      report(&format!("{moment}_parent_rss"), parent / 1024, "KiB");
      report(&format!("{moment}_children_rss"), children / 1024, "KiB");
    }
    None => {
      unavailable(&format!("{moment}_parent_rss"), "KiB");
      unavailable(&format!("{moment}_children_rss"), "KiB");
    }
  }
}

/// A finished conversation of `turns` turns in `project`: a question, a tool call and a reply each.
fn conversation(id: &str, project: &Path, turns: usize) -> String {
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
  serde_json::json!({ "id": id, "project": project, "folder": project, "title": "Baseline", "assistant": "claude", "status": "done", "items": items })
    .to_string()
}

/// Writes the data of `windows` profiles, each with a project of its own and a saved conversation in it.
fn prepare(data: &Path, windows: usize, turns: usize) -> Vec<Profile> {
  let mut list = ws_storage::ProfileList::default();
  for number in 1..windows {
    list.add(&format!("Window {number}")).expect("a profile");
  }
  list.save(&data.join("profiles.json")).unwrap();
  fs::create_dir_all(data.join("conversations")).unwrap();
  let assistant = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_replay.sh");
  for (number, profile) in list.profiles.iter().enumerate() {
    let project = data.join(format!("project-{number}"));
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(profile.dir()).unwrap();
    let mut projects = ws_storage::ProjectList::default();
    projects.add(project.clone());
    projects.save(&profile.projects_path()).unwrap();
    // No update probes, which would reach the network.
    let mut preferences = ws_storage::Preferences { welcome_shown: true, check_updates: false, check_usage: false, ..Default::default() };
    preferences.agents.default_agent = "claude".into();
    let claude = ws_storage::AgentProvider { command: assistant.display().to_string(), ..Default::default() };
    preferences.agents.providers.insert("claude".into(), claude);
    preferences.agents.providers.insert("codex".into(), ws_storage::AgentProvider { disabled: true, ..Default::default() });
    preferences.save(&profile.preferences_path()).unwrap();
    let mut trust = ws_storage::Trust::default();
    trust.trust(&project.canonicalize().unwrap());
    trust.save(&profile.trust_path()).unwrap();
    let id = (number + 1).to_string();
    fs::write(data.join(format!("conversations/{id}.json")), conversation(&id, &project, turns)).unwrap();
  }
  list.profiles
}

/// Opens the saved conversation of a window from its thread column.
fn open_saved(cx: &mut TestAppContext, handle: AnyWindowHandle) {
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
}

/// Whether an element whose path holds `id` is drawn.
fn shows(cx: &mut TestAppContext, handle: AnyWindowHandle, id: &str) -> bool {
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.elements().iter().any(|element| format!("{:?}", element.path()).contains(id))
  })
  .unwrap()
}

/// The value below which `percent` of the sorted times lie, in milliseconds.
fn percentile(sorted: &[Duration], percent: usize) -> f64 {
  sorted[(sorted.len() * percent).div_ceil(100).saturating_sub(1)].as_secs_f64() * 1_000.
}

/// Measures the workload the environment names and prints one line for each figure.
#[gpui_kit::test]
#[ignore = "a measurement, not a check; run scripts/dev/measure-baseline.sh"]
fn measure_baseline(cx: &mut TestAppContext) {
  let turns = setting("BASELINE_TURNS", 10);
  let windows = setting("BASELINE_WINDOWS", 1).max(1);
  let idle = Duration::from_secs(setting("BASELINE_IDLE_SECONDS", 20).max(1) as u64);
  let data = tempfile::tempdir().unwrap();
  std::env::set_var(ws_product::env_name("DATA_DIR"), data.path());
  let profiles = prepare(data.path(), windows, turns);
  // The shells of the windows and the stand-in assistant run as programs of their own, outside the test's scheduler.
  cx.executor().allow_parking();

  // Opening: the windows, then the saved conversation of each.
  let rows_at_start = ws_conversation::rows_read();
  let opening = Instant::now();
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    for profile in &profiles {
      ws_ui::open_window(profile.clone(), cx);
    }
  });
  draw(cx);
  let handles = cx.windows();
  assert_eq!(handles.len(), windows, "every window opened");
  for handle in &handles {
    open_saved(cx, *handle);
    assert!(shows(cx, *handle, "chat-reply-"), "the saved conversation is on screen");
  }
  report("open_history", opening.elapsed().as_secs_f64() * 1_000., "ms");
  report("open_rows_read", ws_conversation::rows_read() - rows_at_start, "rows");

  pass(cx, WARMUP, IDLE_STEP);
  draw(cx);
  report_memory("idle");

  // Idle: nothing is typed and nothing streams. The harness's own waking every step is part of the figure.
  let rows = ws_conversation::rows_read();
  let (began, used) = (Instant::now(), processor_time());
  pass(cx, idle, IDLE_STEP);
  report("idle_cpu", (processor_time() - used).as_secs_f64() / began.elapsed().as_secs_f64() * 100., "percent of one core");
  report("idle_rows_read", ws_conversation::rows_read() - rows, "rows");
  // A headless run has no run loop of its own to wake: the harness drives the timers.
  unavailable("idle_wakeups", "per second");
  unavailable("idle_children_cpu", "percent of one core");

  // Streaming: every window gets a message, and every window is drawn once a frame until all replies have ended.
  let rows = ws_conversation::rows_read();
  let mut sent = Vec::new();
  for handle in &handles {
    cx.update_window(*handle, |_, window, cx| {
      window.render_frame(cx);
      window.click("message-box", cx);
    })
    .unwrap();
    draw(cx);
    cx.simulate_input(*handle, "go on");
    draw(cx);
    sent.push(Instant::now());
    cx.simulate_keystrokes(*handle, "enter");
  }
  let used = processor_time();
  let began = Instant::now();
  let mut first_text: Vec<Option<Duration>> = vec![None; windows];
  let mut ended = vec![false; windows];
  let mut frames = Vec::new();
  while !ended.iter().all(|ended| *ended) {
    assert!(began.elapsed() < TURN_LIMIT, "the replies did not end");
    let step = Instant::now();
    cx.executor().advance_clock(FRAME);
    cx.run_until_parked();
    for (at, handle) in handles.iter().enumerate() {
      if ended[at] {
        continue;
      }
      let time = cx
        .update_window(*handle, |_, window, cx| {
          window.refresh();
          let start = Instant::now();
          drop(window.draw(cx));
          start.elapsed()
        })
        .unwrap();
      if first_text[at].is_none() {
        // Looked for only until it is there, as the lookup draws the window once more.
        if shows(cx, *handle, "chat-writing-") {
          first_text[at] = Some(sent[at].elapsed());
        }
      } else {
        frames.push(time);
        ended[at] = !shows(cx, *handle, "chat-stop");
      }
    }
    std::thread::sleep(FRAME.saturating_sub(step.elapsed()));
  }
  let streamed = began.elapsed();
  report("stream_cpu", (processor_time() - used).as_secs_f64() / streamed.as_secs_f64() * 100., "percent of one core");
  report("stream_duration", streamed.as_secs_f64() * 1_000., "ms");
  let slowest_first = first_text.iter().flatten().max().expect("a reply was seen");
  report("first_visible_text", slowest_first.as_secs_f64() * 1_000., "ms");
  frames.sort();
  assert!(!frames.is_empty(), "frames were timed");
  report("frame_count", frames.len(), "frames");
  report("frame_p50", percentile(&frames, 50), "ms");
  report("frame_p95", percentile(&frames, 95), "ms");
  report("frame_p99", percentile(&frames, 99), "ms");
  let (events, bytes) = ws_conversation::peak_queue_depth();
  report("queue_peak_events", events, "events");
  report("queue_peak_bytes", bytes, "bytes");
  report("stream_rows_read", ws_conversation::rows_read() - rows, "rows");
  report_memory("after_stream");
  // Nothing is presented without a display.
  unavailable("presented_frame_latency", "ms");
}
