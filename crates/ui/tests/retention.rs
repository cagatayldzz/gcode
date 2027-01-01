//! Cycles projects and windows through the real interface and checks that closing them releases what they owned.
//!
//! One test in its own binary, because it counts the whole process: its entities, open files, threads, child processes and memory.
//! `WS_RETENTION_CYCLES` sets the measured cycles (6 by default; 50 for the trend of `docs/memory-retention.md`), and every run first
//! spends the same number of idle cycles as a control. `WS_RETENTION_HOST` names a built `ws-session-host`, so that shells are
//! hosted as in the installed app.

#![cfg(target_os = "macos")]

use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext, LeakDetectorSnapshot, TestAppContext};
use std::{
  collections::{BTreeMap, BTreeSet},
  fs,
  panic::{catch_unwind, AssertUnwindSafe},
  path::{Path, PathBuf},
  process::Command,
  time::{Duration, Instant},
};
use ws_storage::Profile;
use ws_ui::ResourceCensus;

/// Cycles run before anything is measured, so that caches and lazily made things exist already.
const WARMUP: usize = 3;

/// Measured cycles of a run that does not ask for more.
const CYCLES: usize = 6;

/// The fewest cycles whose heap trend is checked: a shorter run is still dominated by caches that fill lazily.
const TREND_CYCLES: usize = 20;

/// The size of the file every temporary project opens.
const LARGE_FILE: usize = 1 << 20;

/// The commits in the history of every temporary project.
const COMMITS: usize = 20;

/// How far the open files may end above the idle control: the system opens a few of its own at times it chooses.
const FILE_TOLERANCE: usize = 4;

/// How far the threads may end above the idle control: the thread pools of the system grow and shrink.
const THREAD_TOLERANCE: usize = 8;

/// How much the live heap may grow per cycle beyond the idle control, in bytes. A closed project that keeps its large file, its
/// highlighting or a terminal's scrollback costs well over this.
const HEAP_TOLERANCE: f64 = 256. * 1024.;

/// What the process holds at one moment.
#[derive(Clone, Copy, Debug)]
struct Process {
  files: usize,
  threads: usize,
  children: usize,
  /// Bytes in live allocations, as the system's `heap` tool counts them; zero where the tool may not look at the process.
  heap: u64,
  resident_kb: u64,
}

/// The output of a system program, which must be there on macOS.
fn output(program: &str, arguments: &[&str]) -> String {
  let output = Command::new(program).args(arguments).output().unwrap_or_else(|error| panic!("{program}: {error}"));
  String::from_utf8_lossy(&output.stdout).into_owned()
}

/// The programs this process started and still holds, without the ones that only measure it.
fn children() -> usize {
  let own = std::process::id().to_string();
  output("/bin/ps", &["-axo", "ppid=,comm="])
    .lines()
    .filter_map(|line| line.trim().split_once(' '))
    .filter(|(parent, command)| *parent == own && *command != "ps" && !command.ends_with("/ps"))
    .count()
}

/// The session host copied next to the test's own program, where the app looks for it; taken away when the test ends, so that
/// other tests keep their shells to themselves.
struct Hosting {
  program: PathBuf,
  host: ws_terminal::SessionHost,
}

impl Hosting {
  /// Sets the host up when the run names one.
  fn start(data: &Path) -> Option<Self> {
    let built = PathBuf::from(std::env::var_os("WS_RETENTION_HOST")?);
    let program = std::env::current_exe().unwrap().with_file_name("ws-session-host");
    fs::copy(&built, &program).expect("copy the session host");
    Some(Self { host: ws_terminal::SessionHost { folder: data.join("runtime"), program: program.clone() }, program })
  }

  /// The folders whose shells the host holds.
  fn owners(&self) -> Vec<PathBuf> {
    self.host.kept().expect("the host answers").into_iter().flatten().filter(|kept| !kept.ended).map(|kept| kept.owner).collect()
  }
}

impl Drop for Hosting {
  /// Removes the copy, and stops the host once it holds nothing.
  fn drop(&mut self) {
    self.host.shut_down_if_unused();
    let _ = fs::remove_file(&self.program);
  }
}

/// The files this process holds open.
fn open_files() -> usize {
  fs::read_dir("/dev/fd").expect("list the open files").count()
}

