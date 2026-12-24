//! A shell in a view: draws the screen of a [`Session`] and sends it keys, mouse events and pastes.

use crate::menu::MenuOnRightClick as _;
use crate::{
  selection::{extend_selection, move_endpoint, word_range},
  theme::colors,
  ClearBuffer, ClosePane, CopySelection, NewTerminal, PasteClipboard, RestartPane, SplitDown, SplitRight,
};
use futures::StreamExt as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    label::Label,
    menu::PopupMenuItem,
    scroll::{ScrollableElement as _, ScrollbarHandle},
    v_flex, ActiveTheme as _, Sizable as _,
  },
  *,
};
use std::{
  cell::Cell,
  path::PathBuf,
  rc::Rc,
  sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
  },
  time::Duration,
};
use unicode_width::UnicodeWidthChar as _;
use ws_terminal::{
  dropped_paths, encode_key, encode_mouse, paste_bytes, CursorShape, Modes, Modifiers as TermModifiers, MouseAction, MouseButton as TermButton,
  MouseEvent as TermMouse, Palette, Rgb, Session, SessionEvent, SessionOptions, Snapshot, SshFailure,
};

const FONT_SIZE: Pixels = px(12.);
const LINE_HEIGHT: Pixels = px(18.);
const PADDING: Pixels = px(10.);
const LINK_UNDERLINE_OFFSET: Pixels = px(14.);
const LINK_UNDERLINE_THICKNESS: Pixels = px(1.);
/// The shortest time between two redraws for new output, so that a build printing without pause does not take the interface.
const REDRAW_INTERVAL: Duration = Duration::from_millis(33);
/// Scroll one row per tick while a selection is held at the edge.
const SELECTION_SCROLL_INTERVAL: Duration = Duration::from_millis(35);

/// Sent when the shell of a terminal exits.
pub(crate) struct TerminalExited(pub Option<i32>);

/// Sent when a foreground job starts or gives the terminal back to the shell.
pub(crate) struct TerminalActivityChanged;

/// A command that had the terminal's foreground ended, after this long.
pub(crate) struct TerminalJobFinished(pub Duration);

impl EventEmitter<TerminalJobFinished> for Terminal {}

/// What the person chose on the notice of a failed SSH connection.
pub(crate) enum SshNotice {
  Reconnect,
  Close,
}

impl EventEmitter<SshNotice> for Terminal {}

/// The SSH connection a terminal holds: what reconnecting starts again, and why it ended.
struct Ssh {
  /// The program and arguments of the connection.
  command: (String, Vec<String>),
  failure: Option<SshFailure>,
}

/// Height of the bar and the line that mark where a command starts.
const BLOCK_LINE: Pixels = px(1.);
/// Width of the colored bar at the left of a command's first row.
const BLOCK_BAR: Pixels = px(3.);

/// A running shell that is not yet in a view.
pub(crate) struct Started {
  session: Session,
  receiver: futures::channel::mpsc::UnboundedReceiver<SessionEvent>,
  pending: Arc<AtomicBool>,
  /// How many events other than redraws, titles and the exit wait to be read.
  queued: Arc<std::sync::atomic::AtomicUsize>,
  /// The newest title waiting to be read.
  title: Arc<Mutex<Option<String>>>,
  /// The bell rang since it was last looked at.
  rang: Arc<AtomicBool>,
  directory: PathBuf,
  is_shell: bool,
}

/// The most events other than redraws, titles and the exit that wait for the interface at once.
const MAX_QUEUED_EVENTS: usize = 256;

/// Owns the onscreen terminal, input and scroll state, and tasks that observe the PTY.
pub(crate) struct Terminal {
  session: Rc<Session>,
  title: SharedString,
  /// Report whether the shell has handed control to a foreground job.
  has_foreground_job: bool,
  /// The program that holds the terminal, whether it works or waits; `None` at the shell's prompt.
  program: Option<SharedString>,
  /// The program holds a conversation with the user, as an assistant does.
  conversation: bool,
  /// When work last started or ended, or the terminal was opened.
  since: std::time::Instant,
  /// Work ended and the pane has not been looked at since.
  done: bool,
  /// The program rang the bell and the pane has not been looked at since.
  attention: bool,
  /// When the command in the foreground started, while there is one.
  job_started: Option<std::time::Instant>,
  directory: Option<PathBuf>,
  focus_handle: FocusHandle,
  content_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
  /// Anchor and end of the selection, as (line, column) cells counted from the start of history.
  selection: Option<((usize, usize), (usize, usize))>,
  selection_dragging: bool,
  /// Runs edge scrolling while a local text selection is held.
  selection_scroll: Option<Task<()>>,
  /// Fractional lines left over from smooth scrolling.
  scroll_remainder: f32,
  /// The button held while the program receives mouse events, to report its release.
  mouse_button: Option<TermButton>,
  /// The cell of the last mouse event sent to the program, so motion is reported once per cell.
  mouse_cell: Option<(usize, usize)>,
  hovered: bool,
  /// The login shell, as opposed to a program that was started in a terminal of its own.
  is_shell: bool,
  /// The program ended; the pane only shows what it left.
  exited: bool,
  /// Set for a terminal that runs `ssh`.
  ssh: Option<Ssh>,
  /// A redraw for new output was asked for and the terminal has not been drawn since. While it is not on screen it is never drawn,
  /// so its output asks for no further redraws; showing it draws the newest screen anyway.
  awaiting_draw: bool,
  _events_task: Task<()>,
  _activity_task: Option<Task<()>>,
}

impl EventEmitter<TerminalExited> for Terminal {}

impl EventEmitter<TerminalActivityChanged> for Terminal {}

