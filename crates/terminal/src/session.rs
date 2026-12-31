//! Owns the PTY, terminal emulator, child process, and delivery of session events.

use crate::{
  blocks::{self, CommandBlock},
  palette::Palette,
  search::{find_in_row, find_regex_in_row, fold_query, Highlight, Match, RowCell},
  shell_integration::{integration_environment, nonce, CommandLog, CommandRecord},
  snapshot::{spans, BlockMark, Cursor, CursorShape, Glyph, RowCache, Snapshot, Span, StyledTail},
};
use alacritty_terminal::{
  event::{Event, EventListener, WindowSize},
  event_loop::{EventLoop, EventLoopSender, Msg},
  grid::{Dimensions, Scroll},
  index::{Column, Line, Point},
  sync::FairMutex,
  term::{
    cell::{Cell, Flags},
    Config, Term, TermMode,
  },
  tty::{self, Options, Shell},
  vte::ansi::NamedColor,
};
use std::{
  collections::HashMap,
  path::PathBuf,
  sync::{Arc, Mutex, OnceLock},
};

/// What a session tells the interface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionEvent {
  /// The screen changed.
  Wakeup,
  /// The program rang the terminal bell.
  Bell,
  /// The program set a window title.
  Title(String),
  /// The shell reported its working directory.
  Directory(PathBuf),
  /// The program asked to put text on the clipboard (OSC 52).
  ClipboardStore(String),
  /// The shell exited.
  Exit(Option<i32>),
  /// [`Session::input_state`] changed.
  InputState,
}

/// Whether what is typed reaches the program. Only a shell of the session host can be anything but `Open`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InputState {
  #[default]
  Open,
  /// The host refused input, which was not delivered. Later input is discarded until [`Session::resume_input`].
  Refused,
  /// No answer came for input, which may or may not have arrived. Later input is discarded until [`Session::resume_input`].
  Unconfirmed,
  /// Another window has control: input is discarded until [`Session::take_control`].
  ReadOnly,
  /// Input still arrives, but the program could not be given the size of this view.
  WrongSize,
  /// The session host is gone.
  Lost,
}

/// How to start a session.
#[derive(Clone, Debug, Default)]
pub struct SessionOptions {
  /// A program and its arguments; `None` starts the user's login shell.
  pub program: Option<(String, Vec<String>)>,
  pub working_directory: Option<PathBuf>,
  /// The initial colors used to answer terminal color queries.
  pub palette: Option<Palette>,
  /// Variables added to the shell's environment, such as the user's secrets.
  pub environment: Vec<(String, String)>,
  /// How many lines of history to keep; `None` keeps [`DEFAULT_SCROLLBACK`]. Never more than [`MAX_SCROLLBACK`].
  pub scrollback: Option<usize>,
  /// The folder holding the scripts of [`crate::install_shell_integration`]; `None` leaves the shell as it is.
  pub integration: Option<PathBuf>,
}

/// The history a session keeps when nothing else is asked for.
pub const DEFAULT_SCROLLBACK: usize = 10_000;

/// The most history a session keeps: every line costs memory for as long as the session lives.
pub const MAX_SCROLLBACK: usize = 100_000;

/// Terminal modes that change how input is encoded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modes {
  pub app_cursor: bool,
  pub bracketed_paste: bool,
  /// The program wants button presses and releases.
  pub mouse_click: bool,
  /// The program also wants motion while a button is held.
  pub mouse_drag: bool,
  /// The program also wants motion with no button held.
  pub mouse_motion: bool,
  /// Mouse reports use the SGR encoding.
  pub sgr_mouse: bool,
  /// The program runs on the alternate screen (a pager or editor), which has no history.
  pub alt_screen: bool,
  /// The wheel is sent as arrow keys on the alternate screen when the mouse is not reported.
  pub alternate_scroll: bool,
  /// The program wants to know when the terminal gains or loses focus.
  pub focus_reporting: bool,
}

impl Modes {
  /// Whether the program asked to receive mouse events.
  pub fn mouse_reporting(&self) -> bool {
    self.mouse_click || self.mouse_drag || self.mouse_motion
  }
}

type Notify = Arc<dyn Fn(SessionEvent) + Send + Sync>;

/// Where input and size go: the event loop of a program this process owns, or the thread that talks to the session host.
#[derive(Clone)]
pub(crate) enum Link {
  Local(EventLoopSender),
  #[cfg(unix)]
  Hosted(std::sync::mpsc::Sender<crate::hosted::Request>),
}

impl Link {
  /// Queue bytes for the program.
  pub(crate) fn input(&self, bytes: std::borrow::Cow<'static, [u8]>) {
    match self {
      Self::Local(sender) => {
        let _ = sender.send(Msg::Input(bytes));
      }
      #[cfg(unix)]
      Self::Hosted(sender) => {
        let _ = sender.send(crate::hosted::Request::Input(bytes.into_owned()));
      }
    }
  }

  /// Give the program a new size.
  fn resize(&self, columns: usize, lines: usize) {
    match self {
      Self::Local(sender) => {
        let _ = sender.send(Msg::Resize(window_size(columns, lines)));
      }
      #[cfg(unix)]
      Self::Hosted(sender) => {
        let _ = sender.send(crate::hosted::Request::Resize(columns as u16, lines as u16));
      }
    }
  }
}

/// Bridges emulator events, child status, and notifications to the session owner.
#[derive(Clone)]
pub(crate) struct Proxy {
  /// Marks of the shell integration arrive as titles and end here.
  pub(crate) commands: Arc<Mutex<CommandLog>>,
  pub(crate) notify: Notify,
  pub(crate) exit_code: Arc<Mutex<Option<i32>>>,
  pub(crate) sender: Arc<OnceLock<Link>>,
  pub(crate) palette: Arc<Mutex<Palette>>,
  #[cfg(unix)]
  pub(crate) foreground: Option<Arc<ForegroundActivity>>,
}

/// Tracks the foreground process group and title signals used to identify active work.
#[cfg(unix)]
pub(crate) struct ForegroundActivity {
  pub(crate) source: ForegroundSource,
  pub(crate) title_activity: Mutex<Option<(u32, bool)>>,
}