/// Everything counted from outside the interface. The live heap is read only when asked for, and is zero otherwise: the tool
/// that reads it is the slowest part of a sample.
fn process(with_heap: bool) -> Process {
  let own = std::process::id().to_string();
  let files = open_files();
  let threads = output("/bin/ps", &["-M", "-p", &own]).lines().count().saturating_sub(1);
  let resident_kb = output("/bin/ps", &["-o", "rss=", "-p", &own]).trim().parse().expect("the resident size");
  let children = children();
  let report = if with_heap { output("/usr/bin/heap", &[&own]) } else { String::new() };
  let heap =
    report.lines().find_map(|line| line.strip_prefix("All zones: ")?.split_once('(')?.1.split_once(" bytes")?.0.parse().ok()).unwrap_or_default();
  Process { files, threads, children, heap, resident_kb }
}

/// Draws every window once, after the tasks that are ready have run.
fn draw(cx: &mut TestAppContext) {
  cx.run_until_parked();
  for handle in cx.windows() {
    // The arena is cleared after every draw, as the app's own frames do. Its elements hold the window's views, so without this
    // a closed window, and the shells of its terminals, would stay alive until some later frame happened to clear it.
    cx.update_window(handle, |_, window, cx| window.draw(cx).clear(cx)).expect("draw the window");
  }
  cx.run_until_parked();
}

/// Lets timers of the test clock fire and threads that work in real time (shells, file watchers) finish.
fn settle(cx: &mut TestAppContext) {
  for _ in 0..20 {
    cx.executor().advance_clock(Duration::from_millis(500));
    draw(cx);
    std::thread::sleep(Duration::from_millis(10));
  }
}

/// Clicks the element with this id, after drawing it.
fn click(cx: &mut TestAppContext, handle: AnyWindowHandle, id: impl Into<gpui_kit::SharedString>) {
  let id = id.into();
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click(id, cx);
  })
  .unwrap();
  draw(cx);
}

/// Clicks the row of the Explorer for `file`; a row is found through its label, which carries the row's id in its path.
fn open_file(cx: &mut TestAppContext, handle: AnyWindowHandle, file: &Path) {
  let row = gpui_kit::ElementId::from(gpui_kit::SharedString::from(format!("entry-{}", file.display())));
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let point = window
      .elements()
      .into_iter()
      .find(|element| element.path().contains(&row))
      .unwrap_or_else(|| panic!("{} in the Explorer", file.display()))
      .bounds()
      .center();
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw(cx);
}

/// The census of a window.
fn census(cx: &mut TestAppContext, handle: AnyWindowHandle) -> ResourceCensus {
  cx.update(|cx| ws_ui::resource_census(handle, cx)).expect("a workspace window")
}

/// A repository with a history and a large file, in a new folder of `parent`.
fn make_project(parent: &Path, name: &str) -> PathBuf {
  let root = parent.join(name);
  let repository = git2::Repository::init(&root).expect("a repository");
  let signature = git2::Signature::now("Test", "test@example.com").unwrap();
  let line = "let value = \"a line of a large file that the editor has to hold and highlight\";\n";
  fs::write(root.join("large.rs"), line.repeat(LARGE_FILE / line.len())).unwrap();
  let mut parent_commit = None;
  for number in 0..COMMITS {
    fs::write(root.join("history.txt"), format!("change {number}\n")).unwrap();
    let mut index = repository.index().unwrap();
    // The large file never changes, so the index keeps it from the first commit; adding it again would hash it for every commit.
    if number == 0 {
      index.add_path(Path::new("large.rs")).unwrap();
    }
    index.add_path(Path::new("history.txt")).unwrap();
    index.write().unwrap();
    let tree = repository.find_tree(index.write_tree().unwrap()).unwrap();
    let parents: Vec<_> = parent_commit.iter().collect();
    let commit = repository.commit(Some("HEAD"), &signature, &signature, &format!("commit {number}"), &tree, &parents).unwrap();
    parent_commit = Some(repository.find_commit(commit).unwrap());
  }
  root
}

/// Records that the profiles trust these folders, so that their shells and tools start as they would for the user.
fn trust(data: &Path, projects: &[PathBuf]) {
  let mut trust = ws_storage::Trust::default();
  for project in projects {
    trust.trust(&project.canonicalize().expect("canonical project folder"));
  }
  trust.save(&data.join("trust.json")).expect("write trust");
}

