//! An opt-in soak of conversations: opens, streams, cancels, switches, closes and idles many times over through the real
//! interface and a simulated assistant, and checks that nothing adds up.
//!
//! One test in its own binary, because it counts the whole process. Run it as `docs/memory-retention.md` describes:
//! `cargo test -p ws-ui --test soak -- --ignored --nocapture`. `WS_SOAK_CYCLES` sets the measured cycles (100 by default).

#![cfg(unix)]

use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext, LeakDetectorSnapshot, TestAppContext};
use stats_alloc::{StatsAlloc, INSTRUMENTED_SYSTEM};
use std::{
  alloc::System,
  collections::{BTreeMap, BTreeSet},
  fs,
  panic::{catch_unwind, AssertUnwindSafe},
  path::Path,
  process::Command,
  time::{Duration, Instant},
};
use ws_storage::Profile;
use ws_ui::ResourceCensus;

/// Counts the bytes of every live allocation of Rust code, which tells retained objects from memory the allocator only keeps.
#[global_allocator]
static ALLOCATOR: &StatsAlloc<System> = &INSTRUMENTED_SYSTEM;

/// Cycles run before anything is measured, so that caches and lazily made things exist already.
const WARMUP: usize = 10;

/// Measured cycles of a run that does not ask for more or fewer.
const CYCLES: usize = 100;

/// The samples of the control, which runs once before the load and once after it.
const CONTROL: usize = 20;

/// How long an idle assistant is kept in this test, in place of half an hour.
const IDLE: Duration = Duration::from_secs(2);

/// How far the open files may end above the controls: the system opens a few of its own at times it chooses.
const FILE_TOLERANCE: usize = 4;

/// How far the threads may end above the controls: the thread pools of the system grow and shrink.
const THREAD_TOLERANCE: usize = 8;

/// How much the live bytes may grow per cycle beyond the controls. The long conversation gains one turn a cycle, which is the
/// only growth that is meant to be there.
const LIVE_TOLERANCE: f64 = 32. * 1024.;

/// What the deliberately retained memory of the last checks holds.
const RETAINED: usize = 8 << 20;

/// What the process and its window hold at one moment.
#[derive(Clone, Copy, Debug)]
struct Sample {
  census: ResourceCensus,
  files: usize,
  threads: usize,
  children: usize,
  /// Bytes in live allocations of Rust code.
  live: usize,
  /// What the system counts for the process, which includes memory the allocator keeps after it was freed.
  resident_kb: u64,
}

/// The bytes that are allocated and not yet freed.
fn live_bytes() -> usize {
  let stats = ALLOCATOR.stats();
  stats.bytes_allocated.saturating_sub(stats.bytes_deallocated)
}

/// The output of a system program.
fn output(program: &str, arguments: &[&str]) -> String {
  let output = Command::new(program).args(arguments).output().unwrap_or_else(|error| panic!("{program}: {error}"));
  String::from_utf8_lossy(&output.stdout).into_owned()
}

/// The programs this process started and still holds, without the one that lists them. An ended one that was not waited for
/// counts too.
fn children() -> usize {
  let own = std::process::id().to_string();
  output("ps", &["-axo", "ppid=,comm="])
    .lines()
    .filter_map(|line| line.trim().split_once(' '))
    .filter(|(parent, command)| *parent == own && !command.trim().ends_with("ps"))
    .count()
}

/// The threads of this process.
fn threads() -> usize {
  let own = std::process::id().to_string();
  let listing = if cfg!(target_os = "macos") { output("ps", &["-M", "-p", &own]) } else { output("ps", &["-L", "-p", &own]) };
  listing.lines().count().saturating_sub(1)
}

/// The files this process holds open.
fn open_files() -> usize {
  fs::read_dir("/dev/fd").expect("list the open files").count()
}

