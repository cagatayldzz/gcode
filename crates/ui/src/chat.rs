//! The screen of one conversation: the messages, the requests waiting for an answer, and the box the next message is written in.

mod cite;
mod completion;
mod follow;
mod selection;
mod summary;

use crate::mentions::{is_picture, readable_title, split_pictures};
use crate::{
  activity_state::age,
  assistants::{configured, named, Assistant},
  components::status_look,
  message_box::{attach_button, message_card_with},
  model_card::{options_button, options_card, AgentModels, CardAction, CardView, OnAction, Options},
  settings::SettingsModel,
  theme::{colors, FONT_SIZE, FONT_SIZE_SM},
};
use futures::{channel::mpsc::UnboundedReceiver, StreamExt as _};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Copy, Cut, Enter, Escape, InputEvent, InputState, MoveDown, MoveUp, Paste, SelectAll, TextareaState},
    label::Label,
    menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenuItem},
    progress::Progress,
    scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode},
    tooltip::Tooltip,
    v_flex, ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _,
  },
  prelude::*,
  *,
};
use std::{
  collections::HashSet,
  path::{Path, PathBuf},
  rc::Rc,
  time::{Duration, SystemTime, UNIX_EPOCH},
};
use ws_conversation::{
  allow_always_line, allow_line, answers_line, deny_line, initialize_line, interrupt_line, questions_of, save, user_line, with_references,
  written_in, Command, Conversation, Event, Item, Process, Request, Start, Status, PLAN_TOOL, QUESTION_TOOL,
};

/// What the workspace does for a conversation.
pub(crate) enum ChatEvent {
  /// A message waits and there is no process: the workspace decides how to start one.
  Connect,
  /// The user asked to see the changes of the folder the conversation works in.
  Review,
  /// The user asked to read a file named in the summary.
  Open(PathBuf),
  /// What a list of conversations shows about this one changed.
  Changed,
  /// The terminal drawer under the conversation was opened or closed: the workspace makes sure a shell is there to show.
  TerminalToggled,
  /// The user approved the conversation, or took the approval back.
  Status(ws_conversation::Status),
  /// The user starred a model or took a star away, by its key.
  Favorite(String),
}

/// One conversation and its process.
pub(crate) struct Chat {
  pub conversation: Conversation,
  /// Where conversations are saved.
  store: PathBuf,
  /// The profile's settings, for what the user changed on the assistant.
  settings: Entity<SettingsModel>,
  process: Option<Process>,
  /// Messages sent before the process was there.
  queued: Vec<String>,
  input: Entity<TextareaState>,
  scroll: ScrollHandle,
  /// Whether the list stays at its end as it grows, and where it was scrolled when last drawn (see `follow.rs`).
  following: bool,
  last_offset: Pixels,
  /// The turns whose tool calls the user unfolded, by the position of their first entry.
  open_turns: HashSet<usize>,
  /// The thoughts the user unfolded, by their position.
  open_thoughts: HashSet<usize>,
  /// The commands the running assistant listed.
  commands: Vec<Command>,
  /// Messages written while the assistant was at work, sent one at a time as it finishes.
  later: Vec<String>,
  /// The options picked for the questions of a request, by request and question.
  picks: HashSet<(String, usize, usize)>,
  /// How often the program had been updated when the running process was started.
  program_version: u64,
  options_open: bool,
  /// What is open inside that card.
  card: CardView,
  /// The field that filters the models in the card of the model button.
  model_search: Entity<InputState>,
  /// The text of the answer the next message replies to.
  replying: Option<String>,
  /// Text just selected in an answer and where the pointer let it go; the bar with *Cite* shows there.
  selected: Option<(String, Point<Pixels>)>,
  /// The card for the comment on a quote, while it is open, and its field.
  commenting: Option<selection::Commenting>,
  comment: Entity<TextareaState>,
  _comment: Subscription,
  /// The quotes that go with the next message.
  cites: Vec<cite::Cite>,
  /// The panel at the right, whether its written files are unfolded and whether all attached ones show.
  summary_open: bool,
  /// The id of the copy button that was just pressed, which shows a check until `copied_reset` puts the copy icon back.
  copied: Option<SharedString>,
  copied_reset: Option<Task<()>>,
  /// The pictures dropped on the conversation, which go with the next message, and the one shown large.
  images: Vec<PathBuf>,
  /// The files and folders attached to the next message, each with whether it is a folder; they show as chips above the text.
  attachments: Vec<(PathBuf, bool)>,
  /// The list open above the box while a marker is being typed.
  completion: Option<Completion>,
  /// The files of the project, for the list after `@`; empty until the scan ends.
  files: Vec<PathBuf>,
  /// The skills on disk, read when the list after `$` first opens.
  skills: Option<Vec<completion::Skill>>,
  _scan: Option<Task<()>>,
  /// The scrolling of the list, so that the row the keys are on stays in view.
  completion_scroll: ScrollHandle,
  /// The picture shown large; the window draws it over everything, so it is read there.
  pub(crate) preview: Option<PathBuf>,
  /// The terminal drawer under the conversation, which the workspace fills, and the panel at the right edge.
  pub(crate) terminal_open: bool,
  /// The buttons the activity drawer adds at the end of the header (open in its place, close); `None` outside the drawer.
  pub(crate) drawer_actions: Option<std::rc::Rc<dyn Fn() -> AnyElement>>,
  pub(crate) side_open: bool,
  /// The panel at the right takes the whole width of the conversation's place.
  pub(crate) side_maximized: bool,
  outputs_open: bool,
  sources_all: bool,
  /// Counts the processes, so that the end of a replaced one is not taken for the end of the current one.
  generation: u64,
  _reading: Option<Task<()>>,
  _input: Subscription,
  /// Typing in the model search redraws the card.
  _model_search: Subscription,
}

impl EventEmitter<ChatEvent> for Chat {}

/// Adds `@` mentions of the files, or of the folder, that the user picks to a message box; paths inside `folder` are written from it.
pub(crate) fn mention_files(input: Entity<TextareaState>, folder: PathBuf, directories: bool, window: &mut Window, cx: &mut App) {
  let chosen = cx.prompt_for_paths(PathPromptOptions { files: !directories, directories, multiple: true, prompt: Some("Attach".into()) });
  window
    .spawn(cx, async move |cx| {
      let Ok(Ok(Some(paths))) = chosen.await else { return };
      let mentions: Vec<String> = paths.iter().map(|path| mention_of(path, &folder)).collect();
      let _ = input.update_in(cx, |input, window, cx| {
        let mut text = input.value().trim_end().to_string();
        if !text.is_empty() {
          text.push(' ');
        }
        text.push_str(&mentions.join(" "));
        input.set_value(text, window, cx);
      });
    })
    .detach();
}

/// The `@` mention of a file, relative to the project when it is inside it. Spaces would end the mention, so such a path is quoted.
pub(crate) fn mention_of(path: &Path, folder: &Path) -> String {
  let path = path.strip_prefix(folder).unwrap_or(path).display().to_string();
  if path.contains(char::is_whitespace) {
    format!("@\"{path}\"")
  } else {
    format!("@{path}")
  }
}

/// The list open above the box and the row the keys are on.
struct Completion {
  trigger: completion::Trigger,
  entries: Vec<completion::Entry>,
  active: usize,
}

/// What a status means, under its name in the status list.
fn status_meaning(status: Status) -> &'static str {
  match status {
    Status::Draft => "Nothing sent yet",
    Status::Working => "The assistant is at work",
    Status::Changed => "Code was changed, to be reviewed",
    Status::Approval => "Waiting for your answer",
    Status::Done => "Approved and finished",
  }
}

/// The width, in rems, of the block that shows the pictures of a sent message.
const GALLERY_WIDTH: f32 = 20.;

/// One round of the dots that say the assistant is busy.
const DOTS_CYCLE: Duration = Duration::from_millis(900);

/// Nine small dots that light up in turn while the assistant is busy.
fn thinking_dots(id: &'static str, color: Hsla) -> impl IntoElement {
  div().flex_none().size_3().with_animation(id, Animation::new(DOTS_CYCLE).repeat(), move |grid, delta| {
    let rows = (0..3).map(|row| {
      let dots = (0..3).map(|column| {
        // The light runs along the diagonals.
        let phase = (delta - (row + column) as f32 / 6.).rem_euclid(1.);
        div().size(rems(0.1875)).rounded_full().bg(color.opacity(0.25 + 0.75 * (1. - phase)))
      });
      h_flex().justify_between().children(dots)
    });
    grid.child(v_flex().size_full().justify_between().children(rows))
  })
}

/// When something was said, as a person would say it: "today at 9:47 PM", "yesterday at 9:47 PM", or the date and the time.
/// The second text is the full date, for a tooltip. The times are the computer's local time.
fn said_at(at: u64) -> (String, String) {
  let zone = jiff::tz::TimeZone::system();
  let Some(moment) = jiff::Timestamp::from_second(at as i64).ok().map(|stamp| stamp.to_zoned_datetime(zone.clone())) else {
    return (age(Duration::from_secs(now().saturating_sub(at))), String::new());
  };
  let today = jiff::Timestamp::now().to_zoned_datetime(zone).date();
  let time = moment.strftime("%-I:%M %p").to_string();
  let text = match today.since(moment.date()).map(|span| span.get_days()) {
    Ok(0) => format!("today at {time}"),
    Ok(1) => format!("yesterday at {time}"),
    _ if moment.year() == today.year() => format!("{} at {time}", moment.strftime("%-d %b")),
    _ => format!("{} at {time}", moment.strftime("%-d %b %Y")),
  };
  (text, moment.strftime("%-I:%M %p, %-d %B %Y").to_string())
}

/// The time of a message at the end of its actions: a clock, the words, and the full date as a tooltip.
fn said(id: String, at: u64, cx: &App) -> Stateful<Div> {
  let (text, full) = said_at(at);
  let muted = cx.theme().muted_foreground;
  h_flex()
    .id(SharedString::from(id))
    .gap_1()
    .items_center()
    .text_xs()
    .text_color(muted)
    .child(Icon::empty().path("icons/clock.svg").size_3().flex_none())
    .child(text)
    .when(!full.is_empty(), |row| row.tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx)))
}