impl Terminal {
  /// Extend the selection to the pointer in the current viewport while keeping its history anchor.
  fn extend_drag(&mut self, bounds: Bounds<Pixels>, position: Point<Pixels>, cell_width: f32, cx: &mut Context<Self>) {
    let Some((anchor, previous)) = self.selection else { return };
    let (top, columns, rows) = self.session.selection_viewport();
    let (row, _) = clamped_cell(bounds, position, cell_width, columns, rows);
    let x = f32::from(position.x - bounds.left() - PADDING);
    let end = (top + row, ((x / cell_width).round().max(0.) as usize).min(columns));
    if end != previous {
      self.selection = Some((anchor, end));
      cx.notify();
    }
  }

  /// Start edge scrolling for a local left-button selection, including beyond the pane.
  fn drag_selection(&mut self, event: &MouseMoveEvent, cell_width: f32, window: &mut Window, cx: &mut Context<Self>) {
    if event.pressed_button != Some(MouseButton::Left) || cx.has_active_drag() || self.selection.is_none() {
      self.selection_dragging = false;
      self.selection_scroll = None;
      return;
    }
    let Some(bounds) = self.content_bounds.get() else { return };
    self.extend_drag(bounds, event.position, cell_width, cx);
    if selection_scroll_direction(bounds, event.position) == 0 {
      self.selection_scroll = None;
    } else if self.selection_scroll.is_none() {
      let executor = cx.background_executor().clone();
      // Continue while the pointer is stationary so reaching history does not require more mouse moves.
      self.selection_scroll = Some(cx.spawn_in(window, async move |this, cx| loop {
        executor.timer(SELECTION_SCROLL_INTERVAL).await;
        if this
          .update_in(cx, |this, window, cx| {
            let Some(bounds) = this.content_bounds.get() else { return };
            let position = window.mouse_position();
            let direction = selection_scroll_direction(bounds, position);
            if this.selection_dragging && this.selection.is_some() && direction != 0 && this.session.scroll(direction) {
              this.extend_drag(bounds, position, cell_width, cx);
              cx.notify();
            }
          })
          .is_err()
        {
          break;
        }
      }));
    }
  }

  /// Starts `program` (with its arguments) in `directory`, or the login shell for `None`, with `environment` added to its variables. Kept apart from [`Terminal::new`] so a
  /// failure can be reported before an entity exists.
  pub fn start(
    directory: PathBuf,
    program: Option<(String, Vec<String>)>,
    environment: Vec<(String, String)>,
    scrollback: usize,
    integration: Option<PathBuf>,
    cx: &App,
  ) -> std::io::Result<Started> {
    let (sender, receiver) = futures::channel::mpsc::unbounded::<SessionEvent>();
    let pending = Arc::new(AtomicBool::new(false));
    let notify_pending = pending.clone();
    let queued = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let notify_queued = queued.clone();
    // A program can change its title as fast as it can write: only the newest one waits to be read.
    let title = Arc::new(Mutex::new(None::<String>));
    let rang = Arc::new(AtomicBool::new(false));
    let notify_rang = rang.clone();
    let notify_title = title.clone();
    let is_shell = program.is_none();
    let options = SessionOptions {
      program,
      working_directory: Some(directory.clone()),
      palette: Some(palette(cx)),
      // The caller decides which credentials the process may receive (see `Workspace::credential_environment`).
      environment,
      scrollback: Some(scrollback),
      integration,
    };
    let session = Session::spawn(options, 80, 24, move |event| {
      // Redraws are coalesced: one queued wakeup covers any number that follow.
      if event == SessionEvent::Wakeup && notify_pending.swap(true, Ordering::AcqRel) {
        return;
      }
      if let SessionEvent::Title(text) = &event {
        let mut waiting = notify_title.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if waiting.replace(text.clone()).is_some() {
          return;
        }
      }
      // A bell does nothing here, and a program that rings it in a loop must not fill the queue. Other events beyond the bound are
      // dropped too; the exit is never dropped, because the tab has to close.
      let counted = !matches!(event, SessionEvent::Wakeup | SessionEvent::Title(_) | SessionEvent::Exit(_));
      if event == SessionEvent::Bell {
        // Kept as a flag, read by the activity watcher, so that a program ringing in a loop queues nothing.
        notify_rang.store(true, Ordering::Release);
        return;
      }
      if counted && notify_queued.fetch_add(1, Ordering::AcqRel) >= MAX_QUEUED_EVENTS {
        notify_queued.fetch_sub(1, Ordering::AcqRel);
        return;
      }
      let _ = sender.unbounded_send(event);
    })?;
    Ok(Started { session, receiver, pending, queued, title, rang, directory, is_shell })
  }

