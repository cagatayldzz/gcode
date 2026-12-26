//! Drives the window of a frame profile and writes what was measured; see `crate::frame_profile`.

use super::*;
use crate::frame_profile::{Layout, Plan};
use anyhow::{bail, ensure, Context as _, Result};
use futures::StreamExt as _;
use gpui_kit::profiler::{set_trace_enabled, FrameEvent, FrameTiming, FrameTimingCollector, PresentTiming};
use gpui_kit::InputEvent as _;
use rustix::time::{clock_gettime, ClockId};
use std::{
  fmt::Write as _,
  time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// How often a keystroke or a scroll step is made while input is part of the load.
const TICK: Duration = Duration::from_millis(25);
/// How long typing and scrolling take turns.
const PHASE: Duration = Duration::from_secs(2);
/// The letter that is typed; the file that is typed into has no other one. A space follows every fifth, so that the text wraps as words do.
const KEY: char = 'j';
/// How long any step of the profile may take before the run is given up.
const LIMIT: Duration = Duration::from_secs(120);

/// One input that was made: when it was sent to the main thread, and when the main thread got to it.
struct Sent {
  kind: &'static str,
  sent: Instant,
  dispatched: Instant,
}

/// Lets `time` pass without holding the main thread.
async fn pause(time: Duration, cx: &mut AsyncApp) {
  cx.background_executor().timer(time).await;
}

/// The time the main thread has spent running, whatever it ran.
fn main_thread_time() -> Duration {
  let time = clock_gettime(ClockId::ThreadCPUTime);
  Duration::new(time.tv_sec.unsigned_abs(), time.tv_nsec as u32)
}

/// Runs `change` on the window and its workspace.
fn with_window<R>(handle: AnyWindowHandle, cx: &mut AsyncApp, change: impl FnOnce(Entity<Workspace>, &mut Window, &mut App) -> R) -> Result<R> {
  handle.update(cx, |root, window, cx| {
    let root = root.downcast::<gpui_kit::base::Root>().ok().context("the window has no root")?;
    let view = root.read(cx).view().clone();
    let workspace = view.downcast::<Workspace>().ok().context("the window has no workspace")?;
    Ok(change(workspace, window, cx))
  })?
}

/// Waits until `ready` holds for the window.
async fn wait_for(
  handle: AnyWindowHandle,
  cx: &mut AsyncApp,
  what: &str,
  mut ready: impl FnMut(Entity<Workspace>, &mut Window, &mut App) -> bool,
) -> Result<()> {
  let started = Instant::now();
  while !with_window(handle, cx, &mut ready)? {
    ensure!(started.elapsed() < LIMIT, "timed out waiting for {what}");
    pause(Duration::from_millis(50), cx).await;
  }
  Ok(())
}

/// The terminals of the profile's project.
fn shells(workspace: &Workspace, project: &Path) -> Vec<Entity<Terminal>> {
  workspace.terminal_tabs.get(project).map(|tabs| tabs.panes().into_iter().cloned().collect()).unwrap_or_default()
}

/// Sets the window up for `plan`, records it under its load, checks that nothing was lost and writes the traces.
pub(crate) async fn drive(plan: Plan, project: PathBuf, cx: &mut AsyncApp) -> Result<()> {
  let opening = Instant::now();
  let handle = loop {
    if let Some(handle) = cx.update(|cx| cx.windows().first().copied()) {
      break handle;
    }
    ensure!(opening.elapsed() < LIMIT, "the window did not open");
    pause(Duration::from_millis(50), cx).await;
  };
  pause(Duration::from_secs(2), cx).await;

  // A conversation with a long history, started as the user starts one. A streaming assistant then waits for `go`.
  let message = if plan.load.assistant { "stream" } else { "quiet" };
  handle.update(cx, |_, window, cx| window.dispatch_action(Box::new(crate::NewThread), cx))?;
  pause(Duration::from_secs(1), cx).await;
  handle.update(cx, |_, window, cx| {
    for character in message.chars() {
      window.dispatch_keystroke(Keystroke { key: character.into(), ..Default::default() }, cx);
    }
  })?;
  pause(Duration::from_millis(500), cx).await;
  handle.update(cx, |_, window, cx| {
    window.dispatch_keystroke(Keystroke { key: "enter".into(), ..Default::default() }, cx);
  })?;
  let streaming = plan.load.assistant;
  wait_for(handle, cx, "the conversation's history", move |workspace, _, cx| {
    workspace.read(cx).shown_chat.as_ref().is_some_and(|chat| {
      let conversation = &chat.read(cx).conversation;
      let written = conversation.writing.contains("History paragraph 120");
      let replied = conversation.items.iter().any(|item| matches!(item, ws_conversation::Item::Reply { .. }));
      if streaming {
        written
      } else {
        replied && !conversation.working
      }
    })
  })
  .await?;
  let chat = with_window(handle, cx, |workspace, _, cx| workspace.read(cx).shown_chat.clone())?.context("no conversation")?;

  // The terminal first, so that the editor or the message box gets the keyboard after it.
  if plan.layout == Layout::Editor {
    let folder = project.clone();
    with_window(handle, cx, |workspace, window, cx| {
      workspace.update(cx, |workspace, cx| workspace.enter_chat_project(folder, window, cx));
    })?;
    pause(Duration::from_secs(1), cx).await;
  }
  handle.update(cx, |_, window, cx| window.dispatch_action(Box::new(ToggleBottomTerminal), cx))?;
  pause(Duration::from_secs(1), cx).await;
  if with_window(handle, cx, |workspace, _, cx| shells(workspace.read(cx), &project).is_empty())? {
    handle.update(cx, |_, window, cx| window.dispatch_action(Box::new(NewTerminal), cx))?;
  }
  pause(Duration::from_secs(3), cx).await;
  let shell = with_window(handle, cx, |workspace, _, cx| shells(workspace.read(cx), &project).first().cloned())?.context("no terminal")?;
  if plan.load.terminal {
    cx.update(|cx| shell.update(cx, |shell, cx| shell.run_line("sh build-log.sh", cx)));
  }
  match plan.layout {
    Layout::Editor => {
      let file = project.join("typed.rs");
      with_window(handle, cx, |workspace, window, cx| {
        workspace.update(cx, |workspace, cx| workspace.open_file(file, window, cx));
      })?;
    }
    Layout::Chat => handle.update(cx, |_, window, cx| chat.update(cx, |chat, cx| chat.focus(window, cx)))?,
  }
  // Startup work (indexing, highlighting, account questions) ends before anything is recorded.
  pause(Duration::from_secs(8), cx).await;

  // Inputs come from a clock thread, as they come from the system, so that a busy main thread shows as a delay rather than as
  // fewer inputs.
  let (ticks, mut arriving) = futures::channel::mpsc::unbounded::<Option<Instant>>();
  let length = plan.window;
  let position = handle.update(cx, |_, window, _| {
    let size = window.viewport_size();
    point(size.width * 0.6, size.height * 0.3)
  })?;
  // Opening a file leaves the keyboard where it was, so the editor is clicked, as a user would before typing.
  if plan.layout == Layout::Editor {
    handle.update(cx, |_, window, cx| {
      let down = MouseDownEvent { position, button: MouseButton::Left, click_count: 1, ..Default::default() };
      window.dispatch_event(down.to_platform_input(), cx);
      let up = MouseUpEvent { position, button: MouseButton::Left, click_count: 1, ..Default::default() };
      window.dispatch_event(up.to_platform_input(), cx);
    })?;
    pause(Duration::from_millis(500), cx).await;
  }

  set_trace_enabled(true);
  let mut frames = FrameTimingCollector::new();
  let active_at_start = handle.update(cx, |_, window, _| window.is_window_active())?;
  let cpu_before = main_thread_time();
  let started = Instant::now();
  // The clock time of the same moment, by which a GPU trace recorded from outside is cut to the measured window.
  let began = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
  // Both stand-ins start on this file.
  std::fs::write(project.join("go"), "")?;
  std::thread::spawn(move || {
    let count = (length.as_millis() / TICK.as_millis()) as u32;
    for step in 1..=count {
      std::thread::sleep((TICK * step).saturating_sub(started.elapsed()));
      if ticks.unbounded_send(Some(Instant::now())).is_err() {
        return;
      }
    }
    let _ = ticks.unbounded_send(None);
  });

  let mut inputs = Vec::new();
  let mut keys = 0usize;
  let mut typed = 0usize;
  let mut scrolled = 0u32;
  while let Some(Some(sent)) = arriving.next().await {
    // A permission request is allowed as soon as the main thread sees it.
    cx.update(|cx| {
      let waiting: Vec<String> = chat.read(cx).conversation.waiting.iter().map(|request| request.id.clone()).collect();
      for id in waiting {
        chat.update(cx, |chat, cx| chat.answer(&id, true, cx));
      }
    });
    if !plan.load.input {
      continue;
    }
    let typing = (sent.duration_since(started).as_millis() / PHASE.as_millis()).is_multiple_of(2);
    let dispatched = Instant::now();
    if typing {
      keys += 1;
      let space = keys.is_multiple_of(6);
      typed += usize::from(!space);
      let key = if space { "space".to_string() } else { KEY.to_string() };
      handle.update(cx, |_, window, cx| {
        window.dispatch_keystroke(Keystroke { key, ..Default::default() }, cx);
      })?;
    } else {
      scrolled += 1;
      // Up and down in equal stretches, so that the view stays inside the text.
      let delta = if (scrolled / 20).is_multiple_of(2) { 32. } else { -32. };
      let delta = if plan.layout == Layout::Editor { -delta } else { delta };
      handle.update(cx, |_, window, cx| {
        let event = ScrollEvent { position, delta: ScrollDelta::Pixels(point(px(0.), px(delta))), ..Default::default() };
        window.dispatch_event(event.to_platform_input(), cx);
      })?;
    }
    inputs.push(Sent { kind: if typing { "type" } else { "scroll" }, sent, dispatched });
  }

  let measured = started.elapsed();
  let cpu = main_thread_time().saturating_sub(cpu_before);
  let events = frames.collect_unseen();
  set_trace_enabled(false);
  let active_at_end = handle.update(cx, |_, window, _| window.is_window_active())?;

  // The loads run on past the window; what they sent is checked once they are through.
  let answer = |cx: &mut App| {
    let waiting: Vec<String> = chat.read(cx).conversation.waiting.iter().map(|request| request.id.clone()).collect();
    for id in waiting {
      chat.update(cx, |chat, cx| chat.answer(&id, true, cx));
    }
  };
  let ending = Instant::now();
  loop {
    cx.update(answer);
    let working = cx.update(|cx| chat.read(cx).conversation.working);
    let printing = plan.load.terminal && !project.join("printed").exists();
    if !working && !printing {
      break;
    }
    ensure!(ending.elapsed() < LIMIT, "the loads did not end");
    pause(Duration::from_millis(50), cx).await;
  }
  pause(Duration::from_secs(2), cx).await;
  // The idle assistant is ended here; it would otherwise be kept for the next start of an app that never comes.
  cx.update(|cx| chat.update(cx, |chat, _| chat.end_process()));

  let mut lost = Vec::new();
  let mut checked = String::new();
  if plan.load.input {
    let found = match plan.layout {
      Layout::Editor => {
        handle.update(cx, |_, window, cx| window.dispatch_action(Box::new(crate::SaveFile), cx))?;
        pause(Duration::from_secs(2), cx).await;
        std::fs::read_to_string(project.join("typed.rs"))?.matches(KEY).count()
      }
      Layout::Chat => cx.update(|cx| chat.read(cx).typed(cx).matches(KEY).count()),
    };
    let _ = writeln!(checked, "typed letters: {found} of {typed} arrived");
    if found != typed {
      lost.push("keystrokes");
    }
  }
  if plan.load.assistant {
    let sent = std::fs::read_to_string(project.join("sent")).context("the assistant did not finish")?;
    let mut counts = sent.split_whitespace().map(str::parse::<usize>);
    let (Some(Ok(words)), Some(Ok(requests))) = (counts.next(), counts.next()) else { bail!("unreadable counts of the assistant") };
    let text = cx.update(|cx| {
      let conversation = &chat.read(cx).conversation;
      let replies = conversation.items.iter().filter_map(|item| match item {
        ws_conversation::Item::Reply { text, .. } => Some(text.as_str()),
        _ => None,
      });
      replies.chain([conversation.writing.as_str()]).collect::<String>()
    });
    let found = (1..=words).filter(|number| text.matches(&format!("w{number:05} ")).count() == 1).count();
    let answered = std::fs::read_to_string(project.join("answered")).unwrap_or_default().lines().count();
    let _ = writeln!(checked, "assistant words: {found} of {words} shown once\npermission requests: {answered} of {requests} answered");
    if found != words {
      lost.push("assistant output");
    }
    if answered != requests {
      lost.push("permission requests");
    }
  }
  if plan.load.terminal {
    let printed: usize = std::fs::read_to_string(project.join("printed"))?.trim().parse()?;
    let text = cx.update(|cx| shell.read(cx).redacted_text());
    let found = (1..=printed).filter(|number| text.matches(&format!("unit-{number:05} ")).count() == 1).count();
    let _ = writeln!(checked, "terminal lines: {found} of {printed} in the history");
    if found != printed {
      lost.push("terminal output");
    }
  }

  let size = handle.update(cx, |_, window, _| window.viewport_size())?;
  let recording = Recording { plan: &plan, started, measured, cpu, events, inputs };
  let mut summary = recording.write()?;
  let _ = writeln!(summary, "window: {} x {}", f32::from(size.width), f32::from(size.height));
  // An inactive window is drawn less often, which would make the figures meaningless.
  let _ = writeln!(summary, "window active: at start {active_at_start}, at end {active_at_end}");
  let _ = writeln!(summary, "window began (Unix seconds): {:.3}", began.as_secs_f64());
  summary.push_str(&checked);
  std::fs::write(plan.out.join(format!("{}.summary.txt", plan.name)), &summary)?;
  print!("{summary}");
  ensure!(active_at_start && active_at_end, "the window was not in front, so these figures are not usable");
  ensure!(lost.is_empty(), "lost: {}", lost.join(", "));
  Ok(())
}

/// What one window of measurement gathered.
struct Recording<'a> {
  plan: &'a Plan,
  started: Instant,
  measured: Duration,
  cpu: Duration,
  events: Vec<FrameEvent>,
  inputs: Vec<Sent>,
}