/// Uses the window as a person does in a project: opens the large file, the history and three terminal panes.
fn work_in(cx: &mut TestAppContext, handle: AnyWindowHandle, project: &Path) {
  show_code(cx, handle, project);
  open_file(cx, handle, &project.join("large.rs"));
  assert!(census(cx, handle).editor_buffers > 0, "the large file has a buffer");
  // Commands reach the window through what has the keyboard, so it goes into the editor first, as it does with a real pointer.
  click(cx, handle, "active-panel");
  cx.dispatch_action(handle, ws_ui::NewTerminal);
  draw(cx);
  cx.dispatch_action(handle, ws_ui::SplitRight);
  draw(cx);
  cx.dispatch_action(handle, ws_ui::SplitDown);
  draw(cx);
  click(cx, handle, "git-view");
  cx.dispatch_action(handle, ws_ui::ShowCommitGraph);
  draw(cx);
  cx.simulate_keystrokes(handle, "escape");
  settle(cx);
}

/// Chooses a project in the title band's menu.
fn choose_project(cx: &mut TestAppContext, handle: AnyWindowHandle, project: &Path) {
  click(cx, handle, "title-projects-filter");
  cx.simulate_input(handle, project.file_name().unwrap().to_str().unwrap());
  draw(cx);
  click(cx, handle, format!("project-menu-{}", project.display()));
}

/// Puts the code view up, when the window stayed on the Git view of the project before.
fn show_code(cx: &mut TestAppContext, handle: AnyWindowHandle, project: &Path) {
  let row = gpui_kit::ElementId::from(gpui_kit::SharedString::from(format!("entry-{}", project.join("large.rs").display())));
  let listed = cx
    .update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.elements().into_iter().any(|element| element.path().contains(&row))
    })
    .unwrap();
  if !listed {
    click(cx, handle, "code-view");
  }
}

/// Takes a project out of the app, through its settings dialog and the question that follows.
fn remove_project(cx: &mut TestAppContext, handle: AnyWindowHandle, project: &Path) {
  click(cx, handle, "title-projects-filter");
  cx.simulate_input(handle, project.file_name().unwrap().to_str().unwrap());
  draw(cx);
  // The row's gear shows while the pointer is on the row.
  let row = gpui_kit::SharedString::from(format!("project-menu-{}", project.display()));
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let point = window.find(row.clone()).bounds().center();
    window.pointer_move(point, None, cx);
  })
  .unwrap();
  draw(cx);
  click(cx, handle, format!("project-menu-settings-{}", project.display()));
  // The dialog slides in; a click before it rests would miss.
  settle(cx);
  // The dialog is taller than the window; its last line, with *Remove*, is scrolled into view.
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.scroll("dialog", gpui_kit::ScrollDelta::Pixels(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(-2000.))), cx);
  })
  .unwrap();
  draw(cx);
  click(cx, handle, "project-remove");
  cx.simulate_keystrokes(handle, "enter");
  draw(cx);
  let listed = ws_storage::ProjectList::load(&Profile::default_profile().projects_path());
  assert!(!listed.projects.iter().any(|kept| kept.path == project), "the project was removed");
}

/// Opens a window of a second profile on `project`, works in it and closes it.
fn window_cycle(cx: &mut TestAppContext, profile: &Profile, project: &Path) {
  let mut projects = ws_storage::ProjectList::default();
  projects.add(project.to_path_buf());
  fs::create_dir_all(profile.dir()).unwrap();
  projects.save(&profile.projects_path()).unwrap();
  cx.update(|cx| ws_ui::open_window(profile.clone(), cx));
  draw(cx);
  let windows = cx.windows();
  assert_eq!(windows.len(), 2, "the second window opened");
  let handle = windows[1];
  work_in(cx, handle, project);
  assert_eq!(census(cx, handle).terminals, 3);
  cx.dispatch_action(handle, ws_ui::LogOutProfile);
  draw(cx);
  assert_eq!(cx.windows().len(), 1, "the second window closed");
}

/// Waits for the shells and threads of what was closed to end, then reads what the process holds. `resting` is the number of
/// programs that run while only the home terminal is open.
fn settled_process(cx: &mut TestAppContext, with_heap: bool, resting: usize) -> Process {
  settle(cx);
  let deadline = Instant::now() + Duration::from_secs(10);
  let mut last = (usize::MAX, usize::MAX);
  loop {
    let now = (open_files(), children());
    // A shell ends on its own thread and can leave the counts unchanged for a while on a busy machine, so steady counts alone
    // are not enough. A shell that never ends runs into the deadline and fails the check.
    if (now == last && now.1 <= resting) || Instant::now() > deadline {
      break;
    }
    last = now;
    std::thread::sleep(Duration::from_millis(200));
    draw(cx);
  }
  process(with_heap)
}