/// Draws every window once, after the tasks that are ready have run.
fn draw(cx: &mut TestAppContext) {
  cx.run_until_parked();
  for handle in cx.windows() {
    cx.update_window(handle, |_, window, cx| drop(window.draw(cx))).expect("draw the window");
  }
  cx.run_until_parked();
}

/// The census of the window.
fn census(cx: &mut TestAppContext, handle: AnyWindowHandle) -> ResourceCensus {
  cx.update(|cx| ws_ui::resource_census(handle, cx)).expect("a workspace window")
}

/// Draws until `done`, for what the assistant and the threads do in their own time.
fn wait(cx: &mut TestAppContext, what: &str, mut done: impl FnMut(&mut TestAppContext) -> bool) {
  let deadline = Instant::now() + Duration::from_secs(30);
  loop {
    draw(cx);
    if done(cx) {
      return;
    }
    assert!(Instant::now() < deadline, "timed out waiting for {what}");
    std::thread::sleep(Duration::from_millis(5));
  }
}

/// Lets the timers of the test clock fire, long enough for every idle assistant to be ended and every short task to finish.
fn idle(cx: &mut TestAppContext) {
  for _ in 0..4 {
    cx.executor().advance_clock(IDLE);
    draw(cx);
  }
}

/// Waits for processes and reading threads to end, then reads what is held.
fn sample(cx: &mut TestAppContext, handle: AnyWindowHandle) -> Sample {
  idle(cx);
  let deadline = Instant::now() + Duration::from_secs(10);
  while children() > 0 && Instant::now() < deadline {
    std::thread::sleep(Duration::from_millis(20));
    draw(cx);
  }
  let census = census(cx, handle);
  let resident_kb = output("ps", &["-o", "rss=", "-p", &std::process::id().to_string()]).trim().parse().expect("the resident size");
  // Read after the programs above have been collected, so that their output is not counted.
  Sample { census, files: open_files(), threads: threads(), children: children(), live: live_bytes(), resident_kb }
}

/// The ids of the elements of the sessions list that stand for conversations.
fn cards(cx: &mut TestAppContext, handle: AnyWindowHandle) -> BTreeSet<String> {
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window
      .elements()
      .into_iter()
      .flat_map(|element| element.path().to_vec())
      .filter_map(|id| match id {
        gpui_kit::ElementId::Name(name) if name.starts_with("nav-session-chat-") => Some(name.to_string()),
        _ => None,
      })
      .collect()
  })
  .unwrap()
}

/// Clicks the card of a conversation with the given button.
fn press_card(cx: &mut TestAppContext, handle: AnyWindowHandle, card: &str, button: gpui_kit::MouseButton) {
  let id = gpui_kit::ElementId::from(gpui_kit::SharedString::from(card.to_string()));
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let point = window.elements().into_iter().find(|element| element.path().contains(&id)).expect("the card").bounds().center();
    window.pointer_move(point, None, cx);
    window.pointer_down(point, button, cx);
    window.pointer_up(point, button, cx);
  })
  .unwrap();
  draw(cx);
}

/// Deletes a conversation as a person does: its menu, whose last row deletes, and Enter to agree.
fn close(cx: &mut TestAppContext, handle: AnyWindowHandle, card: &str) {
  let before = census(cx, handle).conversations;
  press_card(cx, handle, card, gpui_kit::MouseButton::Right);
  dbg_names(cx, handle, "menu");
  for keys in ["up", "enter", "enter"] {
    dbg_names(cx, handle, keys);
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.dispatch_keystroke(gpui_kit::Keystroke::parse(keys).unwrap(), cx);
    })
    .unwrap();
    draw(cx);
  }
  assert_eq!(census(cx, handle).conversations, before - 1, "the conversation was deleted");
}

/// Writes a message into the box and presses Enter.
fn say(cx: &mut TestAppContext, handle: AnyWindowHandle, message: &str) {
  cx.simulate_input(handle, message);
  draw(cx);
  cx.simulate_keystrokes(handle, "enter");
  draw(cx);
}