/// Milliseconds, as the traces write every duration.
fn millis(time: Duration) -> f64 {
  time.as_secs_f64() * 1000.
}

/// The median, the 95th and 99th percentile and the maximum of `values`, as one line of a summary.
fn spread(name: &str, mut values: Vec<f64>) -> String {
  values.sort_by(f64::total_cmp);
  let at = |percent: usize| values.get((values.len() * percent).div_ceil(100).saturating_sub(1)).copied();
  match (at(50), at(95), at(99), values.last()) {
    (Some(median), Some(high), Some(higher), Some(most)) => {
      format!("{name} ms: p50 {median:.2}, p95 {high:.2}, p99 {higher:.2}, max {most:.2} ({} samples)\n", values.len())
    }
    _ => format!("{name} ms: no samples\n"),
  }
}

// Turning the events into traces and a summary.
impl Recording<'_> {
  /// Writes the frame and input traces and returns the summary of them.
  fn write(&self) -> Result<String> {
    // A presented frame is the latest draw before its submission.
    let mut drawn: Option<FrameTiming> = None;
    let mut presented: Vec<(FrameTiming, PresentTiming)> = Vec::new();
    for event in &self.events {
      match event {
        FrameEvent::Draw(frame) => drawn = Some(*frame),
        FrameEvent::Present(present) => presented.extend(drawn.take().map(|frame| (frame, *present))),
      }
    }
    let since = |instant: Instant| millis(instant.saturating_duration_since(self.started));

    let mut frames = String::from("start_ms,draw_ms,layout_ms,prepaint_ms,paint_ms,submit_ms,work_ms,budget_ms,missed_refreshes\n");
    for (frame, present) in &presented {
      let work = frame.work(present.present_start).map(millis).map(|work| format!("{work:.3}")).unwrap_or_default();
      let missed = frame.missed_refreshes(present.present_start).map(|missed| missed.to_string()).unwrap_or_default();
      let _ = writeln!(
        frames,
        "{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{work},{:.3},{missed}",
        since(frame.draw_start),
        millis(frame.draw_duration()),
        millis(frame.phases.request_layout),
        millis(frame.phases.prepaint),
        millis(frame.phases.paint),
        millis(present.present_duration()),
        millis(frame.budget()),
      );
    }
    std::fs::write(self.plan.out.join(format!("{}.frames.csv", self.plan.name)), frames)?;

    let mut inputs = String::from("kind,sent_ms,queue_ms,latency_ms\n");
    let mut latencies = Vec::new();
    let mut unshown = 0;
    for input in &self.inputs {
      // The first frame submitted after the input was handled is the one that can show it.
      let next = presented.partition_point(|(_, present)| present.present_start < input.dispatched);
      let latency = presented.get(next).map(|(_, present)| millis(present.present_end.saturating_duration_since(input.sent)));
      match latency {
        Some(latency) => latencies.push(latency),
        None => unshown += 1,
      }
      let latency = latency.map(|latency| format!("{latency:.3}")).unwrap_or_default();
      let queue = millis(input.dispatched.saturating_duration_since(input.sent));
      let _ = writeln!(inputs, "{},{:.3},{queue:.3},{latency}", input.kind, since(input.sent));
    }
    std::fs::write(self.plan.out.join(format!("{}.inputs.csv", self.plan.name)), inputs)?;

    let refresh = presented.iter().find_map(|(frame, _)| frame.refresh_interval);
    let late = presented.iter().filter(|(frame, present)| frame.is_late(present.present_start) == Some(true)).count();
    let missed: u64 = presented.iter().filter_map(|(frame, present)| frame.missed_refreshes(present.present_start)).sum();
    let mut summary = format!(
      "run: {}\nmeasured seconds: {:.2}\nrefresh rate Hz: {}\nframes presented: {}\nlate frames: {late}\nmissed refreshes: {missed}\nmain thread busy: {:.1} %\n",
      self.plan.name,
      self.measured.as_secs_f64(),
      refresh.map(|interval| format!("{:.0}", 1. / interval.as_secs_f64())).unwrap_or_else(|| "unknown".into()),
      presented.len(),
      self.cpu.as_secs_f64() / self.measured.as_secs_f64() * 100.,
    );
    summary += &spread("draw (main thread)", presented.iter().map(|(frame, _)| millis(frame.draw_duration())).collect());
    summary += &spread("submit (waits for the display or GPU)", presented.iter().map(|(_, present)| millis(present.present_duration())).collect());
    summary += &spread("work (frame signal to submit)", presented.iter().filter_map(|(f, p)| f.work(p.present_start)).map(millis).collect());
    summary += &spread("input queue delay", self.inputs.iter().map(|input| millis(input.dispatched.saturating_duration_since(input.sent))).collect());
    summary += &spread("input to submitted frame", latencies);
    let _ = writeln!(summary, "inputs without a later frame: {unshown}");
    Ok(summary)
  }
}
