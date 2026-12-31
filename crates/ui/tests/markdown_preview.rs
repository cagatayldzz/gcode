//! Draws the real window with a Markdown preview open on a document near the size limit, and checks what the preview keeps and
//! shows. In a binary of its own, since the allocation counter of the measurement is of the whole process.

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
  point, px, AnyWindowHandle, AppContext, Bounds, ElementId, Keystroke, MouseButton, Pixels, PlatformInput, Point, ScrollDelta, ScrollEvent,
  SharedString, TestAppContext,
};
use stats_alloc::{Region, StatsAlloc, INSTRUMENTED_SYSTEM};
use std::{
  alloc::System,
  fs,
  sync::{Mutex, MutexGuard},
  time::{Duration, Instant},
};
use ws_storage::Profile;
use ws_ui::markdown_safety::PREVIEW_LIMIT;

/// Counts every allocation of this test binary.
#[global_allocator]
static ALLOCATOR: &StatsAlloc<System> = &INSTRUMENTED_SYSTEM;

/// A window whose editor shows one Markdown file.
struct Opened {
  handle: AnyWindowHandle,
  _data: tempfile::TempDir,
  _turn: MutexGuard<'static, ()>,
}

/// A document of exactly `length` bytes of short paragraphs that starts with a web link.
fn document(length: usize) -> String {
  let mut text = String::from("https://example.com/first\n\n");
  let paragraph = "A sentence with `code`, **bold** words and a [link](https://a.b).\n\n";
  while text.len() + paragraph.len() <= length {
    text.push_str(paragraph);
  }
  let rest = length - text.len();
  text.push_str(&"x".repeat(rest));
  text
}

/// Lets background work finish and draws every window once.
fn draw(cx: &mut TestAppContext) {
  cx.run_until_parked();
  for handle in cx.windows() {
    cx.update_window(handle, |_, window, cx| drop(window.draw(cx))).expect("draw the window");
  }
  cx.run_until_parked();
}

/// Presses the left button at `at`.
fn click_at(cx: &mut TestAppContext, handle: AnyWindowHandle, at: Point<Pixels>) {
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.pointer_move(at, None, cx);
    window.pointer_down(at, MouseButton::Left, cx);
    window.pointer_up(at, MouseButton::Left, cx);
  })
  .unwrap();
  draw(cx);
}

/// Where the source editor was drawn. It takes half the width while a preview is beside it.
fn source_bounds(cx: &mut TestAppContext, handle: AnyWindowHandle) -> Bounds<Pixels> {
  let id = ElementId::from("input-state");
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.elements().into_iter().find(|element| element.path().last() == Some(&id)).expect("the source editor").bounds()
  })
  .unwrap()
}

/// Opens a window on a project that holds `text` as a Markdown file, and opens that file from the Explorer.
fn open(cx: &mut TestAppContext, text: &str) -> Opened {
  static TURN: Mutex<()> = Mutex::new(());
  let turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
  let data = tempfile::tempdir().expect("a data directory");
  std::env::set_var(ws_product::env_name("DATA_DIR"), data.path());
  ws_storage::Preferences { welcome_shown: true, ..Default::default() }.save(&data.path().join("preferences.json")).unwrap();
  let project = data.path().join("project");
  fs::create_dir(&project).unwrap();
  let path = project.join("notes.md");
  fs::write(&path, text).unwrap();
  let mut projects = ws_storage::ProjectList::default();
  projects.add(project);
  projects.save(&data.path().join("projects.json")).unwrap();
  // A window with a project starts a shell, whose thread wakes the executor from outside the test.
  cx.executor().allow_parking();
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw(cx);
  let handle = cx.windows()[0];
  let row = ElementId::from(SharedString::from(format!("entry-{}", path.display())));
  let at = cx
    .update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.elements().into_iter().find(|element| element.path().contains(&row)).expect("the file in the Explorer").bounds().center()
    })
    .unwrap();
  click_at(cx, handle, at);
  Opened { handle, _data: data, _turn: turn }
}

impl Opened {
  /// Turns the preview on or off with its button.
  fn toggle(&self, cx: &mut TestAppContext) {
    cx.update_window(self.handle, |_, window, cx| {
      window.render_frame(cx);
      window.click("toggle-markdown-preview", cx);
    })
    .unwrap();
    draw(cx);
  }

  /// A point of the formatted text, which starts right of the source, past the border and padding of its column.
  fn in_preview(&self, cx: &mut TestAppContext, right: f32, down: f32) -> Point<Pixels> {
    let source = source_bounds(cx, self.handle);
    point(source.origin.x + source.size.width + px(13. + right), source.origin.y + px(12. + down))
  }

  /// The bytes the editor keeps for the preview.
  fn kept(&self, cx: &mut TestAppContext) -> usize {
    cx.update(|cx| ws_ui::resource_census(self.handle, cx)).expect("a workspace window").markdown_preview_bytes
  }

  /// Puts the cursor in the source, at the start of the document.
  fn focus_source(&self, cx: &mut TestAppContext) {
    let source = source_bounds(cx, self.handle);
    click_at(cx, self.handle, source.center());
    cx.simulate_keystrokes(self.handle, "cmd-up ctrl-home");
    draw(cx);
  }

  /// Clicks the first line of the preview and returns the address that asked to be opened.
  fn follow_first_link(&self, cx: &mut TestAppContext) -> Option<String> {
    let at = self.in_preview(cx, 20., 10.);
    click_at(cx, self.handle, at);
    cx.opened_url()
  }