/// Opens a new conversation with its first message and returns its card.
fn open(cx: &mut TestAppContext, handle: AnyWindowHandle, message: &str) -> String {
  let before = cards(cx, handle);
  cx.dispatch_action(handle, ws_ui::NewThread);
  draw(cx);
  say(cx, handle, message);
  let after = cards(cx, handle);
  after.difference(&before).next().expect("the new conversation has a card").clone()
}

/// Waits until no turn runs.
fn finish(cx: &mut TestAppContext, handle: AnyWindowHandle) {
  wait(cx, "the turn to end", |cx| census(cx, handle).working == 0);
}

/// How many messages the assistants were given.
fn received(project: &Path) -> usize {
  fs::read_to_string(project.join("received")).unwrap_or_default().lines().count()
}

/// Presses the button that stops the turn on screen.
fn cancel(cx: &mut TestAppContext, handle: AnyWindowHandle) {
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("chat-stop", cx);
  })
  .unwrap();
  draw(cx);
}

/// One round: a conversation is opened and streams, its turn is cancelled every other time, the long conversation is switched to
/// and takes a turn, and the new one is deleted.
fn cycle(cx: &mut TestAppContext, handle: AnyWindowHandle, project: &Path, long: &str, number: usize) {
  let cancelled = number.is_multiple_of(2);
  let messages = received(project);
  let short = open(cx, handle, if cancelled { "hold" } else { "stream" });
  if cancelled {
    wait(cx, "the message to arrive", |_| received(project) > messages);
    cancel(cx, handle);
  }
  finish(cx, handle);
  press_card(cx, handle, long, gpui_kit::MouseButton::Left);
  say(cx, handle, "stream");
  finish(cx, handle);
  close(cx, handle, &short);
}

/// The entities made since `snapshot` that are still held, counted by their type. The leak detector only reports them by failing,
/// so its report is read back.
fn new_entities(cx: &mut TestAppContext, snapshot: &LeakDetectorSnapshot) -> BTreeMap<String, usize> {
  let hook = std::panic::take_hook();
  std::panic::set_hook(Box::new(|_| {}));
  let report = cx.update(|cx| catch_unwind(AssertUnwindSafe(|| cx.assert_no_new_leaks(snapshot))));
  std::panic::set_hook(hook);
  let Err(report) = report else { return BTreeMap::new() };
  let report = report.downcast_ref::<String>().expect("the report of the leak detector");
  // A line stands for each handle; an entity with several handles counts once.
  let entities: BTreeSet<_> = report
    .lines()
    .filter_map(|line| line.strip_prefix("Leaked handle for entity ")?.split_once(" (EntityId("))
    .map(|(kind, rest)| (kind.to_string(), rest.split(')').next().unwrap_or_default().to_string()))
    .collect();
  let mut counts = BTreeMap::new();
  for (kind, _) in entities {
    *counts.entry(kind).or_insert(0) += 1;
  }
  counts
}

/// The growth of `value` per cycle over the samples, by least squares.
fn slope(samples: &[Sample], value: impl Fn(&Sample) -> f64) -> f64 {
  let count = samples.len() as f64;
  let middle = (count - 1.) / 2.;
  let mean = samples.iter().map(&value).sum::<f64>() / count;
  let (mut across, mut along) = (0., 0.);
  for (index, sample) in samples.iter().enumerate() {
    let distance = index as f64 - middle;
    across += distance * (value(sample) - mean);
    along += distance * distance;
  }
  across / along
}