/// The entities made since `snapshot` that are still held, counted by their type. The leak detector only reports them by failing,
/// so its report is read back.
fn new_entities(cx: &mut TestAppContext, snapshot: &LeakDetectorSnapshot) -> BTreeMap<String, usize> {
  // The expected failure is not worth printing.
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

/// The types of which more new entities are held at `after` than at `before`.
fn grown(before: &BTreeMap<String, usize>, after: &BTreeMap<String, usize>) -> Vec<String> {
  after
    .iter()
    .filter(|(kind, count)| **count > before.get(*kind).copied().unwrap_or_default())
    .map(|(kind, count)| format!("{kind}: {} → {count}", before.get(kind).copied().unwrap_or_default()))
    .collect()
}

/// The growth of `value` per cycle over the samples, by least squares.
fn slope(samples: &[Process], value: impl Fn(&Process) -> f64) -> f64 {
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

/// Prints one phase's trend.
fn report(phase: &str, samples: &[Process]) {
  let (first, last) = (samples[0], samples[samples.len() - 1]);
  eprintln!(
    "RETENTION {phase}: cycles={} heap {}→{} bytes ({:+.0}/cycle), rss {}→{} KB ({:+.1}/cycle), files {}→{}, threads {}→{}, children {}→{}",
    samples.len() - 1,
    first.heap,
    last.heap,
    slope(samples, |sample| sample.heap as f64),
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

/// Closed projects and windows give back their entities, subscriptions, buffers, files, shells and memory, and the terminal of the
/// project that stays still runs commands. The checks are shown to fail when something is kept on purpose.
#[gpui_kit::test]
fn closing_projects_and_windows_releases_what_they_own(cx: &mut TestAppContext) {
  let cycles: usize = std::env::var("WS_RETENTION_CYCLES").ok().and_then(|value| value.parse().ok()).unwrap_or(CYCLES);
  let data = tempfile::tempdir().expect("a data directory");
  std::env::set_var(ws_product::env_name("DATA_DIR"), data.path());
  // Nothing may leave the machine or depend on it while resources are counted.
  let preferences = ws_storage::Preferences { welcome_shown: true, check_updates: false, check_usage: false, ..Default::default() };
  preferences.save(&data.path().join("preferences.json")).unwrap();
  let hosting = Hosting::start(data.path());

  let home = make_project(data.path(), "home");
  let total = WARMUP + cycles;
  let closed: Vec<_> = (0..total).map(|number| make_project(data.path(), &format!("project-{number:03}"))).collect();
  let windowed: Vec<_> = (0..total).map(|number| make_project(data.path(), &format!("window-{number:03}"))).collect();
  // Opened and not removed at the end, to show that the census notices what a project leaves.
  let unremoved = make_project(data.path(), "unremoved");
  trust(data.path(), &[&[home.clone(), unremoved.clone()][..], &closed, &windowed].concat());
  let mut projects = ws_storage::ProjectList::default();
  for project in [&home, &unremoved].into_iter().chain(&closed) {
    projects.add(project.clone());
  }
  projects.active = Some(home.clone());
  projects.save(&Profile::default_profile().projects_path()).unwrap();

  cx.executor().allow_parking();
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw(cx);
  let handle = cx.windows()[0];
  // The terminal that must outlive every cycle.
  cx.dispatch_action(handle, ws_ui::ToggleTerminal);
  settle(cx);
  let resting = children();

  let second = Profile { id: "second".into(), name: "Second".into() };
  // A profile reads its own settings for what it starts by itself. Without these, each of its windows would run the assistant
  // programs installed on this machine to ask for their usage, and wait for their answers.
  fs::create_dir_all(second.dir()).unwrap();
  preferences.save(&second.preferences_path()).unwrap();
  let cycle = |cx: &mut TestAppContext, number: usize| {
    choose_project(cx, handle, &closed[number]);
    work_in(cx, handle, &closed[number]);
    assert_eq!(census(cx, handle).terminals, 4, "three panes beside the home terminal");
    // Half the projects are removed while shown, half after the window moved on.
    if number.is_multiple_of(2) {
      choose_project(cx, handle, &home);
    }
    remove_project(cx, handle, &closed[number]);
    choose_project(cx, handle, &home);
    window_cycle(cx, &second, &windowed[number]);
  };

  for number in 0..WARMUP {
    cycle(cx, number);
  }

  // Only a long run checks the heap's trend, so only that one reads it.
  let with_heap = cycles >= TREND_CYCLES;

  // The control: the same settling, with nothing opened or closed.
  let mut idle = vec![settled_process(cx, with_heap, resting)];
  for _ in 0..cycles {
    settle(cx);
    idle.push(settled_process(cx, with_heap, resting));
  }
  report("idle control", &idle);

  let held = census(cx, handle);
  let entities = cx.update(|cx| cx.leak_detector_snapshot());
  let mut load = vec![settled_process(cx, with_heap, resting)];
  let mut held_entities = Vec::new();
  for number in WARMUP..total {
    cycle(cx, number);
    load.push(settled_process(cx, with_heap, resting));
    assert_eq!(census(cx, handle), held, "after cycle {number}");
    if let Some(hosting) = &hosting {
      assert_eq!(hosting.owners(), std::slice::from_ref(&home), "the host holds only the home shell after cycle {number}");
    }
    held_entities.push(new_entities(cx, &entities));
    eprintln!("RETENTION cycle {number}: {} new entities held", held_entities[held_entities.len() - 1].values().sum::<usize>());
  }
  report("open and close", &load);

  // What the window draws now is newer than the snapshot and stays. It must not add up from one cycle to the next; two cycles
  // of each kind (the project removed while shown, and after leaving it) are compared.
  let (early, late) = (&held_entities[1], &held_entities[held_entities.len() - 1]);
  assert!(grown(early, late).is_empty(), "entities add up over the cycles: {:?}", grown(early, late));
  let (before, after) = (load[0], load[load.len() - 1]);
  let quiet = idle[idle.len() - 1];
  assert!(after.children <= before.children, "shells outlived their project: {before:?} then {after:?}");
  assert!(after.files <= quiet.files.max(before.files) + FILE_TOLERANCE, "open files grew: {quiet:?} then {after:?}");
  assert!(after.threads <= quiet.threads.max(before.threads) + THREAD_TOLERANCE, "threads grew: {quiet:?} then {after:?}");
  let growth = slope(&load, |sample| sample.heap as f64) - slope(&idle, |sample| sample.heap as f64).max(0.);
  if with_heap {
    assert!(load.iter().all(|sample| sample.heap > 0), "the heap tool could not read the process");
    assert!(growth < HEAP_TOLERANCE, "the heap grows by {growth:.0} bytes a cycle");
  }

  // The terminal that stayed still runs what is typed into it.
  cx.dispatch_action(handle, ws_ui::ToggleTerminal);
  settle(cx);
  cx.dispatch_action(handle, ws_ui::ToggleTerminal);
  draw(cx);
  cx.simulate_input(handle, "printf alive > alive.txt");
  cx.simulate_keystrokes(handle, "enter");
  let deadline = Instant::now() + Duration::from_secs(10);
  while !home.join("alive.txt").exists() && Instant::now() < deadline {
    std::thread::sleep(Duration::from_millis(20));
    draw(cx);
  }
  assert_eq!(fs::read_to_string(home.join("alive.txt")).ok().as_deref(), Some("alive"), "the home terminal is usable");

  // The checks themselves: each must notice something that is kept on purpose.
  let snapshot = cx.update(|cx| cx.leak_detector_snapshot());
  let kept_entity = cx.update(|cx| cx.new(|_| ()));
  assert_eq!(new_entities(cx, &snapshot).values().sum::<usize>(), 1, "a retained entity handle must be counted");
  drop(kept_entity);
  let files = open_files();
  let kept_file = fs::File::open(home.join("large.rs")).unwrap();
  assert!(open_files() > files, "a retained file handle must show in the count");
  drop(kept_file);
  // A project that is opened and not removed is exactly what the census comparison must report.
  choose_project(cx, handle, &unremoved);
  work_in(cx, handle, &unremoved);
  choose_project(cx, handle, &home);
  let kept = census(cx, handle);
  assert!(kept.terminals > held.terminals && kept.editor_buffers > held.editor_buffers, "a project kept open must show: {kept:?}");
}
