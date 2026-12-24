//! The screen of one conversation: the messages, the requests waiting for an answer, and the box the next message is written in.

mod checkpoint;
use crate::strings::{tr, trf};
pub(crate) use checkpoint::checkpoint_prefix;
mod cite;
mod completion;
mod composer;
mod edit_queue;
mod header;
mod inline_edit;
mod process;
mod requests;
mod saving;
mod selection;
mod session;
mod stall;
mod summary;
mod tasks;
mod turns;
pub(crate) use tasks::TaskRow;

use crate::mentions::{readable_title, split_attachments};
use crate::{
  activity_state::age,
  assistants::{configured_one, named, Assistant},
  components::{approval_label, status_look},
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
    input::{Copy, Cut, Enter, Escape, InputEvent, InputState, MoveDown, MoveUp, Paste, SelectAll, Textarea, TextareaState},
    label::Label,
    menu::PopupMenuItem,
    progress::Progress,
    scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode},
    tooltip::Tooltip,
    v_flex, ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _, WindowExt as _,
  },
  prelude::*,
  *,
};
use std::{
  collections::HashSet,
  path::{Path, PathBuf},
  rc::Rc,
  time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use ws_conversation::{
  busy_elsewhere, provider, questions_of, save, set_busy, with_references, written_in, Command, Conversation, EditLocks, Event, Handoff, Item,
  Process, Protocol, Request, Start, StreamJsonProtocol, PLAN_TOOL, QUESTION_TOOL,
};

/// What the workspace does for a conversation.
pub(crate) enum ChatEvent {
  /// A row of the project card was used.
  Card(crate::components::CardRequest),
  /// A message was written while another running app drives the conversation; it was not added to it. The text is empty when it
  /// is still in the box.
  Elsewhere(String),
  /// A message waits and there is no process: the workspace decides how to start one.
  Connect,
  /// A message cannot be sent before the user agreed to something; it was not added to the conversation.
  Held(String, crate::trust_gate::Permission),
  /// The user asked to go on from this conversation in a new one.
  Branch,
  /// The user asked to change the name of the conversation's branch.
  RenameBranch,
  /// The user asked to see the changes of the folder the conversation works in.
  Review,
  /// The panel at the right was opened, so what it counts is wanted now.
  DetailsOpened,
  /// The user asked to read a file named in the summary.
  Open(PathBuf),
  /// A message came while the work of the conversation is out of the folder; it is sent once the work is back.
  Aside(String),
  /// A picture of the conversation was clicked; the window shows it large over everything.
  ShowImage(PathBuf),
  /// What a list of conversations shows about this one changed.
  Changed,
  /// A turn began or ended, or a tool finished that may have changed files. The workspace tells the changes in the folder apart, since
  /// other conversations work in it too.
  TurnBegan,
  ToolFinished(ws_conversation::Reach),
  TurnEnded,
  /// A running turn has reported nothing for a long while; the text says what it was doing.
  Stalled(String),
  /// The switch of the terminal drawer was pressed. The workspace holds the drawer, which all conversations share.
  ToggleDrawer,
  /// The switch of the panel at the right was pressed; that panel is shared the same way.
  ToggleSide,
  /// The user asked to hand a task to another conversation.
  Delegate,
  /// The user asked to read a task, or the conversation a task came from.
  OpenTask(String),
  /// The user stopped this conversation's turn or asked to stop its tasks: they stop with it.
  StopTasks,
  /// The user approves the work, which merges it.
  Approve,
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
  /// To stop the step it is stuck on and go on with what is queued.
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
  /// The tasks delegated from here, and for a task the conversation it came from.
  tasks: Vec<TaskRow>,
  task_parent: Option<TaskRow>,
  /// Where conversations are saved.
  store: PathBuf,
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
  /// The turns as a list that builds only those in sight, one item each, with one more at the end for what waits on the user.
  list: ListState,
  /// Keeps the saves of the transcript in order.
  saves: saving::Saves,
  /// The smooth scroll to the end, while it runs.
  glide: Option<Task<()>>,
  /// The turns whose tool calls the user unfolded, by the position of their first entry.
  open_turns: HashSet<usize>,
  /// The thoughts the user unfolded, by their position.
  open_thoughts: HashSet<usize>,
  /// When the running turn last showed a sign of life, and whether the user was already told that it went quiet.
  heard: Instant,
  stall_told: bool,
  /// Ends the assistant if it does not answer the request to stop a stuck step; cleared when the turn ends.
  _stopping: Option<Task<()>>,
  /// Ends the assistant once the conversation has rested for a while.
  _idle: Option<Task<()>>,
  /// Draws the conversation every second while the assistant works, so that the time it has taken moves.
  _ticking: Option<Task<()>>,
  /// The project the conversation is listed under, for its mark in the header.
  pub(crate) project: Option<ws_storage::Project>,
  /// The commands the running assistant listed.
  commands: Vec<Command>,
  /// Messages written while the assistant was at work, sent one at a time after each turn that completes. After a turn that was
  /// stopped or failed they are held until the user sends or discards them.
  pub(crate) later: Vec<String>,
  /// Whether the user asked the running turn to stop, which decides if the queue goes on after it.
  stop: Stop,
  /// The options picked for the questions of a request, by request and question.
  picks: HashSet<(String, usize, usize)>,
  /// How tall the message box was when it was last drawn, for the room the messages leave it.
  box_height: std::rc::Rc<std::cell::Cell<Pixels>>,
  /// The width of the view under the header, which decides whether the details stand beside the messages.
  card_room: crate::components::CardRoom,
  /// How often the program had been updated when the running process was started.
  program_version: u64,
  options_open: bool,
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
  /// The quotes that go with the next message.
  cites: Vec<cite::Cite>,
  /// The lines added and removed in the uncommitted files of the folder, which the workspace counts while the panel is open.
  pub(crate) changed_lines: Option<(usize, usize)>,
  /// The project's actions and local servers, as the window hands them over for the card.
  pub(crate) actions: Vec<ws_storage::ProjectAction>,
  /// How many of `actions`, from the front, the user saved: the others come from the project's `tasks.json`.
  pub(crate) saved_actions: usize,
  pub(crate) servers: Vec<ws_process::Server>,
  /// The id of the copy button that was just pressed, which shows a check until `copied_reset` puts the copy icon back.
  copied: Option<SharedString>,
  copied_reset: Option<Task<()>>,
  /// What waits above the text to be sent with it, in the order of its marks.
  attachments: Vec<PathBuf>,
  /// The mark under the pointer in the box, whose preview shows.
  hovered_mark: crate::attachment_view::HoveredMark,
  /// The list open above the box while a marker is being typed.
  completion: Option<Completion>,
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
  /// The buttons the activity drawer adds at the end of the header (open in its place, close); `None` outside the drawer.
  pub(crate) drawer_actions: Option<std::rc::Rc<dyn Fn() -> AnyElement>>,
  outputs_open: bool,
  sources_all: bool,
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
    0..60 => trf("Resets in {minutes}m", &[&minutes]),
    60..1440 => trf("Resets in {}h {}m", &[&(minutes / 60), &(minutes % 60)]),
    _ => trf("Resets in {}d {}h", &[&(minutes / 1440), &(minutes % 1440 / 60)]),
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
  /// Shows `conversation`, saved under `store`.
  pub fn new(conversation: Conversation, store: PathBuf, settings: Entity<SettingsModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
    // Enter sends the message and Shift+Enter starts a new line, as in other chats.
    let input = cx.new(|cx| {
      let (fewest, most) = crate::message_box::MESSAGE_LINES;
      TextareaState::new(window, cx).auto_grow(fewest, most).placeholder(tr("Ask anything. @ files, $ skills, / commands")).submit_on_enter(true)
    });
    let subscription = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
      // Shift+Enter only adds a line break, so it must not send. While the completion list is open, Enter takes a row instead.
      if matches!(event, InputEvent::PressEnter { shift: false, .. }) && this.completion.is_none() {
        this.submit(window, cx);
      } else if matches!(event, InputEvent::Change) {
        // Typing a marker opens the list; anything else closes it.
        this.refresh_completion(cx);
      }
    });
    // The marks of the box follow from its text, typed or put in by the app; observing covers both.
    let token_subscription = cx.observe(&input, |this, input, cx| crate::attachment_view::sync_tokens(&input, &this.attachments, cx));
    let model_search = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Search models…")));
    let search_subscription = cx.subscribe(&model_search, |_, _, event: &InputEvent, cx| {
      if matches!(event, InputEvent::Change) {
        cx.notify();
      }
    });
    let comment = cx.new(|cx| TextareaState::new(window, cx).placeholder(tr("Add an optional comment…")).submit_on_enter(true));
    // Enter keeps the quote for later, ⌘Enter sends it at once.
    let comment_subscription = cx.subscribe_in(&comment, window, |this, _, event: &InputEvent, window, cx| match event {
      InputEvent::PressEnter { shift: false, secondary: true } => this.send_comment(window, cx),
      InputEvent::PressEnter { shift: false, .. } => this.save_comment(window, cx),
      _ => {}
    });
    // Follows its end until the user scrolls away from it. The height is a guess for turns not measured yet, which the scrollbar
    // is sized by until they are.
    let list = ListState::new(0, ListAlignment::Top, OVERDRAW).with_uniform_item_height(TURN_HEIGHT_GUESS);
    list.set_follow_mode(FollowMode::Tail);
    let chat = cx.entity().downgrade();
    list.set_scroll_handler(move |_, _, cx| {
      let _ = chat.update(cx, |chat, cx| {
        // The user's own scrolling wins over the glide to the end, and a bar left at the pointer would no longer be beside its text.
        chat.glide = None;
        chat.selected = None;
        cx.notify();
      });
    });
    let unclear = conversation.loose_files();
    // Beside the folder of the conversations, so that every window and app of this data takes turns in one line.
    let edits = EditLocks::new(store.with_file_name("edits"), conversation.id.clone());
    Self {
      edits,
      blocked: Vec::new(),
      conversation,
      tasks: Vec::new(),
      task_parent: None,
      store,
      settings,
      process: None,
      relay: None,
      position: 0,
      saved: Instant::now(),
      queued: Vec::new(),
      ready: false,
      turn: None,
      checkpoint: None,
      input,
      pasted: Vec::new(),
      list,
      saves: Default::default(),
      glide: None,
      open_turns: HashSet::new(),
      open_thoughts: HashSet::new(),
      heard: Instant::now(),
      stall_told: false,
      _stopping: None,
      _idle: None,
      _ticking: None,
      project: None,
      commands: Vec::new(),
      later: Vec::new(),
      stop: Stop::No,
      picks: HashSet::new(),
      box_height: std::rc::Rc::default(),
      card_room: Default::default(),
      program_version: 0,
      options_open: false,
      card: CardView::default(),
      model_search,
      editing: None,
      replying: None,
      selected: None,
      commenting: None,
      comment,
      _comment: comment_subscription,
      _tokens: token_subscription,
      cites: Vec::new(),
      changed_lines: None,
      actions: Vec::new(),
      saved_actions: 0,
      servers: Vec::new(),
      copied: None,
      copied_reset: None,
      attachments: Vec::new(),
      hovered_mark: None,
      completion: None,
      files: Vec::new(),
      skills: None,
      _scan: None,
      _skills_load: None,
      completion_scroll: ScrollHandle::new(),
      behind: None,
      checked_out: None,
      conflicted: false,
      resolving: None,
      move_waits: false,
      fixes: 0,
      drawer_actions: None,
      outputs_open: false,
      sources_all: false,
      generation: 0,
      turn_parts: Default::default(),
      unclear,
      _reading: None,
      _input: subscription,
      _model_search: search_subscription,
    }
  }

  /// Whether the thread details are open. The choice is the profile's, so every conversation follows it.
  pub(crate) fn summary_open(&self, cx: &App) -> bool {
    self.settings.read(cx).preferences.thread_details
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
  pub fn assistant(&self, cx: &App) -> Option<Assistant> {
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
      conversation.session = None;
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
    // What the user sends is shown, wherever they were reading, also when it waits for the running turn.
    self.stick_to_end();
    // What is attached goes as mentions of the files, after the text.
    message = with_attachments(message, &std::mem::take(&mut self.attachments), &self.conversation.folder);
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

  /// Sends a message the user wrote, or queues it while the assistant is at work.
  pub(crate) fn deliver(&mut self, message: String, cx: &mut Context<Self>) {
    if self.conversation.working {
      self.later.push(message);
      cx.notify();
    } else {
      self.send(message, cx);
    }
  }

  /// Shows that the approved work is on its way to the remote, or that this ended.
  pub fn set_pushing(&mut self, pushing: bool, cx: &mut Context<Self>) {
    if self.conversation.pushing != pushing {
      self.conversation.pushing = pushing;
      cx.notify();
    }
  }

  /// Takes in how the folder and the pull request stand against `origin`.
  pub fn set_base_state(&mut self, behind: Option<ws_git::BehindBase>, conflicted: bool, cx: &mut Context<Self>) {
    if (&self.behind, self.conflicted) == (&behind, conflicted) {
      return;
    }
    (self.behind, self.conflicted) = (behind, conflicted);
    cx.emit(ChatEvent::Changed);
    cx.notify();
  }

  /// The strips that say what is wrong with where the work starts or goes, each with what fixes it.
  fn render_base_state(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
    let mut strips = Vec::new();
    let conversation = &self.conversation;
    let in_request = conversation.board_status() == ws_conversation::Status::PullRequest;
    if let Some(branch) = conversation.open_branch().filter(|_| self.conflicted && in_request && !conversation.working) {
      let fix = Button::new("chat-fix-conflicts").label(tr("Fix")).on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::FixConflicts)));
      strips.push(crate::components::repository_notice(trf("This pull request conflicts with {}.", &[&branch.base]), fix, cx));
    }
    if self.move_waits && !conversation.working {
      let review = Button::new("chat-review-move").label(tr("Review")).on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::ReviewMove)));
      strips.push(crate::components::repository_notice(tr("Work waits to be moved until its conflicts are resolved.").to_string(), review, cx));
    }
    // Work on a branch of its own has started already, from where it started.
    if let Some(behind) = self.behind.as_ref().filter(|_| conversation.open_branch().is_none() && !conversation.working) {
      let base = behind.base.clone();
      let update =
        Button::new("chat-update-base").label(tr("Update")).on_click(cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::UpdateBase(base.clone()))));
      strips.push(crate::components::repository_notice(crate::components::behind_text(behind), update, cx));
    }
    strips
  }

  /// Takes in what one of its tools changed in the repository at `root`.
  pub fn claim(&mut self, root: &Path, parts: Vec<ws_git::Part>, cx: &mut Context<Self>) {
    self.conversation.touch(parts.iter().map(|part| root.join(&part.file)).collect());
    self.turn_parts.add(parts);
    self.changed(cx);
  }

  /// These changes and files are committed or need no commit. Files that changed again meanwhile still wait.
  pub fn place(&mut self, files: &[PathBuf], parts: &[ws_git::Part], cx: &mut Context<Self>) {
    self.turn_parts.committed(parts);
    let mut loose = self.conversation.loose_files();
    loose.retain(|file| !files.contains(file) || self.turn_parts.holds(file));
    self.unclear.retain(|file| loose.contains(file));
    self.conversation.loose = Some(loose);
    self.changed(cx);
  }

  /// The branch of the work is on the remote.
  pub fn mark_pushed(&mut self, cx: &mut Context<Self>) {
    self.conversation.pushed();
    self.changed(cx);
  }

  /// Remembers the pull request that was opened for its branch.
  pub fn set_pull_request(&mut self, number: u64, cx: &mut Context<Self>) {
    if let Some(branch) = &mut self.conversation.branch {
      branch.pull_request = Some(number);
      self.changed(cx);
    }
  }

  /// The work is merged, or there was none: nothing waits any longer.
  pub fn settle(&mut self, cx: &mut Context<Self>) {
    self.conversation.settle();
    if !self.conversation.working {
      self.turn_parts = Default::default();
      self.unclear.clear();
    }
    self.changed(cx);
  }

  /// Takes in that its work was discarded; see [`Conversation::discard`].
  pub fn discard(&mut self, notice: String, branch_deleted: bool, cx: &mut Context<Self>) {
    self.conversation.discard(notice, branch_deleted);
    self.turn_parts = Default::default();
    self.unclear.clear();
    self.resolving = None;
    self.fixes = 0;
    self.stick_to_end();
    self.changed(cx);
  }

  /// Remembers whether the work of the open branch is out of the folder.
  pub fn set_aside(&mut self, aside: bool, cx: &mut Context<Self>) {
    if let Some(branch) = self.conversation.branch.as_mut().filter(|branch| branch.aside != aside) {
      branch.aside = aside;
      self.changed(cx);
    }
  }

  /// Lets go of the files under `folder`, which were only there for a while.
  pub fn forget_files(&mut self, folder: &Path, cx: &mut Context<Self>) {
    self.conversation.forget_files(folder);
    self.unclear.retain(|file| !file.starts_with(folder));
    self.changed(cx);
  }

  /// Shows or hides that a move of its work waits for conflicts to be resolved.
  pub fn set_move_waits(&mut self, waits: bool, cx: &mut Context<Self>) {
    if self.move_waits != waits {
      self.move_waits = waits;
      cx.notify();
    }
  }

  /// Remembers the branch the work was committed to.
  pub fn set_branch(&mut self, branch: ws_conversation::WorkBranch, cx: &mut Context<Self>) {
    // Work that goes to another branch leaves the one that was there before behind.
    if self.conversation.branch_name.as_deref() != Some(branch.name.as_str()) {
      self.conversation.adopted_at = None;
    }
    self.conversation.branch = Some(branch);
    self.changed(cx);
  }

  /// Keeps a name for the branch of the work. The lists that show the conversation have nothing new to read.
  pub fn keep_branch_name(&mut self, name: String, cx: &mut Context<Self>) {
    self.conversation.branch_name = Some(name);
    if let Err(error) = self.save_now() {
      crate::failures::save_failed(tr("the conversation"), error, cx);
    }
    cx.notify();
  }

  /// Names the branch of its work as the user asked.
  pub fn name_branch(&mut self, name: &str, cx: &mut Context<Self>) {
    self.conversation.name_branch(name);
    self.changed(cx);
  }

  /// Keeps the conversation at the top of the sessions list, or lets it go back to its place by time.
  pub fn set_pinned(&mut self, pinned: bool, cx: &mut Context<Self>) {
    self.conversation.pinned = pinned;
    self.changed(cx);
  }

  /// Sets the conversation aside, or brings it back to the active list.
  pub fn set_archived(&mut self, archived: bool, cx: &mut Context<Self>) {
    self.conversation.archived = archived;
    // What is set aside no longer stands at the top.
    self.conversation.pinned &= !archived;
    self.changed(cx);
  }

  /// Saves, and tells the lists that show the conversation. The messages stay where they are scrolled to: only `following`, which the
  /// user's own scrolling and sending decide, moves the list to its end.
  pub(crate) fn changed(&mut self, cx: &mut Context<Self>) {
    if let Err(error) = self.save_now() {
      crate::failures::save_failed(tr("the conversation"), error, cx);
    }
    cx.emit(ChatEvent::Changed);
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
}

