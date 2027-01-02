//! Debugging a test from the editor: preparing it, following its session and carrying out the debugger's commands. The panel
//! that shows it is in `debug_panel`.

use super::*;
use crate::debug_marks::{update_marks, DebugMarks};
use crate::strings::{tr, trf};
use futures::StreamExt as _;
use std::collections::{HashMap, HashSet};
use ws_debugger::{Breakpoints, Command, Event, Frame, Language, Scope, Session, Variable};
use ws_index::test_explorer::{find_tests, test_at};
use ws_process::CancelToken;

/// How much of the program's output is kept.
const MAX_OUTPUT: usize = 64 * 1024;

/// How much of it a paired phone is sent.
const REMOTE_OUTPUT: usize = 8 * 1024;

/// What a session is doing.
#[derive(Clone, PartialEq)]
pub(super) enum Status {
  Preparing,
  Running,
  /// Stopped, with the adapter's reason.
  Paused(SharedString),
  Ended(SharedString),
}

/// One debugging session of a window, kept after its end so the output can still be read.
pub(super) struct Debugging {
  pub title: SharedString,
  pub root: PathBuf,
  pub status: Status,
  session: Option<Session>,
  /// Stops the build of a session that is closed while it is prepared.
  cancel: CancelToken,
  pub frames: Vec<Frame>,
  pub selected: Option<i64>,
  pub scopes: Vec<Scope>,
  /// The contents of the scopes and structured variables read since the last stop, by their reference.
  pub children: HashMap<i64, Vec<Variable>>,
  /// The rows the user opened or closed, by their names from the scope down, so they stay that way across stops.
  pub toggled: HashSet<String>,
  pub output: String,
  /// The breakpoints the session was last given.
  sent: Breakpoints,
  _events: Task<()>,
  _breakpoints: Option<Subscription>,
}

impl Debugging {
  /// Whether the row of this key shows its contents; cheap scopes start open, everything else closed.
  pub(super) fn is_open(&self, key: &str, open_at_start: bool) -> bool {
    open_at_start != self.toggled.contains(key)
  }

  /// The references of open rows whose contents have not been read.
  fn unread(&self) -> Vec<i64> {
    let mut wanted = Vec::new();
    let mut rows: Vec<(String, i64, bool)> = self.scopes.iter().map(|scope| (scope.name.clone(), scope.reference, !scope.expensive)).collect();
    while let Some((key, reference, open_at_start)) = rows.pop() {
      if reference == 0 || !self.is_open(&key, open_at_start) {
        continue;
      }
      match self.children.get(&reference) {
        Some(variables) => rows.extend(variables.iter().map(|variable| (format!("{key}/{}", variable.name), variable.reference, false))),
        None => wanted.push(reference),
      }
    }
    wanted
  }

  /// Forgets what only held while the program stood still.
  fn clear_stop(&mut self) {
    self.frames.clear();
    self.selected = None;
    self.scopes.clear();
    self.children.clear();
  }
}

impl Drop for Debugging {
  /// Closing the panel stops the build as well as the program.
  fn drop(&mut self) {
    self.cancel.cancel();
  }
}

impl Workspace {
  /// The debugger of this window as a paired phone shows it; `None` when it debugs nothing of the project at `root`.
  pub(crate) fn remote_debug_state(&self, root: &Path) -> Option<serde_json::Value> {
    let debugging = self.debugging.as_ref().filter(|debugging| debugging.root == root)?;
    let (status, reason) = match &debugging.status {
      Status::Preparing => ("preparing", None),
      Status::Running => ("running", None),
      Status::Paused(reason) => ("paused", Some(reason.to_string())),
      Status::Ended(reason) => ("ended", Some(reason.to_string())),
    };
    let below = |path: &Path| path.strip_prefix(root).ok().map(|path| path.to_string_lossy().into_owned());
    let frames: Vec<serde_json::Value> = debugging
      .frames
      .iter()
      .map(|frame| serde_json::json!({ "id": frame.id, "name": frame.name, "file": frame.path.as_deref().and_then(below), "line": frame.line }))
      .collect();
    // The open rows of the variables tree, each followed by what is inside it.
    let mut rows = Vec::new();
    let mut waiting: Vec<(String, String, Option<String>, i64, usize, bool)> =
      debugging.scopes.iter().rev().map(|scope| (scope.name.clone(), scope.name.clone(), None, scope.reference, 0, !scope.expensive)).collect();
    while let Some((key, name, value, reference, depth, open_at_start)) = waiting.pop() {
      let open = reference != 0 && debugging.is_open(&key, open_at_start);
      let value = value.map(|value| ws_activity::redact_text(&value));
      rows.push(serde_json::json!({ "key": key, "name": name, "value": value, "depth": depth, "open": open, "expandable": reference != 0 }));
      if let Some(variables) = debugging.children.get(&reference).filter(|_| open) {
        waiting.extend(variables.iter().rev().map(|variable| {
          let inner = format!("{key}/{}", variable.name);
          (inner, variable.name.clone(), Some(variable.value.clone()), variable.reference, depth + 1, false)
        }));
      }
    }
    // The end of the output is what a phone has room for.
    let mut start = debugging.output.len().saturating_sub(REMOTE_OUTPUT);
    while !debugging.output.is_char_boundary(start) {
      start += 1;
    }
    Some(serde_json::json!({
      "status": status,
      "reason": reason,
      "title": debugging.title.to_string(),
      "frames": frames,
      "selected": debugging.selected,
      "rows": rows,
      "output": ws_activity::redact_text(&debugging.output[start..]),
    }))
  }