/// Where the foreground process group is read from.
#[cfg(unix)]
pub(crate) enum ForegroundSource {
  /// The pseudo-terminal of a program this process owns.
  Tty(std::fs::File),
  /// What the session host reported last; zero while unknown.
  Reported(Arc<std::sync::atomic::AtomicU32>),
}

#[cfg(unix)]
impl ForegroundActivity {
  /// Read the PTY's foreground process group without querying the terminal view.
  fn group_id(&self) -> Option<u32> {
    match &self.source {
      ForegroundSource::Tty(tty) => rustix::termios::tcgetpgrp(tty).ok().map(|group| group.as_raw_pid() as u32),
      ForegroundSource::Reported(group) => Some(group.load(std::sync::atomic::Ordering::Acquire)).filter(|group| *group != 0),
    }
  }

  /// Update the activity observation when the shell or foreground program changes its title.
  fn observe_title(&self, title: &str) {
    // Codex and Claude Code show a standalone Braille frame while working. It disappears (Codex) or becomes
    // a static mark such as "✳" (Claude Code) when the task ends, though the program keeps the foreground.
    let working = title.split_whitespace().any(|part| {
      let mut chars = part.chars();
      matches!((chars.next(), chars.next()), (Some('\u{2800}'..='\u{28ff}'), None))
    });
    let idle = title.starts_with('✳');
    let waiting = title.contains("[ ! ] Action Required") || title.contains("[ . ] Action Required");
    let mut activity = self.title_activity.lock().unwrap_or_else(|error| error.into_inner());
    if !working && !waiting && !idle && activity.is_none() {
      return;
    }
    let Some(group) = self.group_id() else { return };
    if working || waiting || idle || activity.is_some_and(|(tracked_group, _)| tracked_group == group) {
      *activity = Some((group, working));
    }
  }

  /// Whether the group reports its work in the title, as assistants that hold a conversation do.
  fn is_conversation(&self, group: u32) -> bool {
    self.title_activity.lock().unwrap_or_else(|error| error.into_inner()).is_some_and(|(tracked_group, _)| tracked_group == group)
  }

  /// Use the tracking state for the requested group to decide whether foreground work is active.
  fn is_working(&self, group: u32) -> bool {
    self.title_activity.lock().unwrap_or_else(|error| error.into_inner()).is_none_or(|(tracked_group, working)| tracked_group != group || working)
  }
}

impl EventListener for Proxy {
  /// Translate emulator notifications into session events and coordinate child-exit delivery.
  fn send_event(&self, event: Event) {
    match event {
      Event::Wakeup => (self.notify)(SessionEvent::Wakeup),
      Event::Bell => (self.notify)(SessionEvent::Bell),
      Event::Title(title) => self.send_title(title),
      Event::ResetTitle => self.send_title(String::new()),
      Event::ClipboardStore(_, text) => (self.notify)(SessionEvent::ClipboardStore(text)),
      // ChildExit arrives before the PTY's remaining output is drained. Term::exit sends Exit
      // after that drain, so consumers can safely read the final screen before closing the pane.
      Event::ChildExit(status) => {
        #[cfg(unix)]
        use std::os::unix::process::ExitStatusExt as _;

        let code = status.code();
        #[cfg(unix)]
        let code = code.or_else(|| status.signal().map(|signal| 128 + signal));
        *self.exit_code.lock().unwrap_or_else(|error| error.into_inner()) = code;
      }
      Event::Exit => {
        let code = *self.exit_code.lock().unwrap_or_else(|error| error.into_inner());
        (self.notify)(SessionEvent::Exit(code));
      }
      // Replies the program asked for, such as cursor position reports.
      Event::PtyWrite(text) => {
        // The session host answers these itself for its terminals; a second answer would reach the program as typed text.
        if let Some(link @ Link::Local(_)) = self.sender.get() {
          link.input(text.into_bytes().into());
        }
      }
      Event::ColorRequest(index, format) => {
        let palette = self.palette.lock().unwrap_or_else(|error| error.into_inner());
        let color = match index {
          0..=255 => palette.indexed(index as u8),
          index if index == NamedColor::Background as usize => palette.background,
          _ => palette.foreground,
        };
        if let Some(link) = self.sender.get() {
          link.input(format(alacritty_terminal::vte::ansi::Rgb { r: color.r, g: color.g, b: color.b }).into_bytes().into());
        }
      }
      _ => {}
    }
  }
}

impl Proxy {
  /// Record a new title for activity tracking and forward it to the view.
  fn send_title(&self, title: String) {
    if self.commands.lock().unwrap_or_else(|error| error.into_inner()).observe(&title) {
      return;
    }
    #[cfg(unix)]
    if let Some(foreground) = &self.foreground {
      foreground.observe_title(&title);
    }
    (self.notify)(SessionEvent::Title(title));
  }
}

/// Supplies the grid dimensions used when creating the terminal emulator.
pub(crate) struct Size {
  pub(crate) columns: usize,
  pub(crate) lines: usize,
}

impl Dimensions for Size {
  fn total_lines(&self) -> usize {
    self.lines
  }

  fn screen_lines(&self) -> usize {
    self.lines
  }

  fn columns(&self) -> usize {
    self.columns
  }
}

/// A running shell attached to a pseudo-terminal.
pub struct Session {
  #[cfg(unix)]
  pub(crate) exit_code: Arc<Mutex<Option<i32>>>,
  pub(crate) term: Arc<FairMutex<Term<Proxy>>>,
  pub(crate) sender: Link,
  /// Written by the threads that talk to the session host.
  pub(crate) input_state: Arc<Mutex<InputState>>,
  pub(crate) palette: Arc<Mutex<Palette>>,
  /// What the shell integration reported.
  pub(crate) commands: Arc<Mutex<CommandLog>>,
  /// The values given to the shell, removed from exported output.
  pub(crate) secrets: Vec<String>,
  /// What the last snapshot was made of.
  pub(crate) rows: Mutex<RowCache>,
  #[cfg(unix)]
  pub(crate) child_id: u32,
  #[cfg(unix)]
  pub(crate) foreground: Option<Arc<ForegroundActivity>>,
  /// Present for a shell started through `login`, and filled with the shell's own process id once it is found. All probes share
  /// it, because finding the id starts system programs.
  #[cfg(target_os = "macos")]
  pub(crate) login_shell_id: Option<Arc<OnceLock<u32>>>,
  // Only read by the directory tracking, which exists where the shell's directory can be asked for.
  #[cfg(unix)]
  pub(crate) notify: Notify,
  #[cfg(unix)]
  pub(crate) directory_refresh: Arc<Mutex<DirectoryRefresh>>,
  /// Set while releasing this session must not end its hosted program.
  #[cfg(unix)]
  pub(crate) leave_running: std::sync::atomic::AtomicBool,
}

