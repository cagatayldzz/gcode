//! The screen of one conversation: the messages, the requests waiting for an answer, and the box the next message is written in.

mod background;
mod checkpoint;
use crate::strings::{tr, trf};
pub(crate) use checkpoint::checkpoint_prefix;
mod cite;
pub(crate) mod completion;
mod composer;
// Going on with a conversation in a terminal.
mod continuation;
mod edit_queue;
// The files an answer hands over.
mod files;
mod git_actions;
pub(crate) use composer::box_strip;
pub(crate) use git_actions::GitAction;
mod header;
// What of the history is in memory.
mod history;
mod inline_edit;
mod outline;
mod process;
mod queue;
mod remote;
pub(crate) use remote::TextStreamed;
mod requests;
mod rows;
mod saving;
mod selection;
mod session;
mod setup;
mod solved_issues;
mod spending;
mod stall;
mod streaming;
// The message on its way to the assistant, until it is confirmed.
mod submission;
mod turns;
mod unsent;
mod view;
mod work_state;

use crate::mentions::{readable_title, split_attachments};
use crate::{
  activity_state::age,
  assistants::{configured_one, named, Assistant},
  message_box::message_card_with,
  model_card::{options_button, options_card, AgentModels, CardAction, CardView, OnAction, Options},
  settings::SettingsModel,
  theme::{colors, FONT_SIZE, FONT_SIZE_SM},
};
use futures::StreamExt as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Copy, Cut, Enter, Escape, InputEvent, InputState, MoveDown, MoveUp, Paste, SelectAll, Textarea, TextareaState},
    label::Label,
    menu::PopupMenuItem,
    scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode},
    tooltip::Tooltip,
    v_flex, ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _, WindowExt as _,
  },
  prelude::*,
  *,
};
use std::{
  collections::{HashMap, HashSet},
  ops::Range,
  path::{Path, PathBuf},
  rc::Rc,
  time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use ws_conversation::{
  busy_elsewhere, estimated_tokens, limit_reached, provider, questions_of, set_busy, Command, Conversation, EditLocks, Event, Events, Handoff, Item,
  Process, Protocol, References, Request, Start, StreamJsonProtocol, SubmissionState, PLAN_TOOL, QUESTION_TOOL,
};

/// Marks extra context beside a message or its composer, with the same detail for hover and assistive technology.
fn context_indicator(id: impl Into<ElementId>, detail: String, cx: &App) -> impl IntoElement {
  let detail = SharedString::from(detail);
  h_flex()
    .id(id)
    .test_support()
    .role(gpui_kit::accesskit::Role::Label)
    .aria_label(detail.clone())
    .size_6()
    .flex_none()
    .justify_center()
    .items_center()
    .child(Icon::empty().path("icons/layers.svg").size_3p5().text_color(cx.theme().muted_foreground))
    .tooltip(move |window, cx| Tooltip::new(detail.clone()).max_w(rems(24.)).build(window, cx))
}

/// A message that waits for the conversations it names to be read.
struct Preparing {
  message: String,
  /// The name of its submission.
  submission: String,
  _task: Task<()>,
}

/// What was picked in the card while it could not be applied yet; it is taken up with the next message.
#[derive(Default)]
struct Picked {
  /// The assistant and its model; `None` inside is the assistant's default.
  model: Option<(String, Option<String>)>,
  effort: Option<Option<String>>,
  mode: Option<Option<String>>,
}

/// What the workspace does for a conversation.
pub(crate) enum ChatEvent {
  /// The user picked a model of another assistant, which the app goes on with.
  UseAssistant(String),
  /// A message was written while another running app drives the conversation; it was not added to it. The text is empty when it
  /// is still in the box.
  Elsewhere(String),
  /// A message waits and there is no process: the workspace decides how to start one.
  Connect,
  /// `#` was typed: only the workspace knows which projects there are to name.
  NeedProjects,
  /// A message cannot be sent before the user agreed to something; it was not added to the conversation.
  Held(String, crate::trust_gate::Permission),
  /// A message would pass a token limit the user set; it was not added to the conversation.
  OverLimit(String, ws_conversation::Refusal),
  /// A message still in its box would bring much along; the user is asked first. It carries the message, the estimated tokens
  /// and whether it is the box of an earlier message being changed.
  LargeAddition(String, usize, bool),
  /// The user asked to go on from this conversation in a new one.
  Branch,
  /// The user asked to close the issues the replies name as solved, or to try again after a failure.
  CloseSolved,
  /// The user asked to read one of the issues of that card.
  OpenIssue(u64),
  /// The user asked to change the name of the conversation's branch.
  RenameBranch,
  /// The user asked to see the changes of the folder the conversation works in.
  Review,
  /// The user asked to read a file named in the summary.
  Open(PathBuf),
  /// A message came while the work of the conversation is out of the folder; it is sent once the work is back.
  Aside(String),
  /// A picture of the conversation was clicked; the window shows it large over everything.
  ShowImage(PathBuf),
  /// A video was clicked; the window plays it.
  ShowVideo(PathBuf),
  /// Something was chosen in the menu of a picture of the conversation.
  Image(crate::image_menu::ImageCommand, PathBuf),
  /// What a list of conversations shows about this one changed.
  Changed,
  /// A turn began or ended, or a tool finished that may have changed files. The workspace tells the changes in the folder apart, since
  /// other conversations work in it too.
  TurnBegan,
  ToolFinished(ws_conversation::Reach),
  TurnEnded,
  /// A running turn has reported nothing for a long while; the text says what it was doing.
  Stalled(String),
  /// The assistant told how much of its account's limits is used.
  LimitsReported,
  /// A turn ended because its account had used up a limit, with its work left unfinished.
  LimitReached,
  /// The switch of the terminal drawer was pressed. The workspace holds the drawer, which all conversations share.
  ToggleDrawer,
  /// The switch of the panel at the right was pressed; that panel is shared the same way.
  ToggleSide,
  /// The user approves the work, which merges it.
  Approve,
  /// Another git step was picked in the thread details.
  Git(GitAction),
  /// The user asked to put the files back to how they were before the message at this position.
  Restore(usize),
  /// The user asked to bring this branch of the folder up to `origin`.
  UpdateBase(String),
  /// The user asked to have the conflicts of the pull request fixed.
  FixConflicts,
  /// The user asked to look at a move of work that waits for conflicts to be resolved.
  ReviewMove,
  /// The user starred a model or took a star away, by its key.
  Favorite(String),
}

/// What the user asked of the running turn.
#[derive(Clone, Copy, PartialEq)]
enum Stop {
  /// Nothing: the turn runs to its own end.
  No,
  /// To stop it, so what is queued waits for the user.
  ByUser,
  /// To stop the running step, stuck or cut into by the user, and go on with what is queued.
  ToContinue,
}

/// The conflicts a conversation was asked to combine, which say what the combined files are for.
pub(crate) enum Resolving {
  /// Those of its pull request: the result is committed to its branch.
  Branch(ws_git::Resolution),
  /// Uncommitted changes in the way of the base: the result moves the base forward.
  Base(ws_git::BaseResolution),
}

/// One conversation and its process.
pub(crate) struct Chat {
  pub conversation: Conversation,
  /// Where conversations are saved.
  store: PathBuf,
  /// The assistants its project has turned off, which a conversation never moves to; set when it is shown.
  pub(crate) assistants_off: Vec<String>,
  /// The window's actions for the header; none for a conversation no window shows.
  pub(crate) header_actions: Option<AnyView>,
  /// The window's meter of the account's limits, for the row under the box; none for a conversation no window shows.
  pub(crate) usage_meter: Option<AnyView>,
  /// The window's card that takes up a cut off turn on a chosen account; none for a conversation no window shows.
  pub(crate) resume_card: Option<AnyView>,
  /// The issues the replies name as solved, as last read from them.
  solved_numbers: solved_issues::SolvedNumbers,
  /// The profile's settings, for what the user changed on the assistant.
  settings: Entity<SettingsModel>,
  process: Option<Process>,
  /// The relay folder of the running process, and how much of its output is taken in.
  relay: Option<PathBuf>,
  position: u64,
  /// The files this turn has to itself, and the tools that wait for another conversation to be done with theirs.
  edits: EditLocks,
  blocked: Vec<edit_queue::Blocked>,
  /// When the progress of a turn was last written.
  saved: Instant,
  /// Messages sent before the process was there.
  queued: Vec<String>,
  /// The message whose named conversations are being read before it can be queued.
  preparing: Option<Preparing>,
  /// The process that is being started.
  connecting: Option<Task<()>>,
  /// When the message of the running turn was sent, until its answer begins.
  asked: Option<Instant>,
  /// Reads how much a message that is still in its box would bring along.
  measuring: Option<Task<()>>,
  /// Set while the queued message repeats an unconfirmed one and the program is asked whether it has that.
  recheck: Option<submission::Recheck>,
  /// What the running assistant left working beside the conversation; see `background.rs`.
  background: Vec<ws_conversation::BackgroundTask>,
  /// The same for the assistant another running app drives, as that app recorded it.
  background_elsewhere: Vec<ws_conversation::BackgroundTask>,
  /// Whether this process ever had such work, after which it may begin a turn by itself.
  had_background: bool,
  /// Whether the process takes messages yet; some programs name their session first.
  ready: bool,
  /// The running turn, for a program that has to be told which one to stop.
  turn: Option<String>,
  /// The running save of the files before a turn; nothing is written to the assistant until it is done.
  checkpoint: Option<Task<()>>,
  input: Entity<TextareaState>,
  /// The long pastes behind the marks in the box (see `pasted.rs`). They stay after sending, so that a message taken back or edited
  /// shows its marks again.
  pasted: Vec<String>,
  /// The turns as a list that builds only what is in sight, an item for each block of a turn (see `rows.rs`).
  list: ListState,
  /// What the items of that list show, as of the last frame.
  rows: crate::chat_rows::RowModel,
  /// Keeps the saves of the transcript in order.
  saves: saving::Saves,
  /// When it was last on screen, among all conversations; 0 when it never was.
  visited: u64,
  /// The smooth scroll to the end, while it runs.
  glide: Option<Task<()>>,
  /// The turns the user folded or unfolded against the preference, by the position of their first entry.
  open_turns: HashSet<usize>,
  /// The long sent messages that are shown whole, by the position of their item.
  open_messages: HashMap<usize, turns::OpenMessage>,
  /// The thoughts the user unfolded, by their position.
  open_thoughts: HashSet<usize>,
  /// The line of the outline under the pointer.
  outline: outline::Outline,
  /// When the running turn last showed a sign of life, and whether the user was already told that it went quiet.
  heard: Instant,
  stall_told: bool,
  /// Whether the running turn was stopped for its account's limit and waits for the user's choice.
  limit_paused: bool,
  /// The message the user agreed to send although it brings much along.
  confirmed_large: Option<String>,
  /// The user agreed that the next message goes past a token limit.
  allowed_over: bool,
  /// The tokens put aside for the turn that runs.
  reserved: u64,
  /// What the notes that wait will add to the next message, and what the conversations named in the box would.
  pending: ws_conversation::Added,
  referenced: usize,
  previewing: Option<Task<()>>,
  /// The process was started with other choices than now stand, so the next message starts another.
  stale: bool,
  /// The request for a title that is under way, so that only one runs and it ends with a stop or a deletion.
  pub(crate) naming: Option<crate::workspace::TitleRequest>,
  /// Ends the assistant if it does not answer the request to stop a stuck step; cleared when the turn ends.
  _stopping: Option<Task<()>>,
  /// Ends the assistant once the conversation has rested for a while.
  _idle: Option<Task<()>>,
  /// Draws the conversation every second while the assistant works, so that the time it has taken moves.
  _ticking: Option<Task<()>>,
  /// Whether it is drawn in a panel of another page, which has a header of its own and no room for the window's controls.
  pub(crate) embedded: bool,
  /// Whether this conversation is the one on screen; the text of one that is not is not drawn as it streams.
  shown: bool,
  /// Folds the redraws of streaming text into one per frame, with the timer that ends the running frame.
  pace: crate::stream_pace::StreamPace,
  _frame: Option<Task<()>>,
  /// The project the conversation is listed under, for its mark in the header.
  pub(crate) project: Option<ws_storage::Project>,
  /// The commands the running assistant listed.
  commands: Vec<Command>,
  /// Messages written while the assistant was at work, sent one at a time after each turn that completes. After a turn that was
  /// stopped or failed they are held until the user sends or discards them.
  pub(crate) later: queue::Queue,
  /// Whether the user asked the running turn to stop, which decides if the queue goes on after it.
  stop: Stop,
  /// The options picked for the questions of a request, by request and question.
  picks: HashSet<(String, usize, usize)>,
  /// How often the program had been updated when the running process was started.
  program_version: u64,
  options_open: bool,
  /// The choices of the card that wait for the next message.
  picked: Picked,
  /// What is open inside that card.
  card: CardView,
  /// The field that filters the models in the card of the model button.
  model_search: Entity<InputState>,
  /// The sent message that is being changed where it stands.
  editing: Option<inline_edit::Editing>,
  /// The text of the answer the next message replies to.
  replying: Option<String>,
  /// Text just selected in an answer and where the pointer let it go; the bar with *Cite* shows there.
  selected: Option<(String, Point<Pixels>)>,
  /// The card for the comment on a quote, while it is open, and its field.
  commenting: Option<selection::Commenting>,
  comment: Entity<TextareaState>,
  _comment: Subscription,
  /// Keeps the marks of the box drawn as tokens.
  _tokens: Subscription,
  /// Saves the box once typing pauses.
  _unsent: Option<Task<()>>,
  /// The quotes that go with the next message.
  cites: Vec<cite::Cite>,
  /// The position of the sent message that *Select All* of its menu took whole.
  whole_message: Option<usize>,
  /// Holds the keyboard while a message is taken whole, for the copy key.
  message_focus: FocusHandle,
  /// The lines added and removed by the conversation's work, which the workspace counts while the conversation is shown.
  pub(crate) changed_lines: Option<(usize, usize)>,
  /// The id of the copy button that was just pressed, which shows a check until `copied_reset` puts the copy icon back.
  copied: Option<SharedString>,
  copied_reset: Option<Task<()>>,
  /// What waits above the text to be sent with it, in the order of its marks.
  attachments: Vec<PathBuf>,
  /// Which of them had their mark in the box at its last change; one that loses its mark is taken away.
  marked: Vec<PathBuf>,
  /// The list open above the box while a marker is being typed.
  completion: Option<Completion>,
  /// The projects for the list after `#`, as the workspace told them; `None` until asked for and after the list closed.
  projects: Option<Vec<(PathBuf, String)>>,
  /// The files of the project, for the list after `@`; empty until the scan ends.
  files: Vec<PathBuf>,
  /// The skills on disk, read when the list after `$` first opens.
  skills: Option<Vec<completion::Skill>>,
  _scan: Option<Task<()>>,
  /// The running read of the skills, so that it is started once.
  _skills_load: Option<Task<()>>,
  /// The scrolling of the list, so that the row the keys are on stays in view.
  completion_scroll: ScrollHandle,
  /// How far the branch of the folder is behind `origin`, and whether the open pull request conflicts, as last looked at.
  behind: Option<ws_git::BehindBase>,
  /// The branch checked out in the conversation's folder, as the card last read it off the interface thread.
  pub(crate) checked_out: Option<SharedString>,
  pub(crate) conflicted: bool,
  /// The conflicts the assistant was asked to combine; the end of its turn takes the result to the branch.
  pub(crate) resolving: Option<Resolving>,
  /// Work of this conversation waits to be moved until conflicts are resolved.
  pub(crate) move_waits: bool,
  /// How often in a row the app asked for such a fix by itself, so that one which never succeeds reaches the user.
  pub(crate) fixes: u8,
  /// Counts the processes, so that the end of a replaced one is not taken for the end of the current one.
  generation: u64,
  /// What its turns changed that is not on its branch yet.
  pub turn_parts: crate::turn_files::TurnParts,
  /// Files (absolute) of which only some changes are known, such as those left from before the app started: they are committed whole.
  pub unclear: Vec<PathBuf>,
  _reading: Option<Task<()>>,
  _input: Subscription,
  /// Typing in the model search redraws the card.
  _model_search: Subscription,
}

impl EventEmitter<ChatEvent> for Chat {}

/// The `@` mention of a file, relative to the project when it is inside it. Spaces would end the mention, so such a path is quoted.
pub(crate) fn mention_of(path: &Path, folder: &Path) -> String {
  let path = path.strip_prefix(folder).unwrap_or(path).display().to_string();
  if path.contains(char::is_whitespace) {
    format!("@\"{path}\"")
  } else {
    format!("@{path}")
  }
}

/// The message with what is attached to it as a last paragraph of mentions, in the order of their marks.
pub(crate) fn with_attachments(mut message: String, attachments: &[PathBuf], folder: &Path) -> String {
  if attachments.is_empty() {
    return message;
  }
  if !message.is_empty() {
    message.push_str("\n\n");
  }
  message.push_str(&attachments.iter().map(|path| mention_of(path, folder)).collect::<Vec<_>>().join(" "));
  message
}

/// The list open above the box and the row the keys are on.
struct Completion {
  trigger: completion::Trigger,
  entries: Vec<completion::Entry>,
  active: usize,
}

/// The width, in rems, of the block that shows the pictures of a sent message.
const GALLERY_WIDTH: f32 = 20.;

/// Seconds since the epoch.
fn now() -> u64 {
  SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}

/// The time left until a usage window starts over.
pub(crate) fn remaining(resets_at: u64) -> String {
  let minutes = resets_at.saturating_sub(now()) / 60;
  match minutes {
    0..60 => trf("chatResetsInMinutesM", &[&minutes]),
    60..1440 => trf("chatResetsInHM", &[&(minutes / 60), &(minutes % 60)]),
    _ => trf("chatResetsInDH", &[&(minutes / 1440), &(minutes % 1440 / 60)]),
  }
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
  /// The tasks of this conversation that have not ended, for the resource census.
  pub(crate) fn pending_tasks(&self) -> usize {
    // A finished task stays in its field until the next one replaces it, so being there does not mean that it runs.
    let tasks = [
      &self.checkpoint,
      &self.glide,
      &self._stopping,
      &self._idle,
      &self._ticking,
      &self._frame,
      &self._unsent,
      &self.copied_reset,
      &self._scan,
      &self._skills_load,
      &self._reading,
    ];
    tasks.into_iter().flatten().filter(|task| !task.is_ready()).count() + usize::from(self.save_pending())
  }

  /// The bytes of messages and assistant events that wait, for the resource census.
  pub(crate) fn queued_bytes(&self) -> usize {
    let messages: usize = self.queued.iter().chain(self.later.iter()).map(String::len).sum();
    messages + self.process.as_ref().map_or(0, Process::queued_bytes)
  }

  /// What the message box holds, which the frame profile checks its keystrokes against.
  #[cfg(all(feature = "frame-profile", unix))]
  pub(crate) fn typed(&self, cx: &App) -> SharedString {
    self.input.read(cx).value()
  }

  /// The keyboard goes to the message box.
  pub fn focus(&self, window: &mut Window, cx: &mut App) {
    self.input.read(cx).focus_handle(cx).focus(window, cx);
  }

  /// Shows the newest message: the list goes to its end and stays there while late content, such as a long reply, is laid out.
  pub fn stick_to_end(&mut self) {
    self.list.set_follow_mode(FollowMode::Tail);
  }

  /// The assistant this conversation is with.
  pub fn assistant(&self, cx: &App) -> Option<Rc<Assistant>> {
    configured_one(&self.settings.read(cx).preferences.agents, &self.conversation.assistant)
  }

  /// How the assistant of this conversation is talked to. A conversation whose assistant has no adapter was never started, and
  /// reads as the first protocol.
  pub(crate) fn protocol(&self) -> &'static dyn Protocol {
    provider(&self.conversation.assistant).and_then(|provider| provider.protocol()).unwrap_or(&StreamJsonProtocol)
  }

  /// A conversation from a folder that is gone, such as a removed worktree, goes on in its project. The assistant's session was
  /// tied to that folder, so a new one starts.
  pub fn leave_missing_folder(&mut self) {
    let conversation = &mut self.conversation;
    if conversation.folder != conversation.project && !conversation.folder.is_dir() && conversation.project.is_dir() {
      conversation.folder = conversation.project.clone();
      conversation.drop_session();
    }
  }

  /// Sends what is written in the box.
  pub(crate) fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    // The marks of long pastes are opened here, so that everything below sees the whole message.
    let mut message = crate::pasted::expanded(self.input.read(cx).value().trim(), &self.pasted);
    let nothing = message.is_empty() && self.attachments.is_empty() && self.cites.is_empty();
    // While a question waits, what is written is the answer to it, as in the terminal.
    if self.answer_in_words(&message, window, cx) {
      // What the user sends is shown, wherever they were reading.
      self.stick_to_end();
      return;
    }
    if nothing {
      return;
    }
    // The text stays in the box while the turn belongs to another running app.
    if self.works_elsewhere() {
      cx.emit(ChatEvent::Elsewhere(String::new()));
      return;
    }
    if self.ask_large(&message, false, window, cx) {
      return;
    }
    // What the user sends is shown, wherever they were reading, also when it waits for the running turn.
    self.stick_to_end();
    // What is attached goes as mentions of the files, after the text.
    message = with_attachments(message, &std::mem::take(&mut self.attachments), &self.conversation.folder);
    // A very long paste goes as a file, before anything is put around the user's words.
    message = crate::message_box::file_long_pastes(message, &self.pasted, window, cx);
    self.input.update(cx, |input, cx| input.set_value("", window, cx));
    let message = cite::compose(&std::mem::take(&mut self.cites), &message);
    // A reply quotes the answer it is about, so that the assistant knows which one is meant.
    let message = match self.replying.take() {
      Some(quoted) => format!("{}\n\n{message}", quoted.lines().map(|line| format!("> {line}")).collect::<Vec<_>>().join("\n")),
      None => message,
    };
    // The user's own message is the one thing that brings a reader back to the end.
    self.stick_to_end();
    self.deliver(message, cx);
  }

  /// Whether `message` has to stay in its box for now because of what it would bring along. That is read off the interface
  /// thread; the message then goes by itself, or the user is asked first.
  pub(super) fn ask_large(&mut self, message: &str, edit: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
    // Agreeing counts for this one sending of this message.
    if self.confirmed_large.take().as_deref() == Some(message) || !self.conversation.names_others(message) {
      return false;
    }
    let (lookup, store, message) = (self.conversation.lookup(), self.store.clone(), message.to_string());
    let text = message.clone();
    let work = cx.background_executor().spawn(async move { lookup.read(&text, &store).characters() });
    self.measuring = Some(cx.spawn_in(window, async move |this, cx| {
      let size = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        // Changed meanwhile: what is in the box now was not asked to be sent.
        if this.written(edit, cx).as_deref() != Some(message.as_str()) {
          return;
        }
        if size > ws_conversation::LARGE_ADDITION {
          cx.emit(ChatEvent::LargeAddition(message, estimated_tokens(size), edit));
        } else {
          this.send_large(message, edit, window, cx);
        }
      });
    }));
    true
  }

  /// The words in the message box, or in the box of the message being changed.
  fn written(&self, edit: bool, cx: &App) -> Option<String> {
    let input = if edit { &self.editing.as_ref()?.input } else { &self.input };
    Some(crate::pasted::expanded(input.read(cx).value().trim(), &self.pasted))
  }

  /// Sends what is in the box after the user agreed to what it brings along.
  pub(crate) fn send_large(&mut self, message: String, edit: bool, window: &mut Window, cx: &mut Context<Self>) {
    self.confirmed_large = Some(message);
    if edit {
      self.send_edit(window, cx);
    } else {
      self.submit(window, cx);
    }
  }

  /// Sends a message the user wrote, or queues it while the assistant is at work.
  fn deliver(&mut self, message: String, cx: &mut Context<Self>) {
    if self.conversation.working {
      self.later.push(message);
      cx.notify();
    } else {
      // The user's message goes to what is chosen for the app, which may not be where the conversation was held so far.
      self.take_up_choices(cx);
      self.send(message, cx);
    }
  }

  /// Saves, and tells the lists that show the conversation. The messages stay where they are scrolled to: only `following`, which the
  /// user's own scrolling and sending decide, moves the list to its end.
  pub(crate) fn changed(&mut self, cx: &mut Context<Self>) {
    // Written in the background, so that no update waits for the disk or for another app's write.
    self.save_later(cx);
    self.record_spending(cx);
    self.pending = self.conversation.pending_additions();
    cx.emit(ChatEvent::Changed);
    cx.notify();
  }

  /// Gives this conversation's assistant the app's tools or not, from its next start on.
  pub(crate) fn set_app_tools(&mut self, on: bool, cx: &mut Context<Self>) {
    self.conversation.app_tools = Some(on);
    self.stale = true;
    self.changed(cx);
  }

  /// Applies what was done in the card of the model. A new model, reasoning or mode takes effect with the next message, which starts a
  /// process that goes on with the same session.
  fn card_action(&mut self, action: CardAction, cx: &mut Context<Self>) {
    match action {
      CardAction::Show(tab) => self.card.tab = Some(tab),
      CardAction::ShowMore => self.card.more = true,
      // The workspace keeps the preferences.
      CardAction::Favorite(key) => cx.emit(ChatEvent::Favorite(key)),
      CardAction::Model { agent, name } => self.pick_model(agent, name, cx),
      CardAction::Effort(name) => {
        if self.waits_for_next_turn(cx) {
          self.picked.effort = Some(name);
        } else {
          self.adopt_selection(cx);
          self.choose(|conversation| conversation.effort = name, cx);
        }
      }
      CardAction::Mode(name) => {
        if self.waits_for_next_turn(cx) {
          self.picked.mode = Some(name);
        } else {
          self.adopt_selection(cx);
          self.choose(|conversation| conversation.mode = name, cx);
        }
      }
      // The assistant of a conversation follows the choice made for the app, so its card does not offer this.
      CardAction::AddAgent => {}
    }
    cx.notify();
  }

  /// The assistant the next message goes to: the one chosen for the app when the conversation moves there, else its own.
  fn next_agent(&self, cx: &App) -> String {
    self.next_selection(cx).map_or_else(|| self.conversation.assistant.clone(), |(next, _)| next.id)
  }

  /// Whether a choice has to be kept for the next message: the running turn keeps what it started with, and another assistant takes
  /// its own choices only once the conversation has moved to it.
  fn waits_for_next_turn(&self, cx: &App) -> bool {
    self.conversation.working || self.next_agent(cx) != self.conversation.assistant
  }

  /// Chooses a model in the card. One of another assistant makes that assistant the app's choice, so that the conversation moves to
  /// it with the next message, taking along what was said and done so far.
  fn pick_model(&mut self, agent: String, name: Option<String>, cx: &mut Context<Self>) {
    let switches = agent != self.next_agent(cx);
    if switches {
      // Picking another assistant also ends keeping the one it was started with.
      self.conversation.kept_from = None;
      // Reasoning and modes belong to one assistant, so what was picked for the other one goes.
      self.picked = Picked::default();
      cx.emit(ChatEvent::UseAssistant(agent.clone()));
    }
    if switches || self.waits_for_next_turn(cx) {
      self.picked.model = Some((agent, name));
    } else {
      self.adopt_selection(cx);
      self.apply_model(name, cx);
    }
  }

  /// Gives the conversation a model of its own assistant.
  fn apply_model(&mut self, name: Option<String>, cx: &mut Context<Self>) {
    // A level the new model does not take goes back to the default.
    let levels = self.assistant(cx).and_then(|assistant| {
      let model = assistant.models.iter().find(|model| Some(&model.name) == name.as_ref())?;
      Some(model.levels.clone())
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

  /// Takes up what the user chose since the last turn, before a message of theirs starts the next one: the assistant and account,
  /// and then what was picked in the card meanwhile. A running turn is left as it is.
  pub(crate) fn take_up_choices(&mut self, cx: &mut Context<Self>) {
    if self.conversation.working {
      return;
    }
    self.adopt_selection(cx);
    let Picked { model, effort, mode } = std::mem::take(&mut self.picked);
    // A model of an assistant the conversation could not move to is not one of this assistant's.
    if let Some((_, name)) = model.filter(|(agent, _)| *agent == self.conversation.assistant) {
      self.apply_model(name, cx);
    }
    if let Some(effort) = effort {
      self.choose(|conversation| conversation.effort = effort, cx);
    }
    if let Some(mode) = mode {
      self.choose(|conversation| conversation.mode = mode, cx);
    }
  }

  /// Changes a choice of the conversation and drops the process that was started with the old one.
  fn choose(&mut self, change: impl FnOnce(&mut Conversation), cx: &mut Context<Self>) {
    if self.conversation.working {
      return;
    }
    change(&mut self.conversation);
    self.generation += 1;
    self.drop_process();
    self.changed(cx);
  }
}