  /// Carries out what a paired phone asks of the debugger. Nothing is asked on the computer: an untrusted project is refused.
  pub(crate) fn remote_debug(
    &mut self,
    root: PathBuf,
    action: &ws_remote::DebugAction,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    use ws_remote::DebugAction;
    if let DebugAction::Start { file, name } = action {
      if !self.project_trusted(&root, cx) {
        return Err(tr("remoteNeedsPermission").to_string());
      }
      let file = PathBuf::from(file);
      // Only a test of a file below the project is built.
      let inside = file.components().all(|part| matches!(part, std::path::Component::Normal(_)));
      if !inside || Language::of(&file).is_none() || !root.join(&file).is_file() {
        return Err(tr("debuggingPutCursorRust").to_string());
      }
      self.start_debugging(root, file, name.clone(), window, cx);
      return Ok(());
    }
    // Everything else is about the session of this project.
    if self.debugging.as_ref().is_none_or(|debugging| debugging.root != root) {
      return Err(tr("remoteTaskOver").to_string());
    }
    match action {
      DebugAction::Continue => self.debug_command(Command::Continue),
      DebugAction::Pause => self.debug_command(Command::Pause),
      DebugAction::StepOver => self.debug_command(Command::StepOver),
      DebugAction::StepInto => self.debug_command(Command::StepInto),
      DebugAction::StepOut => self.debug_command(Command::StepOut),
      DebugAction::Stop => self.close_debugging(cx),
      DebugAction::Select { frame } => self.select_debug_frame(*frame, window, cx),
      DebugAction::Toggle { key } => self.toggle_debug_row(key.clone(), cx),
      DebugAction::Look | DebugAction::Start { .. } | DebugAction::Breakpoint { .. } => {}
    }
    Ok(())
  }

  /// Sets or removes a breakpoint on the cursor's line of the focused editor.
  pub(super) fn toggle_breakpoint(&mut self, _: &crate::ToggleBreakpoint, window: &mut Window, cx: &mut Context<Self>) {
    if !self.focused_editor(window, cx).update(cx, |editor, cx| editor.toggle_breakpoint_at_cursor(cx)) {
      window.push_notification(Notification::info(tr("debuggingBreakpointsCan")), cx);
    }
  }

  /// Debugs the test the cursor of the focused editor is in.
  pub(super) fn debug_test_at_cursor(&mut self, _: &crate::DebugTestAtCursor, window: &mut Window, cx: &mut Context<Self>) {
    let context = self.focused_editor(window, cx).read(cx).cursor_context(cx);
    let found = context.zip(self.projects.active.clone()).and_then(|((path, line, text), root)| {
      let file = path.strip_prefix(&root).ok()?.to_path_buf();
      let tests = find_tests(&file, &text);
      let name = test_at(&tests, line)?.name.clone();
      Some((root, file, name))
    });
    let Some((root, file, name)) = found.filter(|(_, file, _)| Language::of(file).is_some()) else {
      window.push_notification(Notification::info(tr("debuggingPutCursorRust")), cx);
      return;
    };
    self.start_debugging(root, file, name, window, cx);
  }