/// Keeps the state needed to update the shell's working directory.
#[cfg(unix)]
#[derive(Default)]
pub(crate) struct DirectoryRefresh {
  running: bool,
  pending: bool,
  closed: bool,
}

impl Session {
  /// Starts the shell. `notify` is called from a background thread whenever
  /// something happens; it must be cheap and must not block.
  pub fn spawn(
    options: SessionOptions,
    columns: usize,
    lines: usize,
    notify: impl Fn(SessionEvent) + Send + Sync + 'static,
  ) -> std::io::Result<Self> {
    tty::setup_env();
    let (columns, lines) = (columns.max(2), lines.max(1));
    let palette = Arc::new(Mutex::new(options.palette.unwrap_or_else(Palette::dark)));
    #[cfg(target_os = "macos")]
    let starts_through_login = options.program.is_none();
    // The caller's variables are the values an export must not repeat.
    let secrets: Vec<String> = options.environment.iter().map(|(_, value)| value.clone()).collect();
    // The caller's variables come first so the terminal's own (`TERM` and friends) cannot be overridden by them.
    let mut environment: HashMap<String, String> = options.environment.into_iter().collect();
    environment.extend(child_environment());
    let program = options.program.as_ref().map(|(program, _)| program.as_str());
    let commands = Arc::new(Mutex::new(command_log(program, options.integration.as_deref(), &mut environment)));
    let pty_options = Options {
      shell: options.program.map(|(program, args)| Shell::new(program, args)),
      working_directory: options.working_directory,
      env: environment,
      ..Options::default()
    };
    let pty = tty::new(&pty_options, window_size(columns, lines), 0)?;
    #[cfg(unix)]
    let child_id = pty.child().id();
    #[cfg(unix)]
    let foreground =
      pty.file().try_clone().ok().map(|tty| Arc::new(ForegroundActivity { source: ForegroundSource::Tty(tty), title_activity: Mutex::new(None) }));
    let proxy = Proxy {
      exit_code: Arc::default(),
      notify: Arc::new(notify),
      sender: Arc::new(OnceLock::new()),
      palette: palette.clone(),
      commands: commands.clone(),
      #[cfg(unix)]
      foreground: foreground.clone(),
    };
    let term = Arc::new(FairMutex::new(Term::new(
      Config { scrolling_history: options.scrollback.unwrap_or(DEFAULT_SCROLLBACK).min(MAX_SCROLLBACK), ..Config::default() },
      &Size { columns, lines },
      proxy.clone(),
    )));
    // Drain on exit reads what the program wrote just before it exited. On macOS that reaches the screen; on Linux and Windows the
    // last lines can still be lost (a known limit, see the platform guide).
    let event_loop = EventLoop::new(term.clone(), proxy.clone(), pty, true, false)?;
    let sender = event_loop.channel();
    let sender = Link::Local(sender);
    let _ = proxy.sender.set(sender.clone());
    event_loop.spawn();
    Ok(Self {
      #[cfg(unix)]
      exit_code: proxy.exit_code.clone(),
      term,
      sender,
      input_state: Arc::default(),
      palette,
      commands,
      secrets,
      rows: Mutex::default(),
      #[cfg(unix)]
      child_id,
      #[cfg(unix)]
      foreground,
      // A shell without a program of its own is started through `login`.
      #[cfg(target_os = "macos")]
      login_shell_id: starts_through_login.then(Arc::default),
      #[cfg(unix)]
      leave_running: Default::default(),
      #[cfg(unix)]
      notify: proxy.notify.clone(),
      #[cfg(unix)]
      directory_refresh: Arc::new(Mutex::new(DirectoryRefresh::default())),
    })
  }