  /// Attach a terminal view to an already-started session and subscribe to its events.
  pub fn new(started: Started, cx: &mut Context<Self>) -> Self {
    let Started { session, mut receiver, pending, queued, title: newest_title, rang, directory, is_shell } = started;
    let title = std::env::var("SHELL").ok().and_then(|path| path.rsplit('/').next().map(|name| name.to_string())).unwrap_or_else(|| "shell".into());
    let events_task = cx.spawn(async move |this, cx| {
      let mut redrawn: Option<std::time::Instant> = None;
      while let Some(event) = receiver.next().await {
        if !matches!(event, SessionEvent::Wakeup | SessionEvent::Title(_) | SessionEvent::Exit(_)) {
          queued.fetch_sub(1, Ordering::AcqRel);
        }
        // Only a redraw that is being handled lets the next one in.
        if event == SessionEvent::Wakeup {
          // Waiting before the next one is let in loses nothing: what arrives meanwhile is part of the screen that is then drawn.
          let executor = cx.background_executor().clone();
          let wait = redrawn.and_then(|last| REDRAW_INTERVAL.checked_sub(executor.now().saturating_duration_since(last)));
          if let Some(wait) = wait {
            executor.timer(wait).await;
          }
          redrawn = Some(executor.now());
          pending.store(false, Ordering::Release);
        }
        // The queued title event may be older than what arrived since: take the newest.
        let event = match event {
          SessionEvent::Title(queued) => {
            SessionEvent::Title(newest_title.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take().unwrap_or(queued))
          }
          event => event,
        };
        if this.update(cx, |this, cx| this.handle_event(event, cx)).is_err() {
          break;
        }
      }
    });
    let probes = is_shell.then(|| session.foreground_job_probe().zip(session.foreground_group_probe()).zip(session.conversation_probe())).flatten();
    let activity_task = probes.map(|((working, group), talking)| {
      cx.spawn(async move |this, cx| {
        let executor = cx.background_executor().clone();
        let (mut previous, mut leader, mut talked) = (false, None, false);
        loop {
          executor.timer(Duration::from_millis(250)).await;
          let (working, group, talking) = (working.clone(), group.clone(), talking.clone());
          let (active, current, conversation) = executor
            .spawn(async move {
              let current = group();
              (working(), current, current.is_some_and(talking))
            })
            .await;
          // The name is asked for only when another program takes the terminal.
          let program = if current == leader {
            None
          } else {
            leader = current;
            Some(executor.spawn(async move { current.and_then(ws_terminal::program_name) }).await)
          };
          let bell = rang.swap(false, Ordering::AcqRel);
          if active == previous && program.is_none() && !bell && conversation == talked {
            if this.upgrade().is_none() {
              break;
            }
            continue;
          }
          let changed = active != previous;
          previous = active;
          talked = conversation;
          if this
            .update(cx, |terminal, cx| {
              if let Some(program) = program {
                terminal.program = program.map(SharedString::from);
              }
              terminal.attention |= bell;
              terminal.conversation = conversation;
              if changed {
                terminal.has_foreground_job = active;
                terminal.since = std::time::Instant::now();
                // New work replaces what was waiting to be seen.
                if active {
                  terminal.done = false;
                  terminal.attention = false;
                }
                // The start is kept while the command runs, so its end can say how long it took.
                match (active, terminal.job_started.take()) {
                  (true, _) => terminal.job_started = Some(std::time::Instant::now()),
                  (false, Some(started)) => cx.emit(TerminalJobFinished(started.elapsed())),
                  (false, None) => {}
                }
              }
              cx.emit(TerminalActivityChanged);
              cx.notify();
            })
            .is_err()
          {
            break;
          }
        }
      })
    });
    Self {
      session: Rc::new(session),
      title: title.into(),
      has_foreground_job: false,
      program: None,
      conversation: false,
      since: std::time::Instant::now(),
      done: false,
      attention: false,
      job_started: None,
      directory: Some(directory),
      focus_handle: cx.focus_handle(),
      content_bounds: Rc::new(Cell::new(None)),
      selection: None,
      selection_dragging: false,
      selection_scroll: None,
      scroll_remainder: 0.,
      mouse_button: None,
      mouse_cell: None,
      hovered: false,
      ssh: None,
      is_shell,
      exited: false,
      awaiting_draw: false,
      _events_task: events_task,
      _activity_task: activity_task,
    }
  }

  /// Request interruption of the foreground process through the terminal session.
  pub(crate) fn interrupt(&self) {
    self.session.write(vec![3]);
  }

  /// Close the running session and let the workspace handle its exit.
  pub(crate) fn terminate(&self) -> std::io::Result<()> {
    self.session.terminate()
  }

  /// What would be lost if the app ended now: the program of a terminal that runs one, or the command running in a shell.
  /// An idle shell and an ended program give `None`.
  pub(crate) fn unfinished_work(&self) -> Option<SharedString> {
    if self.exited {
      return None;
    }
    match self.is_shell {
      false => Some(self.title()),
      true => self.has_foreground_job.then(|| self.program().unwrap_or_else(|| self.title())),
    }
  }

  /// Remember that this terminal runs `ssh`, so a failed connection is explained and can be started again.
  pub(crate) fn connected_over_ssh(&mut self, command: (String, Vec<String>), title: SharedString, cx: &mut Context<Self>) {
    self.ssh = Some(Ssh { command, failure: None });
    self.set_title(title, cx);
  }

  /// The command of the SSH connection, if this terminal runs one.
  pub(crate) fn ssh_command(&self) -> Option<(String, Vec<String>)> {
    self.ssh.as_ref().map(|ssh| ssh.command.clone())
  }

  /// Called when the program ended. `true` keeps the pane, with its last lines and the reason, because the connection failed.
  pub(crate) fn keep_after_exit(&mut self, code: Option<i32>, cx: &mut Context<Self>) -> bool {
    let Some(ssh) = &mut self.ssh else { return false };
    ssh.failure = ws_terminal::ssh_failure(code, &self.session.redacted_text());
    cx.notify();
    ssh.failure.is_some()
  }

  /// The notice over a failed connection, with the reason and what can be done.
  fn ssh_notice(&self, failure: SshFailure, cx: &mut Context<Self>) -> impl IntoElement {
    let theme = colors(cx);
    v_flex()
      .id("ssh-notice")
      .absolute()
      .bottom_2()
      .left_2()
      .right_2()
      .gap_2()
      .p_3()
      .rounded_md()
      .border_1()
      .border_color(theme.deleted)
      .bg(cx.theme().popover)
      .occlude()
      .child(Label::new(failure.reason).text_size(crate::theme::FONT_SIZE))
      .child(Label::new(failure.advice).text_size(crate::theme::FONT_SIZE_SM).text_color(cx.theme().muted_foreground))
      .child(
        h_flex()
          .gap_2()
          .child(Button::new("ssh-reconnect").small().primary().label("Reconnect").on_click(cx.listener(|_, _, _, cx| cx.emit(SshNotice::Reconnect))))
          .child(Button::new("ssh-close").small().label("Close").on_click(cx.listener(|_, _, _, cx| cx.emit(SshNotice::Close)))),
      )
  }

  /// The last line on the screen, to follow a running command from elsewhere.
  pub(crate) fn last_line(&self) -> Option<String> {
    self.session.last_line()
  }

  /// What command `number` printed, while its lines are still in the history.
  pub(crate) fn block_output(&self, number: u64) -> Option<String> {
    self.session.block_output(number)
  }