/// How far above and below the view turns are built, so that scrolling does not show them appearing.
const OVERDRAW: Pixels = px(800.);

/// The height a turn is taken to have before it has been built.
const TURN_HEIGHT_GUESS: Pixels = px(240.);

/// How many frames the scroll to the end takes.
const GLIDE_STEPS: u32 = 18;

impl Chat {
  /// How far the view is above the end of the list.
  fn distance_to_end(&self) -> Pixels {
    self.list.max_offset_for_scrollbar().y + self.list.scroll_px_offset_for_scrollbar().y
  }

  /// Scrolls to the end over a few frames, fast at first and slowing as it arrives, and then follows the end again.
  fn glide_to_end(&mut self, cx: &mut Context<Self>) {
    self.glide = Some(cx.spawn(async move |this, cx| {
      for step in 1..=GLIDE_STEPS {
        cx.background_executor().timer(std::time::Duration::from_millis(16)).await;
        let kept = this.update(cx, |this, cx| {
          // A cubic ease out: this step's share of what is left. The end is read each frame, since the list may grow while it scrolls.
          let left = |step: u32| (1. - step as f32 / GLIDE_STEPS as f32).powi(3);
          this.list.scroll_by(this.distance_to_end() * (1. - left(step) / left(step - 1)));
          if step == GLIDE_STEPS {
            this.stick_to_end();
          }
          cx.notify();
        });
        if kept.is_err() {
          return;
        }
      }
    }));
  }