  /// A background-safe check for a job that has taken control of the shell's terminal and is working.
  pub fn foreground_job_probe(&self) -> Option<impl Fn() -> bool + Clone + Send + 'static> {
    #[cfg(unix)]
    {
      let group = self.foreground_group_probe()?;
      let foreground = self.foreground.clone()?;
      Some(move || group().is_some_and(|group| foreground.is_working(group)))
    }
    #[cfg(not(unix))]
    {
      None::<fn() -> bool>
    }
  }

  /// A background-safe check of whether a process group holds a conversation with an assistant.
  pub fn conversation_probe(&self) -> Option<impl Fn(u32) -> bool + Clone + Send + 'static> {
    #[cfg(unix)]
    {
      let foreground = self.foreground.clone()?;
      Some(move |group| foreground.is_conversation(group))
    }
    #[cfg(not(unix))]
    {
      None::<fn(u32) -> bool>
    }
  }

  /// Whether the program last said in its title that it works, for a terminal that runs one program such as an assistant;
  /// `None` while it has said nothing of the kind.
  pub fn reported_work(&self) -> Option<bool> {
    #[cfg(unix)]
    {
      self.foreground.as_ref()?.title_activity.lock().unwrap_or_else(|error| error.into_inner()).map(|(_, working)| working)
    }
    #[cfg(not(unix))]
    {
      None
    }
  }

  /// A background-safe read of the process group that has taken control of the shell's terminal, whether it works or waits.
  /// An idle shell owns the foreground process group itself.
  pub fn foreground_group_probe(&self) -> Option<impl Fn() -> Option<u32> + Clone + Send + 'static> {
    #[cfg(unix)]
    {
      let foreground = self.foreground.clone()?;
      let child_id = self.child_id;
      #[cfg(target_os = "macos")]
      let login_shell_id = self.login_shell_id.clone();
      Some(move || {
        let group_id = foreground.group_id()?;
        if group_id == child_id {
          return None;
        }
        #[cfg(target_os = "macos")]
        if let Some(shell_id) = &login_shell_id {
          let id = shell_id.get().copied().unwrap_or_else(|| macos_shell_id(child_id));
          if id == child_id {
            // The real shell may not exist yet while login is starting.
            return None;
          }
          let _ = shell_id.set(id);
          if group_id == id {
            return None;
          }
        }
        Some(group_id)
      })
    }
    #[cfg(not(unix))]
    {
      None::<fn() -> Option<u32>>
    }
  }

  /// Stops the shell and everything it started.
  #[cfg(unix)]
  pub fn terminate(&self) -> std::io::Result<()> {
    use rustix::process::{kill_process_group, Pid, Signal};

    // The host ends a program it owns and reports the exit back.
    if let Link::Hosted(sender) = &self.sender {
      return sender.send(crate::hosted::Request::Close(None)).map_err(|_| std::io::Error::other("The terminal is already closed."));
    }

    let exit = self.exit_code.lock().unwrap_or_else(|error| error.into_inner());
    if exit.is_some() {
      return Ok(());
    }
    let pid = Pid::from_raw(self.child_id as i32).ok_or_else(|| std::io::Error::other("The terminal has no child process."))?;
    match kill_process_group(pid, Signal::KILL) {
      Err(rustix::io::Errno::SRCH) => Ok(()),
      result => result.map_err(Into::into),
    }
  }

  /// Stops the shell: shutting the event loop down closes the pseudo-console, which ends the shell and the programs it started.
  #[cfg(windows)]
  pub fn terminate(&self) -> std::io::Result<()> {
    let Link::Local(sender) = &self.sender;
    sender.send(Msg::Shutdown).map_err(|_| std::io::Error::other("The terminal is already closed."))
  }

  /// Queue input bytes for the terminal's PTY writer.
  pub fn write(&self, bytes: impl Into<std::borrow::Cow<'static, [u8]>>) {
    self.sender.input(bytes.into());
    // Typing returns the view to the live output.
    self.term.lock().scroll_display(Scroll::Bottom);
  }

  /// Whether input reaches the program.
  pub fn input_state(&self) -> InputState {
    *self.input_state.lock().unwrap_or_else(|error| error.into_inner())
  }

  /// Accepts input again after some was not delivered. What was typed in between stays discarded.
  pub fn resume_input(&self) {
    #[cfg(unix)]
    if let Link::Hosted(sender) = &self.sender {
      let _ = sender.send(crate::hosted::Request::Resume);
    }
  }

  /// Takes a hosted terminal back from the window that has control of it.
  pub fn take_control(&self) {
    #[cfg(unix)]
    if let Link::Hosted(sender) = &self.sender {
      let _ = sender.send(crate::hosted::Request::TakeControl);
    }
  }

  /// Sends a report the program asked for, such as a mouse event, without leaving the history view.
  pub fn report(&self, bytes: impl Into<std::borrow::Cow<'static, [u8]>>) {
    self.sender.input(bytes.into());
  }

  /// Scrolls the history view by one screen; returns whether the viewport changed.
  pub fn scroll_page(&self, up: bool) -> bool {
    let mut term = self.term.lock();
    let previous = term.grid().display_offset();
    term.scroll_display(if up { Scroll::PageUp } else { Scroll::PageDown });
    term.grid().display_offset() != previous
  }

  /// The commands the shell ran, oldest first. Empty without shell integration.
  pub fn commands(&self) -> Vec<CommandRecord> {
    self.commands.lock().unwrap_or_else(|error| error.into_inner()).records()
  }

  /// The key of the shell integration marks, copied so the terminal is not locked while the command log is.
  fn nonce(&self) -> String {
    self.commands.lock().unwrap_or_else(|error| error.into_inner()).nonce().to_owned()
  }

  /// Where the commands still in the buffer are, oldest first. Empty without shell integration.
  pub fn command_blocks(&self) -> Vec<CommandBlock> {
    let nonce = self.nonce();
    blocks::blocks(&self.term.lock(), &nonce)
  }

  /// What command `number` printed; `None` once its lines left the history or were cleared.
  pub fn block_output(&self, number: u64) -> Option<String> {
    let nonce = self.nonce();
    let term = self.term.lock();
    let block = blocks::blocks(&term, &nonce).into_iter().find(|block| block.number == number)?;
    // The output ends inside a row when the next prompt followed it without a newline.
    let end = match block.end_column {
      0 => (block.output < block.end).then(|| Point::new(Line(block.end - 1), Column(term.columns() - 1))),
      column => (block.output <= block.end).then(|| Point::new(Line(block.end), Column(column - 1))),
    };
    let Some(end) = end else { return Some(String::new()) };
    let start = Point::new(Line(block.output), Column(0));
    Some(term.bounds_to_string(start, end).trim_end().to_owned())
  }

  /// Scrolls so the command line of `number` is at the top; returns whether it is still in the buffer.
  pub fn reveal_command(&self, number: u64) -> bool {
    let Some(block) = self.command_blocks().into_iter().find(|block| block.number == number) else { return false };
    self.scroll_to((-block.line).max(0) as usize);
    true
  }

  /// Scrolls to the command line before (`up`) or after the top of the view. Past the last one it returns to the live screen.
  /// Returns whether the view moved.
  pub fn scroll_to_adjacent_command(&self, up: bool) -> bool {
    let blocks = self.command_blocks();
    if blocks.is_empty() {
      return false;
    }
    let top = -(self.term.lock().grid().display_offset() as i32);
    let target = if up {
      blocks.iter().rev().find(|block| block.line < top).map(|block| block.line)
    } else {
      blocks.iter().find(|block| block.line > top).map(|block| block.line)
    };
    match target {
      Some(line) => self.scroll_to((-line).max(0) as usize),
      None => !up && self.scroll_to(0),
    }
  }

  /// The last line with text on the live screen, to tell what a program is doing without opening its terminal.
  pub fn last_line(&self) -> Option<String> {
    let term = self.term.lock();
    (0..term.screen_lines() as i32)
      .rev()
      .map(|line| row_cells(&term, line).iter().map(|cell| cell.character).collect::<String>().trim().to_owned())
      .find(|line| !line.is_empty())
  }

  /// The history and the screen as text, with secrets removed, ready to be saved. Wrapped rows are joined.
  pub fn redacted_text(&self) -> String {
    let text = {
      let term = self.term.lock();
      let start = Point::new(Line(-(term.grid().history_size() as i32)), Column(0));
      let end = Point::new(Line(term.screen_lines() as i32 - 1), Column(term.columns() - 1));
      term.bounds_to_string(start, end)
    };
    crate::redact(&format!("{}\n", text.trim_end()), &self.secrets)
  }

  /// The last `lines` rows of the history and screen as text, with secrets removed. Only those rows are read, so that looking
  /// again and again costs the same however long the history is.
  pub fn redacted_tail(&self, lines: usize) -> String {
    let text = {
      let term = self.term.lock();
      let bottom = term.screen_lines() as i32 - 1;
      // Blank rows below the last output would otherwise push that output out of what is read.
      let last = (-(term.grid().history_size() as i32)..=bottom)
        .rev()
        .find(|line| row_cells(&term, *line).iter().any(|cell| !cell.character.is_whitespace()))
        .unwrap_or(bottom);
      let first = (last - lines.saturating_sub(1) as i32).max(-(term.grid().history_size() as i32));
      term.bounds_to_string(Point::new(Line(first), Column(0)), Point::new(Line(last), Column(term.columns() - 1)))
    };
    crate::redact(text.trim_end(), &self.secrets)
  }

  /// The newest `history` rows above the live screen and the screen itself, styled and with secrets removed. Only those rows
  /// are read, so asking again costs the same however long the history is.
  pub fn styled_tail(&self, history: usize, palette: &Palette) -> StyledTail {
    let term = self.term.lock();
    let grid = term.grid();
    let (columns, screen) = (term.columns(), term.screen_lines() as i32);
    let first = -(history.min(grid.history_size()) as i32);
    let cursor = term.renderable_content().cursor;
    let cursor =
      (cursor.shape != alacritty_terminal::vte::ansi::CursorShape::Hidden).then(|| ((cursor.point.line.0 - first) as usize, cursor.point.column.0));
    let mut rows = Vec::new();
    let mut wrapped = Vec::new();
    for line in first..screen {
      let row = &grid[Line(line)];
      let mut glyphs: Vec<Glyph> = (0..columns).map(|column| glyph_of(&row[Column(column)], palette)).collect();
      let wraps = row[Column(columns - 1)].flags.contains(Flags::WRAPLINE);
      // Blank cells at the end draw nothing, so they are not sent.
      while !wraps && glyphs.last().is_some_and(|glyph| matches!(glyph.character, ' ' | '\u{200b}') && glyph.background.is_none()) {
        glyphs.pop();
      }
      rows.push(spans(&glyphs));
      wrapped.push(wraps);
    }
    let history_size = grid.history_size();
    drop(term);
    redact_rows(&mut rows, &wrapped, &self.secrets, palette);
    // Empty rows below the cursor are only the unused part of the screen.
    let keep = cursor.map_or(0, |(row, _)| row + 1);
    while rows.len() > keep && rows.last().is_some_and(Vec::is_empty) {
      rows.pop();
    }
    StyledTail { rows, cursor, columns, lines: screen as usize, history_size }
  }

  /// Erases the scrollback history and returns to the live screen.
  pub fn clear_history(&self) {
    self.term.lock().grid_mut().clear_history();
  }

  /// Reads the shell's working directory right now. Blocks briefly, so it is meant for moments
  /// like quitting, not for every frame.
  pub fn current_directory(&self) -> Option<PathBuf> {
    #[cfg(unix)]
    {
      shell_directory(self.child_id).filter(|path| path.is_dir())
    }
    #[cfg(not(unix))]
    {
      None
    }
  }

  /// Refreshes the shell's working directory without blocking the interface.
  pub fn refresh_directory(&self) {
    #[cfg(unix)]
    {
      let mut state = self.directory_refresh.lock().unwrap_or_else(|error| error.into_inner());
      state.pending = true;
      if state.running {
        return;
      }
      state.running = true;
      drop(state);
      let id = self.child_id;
      let notify = self.notify.clone();
      let refresh = self.directory_refresh.clone();
      std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_millis(300));
        {
          let mut state = refresh.lock().unwrap_or_else(|error| error.into_inner());
          if state.closed {
            return;
          }
          state.pending = false;
        }
        let directory = shell_directory(id);
        let mut state = refresh.lock().unwrap_or_else(|error| error.into_inner());
        if state.closed {
          return;
        }
        // A request that came in during the read starts another round, but never holds back what was just read: a stream of
        // requests would otherwise leave the directory unreported for as long as it lasts.
        let again = state.pending;
        state.running = again;
        drop(state);
        if let Some(directory) = directory.filter(|path| path.is_dir()) {
          notify(SessionEvent::Directory(directory));
        }
        if !again {
          return;
        }
      });
    }
  }

  /// Resizes the terminal and the PTY. Returns whether the size changed.
  pub fn resize(&self, columns: usize, lines: usize) -> bool {
    let (columns, lines) = (columns.max(2), lines.max(1));
    let mut term = self.term.lock();
    if term.columns() == columns && term.screen_lines() == lines {
      return false;
    }
    if columns > term.columns() && !term.mode().contains(TermMode::ALT_SCREEN) {
      unwrap_shell_prompt_padding(&mut term);
    }
    term.resize(Size { columns, lines });
    drop(term);
    self.sender.resize(columns, lines);
    true
  }

  /// Scrolls the history view; positive lines go back in time.
  pub fn scroll(&self, lines: i32) -> bool {
    let mut term = self.term.lock();
    let previous = term.grid().display_offset();
    term.scroll_display(Scroll::Delta(lines));
    term.grid().display_offset() != previous
  }

  /// Locate the viewport in the full history without building a render snapshot.
  pub fn selection_viewport(&self) -> (usize, usize, usize) {
    let term = self.term.lock();
    let grid = term.grid();
    (grid.history_size() - grid.display_offset(), term.columns(), term.screen_lines())
  }

  /// The cells from the start of the history to the end of the screen, as a selection of everything.
  pub fn whole_selection(&self) -> ((usize, usize), (usize, usize)) {
    let term = self.term.lock();
    let grid = term.grid();
    ((0, 0), (grid.history_size() + term.screen_lines() - 1, term.columns()))
  }

  /// Read selected cells from the full history, with an exclusive end column.
  pub fn selection_text(&self, (first, from): (usize, usize), (last, to): (usize, usize)) -> String {
    let term = self.term.lock();
    let history = term.grid().history_size();
    let rows = history + term.screen_lines();
    let columns = term.columns();
    let start = first.min(rows) * columns + from.min(columns);
    let end = (last.min(rows) * columns + to.min(columns)).min(rows * columns);
    if start >= end {
      return String::new();
    }
    // Alacritty uses an inclusive endpoint and negative row numbers for history.
    let point = |cell| Point::new(Line((cell / columns) as i32 - history as i32), Column(cell % columns));
    term.bounds_to_string(point(start), point(end - 1)).trim_end_matches('\n').to_owned()
  }

  /// Finds `query` in the whole buffer, history included, oldest hit first.
  pub fn find(&self, query: &str, case_sensitive: bool) -> Vec<Match> {
    let query = fold_query(query, case_sensitive);
    let term = self.term.lock();
    let top = -(term.grid().history_size() as i32);
    (top..term.screen_lines() as i32)
      .flat_map(|line| find_in_row(&row_cells(&term, line), &query, case_sensitive).into_iter().map(move |(start, end)| Match { line, start, end }))
      .collect()
  }

  /// Find regular expression matches throughout the buffer, including scrollback.
  pub fn find_regex(&self, query: &str, case_sensitive: bool) -> Result<Vec<Match>, regex::Error> {
    // Compile before locking the terminal so invalid patterns do not block output processing.
    let regex = regex::RegexBuilder::new(query).case_insensitive(!case_sensitive).build()?;
    let term = self.term.lock();
    let top = -(term.grid().history_size() as i32);
    Ok(
      (top..term.screen_lines() as i32)
        .flat_map(|line| find_regex_in_row(&row_cells(&term, line), &regex).into_iter().map(move |(start, end)| Match { line, start, end }))
        .collect(),
    )
  }

  /// The hits on the visible screen, with `current` marked.
  pub fn highlights(&self, query: &str, case_sensitive: bool, current: Option<Match>) -> Vec<Highlight> {
    let query = fold_query(query, case_sensitive);
    let term = self.term.lock();
    let offset = term.grid().display_offset() as i32;
    (0..term.screen_lines())
      .flat_map(|row| {
        let line = row as i32 - offset;
        find_in_row(&row_cells(&term, line), &query, case_sensitive).into_iter().map(move |(start, end)| Highlight {
          line: row,
          start,
          end,
          current: current == Some(Match { line, start, end }),
        })
      })
      .collect()
  }

  /// Scrolls so `hit` is on screen, in the middle when it was out of view. Returns whether the viewport moved.
  pub fn reveal(&self, hit: Match) -> bool {
    let mut term = self.term.lock();
    let (offset, lines) = (term.grid().display_offset() as i32, term.screen_lines() as i32);
    if (0..lines).contains(&(hit.line + offset)) {
      return false;
    }
    let target = (lines / 2 - hit.line).clamp(0, term.grid().history_size() as i32);
    term.scroll_display(Scroll::Delta(target - offset));
    true
  }

  /// Moves to a history offset, returning whether the viewport changed.
  pub fn scroll_to(&self, offset: usize) -> bool {
    let mut term = self.term.lock();
    let previous = term.grid().display_offset();
    let target = offset.min(term.grid().history_size());
    let delta = (target as i64 - previous as i64).clamp(i32::MIN as i64, i32::MAX as i64) as i32;
    term.scroll_display(Scroll::Delta(delta));
    term.grid().display_offset() != previous
  }

  /// Snapshot terminal modes used for input encoding.
  pub fn modes(&self) -> Modes {
    let mode = *self.term.lock().mode();
    Modes {
      app_cursor: mode.contains(TermMode::APP_CURSOR),
      bracketed_paste: mode.contains(TermMode::BRACKETED_PASTE),
      mouse_click: mode.contains(TermMode::MOUSE_REPORT_CLICK),
      mouse_drag: mode.contains(TermMode::MOUSE_DRAG),
      mouse_motion: mode.contains(TermMode::MOUSE_MOTION),
      sgr_mouse: mode.contains(TermMode::SGR_MOUSE),
      alt_screen: mode.contains(TermMode::ALT_SCREEN),
      alternate_scroll: mode.contains(TermMode::ALTERNATE_SCROLL),
      focus_reporting: mode.contains(TermMode::FOCUS_IN_OUT),
    }
  }

  /// Updates the colors reported to applications querying the terminal.
  pub fn set_palette(&self, palette: Palette) {
    *self.palette.lock().unwrap_or_else(|error| error.into_inner()) = palette;
  }

  /// The current screen, colored with `palette`. The terminal is locked only while the cells are copied out of it: spans and
  /// command states are made afterwards, so that output and input do not wait for them.
  pub fn snapshot(&self, palette: &Palette) -> Snapshot {
    // Read the key before the terminal is locked: the reader thread takes the two locks in the other order.
    let nonce = self.commands.lock().unwrap_or_else(|error| error.into_inner()).nonce().to_owned();
    // The row cache is taken before the terminal, and nothing else takes it, so the two cannot wait for each other.
    let mut cache = self.rows.lock().unwrap_or_else(|error| error.into_inner());
    let term = self.term.lock();
    let (columns, lines) = (term.columns(), term.screen_lines());
    let content = term.renderable_content();
    let offset = content.display_offset;
    let history_size = term.grid().history_size();
    let blank = Glyph { foreground: palette.foreground, ..Glyph::blank() };
    let mut glyphs = cache.scratch(columns * lines, &blank);
    let mut hyperlinks = HashMap::new();
    let mut last_link: Option<Arc<str>> = None;
    let mut wrapped = vec![false; lines];
    for indexed in content.display_iter {
      let line = indexed.point.line.0 + offset as i32;
      let column = indexed.point.column.0;
      if line < 0 || line as usize >= lines || column >= columns {
        continue;
      }
      let cell = indexed.cell;
      // The marks of the shell integration are not links for the person.
      if let Some(link) = cell.hyperlink().filter(|link| !link.uri().starts_with("si:")) {
        let target = match last_link.as_ref().filter(|last| ***last == *link.uri()) {
          Some(same) => same.clone(),
          None => Arc::from(link.uri()),
        };
        hyperlinks.insert((line as usize, column), target.clone());
        last_link = Some(target);
      }
      if cell.flags.contains(Flags::WRAPLINE) {
        wrapped[line as usize] = true;
      }
      glyphs[line as usize * columns + column] = if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
        // The wide character before it already fills both cells.
        Glyph { character: '\u{200b}', ..Glyph::blank() }
      } else {
        glyph_of(cell, palette)
      };
    }
    let cursor = alacritty_terminal::term::point_to_viewport(offset, content.cursor.point)
      .filter(|point| point.line < lines && point.column.0 < columns)
      .and_then(|point| {
        let shape = match content.cursor.shape {
          alacritty_terminal::vte::ansi::CursorShape::Hidden => return None,
          alacritty_terminal::vte::ansi::CursorShape::Underline => CursorShape::Underline,
          alacritty_terminal::vte::ansi::CursorShape::Beam => CursorShape::Beam,
          _ => CursorShape::Block,
        };
        Some(Cursor { line: point.line, column: point.column.0, shape })
      });
    // A command starts on the row whose mark differs from the row above.
    let top = -(history_size as i32);
    let mut above = None;
    let mut starts = Vec::new();
    if !nonce.is_empty() {
      let first = -(offset as i32);
      if first > top {
        above = blocks::row_number(&term, first - 1, &nonce).map(|(number, _)| number);
      }
      for row in 0..lines {
        let number = blocks::row_number(&term, row as i32 - offset as i32, &nonce).map(|(number, _)| number);
        if let Some(number) = number.filter(|number| above != Some(*number)) {
          starts.push((row, number));
        }
        above = number;
      }
    }
    drop(term);
    if let Some(cursor) = cursor.filter(|cursor| cursor.shape == CursorShape::Block) {
      glyphs[cursor.line * columns + cursor.column].invert(palette);
    }
    let lines = cache.spans(glyphs, columns);
    // Only commands that ran are shown.
    let marks = if starts.is_empty() {
      Vec::new()
    } else {
      let log = self.commands.lock().unwrap_or_else(|error| error.into_inner());
      starts.into_iter().filter_map(|(row, number)| log.status_of(number).map(|status| BlockMark { row, status })).collect()
    };
    Snapshot { lines, cursor, columns, scrolled: offset, history_size, hyperlinks, wrapped, blocks: marks }
  }
}