  /// Prepares the adapter and the test off the interface thread, then follows the session's events.
  fn start_debugging(&mut self, root: PathBuf, file: PathBuf, name: String, window: &mut Window, cx: &mut Context<Self>) {
    // Debugging builds and runs the project's own code, which only a trusted project may.
    if !self.project_trusted(&root, cx) {
      let target = root.clone();
      self.ask_to_trust(
        root,
        tr("debuggingDebugItsTests"),
        move |this, window, cx| {
          if this.projects.active.as_ref() == Some(&target) {
            this.start_debugging(target.clone(), file.clone(), name.clone(), window, cx)
          }
        },
        window,
        cx,
      );
      return;
    }
    self.close_debugging(cx);
    let cancel = CancelToken::default();
    let breakpoints = cx.default_global::<DebugMarks>().breakpoints.clone();
    let prepared = cx.background_executor().spawn({
      let (root, name, cancel, breakpoints) = (root.clone(), name.clone(), cancel.clone(), breakpoints.clone());
      async move {
        // An app opened from the Dock has a short `PATH`; the tools are found on the one of the user's shell.
        let inherited = std::env::var("PATH").unwrap_or_default();
        let search_path = match ws_git::shell_path::login_shell_path() {
          Some(login) => format!("{login}{}{inherited}", if cfg!(windows) { ";" } else { ":" }),
          None => inherited,
        };
        let launch = ws_debugger::prepare(&root, &file, &name, &search_path, &cancel)?;
        if cancel.is_cancelled() {
          return Err(ws_process::CANCELLED.to_string());
        }
        Session::start(&launch, breakpoints).map_err(|error| trf("debuggingStartFailed", &[&launch.program.display(), &error]))
      }
    });
    let events = cx.spawn_in(window, async move |this, cx| {
      let (session, mut events) = match prepared.await {
        Ok(started) => started,
        Err(error) => {
          let _ = this.update_in(cx, |this, window, cx| this.debug_event(Event::Ended { exit_code: None, error: Some(error) }, window, cx));
          return;
        }
      };
      let attached = this.update_in(cx, |this, window, cx| {
        let marks = cx.observe_global_in::<DebugMarks>(window, |this, _, cx| this.send_breakpoints(cx));
        if let Some(debugging) = &mut this.debugging {
          debugging.session = Some(session);
          debugging.status = Status::Running;
          debugging._breakpoints = Some(marks);
        }
        // Breakpoints set while the test was building are still to be sent.
        this.send_breakpoints(cx);
        cx.notify();
      });
      if attached.is_err() {
        return;
      }
      while let Some(event) = events.next().await {
        if this.update_in(cx, |this, window, cx| this.debug_event(event, window, cx)).is_err() {
          break;
        }
      }
    });
    self.debugging = Some(Debugging {
      title: name.into(),
      root,
      status: Status::Preparing,
      session: None,
      cancel,
      frames: Vec::new(),
      selected: None,
      scopes: Vec::new(),
      children: HashMap::new(),
      toggled: HashSet::new(),
      output: String::new(),
      sent: breakpoints,
      _events: events,
      _breakpoints: None,
    });
    cx.notify();
  }

  /// Gives the running session the breakpoints when they differ from what it has.
  fn send_breakpoints(&mut self, cx: &mut Context<Self>) {
    let breakpoints = cx.default_global::<DebugMarks>().breakpoints.clone();
    if let Some(debugging) = self.debugging.as_mut().filter(|debugging| debugging.sent != breakpoints) {
      if let Some(session) = &debugging.session {
        session.send(Command::SetBreakpoints(breakpoints.clone()));
        debugging.sent = breakpoints;
      }
    }
  }