  /// Scroll to the command line of `number`; `false` when it is no longer in the history.
  pub(crate) fn reveal_command(&mut self, number: u64, cx: &mut Context<Self>) -> bool {
    let found = self.session.reveal_command(number);
    cx.notify();
    found
  }

  /// Update the title shown for this terminal pane.
  pub(crate) fn set_title(&mut self, title: SharedString, cx: &mut Context<Self>) {
    self.title = title;
    cx.notify();
  }

  /// The commands the shell ran, oldest first.
  pub(crate) fn commands(&self) -> Vec<ws_terminal::CommandRecord> {
    self.session.commands()
  }

  /// The history and screen with secrets removed.
  pub(crate) fn redacted_text(&self) -> String {
    self.session.redacted_text()
  }

  /// Type an earlier command at the prompt again. It holds no line breaks, so nothing runs until the user presses Return.
  pub(crate) fn insert_command(&mut self, command: &str, window: &mut Window, cx: &mut Context<Self>) {
    self.insert_text(command, cx);
    self.focus_handle.focus(window, cx);
  }

  /// Scroll to the newest line that holds `text`.
  pub(crate) fn reveal_text(&mut self, text: &str, cx: &mut Context<Self>) {
    let start: String = text.chars().take(40).collect();
    if let Some(found) = self.session.find(&start, true).pop() {
      self.session.reveal(found);
      cx.notify();
    }
  }

  /// Types a line into the shell and presses Return. Only for what the user asked the app to run.
  pub(crate) fn run_line(&mut self, line: &str, cx: &mut Context<Self>) {
    self.insert_text(line, cx);
    self.session.write(vec![b'\r']);
  }

  /// Types `text` into the program as if it was pasted.
  pub fn insert_text(&mut self, text: &str, cx: &mut Context<Self>) {
    self.session.write(paste_bytes(text, self.session.modes().bracketed_paste));
    self.selection = None;
    cx.notify();
  }

  /// What the shell calls itself (the window title it reports), or the shell's name.
  pub fn title(&self) -> SharedString {
    self.title.clone()
  }

  /// The folder the shell is in, as it last reported it.
  pub fn directory(&self) -> Option<PathBuf> {
    self.directory.clone()
  }

  /// Report whether the shell has handed control to a foreground job.
  pub fn has_foreground_job(&self) -> bool {
    self.has_foreground_job
  }

  /// The program that holds the terminal.
  pub fn program(&self) -> Option<SharedString> {
    self.program.clone()
  }

  /// Whether an assistant in the terminal holds a conversation.
  pub fn in_conversation(&self) -> bool {
    self.conversation
  }

  /// How long ago work last started or ended.
  pub fn idle_for(&self) -> Duration {
    self.since.elapsed()
  }

  /// Whether the program asks for the user: it rang the bell, or says so in its title.
  pub fn needs_attention(&self) -> bool {
    self.attention || self.title.contains("Action Required")
  }

  /// Whether work ended without the user having seen it.
  pub fn is_done(&self) -> bool {
    self.done
  }

  /// Remember that work ended out of the user's sight.
  pub fn mark_done(&mut self, cx: &mut Context<Self>) {
    self.done = true;
    cx.notify();
  }

  /// The user looked at the pane: nothing in it waits to be seen.
  pub fn mark_seen(&mut self, cx: &mut Context<Self>) {
    if self.done || self.attention {
      self.done = false;
      self.attention = false;
      cx.emit(TerminalActivityChanged);
      cx.notify();
    }
  }

  /// Apply visible session changes and emit lifecycle events to the owning workspace.
  fn handle_event(&mut self, event: SessionEvent, cx: &mut Context<Self>) {
    match event {
      // A terminal that was not drawn since the last request is not on screen: asking again would only redraw the window.
      SessionEvent::Wakeup if std::mem::replace(&mut self.awaiting_draw, true) => return,
      SessionEvent::Wakeup => {}
      SessionEvent::Bell => return,
      SessionEvent::Title(title) => self.title = title.into(),
      SessionEvent::Directory(path) => self.directory = Some(path),
      SessionEvent::ClipboardStore(text) => cx.write_to_clipboard(ClipboardItem::new_string(text)),
      SessionEvent::Exit(code) => {
        self.exited = true;
        cx.emit(TerminalExited(code));
      }
    }
    cx.notify();
  }

  /// Copy the selected terminal cells to the system clipboard.
  fn copy(&mut self, cx: &mut Context<Self>) {
    let Some((anchor, end)) = self.selection.filter(|(anchor, end)| anchor != end) else { return };
    let (start, end) = if anchor < end { (anchor, end) } else { (end, anchor) };
    cx.write_to_clipboard(ClipboardItem::new_string(self.session.selection_text(start, end)));
  }

  /// Clears the history above the screen.
  fn clear(&mut self, cx: &mut Context<Self>) {
    self.session.clear_history();
    self.selection = None;
    cx.notify();
  }

  /// Send clipboard data using the terminal's current paste mode.
  fn paste(&mut self, cx: &mut Context<Self>) {
    let Some(item) = cx.read_from_clipboard() else { return };
    if item.entries.iter().any(|entry| matches!(entry, ClipboardEntry::Image(_))) {
      // Programs such as Codex read image data from the clipboard themselves.
      self.session.write(vec![0x16]);
    } else if let Some(text) = item.text() {
      self.session.write(paste_bytes(&text, self.session.modes().bracketed_paste));
    }
    self.selection = None;
    cx.notify();
  }