impl Drop for Session {
  /// Shut down the running child and session services when their owner is released.
  fn drop(&mut self) {
    #[cfg(unix)]
    {
      self.directory_refresh.lock().unwrap_or_else(|error| error.into_inner()).closed = true;
    }
    match &self.sender {
      Link::Local(sender) => {
        let _ = sender.send(Msg::Shutdown);
      }
      // Releasing a hosted terminal ends its program like any other, except while the app quits (then it is what survives) and for
      // one that was never shown.
      #[cfg(unix)]
      Link::Hosted(sender) => {
        if !crate::hosted::keeping() && !self.leave_running.load(std::sync::atomic::Ordering::Acquire) {
          let _ = sender.send(crate::hosted::Request::Close(None));
        }
        // Always last: the emulator itself holds a sender, so the thread that carries requests has to be told to stop.
        let _ = sender.send(crate::hosted::Request::Detach);
      }
    }
  }
}

/// Sets up the marks of the shell integration in `environment` when a script folder is given, and returns the log reading them.
fn command_log(program: Option<&str>, folder: Option<&std::path::Path>, environment: &mut HashMap<String, String>) -> CommandLog {
  let Some(folder) = folder else { return CommandLog::default() };
  let shell = program.map(str::to_owned).or_else(|| std::env::var("SHELL").ok()).unwrap_or_default();
  let key = nonce();
  let variables = integration_environment(&shell, folder, &key, environment);
  environment.extend(variables);
  CommandLog::new(key)
}