  /// Takes one report of the session into the panel and the editor.
  fn debug_event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
    let Some(debugging) = &mut self.debugging else { return };
    let mut shown = None;
    let mut leaves = false;
    match event {
      Event::Stopped { reason, frames } => {
        debugging.clear_stop();
        debugging.status = Status::Paused(reason.into());
        // The first frame with a source on this machine: a panic stops inside the standard library.
        shown = frames.iter().find(|frame| frame.path.as_ref().is_some_and(|path| path.is_file())).cloned();
        debugging.selected = shown.as_ref().or(frames.first()).map(|frame| frame.id);
        debugging.frames = frames;
        if let (Some(frame), Some(session)) = (&shown, &debugging.session) {
          if debugging.frames.first().is_some_and(|first| first.id != frame.id) {
            session.send(Command::SelectFrame(frame.id));
          }
        }
      }
      Event::Running => {
        debugging.clear_stop();
        debugging.status = Status::Running;
        leaves = true;
      }
      Event::Scopes { frame, scopes } => {
        if debugging.selected == Some(frame) {
          debugging.scopes = scopes;
          debugging.children.clear();
          self.read_open_variables();
        }
      }
      Event::Variables { reference, variables } => {
        debugging.children.insert(reference, variables);
        self.read_open_variables();
      }
      Event::Output(text) => {
        debugging.output.push_str(&text);
        if debugging.output.len() > MAX_OUTPUT {
          let mut start = debugging.output.len() - MAX_OUTPUT;
          while !debugging.output.is_char_boundary(start) {
            start += 1;
          }
          debugging.output.drain(..start);
        }
      }
      Event::Ended { exit_code, error } => {
        debugging.clear_stop();
        debugging.session = None;
        leaves = true;
        let status = match (&error, exit_code) {
          (Some(error), _) => error.clone(),
          (None, Some(code)) => trf("debuggingEndedExitCode", &[&code]),
          (None, None) => tr("debuggingEnded").to_string(),
        };
        debugging.status = Status::Ended(status.into());
        if let Some(error) = error {
          window.push_notification(crate::failure(error), cx);
        }
      }
    }
    if let Some(frame) = shown {
      self.show_debug_frame(&frame, window, cx);
    } else if leaves {
      let owner = cx.entity_id();
      update_marks(cx, |marks| {
        marks.current.remove(&owner);
      });
    }
    cx.notify();
  }

  /// Asks for the contents of every open row that has none yet.
  fn read_open_variables(&mut self) {
    if let Some(debugging) = &self.debugging {
      if let Some(session) = &debugging.session {
        for reference in debugging.unread() {
          session.send(Command::Expand(reference));
        }
      }
    }
  }

  /// Opens the source of a frame and marks its line.
  fn show_debug_frame(&mut self, frame: &Frame, window: &mut Window, cx: &mut Context<Self>) {
    let owner = cx.entity_id();
    let Some(path) = frame.path.clone().filter(|path| path.is_file()) else {
      update_marks(cx, |marks| {
        marks.current.remove(&owner);
      });
      return;
    };
    let line = frame.line;
    update_marks(cx, |marks| {
      marks.current.insert(owner, (path.clone(), line));
    });
    // Another project may be open by now; its window is left as it is.
    if self.debugging.as_ref().is_some_and(|debugging| self.projects.active.as_ref() == Some(&debugging.root)) {
      self.open_file(path.clone(), window, cx);
      self.editor_for_path(&path, cx).update(cx, |editor, cx| editor.reveal_position(&path, line as usize, 0, window, cx));
    }
  }

  /// Shows a frame of the call stack and its variables.
  pub(super) fn select_debug_frame(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
    let Some(debugging) = &mut self.debugging else { return };
    let Some(frame) = debugging.frames.iter().find(|frame| frame.id == id).cloned() else { return };
    debugging.selected = Some(id);
    debugging.scopes.clear();
    debugging.children.clear();
    if let Some(session) = &debugging.session {
      session.send(Command::SelectFrame(id));
    }
    self.show_debug_frame(&frame, window, cx);
    cx.notify();
  }

  /// Opens or closes a scope or a structured variable.
  pub(super) fn toggle_debug_row(&mut self, key: String, cx: &mut Context<Self>) {
    if let Some(debugging) = &mut self.debugging {
      if !debugging.toggled.remove(&key) {
        debugging.toggled.insert(key);
      }
      self.read_open_variables();
      cx.notify();
    }
  }

  /// Sends a command to the running session, if there is one.
  fn debug_command(&mut self, command: Command) {
    if let Some(session) = self.debugging.as_ref().and_then(|debugging| debugging.session.as_ref()) {
      session.send(command);
    }
  }

  /// Lets the stopped program go on.
  pub(super) fn debug_continue(&mut self, _: &crate::DebugContinue, _: &mut Window, _: &mut Context<Self>) {
    self.debug_command(Command::Continue);
  }

  /// Stops the running program where it is.
  pub(super) fn debug_pause(&mut self, _: &crate::DebugPause, _: &mut Window, _: &mut Context<Self>) {
    self.debug_command(Command::Pause);
  }

  /// Runs the current line.
  pub(super) fn debug_step_over(&mut self, _: &crate::DebugStepOver, _: &mut Window, _: &mut Context<Self>) {
    self.debug_command(Command::StepOver);
  }

  /// Enters the called function.
  pub(super) fn debug_step_into(&mut self, _: &crate::DebugStepInto, _: &mut Window, _: &mut Context<Self>) {
    self.debug_command(Command::StepInto);
  }

  /// Returns from the current function.
  pub(super) fn debug_step_out(&mut self, _: &crate::DebugStepOut, _: &mut Window, _: &mut Context<Self>) {
    self.debug_command(Command::StepOut);
  }

  /// Ends the session and closes its panel.
  pub(super) fn debug_stop(&mut self, _: &crate::DebugStop, _: &mut Window, cx: &mut Context<Self>) {
    self.close_debugging(cx);
  }

  /// Drops the session, which ends its program, and takes its mark out of the editors.
  fn close_debugging(&mut self, cx: &mut Context<Self>) {
    if self.debugging.take().is_some() {
      let owner = cx.entity_id();
      update_marks(cx, |marks| {
        marks.current.remove(&owner);
      });
      cx.notify();
    }
  }
}