/// How long the assistant worked, as a timer and the seconds.
fn took_for(id: String, seconds: u64, cx: &App) -> Stateful<Div> {
  let muted = cx.theme().muted_foreground;
  h_flex()
    .id(SharedString::from(id))
    .gap_1()
    .items_center()
    .text_xs()
    .text_color(muted)
    .child(Icon::empty().path("icons/timer.svg").size_3().flex_none())
    .child(format!("{seconds}s"))
    .tooltip(move |window, cx| Tooltip::new(format!("Worked for {seconds} seconds")).build(window, cx))
}

/// Seconds since the epoch.
fn now() -> u64 {
  SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}

/// The time left until a usage window starts over.
pub(crate) fn remaining(resets_at: u64) -> String {
  let minutes = resets_at.saturating_sub(now()) / 60;
  match minutes {
    0..60 => format!("Resets in {minutes}m"),
    60..1440 => format!("Resets in {}h {}m", minutes / 60, minutes % 60),
    _ => format!("Resets in {}d {}h", minutes / 1440, minutes % 1440 / 60),
  }
}

/// A count of tokens in thousands, without an empty decimal.
fn thousands(tokens: u64) -> String {
  let text = format!("{:.1}", tokens as f64 / 1000.);
  format!("{}k", text.strip_suffix(".0").unwrap_or(&text))
}

/// The model's name as it is read: `claude-sonnet-5-5` is "Sonnet 5.5". Other names stay as they are reported.
fn model_name(reported: &str) -> String {
  let Some(rest) = reported.strip_prefix("claude-") else { return reported.to_string() };
  let (words, numbers): (Vec<&str>, Vec<&str>) =
    rest.split('-').filter(|part| part.len() < 8).partition(|part| !part.chars().all(|c| c.is_ascii_digit()));
  let words: Vec<String> = words
    .iter()
    .map(|word| {
      let mut letters = word.chars();
      letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
    })
    .collect();
  format!("{} {}", words.join(" "), numbers.join(".")).trim().to_string()
}