  /// Dispatch selection shortcuts or forward the encoded key to the child process.
  fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
    let keystroke = &event.keystroke;
    let held = keystroke.modifiers;
    // Copy, paste and clear are ⌘ on macOS. Elsewhere Control alone is input for the shell, so they take Shift as well.
    let command = if cfg!(target_os = "macos") { held.platform && !held.control } else { held.control && held.shift };
    if command && !held.alt {
      match keystroke.key.as_str() {
        "c" => {
          self.copy(cx);
          cx.stop_propagation();
          return;
        }
        "v" => {
          self.paste(cx);
          cx.stop_propagation();
          return;
        }
        "k" => {
          self.clear(cx);
          cx.stop_propagation();
          return;
        }
        _ => {}
      }
    }
    // ⌘↑ and ⌘↓ (Control+Shift elsewhere) jump between command blocks, when the shell marks them.
    let jumping = command && !held.alt && matches!(keystroke.key.as_str(), "up" | "down") && !self.session.modes().alt_screen;
    if jumping && self.session.scroll_to_adjacent_command(keystroke.key == "up") {
      self.selection = None;
      cx.stop_propagation();
      cx.notify();
      return;
    }
    // ⇧PageUp, ⇧PageDown, ⇧Home and ⇧End move through the history instead of reaching the program.
    let paging =
      held.shift && !held.control && !held.alt && !held.platform && matches!(keystroke.key.as_str(), "pageup" | "pagedown" | "home" | "end");
    if paging && !self.session.modes().alt_screen {
      match keystroke.key.as_str() {
        "pageup" => self.session.scroll_page(true),
        "pagedown" => self.session.scroll_page(false),
        "home" => self.session.scroll_to(usize::MAX),
        _ => self.session.scroll_to(0),
      };
      self.selection = None;
      cx.stop_propagation();
      cx.notify();
      return;
    }
    // ⇧ with an arrow key moves the end of the selection.
    if held.shift && !held.control && !held.alt && !held.platform && matches!(keystroke.key.as_str(), "up" | "down" | "left" | "right") {
      if let Some((anchor, end)) = self.selection {
        let snapshot = self.session.snapshot(&palette(cx));
        let lines: Vec<_> = (0..snapshot.lines.len()).map(|line| snapshot.line_text(line)).collect();
        // The keyboard helper works in viewport coordinates; retain the history anchor.
        let top = snapshot.history_size - snapshot.scrolled;
        let local_end = (end.0.saturating_sub(top), end.1);
        let (row, column) = move_endpoint(&lines, local_end, &keystroke.key);
        self.selection = Some((anchor, (top + row, column)));
        cx.stop_propagation();
        cx.notify();
        return;
      }
    }
    let modifiers = TermModifiers { control: held.control, alt: held.alt, shift: held.shift, command: held.platform };
    let Some(bytes) = encode_key(&keystroke.key, keystroke.key_char.as_deref(), modifiers, self.session.modes().app_cursor) else { return };
    self.session.write(bytes);
    self.selection = None;
    cx.stop_propagation();
    cx.notify();
  }
}

impl Focusable for Terminal {
  fn focus_handle(&self, _: &App) -> FocusHandle {
    self.focus_handle.clone()
  }
}

/// ANSI 0–15 from GitHub Dark Default, in terminal index order.
const DARK_ANSI: [u32; 16] = [
  0x484f58, 0xff7b72, 0x3fb950, 0xd29922, 0x58a6ff, 0xbc8cff, 0x39c5cf, 0xb1bac4, 0x6e7681, 0xffa198, 0x56d364, 0xe3b341, 0x79c0ff, 0xd2a8ff,
  0x56d4dd, 0xffffff,
];

/// ANSI 0–15 from GitHub Light Default, in terminal index order.
const LIGHT_ANSI: [u32; 16] = [
  0x24292f, 0xcf222e, 0x116329, 0x4d2d00, 0x0969da, 0x8250df, 0x1b7c83, 0x6e7781, 0x57606a, 0xa40e26, 0x1a7f37, 0x633c01, 0x218bff, 0xa475f9,
  0x3192aa, 0x8c959f,
];

/// The terminal colors for the current light or dark theme.
pub(crate) fn palette(cx: &App) -> Palette {
  let dark = cx.theme().is_dark();
  let mut palette = if dark { Palette::dark() } else { Palette::light() };
  let theme = colors(cx);
  let terminal_color = |color: Hsla| {
    let color: Rgba = color.into();
    Rgb::new((color.r * 255.).round() as u8, (color.g * 255.).round() as u8, (color.b * 255.).round() as u8)
  };
  // The terminal is part of the window it sits in, so it has the window's background; indexed output uses the reference ANSI colors.
  palette.background = terminal_color(theme.background);
  palette.ansi = if dark { DARK_ANSI } else { LIGHT_ANSI }.map(|value| Rgb::new((value >> 16) as u8, (value >> 8) as u8, value as u8));
  palette.foreground = terminal_color(theme.text);
  palette
}

/// Lets the Kit scrollbar drive the scrollback: the offset is how far the view sits above the live screen.
#[derive(Clone)]
struct TerminalScroll {
  session: Rc<Session>,
  bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
  history: usize,
  scrolled: usize,
}

impl ScrollbarHandle for TerminalScroll {
  fn viewport_bounds(&self) -> Bounds<Pixels> {
    self.bounds.get().unwrap_or_default()
  }

  /// Expose the viewport offset in the coordinates expected by the scrollbar.
  fn offset(&self) -> Point<Pixels> {
    point(px(0.), -(LINE_HEIGHT * self.history.saturating_sub(self.scrolled) as f32))
  }

  /// Translate a scrollbar position back to a terminal history offset.
  fn set_offset(&self, offset: Point<Pixels>) {
    let lines_above = (f32::from(-offset.y) / f32::from(LINE_HEIGHT)).round().max(0.) as usize;
    self.session.scroll_to(self.history.saturating_sub(lines_above));
  }

  /// Describe the full scrollback extent as a pixel size for the scrollbar.
  fn content_size(&self) -> Size<Pixels> {
    let viewport = self.viewport_bounds().size;
    size(viewport.width, viewport.height + LINE_HEIGHT * self.history as f32)
  }
}

/// Resolve a terminal cell color against the current palette.
fn color(rgb: Rgb) -> Hsla {
  gpui_kit::rgb(rgb.hex()).into()
}