/// Everything a login shell started by another process needs: this process's variables, the caller's and the terminal's own,
/// with the shell integration when asked for.
#[cfg(unix)]
pub(crate) fn hosted_environment(options: &SessionOptions) -> (HashMap<String, String>, CommandLog) {
  tty::setup_env();
  let mut environment: HashMap<String, String> =
    std::env::vars_os().filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?))).collect();
  environment.extend(options.environment.iter().cloned());
  environment.extend(child_environment());
  let commands = command_log(None, options.integration.as_deref(), &mut environment);
  (environment, commands)
}

/// The environment every shell starts with.
fn child_environment() -> HashMap<String, String> {
  let mut environment = HashMap::from([
    // Do not advertise the terminal that launched the app to child programs.
    ("TERM_PROGRAM".to_owned(), ws_product::NAME.to_owned()),
    ("TERM_PROGRAM_VERSION".to_owned(), env!("CARGO_PKG_VERSION").to_owned()),
    // Remote hosts rarely know the `alacritty` terminfo entry that the emulator library prefers.
    ("TERM".to_owned(), "xterm-256color".to_owned()),
    ("COLORTERM".to_owned(), "truecolor".to_owned()),
  ]);
  // Apps started from Finder have no locale, which leaves shells unable to type or show non-ASCII text.
  let has_locale = ["LC_ALL", "LC_CTYPE", "LANG"].iter().any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()));
  if !has_locale {
    environment.insert("LANG".to_owned(), "en_US.UTF-8".to_owned());
  }
  environment
}