impl Chat {
  /// Shows `conversation`, saved under `store`.
  pub fn new(conversation: Conversation, store: PathBuf, settings: Entity<SettingsModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
    // Enter sends the message and Shift+Enter starts a new line, as in other chats.
    let input = cx.new(|cx| TextareaState::new(window, cx).placeholder("Ask anything. @ files, $ skills, / commands").submit_on_enter(true));
    let subscription = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
      // Shift+Enter only adds a line break, so it must not send. While the completion list is open, Enter takes a row instead.
      if matches!(event, InputEvent::PressEnter { shift: false, .. }) && this.completion.is_none() {
        this.submit(window, cx);
      } else if matches!(event, InputEvent::Change) {
        // Typing a marker opens the list; anything else closes it.
        this.refresh_completion(cx);
      }
    });
    let model_search = cx.new(|cx| InputState::new(window, cx).placeholder("Search models…"));
    let search_subscription = cx.subscribe(&model_search, |_, _, event: &InputEvent, cx| {
      if matches!(event, InputEvent::Change) {
        cx.notify();
      }
    });
    let comment = cx.new(|cx| TextareaState::new(window, cx).placeholder("Add an optional comment…").submit_on_enter(true));
    // Enter keeps the quote for later, ⌘Enter sends it at once.
    let comment_subscription = cx.subscribe_in(&comment, window, |this, _, event: &InputEvent, window, cx| match event {
      InputEvent::PressEnter { shift: false, secondary: true } => this.send_comment(window, cx),
      InputEvent::PressEnter { shift: false, .. } => this.save_comment(window, cx),
      _ => {}
    });
    let scroll = ScrollHandle::new();
    scroll.scroll_to_bottom();
    Self {
      conversation,
      store,
      settings,
      process: None,
      queued: Vec::new(),
      input,
      scroll,
      following: true,
      last_offset: Pixels::ZERO,
      open_turns: HashSet::new(),
      open_thoughts: HashSet::new(),
      commands: Vec::new(),
      later: Vec::new(),
      picks: HashSet::new(),
      program_version: 0,
      options_open: false,
      card: CardView::default(),
      model_search,
      replying: None,
      selected: None,
      commenting: None,
      comment,
      _comment: comment_subscription,
      cites: Vec::new(),
      summary_open: false,
      copied: None,
      copied_reset: None,
      images: Vec::new(),
      attachments: Vec::new(),
      completion: None,
      files: Vec::new(),
      skills: None,
      _scan: None,
      completion_scroll: ScrollHandle::new(),
      preview: None,
      terminal_open: false,
      drawer_actions: None,
      side_open: false,
      side_maximized: false,
      outputs_open: false,
      sources_all: false,
      generation: 0,
      _reading: None,
      _input: subscription,
      _model_search: search_subscription,
    }
  }

  /// The keyboard goes to the message box.
  pub fn focus(&self, window: &mut Window, cx: &mut App) {
    self.input.read(cx).focus_handle(cx).focus(window, cx);
  }

  /// Shows the newest message: the list goes to its end and stays there while late content, such as a long reply, is laid out.
  pub fn stick_to_end(&mut self) {
    self.following = true;
    self.last_offset = self.scroll.offset().y;
    self.scroll.scroll_to_bottom();
  }

  /// The assistant this conversation is with.
  pub fn assistant(&self, cx: &App) -> Option<Assistant> {
    configured(&self.settings.read(cx).preferences.agents).into_iter().find(|assistant| assistant.id == self.conversation.assistant)
  }

  /// The name of an added account, while it is still set up.
  fn account_name(&self, id: &str, cx: &App) -> Option<String> {
    self.settings.read(cx).preferences.agents.account(id).map(|account| account.name.clone())
  }

  /// A conversation from a folder that is gone, such as a removed worktree, goes on in its project. The assistant's session was
  /// tied to that folder, so a new one starts.
  pub fn leave_missing_folder(&mut self) {
    let conversation = &mut self.conversation;
    if conversation.folder != conversation.project && !conversation.folder.is_dir() && conversation.project.is_dir() {
      conversation.folder = conversation.project.clone();
      conversation.session = None;
    }
  }

  /// Sends what is written in the box.
  fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let mut message = self.input.read(cx).value().trim().to_string();
    let nothing = message.is_empty() && self.images.is_empty() && self.attachments.is_empty() && self.cites.is_empty();
    // While a question waits, what is written is the answer to it, as in the terminal.
    if self.answer_in_words(&message, window, cx) {
      return;
    }
    if nothing {
      return;
    }
    // The pictures go as mentions of their files, after the text.
    for (path, _) in std::mem::take(&mut self.attachments) {
      if !message.is_empty() {
        message.push(' ');
      }
      message.push_str(&mention_of(&path, &self.conversation.folder));
    }
    for image in std::mem::take(&mut self.images) {
      if !message.is_empty() {
        message.push(' ');
      }
      message.push_str(&mention_of(&image, &self.conversation.folder));
    }
    self.input.update(cx, |input, cx| input.set_value("", window, cx));
    let message = cite::compose(&std::mem::take(&mut self.cites), &message);
    // A reply quotes the answer it is about, so that the assistant knows which one is meant.
    let message = match self.replying.take() {
      Some(quoted) => format!("{}\n\n{message}", quoted.lines().map(|line| format!("> {line}")).collect::<Vec<_>>().join("\n")),
      None => message,
    };
    if self.conversation.working {
      self.later.push(message);
      cx.notify();
    } else {
      self.send(message, cx);
    }
  }

  /// Puts a message in the transcript and hands it to the assistant.
  pub fn send(&mut self, message: String, cx: &mut Context<Self>) {
    // A process of the program as it was before an update is replaced; the session goes on in the new one.
    if self.process.is_some() && self.program_version != self.updates_seen(cx) {
      self.generation += 1;
      self.process = None;
      self.commands.clear();
    }
    self.conversation.said(&message);
    // A conversation named by its id is read here: the assistant has no way to look it up.
    self.queued.push(user_line(&with_references(&message, &self.store, &self.conversation.id)));
    if self.process.is_some() {
      self.flush(cx);
    } else {
      cx.emit(ChatEvent::Connect);
    }
    self.changed(cx);
  }

  /// Starts the process the workspace decided on and hands it what waits.
  pub fn connect(&mut self, start: Result<Start, String>, cx: &mut Context<Self>) {
    let (process, events) = match start.and_then(|start| Process::start(&start)) {
      Ok(started) => started,
      Err(error) => return self.failed(format!("Could not start the assistant: {error}"), cx),
    };
    self.generation += 1;
    self.process = Some(process);
    self.program_version = self.updates_seen(cx);
    self.read(events, self.generation, cx);
    // Asked first, so that the commands are known whether or not a message follows.
    self.queued.insert(0, initialize_line());
    self.flush(cx);
  }

  /// The message could not be delivered: the transcript says why.
  pub fn failed(&mut self, reason: String, cx: &mut Context<Self>) {
    self.queued.clear();
    self.conversation.apply(Event::Closed(reason));
    self.changed(cx);
  }

  /// Takes in the events of one process until it ends.
  fn read(&mut self, mut events: UnboundedReceiver<Event>, generation: u64, cx: &mut Context<Self>) {
    self._reading = Some(cx.spawn(async move |this, cx| {
      while let Some(event) = events.next().await {
        let alive = this.update(cx, |this, cx| {
          if this.generation != generation {
            return false;
          }
          let ended = matches!(event, Event::Closed(_));
          // Only these change what the list of conversations shows.
          let listed = matches!(event, Event::Permission(_) | Event::Withdrawn(_) | Event::Finished { .. } | Event::Closed(_));
          // A reader who scrolled up stays there.
          let follow = this.scroll.max_offset().y + this.scroll.offset().y < rems(4.).to_pixels(FONT_SIZE);
          if ended {
            this.process = None;
          }
          let finished = matches!(event, Event::Finished { .. });
          if let Event::Commands(commands) = event {
            this.commands = commands;
            this.refresh_completion(cx);
          } else {
            this.conversation.apply(event);
          }
          // A process that died leaves the queue to the next one.
          if (finished || ended) && !this.later.is_empty() {
            let next = this.later.remove(0);
            this.send(next, cx);
          }
          if follow {
            this.scroll.scroll_to_bottom();
          }
          if listed {
            this.changed(cx);
          }
          cx.notify();
          !ended
        });
        if !matches!(alive, Ok(true)) {
          break;
        }
      }
    }));
  }

  /// How often the assistant's program was updated while the app ran.
  fn updates_seen(&self, cx: &App) -> u64 {
    self.settings.read(cx).tools.installed.get(&self.conversation.assistant).copied().unwrap_or_default()
  }

  /// Writes the lines that wait.
  fn flush(&mut self, cx: &mut Context<Self>) {
    let lines = std::mem::take(&mut self.queued);
    for line in lines {
      self.write(&line, cx);
    }
  }

  /// Writes one line to the process; a broken pipe ends the turn with the reason.
  fn write(&mut self, line: &str, cx: &mut Context<Self>) {
    let Some(process) = self.process.as_mut() else { return };
    if let Err(error) = process.send(line) {
      self.process = None;
      self.failed(format!("The assistant cannot be reached: {error}"), cx);
    }
  }

  /// Puts the conversation in the column the user chose.
  pub fn set_status(&mut self, status: ws_conversation::Status, cx: &mut Context<Self>) {
    self.conversation.status = Some(status);
    self.changed(cx);
  }

  /// The column the user chose for the conversation, if they did.
  pub fn chosen_status(&self) -> Option<ws_conversation::Status> {
    self.conversation.status
  }

  /// Puts the choice of column back as it was: `None` lets the conversation follow what it does again.
  pub fn restore_status(&mut self, status: Option<ws_conversation::Status>, cx: &mut Context<Self>) {
    self.conversation.status = status;
    self.changed(cx);
  }

  /// Sets the conversation aside, or brings it back to the active list.
  pub fn set_archived(&mut self, archived: bool, cx: &mut Context<Self>) {
    self.conversation.archived = archived;
    self.changed(cx);
  }

  /// Saves, and tells the lists that show the conversation.
  fn changed(&mut self, cx: &mut Context<Self>) {
    if let Err(error) = save(&self.store, &self.conversation) {
      crate::failures::save_failed("the conversation", error, cx);
    }
    self.scroll.scroll_to_bottom();
    cx.emit(ChatEvent::Changed);
    cx.notify();
  }

  /// Answers the request with the given id.
  pub(crate) fn answer(&mut self, id: &str, allowed: bool, cx: &mut Context<Self>) {
    let Some(at) = self.conversation.waiting.iter().position(|request| request.id == id) else { return };
    let request = self.conversation.waiting.remove(at);
    let line = if allowed { allow_line(&request) } else { deny_line(&request) };
    self.write(&line, cx);
    self.changed(cx);
  }

  /// Allows the request and has the assistant remember it.
  fn allow_always(&mut self, id: &str, cx: &mut Context<Self>) {
    let Some(at) = self.conversation.waiting.iter().position(|request| request.id == id) else { return };
    let request = self.conversation.waiting.remove(at);
    self.write(&allow_always_line(&request), cx);
    self.changed(cx);
  }

  /// Picks an option of a question; a question that takes one drops the earlier pick.
  fn pick(&mut self, id: &str, question: usize, option: usize, several: bool, cx: &mut Context<Self>) {
    let pick = (id.to_string(), question, option);
    if !self.picks.remove(&pick) {
      if !several {
        self.picks.retain(|(request, asked, _)| request != id || *asked != question);
      }
      self.picks.insert(pick);
    }
    cx.notify();
  }

  /// Sends the answers to the questions of a request: the picked options, or `words` for a question without a pick.
  fn send_answers(&mut self, id: &str, words: Option<&str>, cx: &mut Context<Self>) {
    let Some(at) = self.conversation.waiting.iter().position(|request| request.id == id) else { return };
    let answers: Vec<(String, String)> = questions_of(&self.conversation.waiting[at])
      .into_iter()
      .enumerate()
      .filter_map(|(asked, question)| {
        let picked: Vec<String> = question
          .options
          .into_iter()
          .enumerate()
          .filter(|(option, _)| self.picks.contains(&(id.to_string(), asked, *option)))
          .map(|(_, (label, _))| label)
          .collect();
        let answer = if picked.is_empty() { words.map(str::to_string) } else { Some(picked.join(", ")) };
        answer.map(|answer| (question.text, answer))
      })
      .collect();
    let request = self.conversation.waiting.remove(at);
    self.picks.retain(|(picked, ..)| picked != id);
    self.write(&answers_line(&request, &answers), cx);
    self.changed(cx);
  }

  /// Takes what was written as the answer to a waiting question, if there is one.
  fn answer_in_words(&mut self, words: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
    let asked = self.conversation.waiting.iter().find(|request| request.tool == QUESTION_TOOL).map(|request| request.id.clone());
    let Some(id) = asked.filter(|_| !words.is_empty()) else { return false };
    self.send_answers(&id, Some(words), cx);
    self.input.update(cx, |input, cx| input.set_value("", window, cx));
    true
  }

  /// Lets the assistant carry out its plan; the conversation leaves plan mode, so that a later message does not return to it.
  fn approve_plan(&mut self, id: &str, cx: &mut Context<Self>) {
    if self.conversation.mode.as_deref() == Some("Plan") {
      self.conversation.mode = None;
    }
    self.answer(id, true, cx);
  }

  /// Asks the assistant to stop the turn.
  fn stop(&mut self, cx: &mut Context<Self>) {
    let line = interrupt_line(self.generation);
    self.write(&line, cx);
    cx.notify();
  }

  /// Applies what was done in the card of the model. A new model, reasoning or mode takes effect with the next message, which starts a
  /// process that goes on with the same session.
  fn card_action(&mut self, action: CardAction, cx: &mut Context<Self>) {
    match action {
      CardAction::Show(tab) => self.card.tab = Some(tab),
      CardAction::Permissions(open) => self.card.permissions_open = open,
      CardAction::ShowMore => self.card.more = true,
      // The workspace keeps the preferences.
      CardAction::Favorite(key) => cx.emit(ChatEvent::Favorite(key)),
      CardAction::Model { name, .. } => {
        // A level the new model does not take goes back to the default.
        let levels = self.assistant(cx).and_then(|assistant| {
          let model = assistant.models.into_iter().find(|model| Some(&model.name) == name.as_ref())?;
          Some(model.levels)
        });
        self.choose(
          |conversation| {
            conversation.model = name;
            if levels.is_some_and(|levels| !levels.is_empty() && conversation.effort.as_ref().is_some_and(|effort| !levels.contains(effort))) {
              conversation.effort = None;
            }
          },
          cx,
        )
      }
      CardAction::Effort(name) => self.choose(|conversation| conversation.effort = name, cx),
      CardAction::Mode(name) => self.choose(|conversation| conversation.mode = name, cx),
      // A conversation stays with its assistant, so its card does not offer this.
      CardAction::AddAgent => {}
    }
    cx.notify();
  }

  /// Changes a choice of the conversation and drops the process that was started with the old one.
  fn choose(&mut self, change: impl FnOnce(&mut Conversation), cx: &mut Context<Self>) {
    if self.conversation.working {
      return;
    }
    change(&mut self.conversation);
    self.generation += 1;
    self.process = None;
    self.changed(cx);
  }

  /// What the card of the model offers and what the conversation has chosen in it.
  fn options(&self, cx: &App) -> Option<Options> {
    let assistant = self.assistant(cx)?;
    Some(Options {
      current: assistant.id.clone(),
      // The saved name as the list writes it, so that its row is the checked one.
      model: self
        .conversation
        .model
        .as_ref()
        .map(|name| named(&assistant.models, name).map_or_else(|| name.clone(), |at| assistant.models[at].name.clone())),
      effort: self.conversation.effort.clone(),
      mode: self.conversation.mode.clone(),
      reported: model_name(&self.conversation.reported_model),
      locked: self.conversation.working,
      favorites: self.settings.read(cx).preferences.agents.favorites.clone(),
      search: self.model_search.clone(),
      view: self.card.clone(),
      can_add: false,
      efforts: assistant.efforts,
      modes: assistant.modes,
      agents: vec![AgentModels { id: assistant.id, name: assistant.name, icon: assistant.icon, models: assistant.models }],
    })
  }

  /// The model button of the box, with the card that changes the model, its reasoning and its permissions.
  fn model_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let options = self.options(cx)?;
    let (chat, opened) = (cx.entity(), cx.weak_entity());
    Some(options_button(
      "chat-model",
      options,
      self.options_open,
      move |open, _, cx| {
        let _ = opened.update(cx, |this, cx| {
          this.options_open = open;
          this.card = CardView::default();
          cx.notify();
        });
      },
      move |_, cx| {
        let on_action: OnAction = {
          let chat = chat.clone();
          Rc::new(move |action, _, cx| chat.update(cx, |this, cx| this.card_action(action, cx)))
        };
        chat.update(cx, |this, cx| this.options(cx).map_or_else(div, |options| options_card(&options, on_action, cx)))
      },
      cx,
    ))
  }

  /// A button that copies a message; a check stands in its place for a moment, as in the Git panel.
  fn copy_button(&self, id: String, text: String, cx: &mut Context<Self>) -> Button {
    let id = SharedString::from(id);
    let copied = self.copied.as_ref() == Some(&id);
    let pressed = id.clone();
    Button::new(id)
      .ghost()
      .xsmall()
      .icon(Icon::empty().path(if copied { "icons/check.svg" } else { "icons/copy.svg" }))
      .tooltip(if copied { "Copied" } else { "Copy" })
      .on_click(cx.listener(move |this, _, _, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        this.copied = Some(pressed.clone());
        // The copy icon comes back after a moment; the task is the chat's own, so a newer press replaces it.
        this.copied_reset = Some(cx.spawn(async move |this, cx| {
          cx.background_executor().timer(Duration::from_millis(1500)).await;
          let _ = this.update(cx, |this, cx| {
            this.copied = None;
            cx.notify();
          });
        }));
        cx.notify();
      }))
  }

  /// Text of the assistant. Pictures are not fetched: a reply must not make the app contact an address. A finished selection is
  /// offered for quoting, and a right click has the menu of selected text.
  fn markdown(id: String, text: String, cx: &mut Context<Self>) -> impl IntoElement {
    let chat = cx.entity().downgrade();
    // The Kit's base view: the component one does not report what is selected.
    let view = gpui_kit::base::TextView::markdown(SharedString::from(id.clone()), text)
      .selectable(true)
      .image_source(|_| ImageSource::Resource(Resource::Path(PathBuf::new().into())))
      .on_selection_change(move |selection, _, cx| {
        let selected = selection.filter(|found| !found.text.is_empty()).and_then(|found| Some((found.text.clone(), found.position?)));
        let _ = chat.update(cx, |chat, cx| {
          chat.selected = selected;
          cx.notify();
        });
      });
    div().id(SharedString::from(format!("{id}-menu"))).child(view).context_menu(|menu, _, _| {
      // An answer is only read, so cutting and pasting are shown but not offered.
      menu
        .item(PopupMenuItem::new("Cut").action(Box::new(Cut)).disabled(true))
        .item(PopupMenuItem::new("Copy").action(Box::new(Copy)))
        .item(PopupMenuItem::new("Paste").action(Box::new(Paste)).disabled(true))
        .item(PopupMenuItem::new("Select All").action(Box::new(SelectAll)))
    })
  }

  /// One turn: what the user said, what the assistant did and answered.
  fn render_turn(&self, start: usize, items: &[Item], last: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
    let muted = cx.theme().muted_foreground;
    let working = last && self.conversation.working;
    let name = self.assistant(cx).map_or_else(|| "Assistant".to_string(), |assistant| assistant.name);
    let tools: Vec<&Item> = items.iter().filter(|item| matches!(item, Item::Tool { .. })).collect();
    let took = items.iter().find_map(|item| match item {
      Item::Worked { milliseconds } => Some(*milliseconds / 1000),
      _ => None,
    });
    let mut shown: Vec<AnyElement> = Vec::new();
    // The answer's text and its actions form one block.
    let mut answer: Vec<AnyElement> = Vec::new();
    let mut replies = String::new();
    let mut answered = 0;
    let mut replied = 0;
    let mut asked: Option<String> = None;
    for (offset, item) in items.iter().enumerate() {
      let at = start + offset;
      match item {
        Item::User { text, at: when } => {
          asked = Some(text.clone());
          let edited = text.clone();
          // The pictures of the message show above its text instead of as `@path` words.
          let (pictures, words) = split_pictures(text, &self.conversation.folder);
          let gallery = self.render_gallery(at, pictures, cx);
          let edit = Button::new(SharedString::from(format!("chat-edit-{at}")))
            .ghost()
            .xsmall()
            .icon(Icon::empty().path("icons/pencil.svg"))
            .tooltip("Edit and send again")
            .on_click(cx.listener(move |this, _, window, cx| this.rewrite(edited.clone(), window, cx)));
          let group = SharedString::from(format!("chat-message-{at}"));
          shown.push(
            v_flex()
              .id(group.clone())
              .group(group.clone())
              .items_end()
              .gap_1()
              // The pictures are a block of their own above the text bubble, so that many of them sit side by side.
              .children(gallery)
              .when(!words.is_empty(), |column| {
                column.child(div().max_w(rems(32.)).px_4().py_2p5().rounded_2xl().bg(cx.theme().primary.opacity(0.14)).child(
                  v_flex().gap_1p5().children(cite::parts(&words).into_iter().map(|part| {
                    match part {
                      cite::Part::Words(words) => div().child(words),
                      // A quote is a quiet line of its own above the words about it.
                      cite::Part::Quote(quote) => div()
                        .px_2p5()
                        .py_1()
                        .rounded_md()
                        .bg(cx.theme().foreground.opacity(0.08))
                        .text_size(FONT_SIZE_SM)
                        .text_color(muted)
                        .truncate()
                        .child(quote.split_whitespace().collect::<Vec<_>>().join(" ")),
                    }
                  })),
                ))
              })
              .child(
                h_flex()
                  .gap_1()
                  .items_center()
                  .text_color(muted)
                  // The actions stay out of the way until the message is pointed at.
                  .opacity(0.)
                  .group_hover(group, |row| row.opacity(1.))
                  .child(self.copy_button(format!("chat-copy-{at}"), text.clone(), cx))
                  .child(edit)
                  .child(said(format!("chat-said-{at}"), *when, cx)),
              )
              .into_any_element(),
          );
          // What the assistant did comes under the message, over its answer.
          if !tools.is_empty() || took.is_some() || working {
            shown.push(self.render_work(start, &name, &tools, took, working, cx));
          }
        }
        Item::Thought { text } => answer.push(self.render_thought(at, text.clone(), false, cx)),
        Item::Reply { text, at: when } => {
          replied = *when;
          replies.push_str(text);
          replies.push_str("\n\n");
          answered = at;
          answer.push(Self::markdown(format!("chat-reply-{at}"), text.clone(), cx).into_any_element());
        }
        Item::Notice { text } => answer.push(div().text_color(cx.theme().danger).child(text.clone()).into_any_element()),
        Item::Tool { .. } | Item::Worked { .. } => {}
      }
    }
    if working && !self.conversation.pondering.is_empty() {
      answer.push(self.render_thought(start, self.conversation.pondering.clone(), true, cx));
    }
    if working && !self.conversation.writing.is_empty() {
      answer.push(Self::markdown(format!("chat-writing-{start}"), self.conversation.writing.clone(), cx).into_any_element());
    }
    if !working && !replies.is_empty() {
      let retry = asked.map(|message| {
        Button::new(SharedString::from(format!("chat-retry-{answered}")))
          .ghost()
          .xsmall()
          .icon(Icon::empty().path("icons/rotate-cw.svg"))
          .tooltip("Ask again")
          .disabled(self.conversation.working)
          .on_click(cx.listener(move |this, _, _, cx| this.send(message.clone(), cx)))
      });
      // Replying puts this answer above the box; the next message quotes it.
      let quoted = replies.trim_end().to_string();
      let reply = Button::new(SharedString::from(format!("chat-reply-to-{answered}")))
        .ghost()
        .xsmall()
        .icon(Icon::empty().path("icons/reply.svg"))
        .tooltip("Reply to this response")
        .on_click(cx.listener(move |this, _, window, cx| {
          this.replying = Some(quoted.clone());
          this.focus(window, cx);
          cx.notify();
        }));
      // The newest answer keeps its actions in sight; older ones show them under the pointer.
      let group = SharedString::from(format!("chat-answer-{start}"));
      answer.push(
        h_flex()
          .gap_2()
          .items_center()
          .text_color(muted)
          .when(!last, |row| row.opacity(0.).group_hover(group.clone(), |row| row.opacity(1.)))
          .child(self.copy_button(format!("chat-copy-{answered}"), replies.trim_end().to_string(), cx))
          .children(retry)
          .child(reply)
          .children(took.map(|seconds| took_for(format!("chat-took-{answered}"), seconds, cx)))
          .child(said(format!("chat-said-{answered}"), replied, cx))
          .into_any_element(),
      );
      shown.push(v_flex().id(group.clone()).group(group).gap_3().children(std::mem::take(&mut answer)).into_any_element());
    }
    shown.extend(answer);
    // What the turn changed, once it is over.
    let written = written_in(items, &self.conversation.folder);
    if !working && !written.is_empty() {
      shown.push(self.render_written(start, written, cx));
    }
    shown
  }

  /// Opens the terminal under the conversation, as the header's button does.
  fn open_terminal_drawer(&mut self, cx: &mut Context<Self>) {
    if !self.terminal_open {
      self.terminal_open = true;
      cx.emit(ChatEvent::TerminalToggled);
      cx.notify();
    }
  }

  /// What fills the panel at the right while nothing is open in it, built like the second editor group: a strip with the plus button
  /// that opens a surface, and under it the list of what can open. The window draws the panel around it and its maximize button.
  pub(crate) fn render_side(&self, cx: &mut Context<Self>) -> Div {
    let muted = cx.theme().muted_foreground;
    let chat = cx.entity();
    let add = Button::new("chat-side-add")
      .ghost()
      .small()
      .size_7()
      .rounded_md()
      .icon(IconName::Plus)
      .tooltip("Open in this pane")
      .accessibility_label("Open in this pane")
      .dropdown_menu(move |menu, _, _| {
        let terminal = chat.clone();
        menu
          .item(
            PopupMenuItem::new("Terminal")
              .icon(Icon::empty().path("icons/terminal.svg"))
              .on_click(move |_, _, cx| terminal.update(cx, |this, cx| this.open_terminal_drawer(cx))),
          )
          .item(PopupMenuItem::new("Device").icon(Icon::empty().path("icons/smartphone.svg")).action(Box::new(crate::ShowSimulatorPane)))
      });
    let entry = |id: &'static str, label: &'static str, icon: &'static str| {
      Button::new(id).ghost().w_full().justify_start().icon(Icon::empty().path(icon).text_color(muted)).label(label)
    };
    v_flex().size_full().child(h_flex().flex_none().h_10().px_2().items_center().child(add)).child(
      v_flex().flex_1().min_h_0().items_center().justify_center().child(
        v_flex()
          .w(rems(16.))
          .gap_1()
          .child(Label::new("Open a surface").font_weight(FontWeight::SEMIBOLD).text_center().pb_2())
          .child(
            entry("chat-surface-terminal", "Terminal", "icons/terminal.svg").on_click(cx.listener(|this, _, _, cx| this.open_terminal_drawer(cx))),
          )
          .child(
            entry("chat-surface-device", "Device", "icons/smartphone.svg")
              .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::ShowSimulatorPane), cx)),
          ),
      ),
    )
  }

  /// Takes what was dropped on the conversation: pictures wait as thumbnails, other files and folders become chips.
  fn dropped(&mut self, paths: &[PathBuf], _window: &mut Window, cx: &mut Context<Self>) {
    let mut pictures = Vec::new();
    for path in paths {
      if is_picture(path) {
        pictures.push(path.clone());
      } else {
        self.attach(path.clone());
      }
    }
    // The pictures wait as copies kept by the app: the dropped files may be temporary ones that are gone by the time the message is read.
    if !pictures.is_empty() {
      let kept = crate::message_box::keep_pictures(pictures, cx);
      cx.spawn(async move |this, cx| {
        let kept = kept.await;
        let _ = this.update(cx, |this, cx| {
          for path in kept {
            if !this.images.contains(&path) {
              this.images.push(path);
            }
          }
          cx.notify();
        });
      })
      .detach();
    }
    cx.notify();
  }

  /// Adds a file or folder to the chips above the text, once.
  fn attach(&mut self, path: PathBuf) {
    if self.attachments.iter().all(|(known, _)| known != &path) {
      let directory = path.is_dir();
      self.attachments.push((path, directory));
    }
  }

  /// Asks for files or a folder and attaches what is chosen.
  fn pick_attachments(&mut self, directories: bool, window: &mut Window, cx: &mut Context<Self>) {
    let chosen = cx.prompt_for_paths(PathPromptOptions { files: !directories, directories, multiple: true, prompt: Some("Attach".into()) });
    cx.spawn_in(window, async move |this, cx| {
      let Ok(Ok(Some(paths))) = chosen.await else { return };
      let _ = this.update(cx, |this, cx| {
        for path in paths {
          this.attach(path);
        }
        cx.notify();
      });
    })
    .detach();
  }

  /// Opens or closes the list for the word under the cursor, and starts the scan of the project the first time `@` is typed.
  fn refresh_completion(&mut self, cx: &mut Context<Self>) {
    let (text, cursor) = {
      let input = self.input.read(cx);
      (input.value(), input.cursor())
    };
    let Some(trigger) = completion::trigger(&text, cursor) else {
      self.completion = None;
      cx.notify();
      return;
    };
    if trigger.kind == completion::Kind::File && self.files.is_empty() && self._scan.is_none() {
      // The scan reads the disk, so it runs off the interface thread.
      let root = self.conversation.folder.clone();
      self._scan = Some(cx.spawn(async move |this, cx| {
        let files = cx.background_spawn(async move { completion::scan_files(&root) }).await;
        let _ = this.update(cx, |this, cx| {
          this.files = files;
          this.refresh_completion(cx);
        });
      }));
    }
    if trigger.kind == completion::Kind::Skill && self.skills.is_none() {
      self.skills = Some(completion::load_skills(&self.conversation.folder));
    }
    let entries = completion::entries(&trigger, &self.files, self.skills.as_deref().unwrap_or(&[]), &self.commands);
    // The commands are the assistant's own, so it is started to tell them when `/` is typed before the first message.
    if trigger.kind == completion::Kind::Command && self.commands.is_empty() && self.process.is_none() {
      cx.emit(ChatEvent::Connect);
    }
    self.completion_scroll.scroll_to_item(0);
    self.completion = (!entries.is_empty()).then_some(Completion { trigger, entries, active: 0 });
    cx.notify();
  }

  /// Moves the row the keys are on, stopping at the ends.
  fn move_completion(&mut self, step: isize, cx: &mut Context<Self>) {
    if let Some(menu) = &mut self.completion {
      menu.active = menu.active.saturating_add_signed(step).min(menu.entries.len() - 1);
      self.completion_scroll.scroll_to_item(menu.active);
      cx.notify();
    }
  }

  /// Takes a row of the list: a file becomes a chip, a skill or command replaces the word typed.
  fn choose_completion(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
    let Some(menu) = self.completion.take() else { return };
    let Some(entry) = menu.entries.get(index).cloned() else { return };
    let (text, cursor) = {
      let input = self.input.read(cx);
      (input.value().to_string(), input.cursor().min(input.value().len()))
    };
    let (before, after) = (&text[..menu.trigger.start.min(cursor)], &text[cursor..]);
    let replacement = match &entry.path {
      Some(path) => {
        self.attach(self.conversation.folder.join(path));
        String::new()
      }
      None => entry.insert.clone(),
    };
    let text = format!("{before}{replacement}{after}");
    self.input.update(cx, |input, cx| input.set_value(text, window, cx));
    cx.notify();
  }

  /// The list above the box: files with their icon and folder, skills with what they do, commands with their name.
  fn render_completion(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let menu = self.completion.as_ref()?;
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let rows = menu.entries.iter().enumerate().map(|(index, entry)| {
      let selected = index == menu.active;
      let lead = match (&entry.path, menu.trigger.kind) {
        (Some(path), _) => Some(crate::file_icons::render(path, cx).into_any_element()),
        _ => None,
      };
      let full = entry.detail.clone();
      let skill = menu.trigger.kind == completion::Kind::Skill;
      h_flex()
        .id(("chat-completion", index))
        .flex_none()
        .h_8()
        .px_2()
        .gap_2()
        .items_center()
        .rounded_md()
        .cursor_pointer()
        .when(selected, |row| row.bg(palette.hover))
        .hover(|row| row.bg(palette.hover))
        .children(lead)
        .child(Label::new(entry.label.clone()).text_sm().font_weight(FontWeight::MEDIUM).flex_none())
        .child(div().flex_1().min_w_0().truncate().text_xs().text_color(muted).child(entry.detail.clone()))
        .when(skill, |row| {
          row
            .child(
              h_flex()
                .flex_none()
                .gap_1()
                .items_center()
                .text_xs()
                .text_color(muted)
                .child(Icon::empty().path("icons/user.svg").size_3())
                .child(entry.group),
            )
            .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx))
        })
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |this, _, window, cx| this.choose_completion(index, window, cx)))
    });
    Some(
      div()
        .absolute()
        .bottom(relative(1.))
        // As wide as the box, on its top edge, with no line where they meet.
        .left_0()
        .right_0()
        .rounded_t_xl()
        .border_1()
        .border_b_0()
        .border_color(palette.border)
        // Solid: the theme's own background is see-through, and the messages must not show through the list.
        .bg(Hsla { a: 1., ..cx.theme().background })
        .child(v_flex().id("chat-completion-list").max_h(rems(18.)).overflow_y_scroll().track_scroll(&self.completion_scroll).p_1().children(rows))
        .child(
          div().absolute().inset_0().child(
            Scrollbar::new(&self.completion_scroll)
              .id("chat-completion-scrollbar")
              .axis(ScrollbarAxis::Vertical)
              .mode(ScrollbarMode::Scrolling)
              .viewport_from_layout(),
          ),
        )
        .into_any_element(),
    )
  }

  /// The pictures of a sent message as one rounded block: a single picture is large, several sit side by side in rows of two or three.
  /// A click on one shows it large.
  fn render_gallery(&self, at: usize, pictures: Vec<PathBuf>, cx: &mut Context<Self>) -> Option<AnyElement> {
    if pictures.is_empty() {
      return None;
    }
    let palette = colors(cx);
    // The tile size follows the count, so that the block keeps a similar width however many pictures were sent.
    let columns = match pictures.len() {
      1 => 1,
      2..=4 => 2,
      _ => 3,
    };
    let (width, height) = match columns {
      1 => (GALLERY_WIDTH, GALLERY_WIDTH * 0.7),
      2 => (GALLERY_WIDTH / 2., GALLERY_WIDTH * 0.35),
      _ => (GALLERY_WIDTH / 3., GALLERY_WIDTH * 0.3),
    };
    let rows: Vec<AnyElement> = pictures
      .chunks(columns)
      .enumerate()
      .map(|(row, chunk)| {
        let tiles = chunk.iter().map(|path| {
          let shown = path.clone();
          div()
            .id(SharedString::from(format!("chat-sent-{at}-{}", path.display())))
            .w(rems(width))
            .h(rems(height))
            .flex_none()
            .overflow_hidden()
            .cursor_pointer()
            .child(img(path.clone()).size_full().object_fit(ObjectFit::Cover))
            .on_click(cx.listener(move |this, _, _, cx| {
              this.preview = Some(shown.clone());
              cx.notify();
            }))
        });
        h_flex().id(SharedString::from(format!("chat-sent-{at}-row-{row}"))).gap_px().bg(palette.border).children(tiles).into_any_element()
      })
      .collect();
    // The hairlines between the tiles are the block's own border color showing through the gaps.
    Some(
      v_flex().gap_px().rounded_xl().overflow_hidden().border_1().border_color(palette.border).bg(palette.border).children(rows).into_any_element(),
    )
  }

  /// The thumbnails above the text: a cross takes one away, and a click shows it large.
  fn render_images(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    if self.images.is_empty() && self.attachments.is_empty() && self.cites.is_empty() {
      return None;
    }
    let palette = colors(cx);
    let link = cx.theme().link;
    // A file or folder is a chip with its name as a link; the whole path shows when the pointer rests on it.
    let chips: Vec<AnyElement> = self
      .attachments
      .iter()
      .map(|(path, directory)| {
        let removed = path.clone();
        let full = SharedString::from(path.display().to_string());
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let lead = if *directory {
          Icon::empty().path("icons/folder.svg").size_4().text_color(cx.theme().muted_foreground).into_any_element()
        } else {
          crate::file_icons::render(path, cx).into_any_element()
        };
        h_flex()
          .id(SharedString::from(format!("chat-attachment-{}", path.display())))
          .h_8()
          .pl_2()
          .pr_1()
          .gap_1p5()
          .items_center()
          .rounded_md()
          .border_1()
          .border_color(palette.border)
          .child(lead)
          .child(div().text_sm().text_color(link).underline().child(name))
          .child(
            Button::new(SharedString::from(format!("chat-attachment-remove-{}", removed.display())))
              .ghost()
              .xsmall()
              .rounded_full()
              .icon(IconName::Close)
              .tooltip("Remove")
              .on_click(cx.listener(move |this, _, _, cx| {
                this.attachments.retain(|(path, _)| path != &removed);
                cx.notify();
              })),
          )
          .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx))
          .into_any_element()
      })
      .collect();
    let thumbs = self.images.iter().map(|path| {
      let (shown, removed) = (path.clone(), path.clone());
      crate::message_box::picture_tile(
        "chat",
        path,
        cx.listener(move |this, _, _, cx| {
          this.images.retain(|image| image != &removed);
          cx.notify();
        }),
        // A click shows the picture large.
        Some(Rc::new(cx.listener(move |this, _, _, cx| {
          this.preview = Some(shown.clone());
          cx.notify();
        }))),
        cx,
      )
    });
    // Collected first: drawing the quotes needs the context the thumbnails still borrow.
    let thumbs: Vec<_> = thumbs.collect();
    let cites = self.render_cites(cx);
    Some(h_flex().gap_2().flex_wrap().items_center().pb_1().children(cites).children(thumbs).children(chips).into_any_element())
  }

  /// Puts an earlier message back into the box, to be changed and sent as a new one.
  fn rewrite(&mut self, message: String, window: &mut Window, cx: &mut Context<Self>) {
    self.input.update(cx, |input, cx| input.set_value(message, window, cx));
    self.focus(window, cx);
    cx.notify();
  }

  /// A summary of what the assistant thought, folded to its first line until clicked; while it arrives (`live`) all of it shows.
  fn render_thought(&self, at: usize, text: String, live: bool, cx: &mut Context<Self>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let open = live || self.open_thoughts.contains(&at);
    let preview = text.lines().find(|line| !line.trim().is_empty()).unwrap_or_default().to_string();
    let head = h_flex()
      .id(SharedString::from(format!("chat-thought-{at}")))
      .gap_2()
      .items_center()
      .text_size(FONT_SIZE_SM)
      .text_color(muted)
      .child(Icon::empty().path("icons/brain.svg").size_3p5().flex_none())
      .child(div().flex_none().font_weight(FontWeight::MEDIUM).child(if live { "Thinking" } else { "Thought" }))
      .when(live, |row| row.child(thinking_dots("chat-pondering", cx.theme().primary)))
      .when(!open, |row| row.child(div().flex_1().min_w_0().truncate().child(preview)))
      .when(!live, |row| {
        row.child(Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).size_3p5().flex_none()).cursor_pointer().on_click(
          cx.listener(move |this, _, _, cx| {
            // As with the list of tools, unfolding must not push its own line out of sight.
            this.following = false;
            if !this.open_thoughts.insert(at) {
              this.open_thoughts.remove(&at);
            }
            cx.notify();
          }),
        )
      });
    v_flex()
      .gap_1()
      .child(head)
      .when(open, |column| column.child(div().pl_6().text_size(FONT_SIZE_SM).text_color(muted).child(text)))
      .into_any_element()
  }

  /// The line that says how long the assistant worked, opening to the tools it used.
  fn render_work(&self, turn: usize, name: &str, tools: &[&Item], took: Option<u64>, working: bool, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    // The tools stay folded, also while the assistant works, so that the transcript does not move; a click opens them.
    let open = self.open_turns.contains(&turn);
    // Nothing has come of the turn yet: it is being thought about.
    let thinking = working && tools.is_empty() && self.conversation.writing.is_empty() && self.conversation.pondering.is_empty();
    let title = match took {
      Some(seconds) if !working => format!("{name} worked for {seconds}s"),
      _ if thinking => "Thinking…".to_string(),
      _ if working => format!("{name} is working…"),
      _ => format!("{name} worked"),
    };
    let header = h_flex()
      .id(SharedString::from(format!("chat-work-{turn}")))
      .h_7()
      .px_3()
      .gap_2()
      .items_center()
      .rounded_full()
      .border_1()
      .border_color(palette.border)
      .bg(crate::theme::raised(palette.surface_alt, cx))
      .cursor_pointer()
      .hover(|row| row.bg(palette.hover))
      .text_size(FONT_SIZE_SM)
      .text_color(muted)
      .map(|row| match working {
        true => row.child(thinking_dots("chat-thinking", cx.theme().primary)),
        false => row.child(Icon::empty().path("icons/sparkles.svg").size_3p5().flex_none().text_color(cx.theme().warning)),
      })
      .child(title)
      .when(!tools.is_empty(), |row| row.child(Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).size_3p5()))
      .on_click(cx.listener(move |this, _, _, cx| {
        // Opening the list at the end of the conversation must not push its own line out of sight.
        this.following = false;
        // Inserting reports whether the list was folded; if it was not, this click folds it again.
        if !this.open_turns.insert(turn) {
          this.open_turns.remove(&turn);
        }
        cx.notify();
      }));
    let rows = tools.iter().filter_map(|item| match item {
      Item::Tool { name, summary, output, failed, .. } => Some(
        h_flex()
          .h_7()
          .px_3()
          .gap_2()
          .items_center()
          .text_size(FONT_SIZE_SM)
          .child(div().size_3p5().flex_none().map(|mark| match (failed, output.is_some()) {
            (true, _) => mark.child(Icon::new(IconName::Close).size_3p5().text_color(cx.theme().danger)),
            (false, true) => mark.child(Icon::new(IconName::Check).size_3p5().text_color(cx.theme().success)),
            (false, false) => mark,
          }))
          .child(Label::new(name.clone()).flex_none().font_weight(FontWeight::MEDIUM))
          .child(Label::new(summary.clone()).flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(muted)),
      ),
      _ => None,
    });
    v_flex()
      .items_start()
      .gap_2()
      .child(header)
      .when(open && !tools.is_empty(), |column| {
        column.child(v_flex().w_full().py_1().rounded_lg().border_1().border_color(palette.border).children(rows))
      })
      .into_any_element()
  }

  /// What waits for the user: a question with its options, a plan to approve, or a tool that asks for permission.
  fn render_requests(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
    let waiting = self.conversation.waiting.iter();
    waiting
      .map(|request| match request.tool.as_str() {
        QUESTION_TOOL => self.render_question(request, cx),
        PLAN_TOOL => self.render_plan(request, cx),
        _ => self.render_permission(request, cx),
      })
      .collect()
  }

  /// The frame every request is shown in.
  fn request_card(cx: &App) -> Div {
    v_flex().gap_2().p_3().rounded_lg().border_1().border_color(colors(cx).border)
  }

  /// A tool waiting for permission: refuse, allow once, or allow and do not ask again.
  fn render_permission(&self, request: &Request, cx: &mut Context<Self>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let (allow, deny, always) = (request.id.clone(), request.id.clone(), request.id.clone());
    let remembers = request.suggestions.as_array().is_some_and(|suggestions| !suggestions.is_empty());
    Self::request_card(cx)
      .child(Label::new(format!("Allow {}?", request.tool)).font_weight(FontWeight::SEMIBOLD))
      .child(div().font_family(cx.theme().mono_font_family.clone()).text_size(FONT_SIZE_SM).text_color(muted).child(request.summary.clone()))
      .child(
        h_flex()
          .gap_2()
          .justify_end()
          .child(
            Button::new(SharedString::from(format!("chat-deny-{}", request.id)))
              .small()
              .outline()
              .label("Deny")
              .on_click(cx.listener(move |this, _, _, cx| this.answer(&deny, false, cx))),
          )
          .children(remembers.then(|| {
            Button::new(SharedString::from(format!("chat-always-{}", request.id)))
              .small()
              .outline()
              .label("Always allow")
              .on_click(cx.listener(move |this, _, _, cx| this.allow_always(&always, cx)))
          }))
          .child(
            Button::new(SharedString::from(format!("chat-allow-{}", request.id)))
              .small()
              .primary()
              .label("Allow once")
              .on_click(cx.listener(move |this, _, _, cx| this.answer(&allow, true, cx))),
          ),
      )
      .into_any_element()
  }

  /// The questions of the assistant, each with its options; an answer of one's own is written in the message box.
  fn render_question(&self, request: &Request, cx: &mut Context<Self>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let questions = questions_of(request);
    let answered = (0..questions.len()).all(|asked| self.picks.iter().any(|(id, question, _)| id == &request.id && *question == asked));
    let (send, skip) = (request.id.clone(), request.id.clone());
    let blocks = questions.into_iter().enumerate().map(|(asked, question)| {
      let several = question.several;
      let options = question.options.into_iter().enumerate().map(|(option, (label, description))| {
        let picked = self.picks.contains(&(request.id.clone(), asked, option));
        let id = request.id.clone();
        Button::new(SharedString::from(format!("chat-option-{}-{asked}-{option}", request.id)))
          .outline()
          .h_auto()
          .w_full()
          .py_1p5()
          .selected(picked)
          .child(
            v_flex()
              .w_full()
              .items_start()
              .child(Label::new(label).font_weight(FontWeight::MEDIUM))
              .child(div().text_xs().text_color(muted).child(description)),
          )
          .on_click(cx.listener(move |this, _, _, cx| this.pick(&id, asked, option, several, cx)))
      });
      v_flex().gap_1p5().child(Label::new(question.text).font_weight(FontWeight::SEMIBOLD)).children(options)
    });
    Self::request_card(cx)
      .gap_3()
      .children(blocks)
      .child(
        h_flex()
          .gap_2()
          .items_center()
          .child(div().flex_1().text_xs().text_color(muted).child("Or write your own answer below."))
          .child(
            Button::new(SharedString::from(format!("chat-skip-{}", request.id)))
              .small()
              .outline()
              .label("Skip")
              .on_click(cx.listener(move |this, _, _, cx| this.answer(&skip, false, cx))),
          )
          .child(
            Button::new(SharedString::from(format!("chat-answer-{}", request.id)))
              .small()
              .primary()
              .label("Answer")
              .disabled(!answered)
              .on_click(cx.listener(move |this, _, _, cx| this.send_answers(&send, None, cx))),
          ),
      )
      .into_any_element()
  }

  /// The plan the assistant wrote in plan mode, to approve or to send back.
  fn render_plan(&self, request: &Request, cx: &mut Context<Self>) -> AnyElement {
    let plan = request.input.get("plan").and_then(|plan| plan.as_str()).unwrap_or_default().to_string();
    let (approve, keep) = (request.id.clone(), request.id.clone());
    Self::request_card(cx)
      .child(Label::new("Ready to code?").font_weight(FontWeight::SEMIBOLD))
      .child(div().child(plan))
      .child(
        h_flex()
          .gap_2()
          .justify_end()
          .child(
            Button::new(SharedString::from(format!("chat-plan-keep-{}", request.id)))
              .small()
              .outline()
              .label("Keep planning")
              .on_click(cx.listener(move |this, _, _, cx| this.answer(&keep, false, cx))),
          )
          .child(
            Button::new(SharedString::from(format!("chat-plan-approve-{}", request.id)))
              .small()
              .primary()
              .label("Approve plan")
              .on_click(cx.listener(move |this, _, _, cx| this.approve_plan(&approve, cx))),
          ),
      )
      .into_any_element()
  }

  /// One line of the session card: what is measured, how full it is and the figure; the rest is told under the pointer.
  fn meter(id: &'static str, title: &'static str, percent: u64, tint: Hsla, detail: String, cx: &App) -> Stateful<Div> {
    let muted = cx.theme().muted_foreground;
    h_flex()
      .id(SharedString::from(format!("{id}-row")))
      .gap_2()
      .items_center()
      .text_size(FONT_SIZE_SM)
      .child(div().w_16().flex_none().text_color(muted).child(title))
      .child(div().flex_1().min_w_0().child(Progress::new(id).value(percent as f32).color(tint)))
      .child(h_flex().w_9().flex_none().justify_end().child(format!("{percent}%")))
      .tooltip(move |window, cx| Tooltip::new(detail.clone()).build(window, cx))
  }

  /// The color of a meter, which warms up as the room runs out.
  fn meter_tint(percent: u64, cx: &App) -> Hsla {
    match percent {
      90.. => cx.theme().danger,
      70.. => cx.theme().warning,
      _ => cx.theme().primary,
    }
  }

  /// The pill at the right of the header: how full the context is, opening to the card about the session.
  fn render_session(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let (used, window) = (self.conversation.context_used, self.conversation.context_window);
    let limits = self.conversation.limits;
    // The context is the figure shown; before it is known, the usage of the account stands in.
    let percent = match (window, limits.week.or(limits.five_hours)) {
      (0, None) => None,
      (0, Some(limit)) => Some((limit.used * 100.).round() as u64),
      _ => Some((used.saturating_mul(100) / window).min(100)),
    };
    let muted = cx.theme().muted_foreground;
    let arrow = if self.summary_open { "icons/chevron-up.svg" } else { "icons/chevron-down.svg" };
    let trigger = Button::new("chat-context-button").ghost().h_6().rounded_md().px_2().cursor_pointer().child(
      h_flex()
        .gap_2()
        .items_center()
        // Before anything is known the figure is left out, but the button stays: it still opens the details.
        .children(percent.map(|percent| {
          h_flex()
            .gap_1p5()
            .items_center()
            .child(div().w_8().child(Progress::new("chat-context-bar").value(percent as f32).color(Self::meter_tint(percent, cx))))
            .child(div().text_size(FONT_SIZE_SM).font_weight(FontWeight::SEMIBOLD).child(format!("{percent}%")))
        }))
        .when(percent.is_none(), |row| row.child(Icon::empty().path("icons/monitor.svg").size_4().text_color(muted)))
        .child(Icon::empty().path(arrow).size_3p5().text_color(muted)),
    );
    // The figure opens and closes the thread details at the right, which hold the session and the context.
    Some(
      trigger
        .selected(self.summary_open)
        .tooltip("Toggle thread details")
        .on_click(cx.listener(|this, _, _, cx| {
          this.summary_open = !this.summary_open;
          cx.notify();
        }))
        .into_any_element(),
    )
  }

  /// Who the conversation is with and on which branch, the room left in the context and the account's usage windows.
  pub(super) fn render_session_card(&self, cx: &mut Context<Self>) -> Div {
    let muted = cx.theme().muted_foreground;
    let mono = cx.theme().mono_font_family.clone();
    let (used, window) = (self.conversation.context_used, self.conversation.context_window);
    let limits = self.conversation.limits;
    let name = self.assistant(cx).map_or_else(|| "Assistant".to_string(), |assistant| assistant.name);
    // The assistant's own logo, in its accent color; a generic mark when it has none.
    let logo = self.assistant(cx).and_then(|assistant| assistant.icon).unwrap_or_else(|| "icons/sparkles.svg".to_string());
    let spark = || Icon::empty().path(logo.clone()).size_4().flex_none().text_color(cx.theme().warning);
    let model = self.conversation.reported_model.as_str();
    // Who answers, with which model; how much of the context is taken stands at the right.
    let head = h_flex()
      .gap_2()
      .items_center()
      .child(spark())
      .child(div().flex_none().font_weight(FontWeight::SEMIBOLD).child(name))
      .child(div().flex_1().min_w_0().truncate().text_size(FONT_SIZE_SM).text_color(muted).child(model_name(model)))
      .when(window > 0, |row| {
        row.child(div().flex_none().font_family(mono.clone()).text_xs().text_color(muted).child(format!(
          "{} / {}",
          thousands(used),
          thousands(window)
        )))
      });
    let context = (window > 0).then(|| {
      let percent = (used.saturating_mul(100) / window).min(100);
      let detail = format!("{} tokens left", thousands(window.saturating_sub(used)));
      Self::meter("context-used", "Context", percent, Self::meter_tint(percent, cx), detail, cx)
    });
    let usage =
      [("usage-five-hours", "5 hours", limits.five_hours), ("usage-week", "Week", limits.week)].into_iter().filter_map(|(id, title, limit)| {
        let limit = limit?;
        let percent = (limit.used * 100.).round() as u64;
        Some(Self::meter(id, title, percent, Self::meter_tint(percent, cx), remaining(limit.resets_at), cx))
      });
    v_flex().w_full().px_3().py_2p5().gap_1p5().child(head).children(context).children(usage)
  }

  /// The branch checked out where the conversation works.
  fn branch(folder: &Path) -> Option<SharedString> {
    // The `HEAD` file answers without opening the repository, which is too slow for drawing.
    let git = folder.join(".git");
    let folder = match std::fs::read_to_string(&git) {
      Ok(pointer) => PathBuf::from(pointer.strip_prefix("gitdir:")?.trim()),
      Err(_) => git,
    };
    let head = std::fs::read_to_string(folder.join("HEAD")).ok()?;
    head.trim().strip_prefix("ref: refs/heads/").map(|branch| SharedString::from(branch.to_string()))
  }

  /// The message box: the field, the paperclip, the model and the send button; above it the answer being replied to.
  fn render_box(&self, window: &Window, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let written = !self.input.read(cx).value().trim().is_empty() || !self.images.is_empty() || !self.attachments.is_empty();
    // Gray while there is nothing to send, filled once there is.
    let send = if self.conversation.working && !written {
      Button::new("chat-stop")
        .small()
        .rounded_full()
        .icon(Icon::empty().path("icons/square.svg"))
        .tooltip("Stop")
        .on_click(cx.listener(|this, _, _, cx| this.stop(cx)))
    } else {
      crate::message_box::send_button("chat-send", written, "Send", cx.listener(|this, _, window, cx| this.submit(window, cx)), cx)
    };
    // The chat is told what to attach through its handle, so that the files become chips and not text.
    let chat = cx.entity().downgrade();
    let attach = attach_button(
      "chat-attach",
      move |directories, window, cx| {
        let _ = chat.update(cx, |chat, cx| chat.pick_attachments(directories, window, cx));
      },
      cx,
    );
    // What waits to be sent once the assistant is done, each of which can be taken back.
    let later = self.later.iter().enumerate().map(|(at, message)| {
      h_flex()
        .mx_3()
        .px_3()
        .h_7()
        .gap_2()
        .items_center()
        .text_xs()
        .text_color(muted)
        .child(Label::new("Queued").font_weight(FontWeight::SEMIBOLD))
        .child(div().flex_1().min_w_0().truncate().child(message.split_whitespace().collect::<Vec<_>>().join(" ")))
        .child(Button::new(("chat-unqueue", at)).ghost().xsmall().icon(Icon::new(IconName::Close).text_color(muted)).on_click(cx.listener(
          move |this, _, _, cx| {
            if at < this.later.len() {
              this.later.remove(at);
            }
            cx.notify();
          },
        )))
    });
    let later: Vec<_> = later.collect();
    // The answer the next message replies to, in a strip that sits on the top edge of the box.
    let reply = self.replying.clone().map(|text| {
      let preview: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
      h_flex()
        .mx_3()
        .px_3()
        .h_8()
        .gap_2()
        .items_center()
        .rounded_t_xl()
        .border_1()
        .border_b_0()
        .border_color(palette.border)
        // Solid, so that the messages do not show through the strip.
        .bg(Hsla { a: 1., ..cx.theme().background })
        .text_xs()
        .text_color(muted)
        .child(Icon::empty().path("icons/reply.svg").size_3p5().flex_none())
        .child(Label::new("Replying to").font_weight(FontWeight::SEMIBOLD).text_color(cx.theme().foreground))
        .child(div().flex_1().min_w_0().truncate().child(preview))
        .child(Button::new("chat-reply-cancel").ghost().xsmall().icon(Icon::new(IconName::Close).text_color(muted)).on_click(cx.listener(
          |this, _, _, cx| {
            this.replying = None;
            cx.notify();
          },
        )))
    });
    let send = h_flex().gap_1().items_center().child(send);
    // See-through, so that the messages show under it.
    v_flex()
      .relative()
      .w_full()
      // While the list is open, the keys move in it and a row is taken with Enter; otherwise they reach the field as always.
      .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
        if this.completion.is_some() {
          this.move_completion(-1, cx);
          cx.stop_propagation();
        }
      }))
      .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
        if this.completion.is_some() {
          this.move_completion(1, cx);
          cx.stop_propagation();
        }
      }))
      .capture_action(cx.listener(|this, _: &Enter, window, cx| {
        if let Some(active) = this.completion.as_ref().map(|menu| menu.active) {
          this.choose_completion(active, window, cx);
          cx.stop_propagation();
        }
      }))
      .capture_action(cx.listener(|this, _: &Escape, _, cx| {
        if this.completion.take().is_some() {
          cx.notify();
          cx.stop_propagation();
        } else if this.conversation.working {
          // As in the terminal, Escape stops what the assistant is doing.
          this.stop(cx);
          cx.stop_propagation();
        }
      }))
      .children(self.render_completion(cx))
      .children(later)
      .children(reply)
      .child(
        message_card_with(
          self.render_images(cx),
          &self.input,
          attach,
          h_flex().gap_1().items_center().children(self.model_button(cx)).child(send),
          window,
          cx,
        )
        // The theme's own background is see-through, so the box is filled with the same color made solid: the messages must not show
        // through it.
        .bg(Hsla { a: 1., ..cx.theme().background }),
      )
  }

  /// The header: the title with where it works under it, and at the right the verdict, the context figure and, in the drawer, its
  /// buttons.
  fn render_header(&self, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let project = self.conversation.project.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let title = if self.conversation.title.is_empty() { "New conversation".to_string() } else { readable_title(&self.conversation.title) };
    let mut assistant = self.assistant(cx).map_or_else(|| self.conversation.assistant.clone(), |assistant| assistant.name);
    // A conversation on an added account says which one.
    if let Some(account) = self.conversation.account.as_deref().and_then(|id| self.account_name(id, cx)) {
      assistant = format!("{assistant} · {account}");
    }
    let fact = |icon: &'static str, text: SharedString| {
      h_flex().min_w_0().gap_1().items_center().child(Icon::empty().path(icon).size_3().flex_none()).child(div().min_w_0().truncate().child(text))
    };
    // A narrow column wraps the controls to a line of their own, so that neither side is squeezed out.
    h_flex()
      .flex_none()
      .flex_wrap()
      .w_full()
      .min_h(rems(3.5))
      .px_4()
      .py_2()
      .gap_3()
      .items_center()
      .border_b_1()
      .border_color(palette.border)
      .child(
        v_flex()
          .flex_1()
          .min_w_48()
          .gap_0p5()
          .child(
            h_flex()
              .gap_2()
              .items_center()
              .child(div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(title))
              .when(self.conversation.working, |row| row.child(thinking_dots("chat-title-thinking", cx.theme().primary))),
          )
          .child(
            h_flex()
              .min_w_0()
              .gap_3()
              .items_center()
              .text_xs()
              .text_color(muted)
              .child(fact("icons/folder.svg", project.into()))
              .children(Self::branch(&self.conversation.folder).map(|branch| fact("icons/git-branch.svg", branch)))
              .child(fact("icons/bot.svg", assistant.into())),
          ),
      )
      .child(
        h_flex()
          .flex_none()
          .gap_2()
          .items_center()
          // The status and the context share one frame, like the project and branch of the title band.
          .child(
            h_flex()
              .h_8()
              .px_0p5()
              .items_center()
              .rounded_lg()
              .border_1()
              .border_color(palette.border)
              .bg(crate::theme::raised(palette.surface_alt, cx))
              .child(self.status_button(cx))
              // The verdict on the work is given beside the status it changes.
              .children(self.render_approval(cx))
              .children(
                self.render_session(cx).map(|context| h_flex().items_center().child(div().mx_0p5().w_px().h_4().bg(palette.border)).child(context)),
              ),
          )
          .children(self.drawer_actions.as_ref().map(|actions| actions())),
      )
  }

  /// The check beside the status that approves an answered conversation.
  fn render_approval(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let approvable = self.conversation.board_status().awaits_user() && self.conversation.waiting.is_empty();
    approvable.then(|| {
      Button::new("chat-approve")
        .ghost()
        .small()
        .h_6()
        .rounded_md()
        .cursor_pointer()
        .icon(Icon::empty().path("icons/check.svg").text_color(cx.theme().success))
        .tooltip("Approve")
        .accessibility_label("Approve")
        .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::Status(Status::Done))))
        .into_any_element()
    })
  }

  /// The status, as a button with the list that changes it.
  fn status_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let status = self.conversation.board_status();
    let (icon, tint) = status_look(status, cx);
    let chat = cx.entity();
    let looks = Status::ALL.map(|status| (status, status_look(status, cx)));
    Button::new("chat-status")
      .ghost()
      .small()
      .h_6()
      .rounded_md()
      .cursor_pointer()
      .icon(Icon::empty().path(icon).text_color(tint))
      .label(status.title())
      .dropdown_caret(true)
      .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
        menu = menu.label("Set status");
        // Working is what the assistant does, not something to pick.
        for (choice, (icon, tint)) in looks.into_iter().filter(|(choice, _)| *choice != Status::Working) {
          let chat = chat.clone();
          menu = menu.item(
            // Each choice says what it means; the current one is ticked at the right, so that the rows stay aligned.
            PopupMenuItem::element(move |_, cx| {
              h_flex()
                .w(rems(15.))
                .py_1()
                .gap_2p5()
                .items_center()
                .child(
                  div()
                    .size_7()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_md()
                    .bg(tint.opacity(0.14))
                    .child(Icon::empty().path(icon).size_4().text_color(tint)),
                )
                .child(
                  v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_weight(FontWeight::MEDIUM).child(choice.title()))
                    .child(div().text_xs().text_color(cx.theme().muted_foreground).child(status_meaning(choice))),
                )
                .when(choice == status, |row| row.child(Icon::new(IconName::Check).size_4().flex_none().text_color(cx.theme().primary)))
            })
            .on_click(move |_, _, cx| chat.update(cx, |_, cx| cx.emit(ChatEvent::Status(choice)))),
          );
        }
        menu
      })
  }

  /// The files a turn wrote, under its answer: each opens, and the changes of the folder can be reviewed.
  fn render_written(&self, turn: usize, files: Vec<PathBuf>, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let heading = format!("{} {} changed", files.len(), if files.len() == 1 { "file" } else { "files" });
    let rows = files.into_iter().map(|path| {
      let shown = path.strip_prefix(&self.conversation.folder).unwrap_or(&path).display().to_string();
      h_flex()
        .id(SharedString::from(format!("chat-written-{turn}-{}", path.display())))
        .h_7()
        .px_3()
        .gap_2()
        .items_center()
        .cursor_pointer()
        .hover(|row| row.bg(palette.hover))
        .child(Icon::empty().path("icons/file.svg").size_3p5().flex_none().text_color(muted))
        .child(div().min_w_0().truncate().child(shown))
        .on_click(cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::Open(path.clone()))))
    });
    let rows: Vec<_> = rows.collect();
    v_flex()
      .rounded_lg()
      .border_1()
      .border_color(palette.border)
      .overflow_hidden()
      .text_size(FONT_SIZE_SM)
      .child(
        h_flex()
          .h_8()
          .pl_3()
          .pr_1()
          .items_center()
          .justify_between()
          .bg(crate::theme::raised(palette.surface_alt, cx))
          .child(div().font_weight(FontWeight::SEMIBOLD).child(heading))
          .child(
            Button::new(SharedString::from(format!("chat-review-{turn}")))
              .ghost()
              .xsmall()
              .cursor_pointer()
              .label("Review changes")
              .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::Review))),
          ),
      )
      .child(v_flex().py_1().children(rows))
      .into_any_element()
  }

  /// The two switches of the terminal drawer and of the panel at the right, which the window shows at the end of its title band.
  pub(crate) fn layout_buttons(&self, cx: &mut Context<Self>) -> impl IntoElement {
    h_flex()
      .gap_1()
      .items_center()
      .child(
        Button::new("chat-terminal-button")
          .cursor_pointer()
          .ghost()
          .small()
          .size_7()
          .rounded_md()
          .icon(Icon::empty().path("icons/panel-bottom.svg"))
          .selected(self.terminal_open)
          .tooltip("Toggle terminal drawer")
          .on_click(cx.listener(|this, _, _, cx| {
            this.terminal_open = !this.terminal_open;
            cx.emit(ChatEvent::TerminalToggled);
            cx.notify();
          })),
      )
      .child(
        Button::new("chat-side-button")
          .cursor_pointer()
          .ghost()
          .small()
          .size_7()
          .rounded_md()
          .icon(Icon::empty().path("icons/panel-right.svg"))
          .selected(self.side_open)
          .tooltip("Toggle right panel")
          .on_click(cx.listener(|this, _, _, cx| {
            this.side_open = !this.side_open;
            cx.notify();
          })),
      )
  }
}