/// Convert a pointer location into a cell of the terminal grid.
fn cell_at(bounds: Bounds<Pixels>, position: Point<Pixels>, cell_width: f32) -> Option<(usize, usize)> {
  let x = f32::from(position.x - bounds.origin.x - PADDING);
  let y = f32::from(position.y - bounds.origin.y - PADDING);
  (bounds.contains(&position) && x >= 0. && y >= 0.).then(|| ((y / f32::from(LINE_HEIGHT)).floor() as usize, (x / cell_width).floor() as usize))
}

/// Recognize links the terminal can open through the system.
fn is_web_link(target: &str) -> bool {
  target.starts_with("http://") || target.starts_with("https://")
}

/// The cell under the mouse, held inside the screen, for programs that follow the mouse.
fn clamped_cell(bounds: Bounds<Pixels>, position: Point<Pixels>, cell_width: f32, columns: usize, lines: usize) -> (usize, usize) {
  let x = f32::from(position.x - bounds.origin.x - PADDING);
  let y = f32::from(position.y - bounds.origin.y - PADDING);
  let line = ((y / f32::from(LINE_HEIGHT)).floor().max(0.) as usize).min(lines.saturating_sub(1));
  let column = ((x / cell_width).floor().max(0.) as usize).min(columns.saturating_sub(1));
  (line, column)
}

/// Forward the pointer event if the child requested mouse reporting.
fn report_mouse(session: &Session, modes: Modes, button: TermButton, action: MouseAction, (line, column): (usize, usize), held: &Modifiers) {
  let modifiers = TermModifiers { control: held.control, alt: held.alt, shift: held.shift, command: false };
  if let Some(bytes) = encode_mouse(TermMouse { button, action, column, line, modifiers }, modes.sgr_mouse) {
    session.report(bytes);
  }
}

impl Terminal {
  /// End the reported button press and clear its held state.
  fn release_mouse(&mut self, position: Point<Pixels>, held: &Modifiers, cell_width: f32, size: (usize, usize)) {
    self.selection_dragging = false;
    self.selection_scroll = None;
    let (Some(button), Some(bounds)) = (self.mouse_button.take(), self.content_bounds.get()) else { return };
    self.mouse_cell = None;
    let cell = clamped_cell(bounds, position, cell_width, size.0, size.1);
    report_mouse(&self.session, self.session.modes(), button, MouseAction::Release, cell, held);
  }
}

/// Scroll toward the history at the top and toward the live screen at the bottom.
fn selection_scroll_direction(bounds: Bounds<Pixels>, position: Point<Pixels>) -> i32 {
  if position.y < bounds.top() + PADDING {
    1
  } else if position.y >= bounds.bottom() - PADDING {
    -1
  } else {
    0
  }
}

impl Render for Terminal {
  /// Draw the latest grid snapshot and attach keyboard, pointer, and scroll interactions.
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    self.awaiting_draw = false;
    let palette = palette(cx);
    self.session.set_palette(palette.clone());
    let snapshot = Rc::new(self.session.snapshot(&palette));
    let font = font(cx.theme().mono_font_family.clone());
    let text_system = window.text_system();
    let font_id = text_system.resolve_font(&font);
    let cell_width_px = text_system.advance(font_id, FONT_SIZE, 'm').map(|size| size.width).unwrap_or(FONT_SIZE * 0.6);
    let cell_width = f32::from(cell_width_px);
    let session = self.session.clone();
    let content_bounds = self.content_bounds.clone();
    let columns = snapshot.columns;
    let line_count = snapshot.lines.len();
    let selection = self.selection;
    let selection_color = cx.theme().selection;
    let reporting = self.session.modes().mouse_reporting();
    let focused = self.focus_handle.is_focused(window);
    let scroll_handle = TerminalScroll {
      session: self.session.clone(),
      bounds: self.content_bounds.clone(),
      history: snapshot.history_size,
      scrolled: snapshot.scrolled,
    };
    let has_scrollbar = snapshot.history_size > 0;
    let link_cell = (self.hovered && window.is_window_active() && window.modifiers().secondary(cx))
      .then(|| content_bounds.get().and_then(|bounds| cell_at(bounds, window.mouse_position(), cell_width)))
      .flatten();
    let hovered_link = link_cell.and_then(|(line, column)| {
      let (target, start, end) = snapshot.link_range_at(line, column)?;
      is_web_link(&target).then_some((line, start, end))
    });
    let clicked_snapshot = snapshot.clone();
    let drag_owner = cx.entity().downgrade();