  /// Draws one frame in which nothing changed, and returns the bytes it allocated and how long it took.
  fn redraw(&self, cx: &mut TestAppContext) -> (usize, Duration) {
    cx.update_window(self.handle, |_, window, cx| {
      window.refresh();
      let region = Region::new(ALLOCATOR);
      let started = Instant::now();
      drop(window.draw(cx));
      (region.change().bytes_allocated, started.elapsed())
    })
    .unwrap()
  }

  /// Scrolls the preview down and draws the frame, returning what [`Self::redraw`] returns.
  fn scroll(&self, cx: &mut TestAppContext) -> (usize, Duration) {
    let position = self.in_preview(cx, 100., 100.);
    cx.update_window(self.handle, |_, window, cx| {
      let delta = ScrollDelta::Pixels(point(px(0.), px(-200.)));
      window.dispatch_event(PlatformInput::Scroll(ScrollEvent { position, delta, ..Default::default() }), cx);
      let region = Region::new(ALLOCATOR);
      let started = Instant::now();
      drop(window.draw(cx));
      (region.change().bytes_allocated, started.elapsed())
    })
    .unwrap()
  }
}

/// The copy is made when the preview opens and on an edit, and is gone once the preview is closed or the document passes the
/// limit. Scrolling and a theme change leave it and the links working. That an unchanged buffer is not copied again is checked in
/// `preview_text.rs`.
#[gpui_kit::test]
fn the_preview_follows_edits_and_releases_its_copy(cx: &mut TestAppContext) {
  let length = PREVIEW_LIMIT - 100;
  let opened = open(cx, &document(length));
  assert_eq!(opened.kept(cx), 0);
  opened.toggle(cx);
  assert_eq!(opened.kept(cx), length);
  assert_eq!(opened.follow_first_link(cx).as_deref(), Some("https://example.com/first"));

  opened.scroll(cx);
  cx.update_window(opened.handle, |_, window, cx| Theme::change(ThemeMode::Light, Some(window), cx)).unwrap();
  draw(cx);
  assert_eq!(opened.kept(cx), length);

  // Closing releases the copy while the file stays in front, and reopening makes it again.
  let beside = source_bounds(cx, opened.handle).size.width;
  opened.toggle(cx);
  assert!(source_bounds(cx, opened.handle).size.width > beside, "the source has the whole width again");
  assert_eq!(opened.kept(cx), 0);
  opened.toggle(cx);
  assert_eq!(opened.kept(cx), length);

  // An edit is what the preview shows next: its first line is now the typed address.
  opened.focus_source(cx);
  cx.simulate_input(opened.handle, "https://example.com/second\n\n");
  draw(cx);
  let typed = "https://example.com/second\n\n".len();
  assert_eq!(opened.kept(cx), length + typed);
  assert_eq!(opened.follow_first_link(cx).as_deref(), Some("https://example.com/second"));

  // Past the limit nothing is formatted, and nothing is kept.
  opened.focus_source(cx);
  cx.simulate_input(opened.handle, &"y".repeat(100));
  draw(cx);
  assert_eq!(opened.kept(cx), 0);
}

/// Prints what frames cost for a small document and near the size limit, with and without the preview. Run with
/// `--ignored --nocapture`.
#[gpui_kit::test]
#[ignore = "a measurement, not a check"]
fn measure_frames_near_the_limit(cx: &mut TestAppContext) {
  let length = std::env::var("PREVIEW_MEASURE_BYTES").ok().and_then(|bytes| bytes.parse().ok()).unwrap_or(PREVIEW_LIMIT - 1000);
  let opened = open(cx, &document(length));
  println!("document of {length} bytes");
  let report = |name: &str, frames: Vec<(usize, Duration)>| {
    let count = frames.len();
    let bytes = frames.iter().map(|frame| frame.0).sum::<usize>() / count;
    let mut times: Vec<Duration> = frames.into_iter().map(|frame| frame.1).collect();
    times.sort();
    println!("{name}: median {:?}, worst {:?}, {bytes} bytes allocated", times[count / 2], times[count - 1]);
  };
  opened.redraw(cx);
  report("redraw, preview closed", (0..50).map(|_| opened.redraw(cx)).collect());
  let started = Instant::now();
  opened.toggle(cx);
  println!("opening the preview, parse and frames included: {:?}", started.elapsed());
  opened.redraw(cx);
  report("redraw, preview open", (0..50).map(|_| opened.redraw(cx)).collect());
  report("scroll, preview open", (0..50).map(|_| opened.scroll(cx)).collect());
  // The button leaves the cursor in the source, so the same typing is timed without and with the preview.
  opened.focus_source(cx);
  // One keystroke: what the interface thread spends until its frame is drawn, then everything including the background parse.
  let type_twenty = |cx: &mut TestAppContext, name: &str| {
    let (mut frames, mut whole) = (Vec::new(), Vec::new());
    for _ in 0..20 {
      let region = Region::new(ALLOCATOR);
      let started = Instant::now();
      let frame = cx
        .update_window(opened.handle, |_, window, cx| {
          let region = Region::new(ALLOCATOR);
          let started = Instant::now();
          window.dispatch_keystroke(Keystroke::parse("z").unwrap().with_simulated_ime(), cx);
          drop(window.draw(cx));
          (region.change().bytes_allocated, started.elapsed())
        })
        .unwrap();
      draw(cx);
      frames.push(frame);
      whole.push((region.change().bytes_allocated, started.elapsed()));
    }
    report(&format!("keystroke frame, preview {name}"), frames);
    report(&format!("keystroke until parsed, preview {name}"), whole);
  };
  opened.toggle(cx);
  type_twenty(cx, "closed");
  opened.toggle(cx);
  type_twenty(cx, "open");
  assert_eq!(opened.kept(cx), length + 40, "every keystroke reached the buffer");
}