  /// Where each turn starts: at the first item and at every message of the user.
  fn turn_starts(&self) -> Vec<usize> {
    let items = &self.conversation.items;
    (0..items.len()).filter(|&at| at == 0 || matches!(items[at], Item::User { .. })).collect()
  }

  /// Gives the list an item for each turn and one for what waits on the user, keeping what it knows about those that stay.
  fn sync_list(&mut self, turns: usize) {
    let (old, new) = (self.list.item_count(), turns + 1);
    if old == new {
      return;
    }
    let kept = old.min(new).saturating_sub(1);
    self.list.splice(kept..old, new - kept);
    // The turn that was the last one changes its look once another follows; its place in the view stays.
    self.list.remeasure_items(kept.saturating_sub(1)..kept);
  }

  /// One item of the list: a turn, or after the last one the requests and notes that wait on the user.
  fn render_list_item(&mut self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
    let column = || v_flex().flex_none().w_full().max_w(rems(48.)).px_6();
    let starts = self.turn_starts();
    let shown = match starts.get(ix) {
      Some(&start) => {
        let end = starts.get(ix + 1).copied().unwrap_or(self.conversation.items.len());
        let turn = self.render_turn(start, &self.conversation.items[start..end], ix + 1 == starts.len(), cx);
        column().py_3().gap_4().children(turn)
      }
      None => {
        let mut requests = self.render_requests(cx);
        requests.extend(self.render_edit_queue(cx));
        requests.extend(self.render_stall(cx));
        column().when(!requests.is_empty(), |column| column.py_2().gap_3().children(requests))
      }
    };
    v_flex().w_full().items_center().child(shown).into_any_element()
  }
}