    div()
      .id("terminal")
      .key_context("Terminal")
      .track_focus(&self.focus_handle)
      .on_key_down(cx.listener(Self::on_key_down))
      .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
        let text = dropped_paths(paths.paths().iter().map(|path| path.as_path()));
        this.session.write(paste_bytes(&text, this.session.modes().bracketed_paste));
        this.focus_handle.focus(window, cx);
        this.selection = None;
        cx.notify();
      }))
      .on_action(cx.listener(|this, _: &CopySelection, _, cx| this.copy(cx)))
      .on_action(cx.listener(|this, _: &PasteClipboard, _, cx| this.paste(cx)))
      .on_action(cx.listener(|this, _: &ClearBuffer, _, cx| this.clear(cx)))
      // A right click puts the keyboard in this shell, so the menu's Copy, Paste and Clear act on it.
      .on_mouse_down(MouseButton::Right, cx.listener(|this, _: &MouseDownEvent, window, cx| this.focus_handle.focus(window, cx)))
      .relative()
      .size_full()
      .overflow_hidden()
      .bg(crate::theme::surface(color(palette.background), cx))
      .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
      .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
        this.hovered = *hovered;
        cx.notify();
      }))
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
          this.focus_handle.focus(window, cx);
          this.selection_dragging = false;
          this.selection_scroll = None;
          let modes = this.session.modes();
          let Some(bounds) = this.content_bounds.get() else { return };
          if modes.mouse_reporting() && !event.modifiers.shift && !event.modifiers.secondary(cx) {
            // The program follows the mouse itself; holding Shift selects text instead.
            let cell = clamped_cell(bounds, event.position, cell_width, columns, line_count);
            this.selection = None;
            this.mouse_button = Some(TermButton::Left);
            this.mouse_cell = Some(cell);
            report_mouse(&this.session, modes, TermButton::Left, MouseAction::Press, cell, &event.modifiers);
            return;
          }
          let Some((line, column)) = cell_at(bounds, event.position, cell_width) else { return };
          if event.modifiers.secondary(cx) {
            if let Some(target) = clicked_snapshot.link_at(line, column).filter(|target| is_web_link(target)) {
              cx.open_url(&target);
              return;
            }
          }
          let viewport = this.session.snapshot(&palette_for(cx));
          let row = line.min(viewport.lines.len().saturating_sub(1));
          let position = (viewport.history_size - viewport.scrolled + row, column.min(viewport.columns));
          let text = viewport.line_text(row);
          let extend = event.modifiers.shift && event.click_count < 2;
          this.selection = if let (true, Some(selection)) = (extend, this.selection) {
            Some(extend_selection(&text, selection, position))
          } else if event.click_count < 2 {
            Some((position, position))
          } else if event.click_count >= 3 {
            let width = text.chars().map(|character| character.width().unwrap_or(0)).sum();
            Some(((position.0, 0), (position.0, width)))
          } else {
            word_range(&text, position.1).map(|(start, end)| ((position.0, start), (position.0, end)))
          };
          this.selection_dragging = this.selection.is_some();
          cx.notify();
        }),
      )
      .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
        let Some(bounds) = this.content_bounds.get() else { return };
        let cell = if event.modifiers.secondary(cx) { cell_at(bounds, event.position, cell_width) } else { None };
        if cell != link_cell {
          cx.notify();
        }
        if reporting && !this.selection_dragging && !event.modifiers.shift && (!event.modifiers.secondary(cx) || this.mouse_button.is_some()) {
          let modes = this.session.modes();
          let wanted = if this.mouse_button.is_some() { modes.mouse_drag || modes.mouse_motion } else { modes.mouse_motion };
          let cell = clamped_cell(bounds, event.position, cell_width, columns, line_count);
          if wanted && this.mouse_cell != Some(cell) {
            this.mouse_cell = Some(cell);
            let (button, action) = match this.mouse_button {
              Some(button) => (button, MouseAction::Drag),
              None => (TermButton::None, MouseAction::Move),
            };
            report_mouse(&this.session, modes, button, action, cell, &event.modifiers);
          }
        }
      }))
      .on_mouse_up(
        MouseButton::Left,
        cx.listener(move |this, event: &MouseUpEvent, _, _| this.release_mouse(event.position, &event.modifiers, cell_width, (columns, line_count))),
      )
      .on_mouse_up_out(
        MouseButton::Left,
        cx.listener(move |this, event: &MouseUpEvent, _, _| this.release_mouse(event.position, &event.modifiers, cell_width, (columns, line_count))),
      )
      .on_mouse_down(
        MouseButton::Middle,
        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
          this.focus_handle.focus(window, cx);
          if !this.session.modes().mouse_reporting() {
            this.paste(cx);
          }
        }),
      )
      .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
        this.scroll_remainder += f32::from(event.delta.pixel_delta(LINE_HEIGHT).y) / f32::from(LINE_HEIGHT);
        let lines = this.scroll_remainder.trunc();
        if lines == 0. {
          return;
        }
        this.scroll_remainder -= lines;
        let modes = this.session.modes();
        let (up, count) = (lines > 0., (lines.abs() as usize).min(20));
        if modes.mouse_reporting() && !event.modifiers.shift {
          // A program that follows the mouse scrolls itself.
          if let Some(bounds) = this.content_bounds.get() {
            let cell = clamped_cell(bounds, event.position, cell_width, columns, line_count);
            let button = if up { TermButton::WheelUp } else { TermButton::WheelDown };
            for _ in 0..count {
              report_mouse(&this.session, modes, button, MouseAction::Press, cell, &event.modifiers);
            }
          }
        } else if modes.alt_screen && modes.alternate_scroll {
          // Pagers and editors have no history; the wheel moves their cursor like the arrow keys.
          if let Some(bytes) = encode_key(if up { "up" } else { "down" }, None, Default::default(), modes.app_cursor) {
            for _ in 0..count {
              this.session.report(bytes.clone());
            }
          }
        } else if this.session.scroll(lines as i32) {
          // A held selection follows the pointer as the viewport moves under it.
          if this.selection_dragging {
            if let Some(bounds) = this.content_bounds.get() {
              this.extend_drag(bounds, event.position, cell_width, cx);
            }
          }
          cx.notify();
        }
      }))
      // Fits the PTY to the space this panel was given.
      .child(
        canvas(
          move |bounds, window, _| {
            content_bounds.set(Some(bounds));
            let columns = ((f32::from(bounds.size.width) - 2. * f32::from(PADDING)) / cell_width).floor().max(2.) as usize;
            let lines = ((f32::from(bounds.size.height) - 2. * f32::from(PADDING)) / f32::from(LINE_HEIGHT)).floor().max(1.) as usize;
            if session.resize(columns, lines) {
              window.refresh();
            }
          },
          move |_, _, window, _| {
            // Capture movement even when the held pointer leaves the terminal hitbox.
            let owner = drag_owner.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
              if phase == DispatchPhase::Capture && owner.read_with(cx, |this, _| this.selection_dragging).unwrap_or(false) {
                let _ = owner.update(cx, |this, cx| this.drag_selection(event, cell_width, window, cx));
              }
            });
          },
        )
        .absolute()
        .size_full(),
      )
      .when(!reporting && hovered_link.is_none(), |this| this.cursor_text())
      .child(
        // Out of the flow, so the panel's size comes only from the space layout gives it.
        div()
          .absolute()
          .size_full()
          .overflow_hidden()
          .p(PADDING)
          .text_size(FONT_SIZE)
          .font_family(font.family.clone())
          .text_color(color(palette.foreground))
          .child(rows(&snapshot, &font)),
      )
      // A line above each command and a colored bar beside it show where one command's output ends and the next begins.
      .children(snapshot.blocks.iter().filter(|_| !self.session.modes().alt_screen).map(|block| {
        let theme = colors(cx);
        let color = match block.status {
          Some(0) => theme.new,
          Some(_) => theme.deleted,
          None => theme.modified,
        };
        let top = PADDING + LINE_HEIGHT * block.row as f32;
        div()
          .absolute()
          .top(top)
          .left_0()
          .right_0()
          .h(LINE_HEIGHT)
          .child(div().absolute().top_0().left(PADDING).right(PADDING).h(BLOCK_LINE).bg(cx.theme().border))
          .child(div().absolute().top_0().left(BLOCK_BAR).w(BLOCK_BAR).h_full().bg(color))
      }))
      .when_some(self.ssh.as_ref().and_then(|ssh| ssh.failure), |this, failure| this.child(self.ssh_notice(failure, cx)))
      .when_some(selection, |this, (anchor, end)| {
        let (start, end) = if anchor < end { (anchor, end) } else { (end, anchor) };
        // Intersect the history selection with the visible rows before painting.
        let top = snapshot.history_size - snapshot.scrolled;
        this.children((start.0.max(top)..end.0.saturating_add(1).min(top + line_count)).filter_map(|row| {
          let line = row - top;
          let text_width: usize = snapshot.line_text(line).chars().map(|character| character.width().unwrap_or(0)).sum();
          let from = if row == start.0 { start.1 } else { 0 };
          let to = (if row == end.0 { end.1 } else { columns }).min(text_width);
          (to > from).then(|| {
            div()
              .absolute()
              .left(PADDING + cell_width_px * from as f32)
              .top(PADDING + LINE_HEIGHT * line as f32)
              .w(cell_width_px * (to - from) as f32)
              .h(LINE_HEIGHT)
              .bg(selection_color.opacity(0.4))
          })
        }))
      })
      .when_some(hovered_link, |this, (line, start, end)| {
        this.cursor_pointer().child(
          div()
            .absolute()
            .left(PADDING + cell_width_px * start as f32)
            .top(PADDING + LINE_HEIGHT * line as f32 + LINK_UNDERLINE_OFFSET)
            .w(cell_width_px * (end - start) as f32)
            .h(LINK_UNDERLINE_THICKNESS)
            .bg(color(palette.foreground)),
        )
      })
      .when_some(snapshot.cursor.filter(|cursor| focused && cursor.shape != CursorShape::Block), |this, cursor| {
        let (width, height, offset) = match cursor.shape {
          CursorShape::Beam => (px(2.), LINE_HEIGHT, px(0.)),
          _ => (cell_width_px, px(2.), LINE_HEIGHT - px(2.)),
        };
        this.child(
          div()
            .absolute()
            .left(PADDING + cell_width_px * cursor.column as f32)
            .top(PADDING + LINE_HEIGHT * cursor.line as f32 + offset)
            .w(width)
            .h(height)
            .bg(color(palette.foreground)),
        )
      })
      .when(has_scrollbar, |this| this.child(div().id("terminal-scrollbar").absolute().size_full().vertical_scrollbar(&scroll_handle)))
      .native_context_menu(
        {
          let focus = self.focus_handle.clone();
          move |menu, _, _| {
            menu
              // The rows act on the terminal that was right clicked.
              .action_context(focus.clone())
              .item(PopupMenuItem::new("New Tab").action(Box::new(NewTerminal)))
              .separator()
              .item(PopupMenuItem::new("Split Pane Vertically").action(Box::new(SplitRight)))
              .item(PopupMenuItem::new("Split Pane Horizontally").action(Box::new(SplitDown)))
              .separator()
              .item(PopupMenuItem::new("Copy").action(Box::new(CopySelection)))
              .item(PopupMenuItem::new("Paste").action(Box::new(PasteClipboard)))
              .item(PopupMenuItem::new("Clear Buffer").action(Box::new(ClearBuffer)))
              .separator()
              .item(PopupMenuItem::new("Restart Session").action(Box::new(RestartPane)))
              .item(PopupMenuItem::new("Close").action(Box::new(ClosePane)))
          }
        },
        cx,
      )
  }
}