/// How one cell is drawn with `palette`, before the cursor is put on it.
fn glyph_of(cell: &Cell, palette: &Palette) -> Glyph {
  // The wide character before a spacer already fills both cells.
  if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
    return Glyph { character: '\u{200b}', ..Glyph::blank() };
  }
  let background = palette.resolve(cell.bg);
  let mut glyph = Glyph {
    character: if cell.flags.contains(Flags::HIDDEN) || cell.c == '\t' { ' ' } else { cell.c },
    foreground: palette.resolve(cell.fg),
    background: (background != palette.background).then_some(background),
    bold: cell.flags.contains(Flags::BOLD),
    italic: cell.flags.contains(Flags::ITALIC),
    underline: cell.flags.intersects(Flags::ALL_UNDERLINES),
    strikeout: cell.flags.contains(Flags::STRIKEOUT),
  };
  if cell.flags.contains(Flags::INVERSE) {
    glyph.invert(palette);
  }
  if cell.flags.contains(Flags::DIM) {
    glyph.foreground = glyph.foreground.faint_on(glyph.background.unwrap_or(palette.background));
  }
  glyph
}

/// Removes secrets from styled rows. A wrapped line is checked as one, so a secret cannot hide across the break; a line that
/// holds one is sent as plain text without it.
fn redact_rows(rows: &mut [Vec<Span>], wrapped: &[bool], secrets: &[String], palette: &Palette) {
  let mut start = 0;
  while start < rows.len() {
    let mut end = start;
    while end + 1 < rows.len() && wrapped[end] {
      end += 1;
    }
    let text: String = rows[start..=end].iter().flatten().map(|span| span.text.as_str()).collect();
    let clean = crate::redact(&text, secrets);
    if clean != text {
      let plain =
        Span { text: clean, foreground: palette.foreground, background: None, bold: false, italic: false, underline: false, strikeout: false };
      rows[start] = vec![plain];
      rows[start + 1..=end].iter_mut().for_each(Vec::clear);
    }
    start = end + 1;
  }
}