impl Render for Chat {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    self.sync_list(self.turn_starts().len());
    let column = || v_flex().flex_none().w_full().max_w(rems(48.)).px_6();
    // In a narrow view the details give way to the messages; the user's choice to show them stays.
    let summary = (self.summary_open(cx) && self.card_room.fits(window.rem_size())).then(|| self.render_summary(cx));
    // The messages run under the message box, which floats over them on a see-through card; room is left at their end so that the
    // last one can be read.
    // The box grows with its text and pictures, so the room follows its height as it was last drawn, with a gap above and below.
    let room = rems(11.).to_pixels(window.rem_size()).max(self.box_height.get() + rems(3.5).to_pixels(window.rem_size()));
    let (drawn, view) = (self.box_height.clone(), cx.entity().downgrade());
    let message_box = column().child(self.render_box(window, cx)).on_children_prepainted(move |bounds, window, cx| {
      let Some(height) = bounds.first().map(|bounds| bounds.size.height) else { return };
      // Drawn once more with the new room; the same height again asks for nothing.
      if drawn.replace(height) != height {
        let view = view.clone();
        window.defer(cx, move |_, cx| {
          let _ = view.update(cx, |_, cx| cx.notify());
        });
      }
    });
    let at_end = self.distance_to_end() < rems(2.).to_pixels(FONT_SIZE);
    let to_end = (!at_end && !self.list.is_following_tail()).then(|| {
      Button::new("chat-scroll-end")
        .cursor_pointer()
        .small()
        .rounded_md()
        .outline()
        .icon(Icon::empty().path("icons/chevron-down.svg"))
        .label(tr("Scroll to end"))
        .on_click(cx.listener(|this, _, _, cx| this.glide_to_end(cx)))
    });
    // The button stands over the messages, so it has a solid ground of its own: the window's surface may be see-through.
    let to_end = to_end.map(|button| div().rounded_md().shadow_md().bg(crate::theme::modal_fill().unwrap_or(cx.theme().popover)).child(button));
    let conversation = v_flex().flex_1().min_w_0().h_full().child(
      div()
        .relative()
        .flex_1()
        .min_h_0()
        .child(
          div()
            .id("chat-messages")
            .size_full()
            .child(list(self.list.clone(), cx.processor(|this, ix: usize, _, cx| this.render_list_item(ix, cx))).size_full().pt_2().pb(room)),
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
            .children(self.render_base_state(cx).into_iter().map(|strip| column().child(strip)))
            .child(message_box),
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
          .on_children_prepainted({
            let (room, view) = (self.card_room.clone(), cx.entity().downgrade());
            move |bounds, window, cx| {
              if let Some(row) = bounds.first() {
                room.measured(row.size.width, &view, window, cx);
              }
            }
          })
          .child(h_flex().flex_1().min_w_0().h_full().child(conversation).children(summary))
          // The scrollbar over the right edge of the view, beyond the details when they are open: shown while the messages scroll,
          // faded out when they rest.
          .child(div().absolute().inset_0().child(
            Scrollbar::new(&self.list).id("chat-scrollbar").axis(ScrollbarAxis::Vertical).mode(ScrollbarMode::Scrolling).viewport_from_layout(),
          )),
      )
      .children(self.render_selection(cx))
  }
}