impl Render for Chat {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let items = self.conversation.items.clone();
    let starts: Vec<usize> = (0..items.len()).filter(|&at| at == 0 || matches!(items[at], Item::User { .. })).collect();
    // Asking the handle here, in the same frame the content is laid out, shows the end without a jump.
    let (offset, max) = (self.scroll.offset().y, self.scroll.max_offset().y);
    self.following = follow::follows_end(self.following, self.last_offset.into(), offset.into(), max.into());
    self.last_offset = offset;
    if self.following {
      self.scroll.scroll_to_bottom();
    }
    let column = || v_flex().flex_none().w_full().max_w(rems(48.)).px_6();
    // Each turn is one child of the scrolled column.
    let mut turns: Vec<AnyElement> = Vec::new();
    for (number, &start) in starts.iter().enumerate() {
      let end = starts.get(number + 1).copied().unwrap_or(items.len());
      let shown = self.render_turn(start, &items[start..end], number + 1 == starts.len(), cx);
      turns.push(column().py_3().gap_4().children(shown).into_any_element());
    }
    let requests = self.render_requests(cx);
    if !requests.is_empty() {
      turns.push(column().py_2().gap_3().children(requests).into_any_element());
    }
    let summary = self.summary_open.then(|| self.render_summary(cx));
    // The messages run under the message box, which floats over them on a see-through card; room is left at their end so that the
    // last one can be read.
    let room = rems(if self.images.is_empty() { 11. } else { 16. });
    let at_end = self.scroll.max_offset().y + self.scroll.offset().y < rems(2.).to_pixels(FONT_SIZE);
    let to_end = (!at_end && !self.following).then(|| {
      Button::new("chat-scroll-end")
        .cursor_pointer()
        .small()
        .rounded_full()
        .outline()
        .bg(cx.theme().background)
        .icon(Icon::empty().path("icons/chevron-down.svg"))
        .label("Scroll to end")
        .on_click(cx.listener(|this, _, _, cx| {
          this.stick_to_end();
          cx.notify();
        }))
    });
    let conversation = v_flex().flex_1().min_w_0().h_full().child(
      div()
        .relative()
        .flex_1()
        .min_h_0()
        .child(
          v_flex()
            .id("chat-messages")
            .size_full()
            .items_center()
            .pt_2()
            .pb(room)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            // The button follows the scroll.
            // A bar left at the pointer would no longer be beside its text.
            .on_scroll(cx.listener(|this, _, _, cx| {
              this.selected = None;
              cx.notify();
            }))
            .children(turns),
        )
        .child(
          v_flex()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .items_center()
            .gap_2()
            .pb_6()
            .children(to_end)
            .child(column().child(self.render_box(window, cx))),
        ),
    );
    // The header runs over the whole width; the details are a column beside the messages, under the header's button.
    v_flex()
      .id("chat-view")
      .size_full()
      .bg(crate::theme::surface(cx.theme().background, cx))
      // Pictures dropped on the conversation wait above the text; other files become mentions.
      .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| this.dropped(paths.paths(), window, cx)))
      .child(self.render_header(cx))
      .child(
        h_flex()
          .relative()
          .flex_1()
          .min_h_0()
          .child(h_flex().flex_1().min_w_0().h_full().child(conversation).children(summary))
          // The scrollbar over the right edge of the view, beyond the details when they are open: shown while the messages scroll,
          // faded out when they rest.
          .child(div().absolute().inset_0().child(
            Scrollbar::new(&self.scroll).id("chat-scrollbar").axis(ScrollbarAxis::Vertical).mode(ScrollbarMode::Scrolling).viewport_from_layout(),
          )),
      )
      .children(self.render_selection(cx))
  }
}