/// Build the terminal session's color palette from the selected application theme.
fn palette_for(cx: &App) -> Palette {
  palette(cx)
}

/// Convert a terminal snapshot into the runs consumed by the renderer.
fn rows(snapshot: &Snapshot, base: &Font) -> impl IntoElement {
  let bold = Font { weight: FontWeight::BOLD, ..base.clone() };
  let italic = Font { style: FontStyle::Italic, ..base.clone() };
  let bold_italic = Font { weight: FontWeight::BOLD, style: FontStyle::Italic, ..base.clone() };
  let lines = snapshot.lines.iter().enumerate().map(|(index, spans)| {
    let mut text = String::new();
    let mut runs = Vec::with_capacity(spans.len());
    for span in spans {
      text.push_str(&span.text);
      let foreground = color(span.foreground);
      runs.push(TextRun {
        len: span.text.len(),
        font: match (span.bold, span.italic) {
          (true, true) => bold_italic.clone(),
          (true, false) => bold.clone(),
          (false, true) => italic.clone(),
          (false, false) => base.clone(),
        },
        color: foreground,
        background_color: span.background.map(color),
        underline: span.underline.then(|| UnderlineStyle { thickness: px(1.), color: Some(foreground), wavy: false }),
        strikethrough: span.strikeout.then(|| StrikethroughStyle { thickness: px(1.), color: Some(foreground) }),
      });
    }
    div()
      .id(("line", index))
      .h(LINE_HEIGHT)
      .w_full()
      .flex_shrink_0()
      .overflow_hidden()
      .whitespace_nowrap()
      .child(StyledText::new(text).with_runs(runs))
  });
  div().w_full().children(lines)
}