/// The characters of one row with the cells they cover; the filler cell after a wide character is left out.
fn row_cells(term: &Term<Proxy>, line: i32) -> Vec<RowCell> {
  let row = &term.grid()[Line(line)];
  (0..term.columns())
    .filter_map(|column| {
      let cell = &row[Column(column)];
      if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
        return None;
      }
      Some(RowCell { character: cell.c, column, width: if cell.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 } })
    })
    .collect()
}

/// Translate cell geometry into the dimensions supplied to the PTY.
fn window_size(columns: usize, lines: usize) -> WindowSize {
  WindowSize { num_lines: lines as u16, num_cols: columns as u16, cell_width: 1, cell_height: 1 }
}

/// How long a question to the system about a shell may take; the answer is only a convenience.
#[cfg(target_os = "macos")]
const PROBE_LIMIT: std::time::Duration = std::time::Duration::from_secs(2);

/// Ask the operating system for the working directory of the shell process.
#[cfg(unix)]
fn shell_directory(id: u32) -> Option<PathBuf> {
  #[cfg(target_os = "macos")]
  {
    // The pty child is `/usr/bin/login`, which runs the shell as its own child. `login` is
    // privileged, so its directory cannot be read, and it never changes anyway.
    let id = macos_shell_id(id);
    ws_process::run(&ws_process::Invocation::new("/usr/sbin/lsof").args(["-a", "-p", &id.to_string(), "-d", "cwd", "-Fn"]).timeout(PROBE_LIMIT), None)
      .ok()
      .map(|output| output.stdout)
      .and_then(|text| text.lines().find_map(|line| line.strip_prefix('n').map(PathBuf::from)))
  }
  #[cfg(not(target_os = "macos"))]
  {
    std::fs::read_link(format!("/proc/{id}/cwd")).ok()
  }
}

/// The shell's process id: the first child when `id` is `login`, otherwise `id` itself.
#[cfg(target_os = "macos")]
fn macos_shell_id(id: u32) -> u32 {
  let run = |program: &str, args: &[&str]| {
    ws_process::run(&ws_process::Invocation::new(program).args(args.iter().copied()).timeout(PROBE_LIMIT), None).ok().map(|output| output.stdout)
  };
  let is_login = run("/bin/ps", &["-o", "comm=", "-p", &id.to_string()]).is_some_and(|name| name.trim().ends_with("/login"));
  if !is_login {
    return id;
  }
  run("/usr/bin/pgrep", &["-P", &id.to_string()]).and_then(|text| text.lines().next().and_then(|line| line.trim().parse().ok())).unwrap_or(id)
}

/// Cuts soft wraps caused by a shell's inverse-video end-of-line prompt marker.
///
/// The spaces after the marker can wrap before zsh writes the next prompt at column zero.
/// Ordinary spacing inside formatted output keeps its soft wrap so the emulator can reflow it.
fn unwrap_shell_prompt_padding<T>(term: &mut Term<T>) {
  let last = Column(term.columns() - 1);
  let top = -(term.grid().history_size() as i32);
  for line in top..term.screen_lines() as i32 {
    let row = &mut term.grid_mut()[Line(line)];
    if !row[last].flags.contains(Flags::WRAPLINE) || row[last].c != ' ' {
      continue;
    }
    let marker = (0..last.0).rev().map(|column| &row[Column(column)]).find(|cell| cell.c != ' ');
    if marker.is_some_and(|cell| matches!(cell.c, '%' | '#') && cell.flags.contains(Flags::INVERSE)) {
      row[last].flags.remove(Flags::WRAPLINE);
    }
  }
}

/// The name of the program that leads a process group, as a person would call it; `None` when the system does not tell.
pub fn program_name(group: u32) -> Option<String> {
  #[cfg(unix)]
  {
    let invocation = ws_process::Invocation::new("/bin/ps").args(["-o", "command=", "-p", &group.to_string()]).timeout(NAME_LIMIT);
    command_name(&ws_process::run(&invocation, None).ok()?.stdout)
  }
  #[cfg(not(unix))]
  {
    let _ = group;
    None
  }
}

/// How long the system may take to name a program.
#[cfg(unix)]
const NAME_LIMIT: std::time::Duration = std::time::Duration::from_secs(2);

/// The program a command line runs. An interpreter is named after the script it was given.
pub fn command_name(command: &str) -> Option<String> {
  let file = |word: &str| word.rsplit('/').next().unwrap_or(word).trim_start_matches('-').to_string();
  let mut words = command.split_whitespace();
  let program = file(words.next()?);
  if matches!(program.as_str(), "node" | "bun" | "deno" | "python" | "python3" | "ruby") {
    if let Some(script) = words.find(|word| !word.starts_with('-')).filter(|word| word.contains('/')) {
      let script = file(script);
      return Some(script.strip_suffix(".js").unwrap_or(&script).to_string());
    }
  }
  Some(program).filter(|name| !name.is_empty())
}