/// Prints the trend of one run of samples, which is the baseline a later run is compared with.
fn report(phase: &str, samples: &[Sample]) {
  let (first, last) = (samples[0], samples[samples.len() - 1]);
  eprintln!(
    "SOAK {phase}: samples={} live {}→{} bytes ({:+.0}/cycle), rss {}→{} KB ({:+.1}/cycle), files {}→{}, threads {}→{}, children {}→{}",
    samples.len(),
    first.live,
    last.live,
    slope(samples, |sample| sample.live as f64),
    first.resident_kb,
    last.resident_kb,
    slope(samples, |sample| sample.resident_kb as f64),
    first.files,
    last.files,
    first.threads,
    last.threads,
    first.children,
    last.children,
  );
}

/// Samples with nothing opened or closed, which shows what the measuring itself adds.
fn control(cx: &mut TestAppContext, handle: AnyWindowHandle, phase: &str) -> Vec<Sample> {
  let samples: Vec<_> = (0..CONTROL).map(|_| sample(cx, handle)).collect();
  report(phase, &samples);
  samples
}

/// Conversations that are opened, cancelled and deleted over and over, beside one that goes on, leave nothing behind, and a
/// window whose conversations are all deleted holds no task and no process. The checks are shown to fail when something is kept
/// on purpose.
#[gpui_kit::test]
#[ignore = "opt-in soak: takes minutes"]
fn conversations_give_back_what_they_own(cx: &mut TestAppContext) {
  let cycles: usize = std::env::var("WS_SOAK_CYCLES").ok().and_then(|value| value.parse().ok()).unwrap_or(CYCLES);
  let data = tempfile::tempdir().expect("a data directory");
  std::env::set_var(ws_product::env_name("DATA_DIR"), data.path());
  // The user's shell and its startup files would make every start slower and different from one machine to the next.
  std::env::set_var("SHELL", "/bin/sh");
  let project = data.path().join("project");
  fs::create_dir(&project).unwrap();
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  let mut preferences = ws_storage::Preferences { welcome_shown: true, check_updates: false, ..Default::default() };
  preferences.agents.default_agent = "claude".into();
  let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_soak.sh");
  let claude = ws_storage::AgentProvider { command: program.display().to_string(), ..Default::default() };
  preferences.agents.providers.insert("claude".into(), claude);
  preferences.agents.providers.insert("codex".into(), ws_storage::AgentProvider { disabled: true, ..Default::default() });
  preferences.save(&data.path().join("preferences.json")).unwrap();
  let mut trust = ws_storage::Trust::default();
  trust.trust(&project.canonicalize().unwrap());
  trust.save(&data.path().join("trust.json")).unwrap();

  cx.executor().allow_parking();
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    cx.set_global(ws_ui::warm_sessions::IdleLimit(IDLE));
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw(cx);
  let handle = cx.windows()[0];
  let long = open(cx, handle, "stream");
  finish(cx, handle);

  for number in 0..WARMUP {
    cycle(cx, handle, &project, &long, number);
  }
  let before = control(cx, handle, "control before");
  let held = before[before.len() - 1].census;
  assert_eq!(
    (held.conversations, held.working, held.assistants, held.conversation_tasks, held.queued_bytes),
    (1, 0, 0, 0, 0),
    "only the long conversation is left, at rest: {held:?}"
  );
  let entities = cx.update(|cx| cx.leak_detector_snapshot());
  // Made room for up front, so that keeping the samples does not read as growth.
  let mut load = Vec::with_capacity(cycles + 1);
  load.push(sample(cx, handle));
  let mut early = None;
  for number in 0..cycles {
    cycle(cx, handle, &project, &long, number);
    load.push(sample(cx, handle));
    assert_eq!(load[number + 1].census, held, "after cycle {number}");
    assert_eq!(load[number + 1].children, 0, "a process outlived cycle {number}");
    // The second and the last cycle of the same kind are compared.
    if number == 1 {
      early = Some(new_entities(cx, &entities));
    }
    if number.is_multiple_of(10) {
      report(&format!("cycle {number}"), &load);
    }
  }
  report("load", &load);
  let late = new_entities(cx, &entities);
  let early = early.expect("at least two cycles");
  let grown: Vec<_> = late.iter().filter(|(kind, count)| **count > early.get(*kind).copied().unwrap_or_default()).collect();
  assert!(grown.is_empty(), "entities add up over the cycles: {grown:?}");
  let after = control(cx, handle, "control after");

  // Each window of the load is compared with the controls, so that a late start of growth is not averaged away.
  let quiet = slope(&before, |sample| sample.live as f64).max(slope(&after, |sample| sample.live as f64)).max(0.);
  for (at, window) in load.chunks(load.len().div_ceil(4)).enumerate().filter(|(_, window)| window.len() >= 10) {
    let growth = slope(window, |sample| sample.live as f64) - quiet;
    eprintln!("SOAK window {at}: live {growth:+.0} bytes/cycle beyond the controls");
    assert!(growth < LIVE_TOLERANCE, "live memory grows by {growth:.0} bytes a cycle in window {at}");
  }
  let last = load[load.len() - 1];
  let files = before.iter().chain(&after).map(|sample| sample.files).max().unwrap_or_default();
  let pool = before.iter().chain(&after).map(|sample| sample.threads).max().unwrap_or_default();
  assert!(last.files <= files + FILE_TOLERANCE, "open files grew from {files} to {}", last.files);
  assert!(last.threads <= pool + THREAD_TOLERANCE, "threads grew from {pool} to {}", last.threads);

  // Teardown: with the long conversation deleted too, nothing of any conversation is left.
  close(cx, handle, &long);
  let empty = sample(cx, handle);
  report("teardown", &[empty, sample(cx, handle)]);
  let held = empty.census;
  assert_eq!(
    (held.conversations, held.conversation_listeners, held.working, held.assistants, held.conversation_tasks, held.queued_bytes),
    (0, 0, 0, 0, 0, 0),
    "{held:?}"
  );
  assert_eq!(empty.children, 0, "a process outlived its conversation");
  for process in fs::read_to_string(project.join("pids.log")).expect("the assistants ran").lines() {
    assert!(output("ps", &["-o", "pid=", "-p", process]).trim().is_empty(), "assistant {process} still runs");
  }

  // The checks themselves: each must notice something that is kept on purpose.
  let snapshot = cx.update(|cx| cx.leak_detector_snapshot());
  let kept_entity = cx.update(|cx| cx.new(|_| ()));
  assert_eq!(new_entities(cx, &snapshot).values().sum::<usize>(), 1, "a retained entity handle must be counted");
  drop(kept_entity);
  let bytes = live_bytes();
  let kept_memory = std::hint::black_box(vec![1u8; RETAINED]);
  assert!(live_bytes() >= bytes + RETAINED / 2, "retained memory must show in the live bytes");
  drop(kept_memory);
  let files = open_files();
  let kept_file = fs::File::open(project.join("received")).unwrap();
  assert!(open_files() > files, "a retained file handle must show in the count");
  drop(kept_file);
  // A conversation that is left in the middle of its turn is exactly what the census and the process count must report.
  open(cx, handle, "hold");
  wait(cx, "the assistant of the kept conversation", |cx| census(cx, handle).assistants == 1);
  let kept = census(cx, handle);
  assert!(kept.conversations == 1 && kept.conversation_listeners == 2 && kept.working == 1, "a kept conversation must show: {kept:?}");
  assert!(kept.conversation_tasks > 0 && children() > 0, "its tasks and its process must show: {kept:?}");
}

fn dbg_names(cx: &mut TestAppContext, handle: AnyWindowHandle, at: &str) {
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let names: BTreeSet<String> = window.elements().into_iter().filter_map(|e| { let p = format!("{:?}", e.path()); (p.contains("menu") || p.contains("dialog") || p.contains("alert")).then(|| p.chars().rev().take(160).collect::<String>().chars().rev().collect()) }).collect();
    eprintln!("AT {at}: {names:#?}");
  }).unwrap();
}
