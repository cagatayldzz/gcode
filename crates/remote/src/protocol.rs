//! The requests a phone makes. A line is `{"id": 1, "method": "…", …}`; the answer carries the same id with `ok`, `unchanged` or
//! `error`. The first line of a connection must be `hello` with the pairing secret and the phone's protocol version; its answer names the
//! computer's version and capabilities.
//! A request is answered when it is done, so a phone may send the next one meanwhile and tells the answers apart by their ids;
//! `{"method": "cancel", "request": 7}` says that the answer to request 7 is no longer waited for. A request that changes something
//! carries an `operation` id of the phone's own; sending it again under that id does it once.
//! After `watch` the connection only carries the computer's lines: the conversation, then each `change` to it, and a `ping` while
//! there is none.

use crate::{Cancel, Edit, FileChange, Reviewed, SearchQuery, Signal, StartChoice};
use serde::Deserialize;
use serde_json::Value;
use std::sync::mpsc::Sender;
use ws_storage::{Every, Schedule};

/// Raised when a change would break a phone that is not updated.
pub const PROTOCOL_VERSION: u32 = 1;

/// The oldest phone that is still served. A phone that names no version speaks version 1.
pub const OLDEST_PHONE_VERSION: u32 = 1;

/// The methods this computer answers, told to the phone so that it offers only those. A computer that lists none answers the ones
/// of version 1, so a new method has to be added here to be offered.
pub const CAPABILITIES: &[&str] = &[
  "overview",
  "thread",
  "watch",
  "send",
  "start",
  "start_options",
  "composer",
  "choose",
  "input",
  "answer",
  "reply",
  "stop",
  "folder",
  "file",
  "git",
  "repository",
  "git_status",
  "git_diff",
  "git_stage",
  "git_run",
  "git_task",
  "terminals",
  "screen",
  "previews",
  "tunnel",
  "attach",
  "attachment",
  "usage",
  "settings",
  "change_setting",
  "backup_status",
  "trust_project",
  "find_files",
  "project_tests",
  "run_test",
  "packages",
  "running_commands",
  "stop_command",
  "notices",
  "dismiss_notice",
  "snippets",
  "feedback",
  "debug",
  "trust_list",
  "distrust",
  "environment",
  "secrets",
  "profiles",
  "skills",
  "storage",
  "backup",
  "workspace_export",
  "workspace_import",
  "hosting_accounts",
  "agent_accounts",
  "computer_terminal",
  "device_setup",
  "design",
  "spotify",
  "back_up_now",
  "automations",
  "save_automation",
  "switch_automation",
  "run_automation",
  "delete_automation",
  "devices",
  "device",
  "frame",
  "touch",
  "pulls",
  "pull_draft",
  "open_pull",
  "pull",
  "pull_diff",
  "pull_review",
  "merge_pull",
  "runs",
  "run_jobs",
  "job_log",
  "rerun_run",
  "extensions",
  "toggle",
  "notes",
  "note",
  "createnote",
  "editnote",
  "pinnote",
  "deletenote",
  "buffer",
  "save",
  "history",
  "version",
  "shells",
  "open_shell",
  "close_shell",
  "shell_input",
  "console",
  "projects",
  "favorite",
  "open_project",
  "clone_project",
  "create_project",
  "import_project",
  "cancel_task",
  "actions",
  "run_action",
  "stop_action",
  "language",
  "apply_edit",
  "search",
  "replace_preview",
  "replace",
  "plan_change",
  "change_file",
  "threads",
  "entries",
  "tool_output",
  "organize",
  "find_threads",
  "lineage",
  "edit_queued",
  "cancel_queued",
  "regenerate",
  "branch",
  "upload_begin",
  "upload_chunk",
  "upload_cancel",
  "submit",
  "repositories",
  "issues",
  "issue",
  "create_issue",
  "edit_issue",
  "comment_issue",
  "set_issue_state",
  "tasks",
  "worktrees",
  "task_review",
  "task_merge",
  "work",
  "continuation",
  "push_register",
  "push_revoke",
  "push_event",
  "browser_tabs",
  "browser",
  "browser_frame",
  "browser_input",
  "tool_servers",
  "change_tool_server",
];

/// What this computer does beyond answering methods, listed to the phone with them.
///
/// - `multiplex`: requests of one connection are answered as each is done, not in the order sent, and `cancel` is understood.
/// - `operations`: a request with an `operation` id is carried out once, and `hello` names the `ledger` that remembers it.
/// - `maintenance`: the `repository` method takes the `maintenance` action.
pub const FEATURES: &[&str] = &["multiplex", "operations", "maintenance", "history_edit"];

/// Whose folder a look at files or the repository means: a listed project's, or the one a conversation works in.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Place {
  #[serde(default)]
  pub project: Option<String>,
  #[serde(default)]
  pub thread: Option<String>,
}

/// What a finger does on a device's screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TouchStroke {
  Down,
  Move,
  Up,
}

/// What can be done with one device.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "lowercase")]
pub enum DeviceAction {
  /// Starts the device, or connects to one that runs already, so that its screen can be read.
  Start,
  /// Turns the device off.
  Stop,
  /// Gives up the connection to the screen; the device goes on running.
  Release,
  Home,
  /// Android's back key.
  Back,
  /// Android's list of recent apps.
  Recents,
  /// A quarter turn.
  Rotate,
  /// Opens a deep link or web address.
  Link {
    url: String,
  },
  /// The last lines of the device's log.
  Logs,
  /// The screen as a PNG.
  Screenshot,
  /// Starts recording the screen.
  Record,
  /// Stops the recording and keeps its video on the computer.
  Finish,
  /// The video that was last recorded.
  Video,
  /// The apps a listed project has built for this kind of device.
  Builds {
    project: String,
  },
  /// Installs one of those builds and opens it.
  Install {
    project: String,
    build: String,
  },
}

/// What a phone does with a shared browser tab.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "lowercase")]
pub enum BrowserAction {
  /// Puts the tab on the computer's screen, which is where its pictures are taken.
  Select,
  Back,
  Forward,
  Reload,
  Close,
  /// Goes to a web address.
  Open {
    url: String,
  },
}

/// What a phone does on the page of a shared tab. Places and distances are ten-thousandths of the picture.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum BrowserInput {
  Tap {
    x: u16,
    y: u16,
  },
  /// Scrolls what is at the place by `dx` across and `dy` down.
  Scroll {
    x: u16,
    y: u16,
    dx: i16,
    dy: i16,
  },
  /// Text for the field that has the focus.
  Text {
    text: String,
  },
  /// `enter`, `backspace` or `escape`.
  Key {
    key: String,
  },
}

/// What a new terminal runs.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ShellKind {
  /// The login shell, in a tab of its own or in a pane split off the terminal `split`.
  Shell {
    #[serde(default)]
    split: Option<String>,
    /// The new pane goes below instead of beside.
    #[serde(default)]
    down: bool,
  },
  /// One of the project's listed tasks, by the id it was listed with.
  Task { task: String },
  /// A saved SSH connection, by its name. A phone cannot write a destination of its own.
  Ssh { profile: String },
}

/// What a phone types: text, a named key, or both in that order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Typed {
  /// Pasted as it is, inside paste markers when the program asked for them.
  #[serde(default)]
  pub text: Option<String>,
  /// A key name such as `enter`, `up`, `tab` or a single letter.
  #[serde(default)]
  pub key: Option<String>,
  #[serde(default)]
  pub control: bool,
  #[serde(default)]
  pub alt: bool,
  #[serde(default)]
  pub shift: bool,
}

/// What a phone asks the language server about a file. Lines and columns start at 0 and columns count UTF-16 units.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "lowercase")]
pub enum LanguageAction {
  /// The problems of the file.
  Diagnostics,
  Completion {
    line: u32,
    column: u32,
  },
  Hover {
    line: u32,
    column: u32,
  },
  /// The declarations of the project named like `query`.
  Symbols {
    query: String,
  },
  Definition {
    line: u32,
    column: u32,
  },
  References {
    line: u32,
    column: u32,
  },
  /// A preview of giving the symbol there a new name.
  Rename {
    line: u32,
    column: u32,
    name: String,
  },
  /// A preview of the file as its server would format it.
  Format,
  /// The declarations of the file, as a tree written flat.
  Outline,
  /// Previews of the fixes offered for the line.
  Fixes {
    line: u32,
    column: u32,
  },
}

/// What the user decided about a permission or a plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Decision {
  Allow,
  /// Allow this tool for the rest of the conversation.
  Always,
  Deny,
}

/// An automation as the phone's form writes it. What it does not offer, such as the model, stays as it was.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct AutomationDraft {
  pub name: String,
  pub prompt: String,
  /// The path of a listed project.
  pub project: String,
  /// The id of an agent that can talk as a conversation.
  pub agent: String,
  pub once: bool,
  pub every: Every,
  /// `HH:MM` on the clock of the zone; not looked at for one that repeats within a day.
  pub time: String,
  /// The day of a weekly one, Monday being 0.
  pub weekday: i8,
  /// An IANA time zone name; empty follows the computer's clock.
  pub zone: String,
}

// Reading the written schedule.
impl AutomationDraft {
  /// When it runs; nothing when a time is needed and the one written is not hours and minutes.
  pub fn schedule(&self) -> Option<Schedule> {
    let within_day = !self.once && self.every.within_day();
    let written = self.time.split_once(':').and_then(|(hour, minute)| Some((hour.parse().ok()?, minute.parse().ok()?)));
    let (hour, minute) = if within_day { written.unwrap_or_default() } else { written? };
    Some(Schedule { once: self.once, every: self.every, hour, minute, weekday: self.weekday, zone: self.zone.clone() })
  }
}

/// What a review of a pull request says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
  Approve,
  /// Asks for changes.
  Changes,
  Comment,
}

/// A comment a review puts on one line of the diff.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct LineNote {
  pub path: String,
  pub line: u32,
  /// The comment is about a removed line, numbered as in the old file.
  #[serde(default)]
  pub old: bool,
  pub body: String,
}

/// What a phone does with a project's environment profiles.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum EnvironmentAction {
  List,
  Set { profile: String, name: String, value: String },
  Remove { profile: String, name: String },
  Activate { profile: String },
}

/// What a phone does with the named secrets.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum SecretAction {
  List,
  Set { name: String, category: String, value: String },
  Remove { name: String },
}

/// What a phone does with the app's profiles.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ProfileAction {
  List,
  Add { name: String },
  Rename { profile: String, name: String },
  Delete { profile: String },
}

/// What a phone does with the backups.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum BackupAction {
  /// Reads the newest backup and says whether it is whole.
  Check,
  /// What restoring it would change, with nothing written.
  Preview,
  /// Puts it back; `merge` keeps what is here and adds the rest.
  Restore {
    #[serde(default)]
    merge: bool,
  },
  /// Takes the newest restore back.
  Undo,
}

/// What a phone does with the hosting accounts.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum HostingAccountAction {
  List,
  Connect {
    provider: String,
    #[serde(default)]
    host: String,
    #[serde(default)]
    organization: String,
    token: String,
  },
  Disconnect {
    key: String,
  },
}

/// What a phone does with the assistants' sign-ins.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum AgentAccountAction {
  List,
  /// Adds an account and starts its sign-in in the computer's terminal.
  Add {
    agent: String,
  },
  SignIn {
    agent: String,
    account: Option<String>,
  },
  SignOut {
    agent: String,
    account: Option<String>,
  },
  Remove {
    account: String,
  },
}

/// What a phone does with the computer's own terminal.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ComputerTerminalAction {
  Look,
  /// Types a line and presses Return.
  Line {
    text: String,
  },
  /// Sends Ctrl+C.
  Interrupt,
}

/// What a phone does to set devices up.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum DeviceSetupAction {
  Options,
  /// Makes a simulator (`ios`: device type and runtime) or an emulator (`android`: profile and system image).
  Create {
    platform: String,
    name: String,
    kind: String,
    system: String,
  },
  /// Downloads an iOS runtime of a version, or an Android system image, in the computer's terminal.
  Download {
    platform: String,
    system: String,
  },
}

/// What a phone looks at among the designs.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum DesignAction {
  List,
  /// A picture of one board of one design.
  Board {
    file: String,
    board: String,
  },
}

/// A button of the computer's Spotify player.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum SpotifyAction {
  Look,
  Toggle,
  Next,
  Previous,
}

/// What a phone asks of the debugger.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum DebugAction {
  /// How the session stands.
  Look,
  /// Builds and debugs one test of a trusted project.
  Start {
    file: String,
    name: String,
  },
  Continue,
  Pause,
  StepOver,
  StepInto,
  StepOut,
  Stop,
  /// Shows another frame of the call stack.
  Select {
    frame: i64,
  },
  /// Opens or closes a row of the variables.
  Toggle {
    key: String,
  },
  /// Sets or removes the breakpoint of a line, counted from 0.
  Breakpoint {
    file: String,
    line: u32,
  },
}

/// One request of a paired phone.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "method", rename_all = "lowercase")]
pub enum Method {
  /// The projects and the conversations.
  Overview,
  /// One conversation with what waits for the user.
  Thread { thread: String },
  /// The conversations listed after the cursor `before`, which the overview or an earlier page named.
  Threads { before: String },
  /// Up to `limit` entries of a conversation that end before the position `before`. `at` and `mark` name an entry the phone
  /// holds, so that a transcript which was rewritten meanwhile is not mixed with what it has.
  Entries { thread: String, at: usize, mark: String, before: usize, limit: usize },
  /// The whole summary and output of the tool step at `position`, a piece from the character `offset` on.
  #[serde(rename = "tool_output")]
  ToolOutput { thread: String, position: usize, mark: String, offset: usize },
  /// The same, followed by what changes in it until the phone closes the connection.
  Watch { thread: String },
  /// A message for a conversation.
  Send { thread: String, text: String },
  /// A new conversation in one of the listed projects. Without a choice it starts with what the computer's settings say.
  Start {
    project: String,
    text: String,
    #[serde(default)]
    choice: Option<StartChoice>,
  },
  /// What a new conversation in a listed project can be started with.
  #[serde(rename = "start_options")]
  StartOptions { project: String },
  /// What the message box of a conversation offers: the models, reasoning levels, permission modes and the account's limits.
  Composer { thread: String },
  /// The model, reasoning level and permission mode the next message of a conversation goes with; `None` is the assistant's
  /// default. All three are sent, as the phone showed them.
  Choose {
    thread: String,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    effort: Option<String>,
    #[serde(default)]
    mode: Option<String>,
  },
  /// The whole input of a waiting request, for one that was sent cut off.
  Input { thread: String, request: String },
  /// The decision about a permission request or a plan. Agreeing names the revision of the request that was reviewed.
  Answer {
    thread: String,
    request: String,
    decision: Decision,
    #[serde(default)]
    revision: Option<String>,
  },
  /// The answers to the assistant's questions, each as the question and the answer.
  Reply { thread: String, request: String, answers: Vec<(String, String)> },
  /// Ends the running turn.
  Stop { thread: String },
  /// Pins or unpins and archives or restores a conversation; what is absent stays.
  Organize {
    thread: String,
    #[serde(default)]
    pinned: Option<bool>,
    #[serde(default)]
    archived: Option<bool>,
  },
  /// Searches all conversations, archived ones when asked; without words it lists the archived ones.
  #[serde(rename = "find_threads")]
  FindThreads {
    #[serde(default)]
    query: String,
    #[serde(default)]
    archived: bool,
  },
  /// Where a conversation came from and what was branched off it.
  Lineage { thread: String },
  /// New words for a message that still waits in the queue.
  #[serde(rename = "edit_queued")]
  EditQueued { thread: String, message: String, text: String },
  /// Takes a waiting message out of the queue.
  #[serde(rename = "cancel_queued")]
  CancelQueued { thread: String, message: String },
  /// Sends the message at `position` again, while it is still the one said at `at`.
  Regenerate { thread: String, position: usize, at: u64 },
  /// Starts a new conversation that refers to this one.
  Branch { thread: String, text: String },
  /// A picture attached to a message of a conversation, by the path the message names it with.
  Attachment { thread: String, path: String },
  /// The entries of a folder; `path` is relative to the place, empty for the place itself.
  Folder {
    #[serde(flatten)]
    place: Place,
    path: String,
  },
  /// The text of a file, relative to the place.
  File {
    #[serde(flatten)]
    place: Place,
    path: String,
  },
  /// The branch and the changed files of the place's repository.
  Git {
    #[serde(flatten)]
    place: Place,
  },
  /// The history and branches of a listed project's repository, and finishing what stopped on conflicts.
  Repository {
    project: String,
    #[serde(flatten)]
    action: crate::RepositoryAction,
  },
  /// What there is to review before staging, committing or publishing in the place's repository. `remote` picks where a push
  /// would go.
  #[serde(rename = "git_status")]
  GitStatus {
    #[serde(flatten)]
    place: Place,
    #[serde(default)]
    remote: Option<String>,
  },
  /// The diff of one file on one side, in hunks, with the revision of what was read.
  #[serde(rename = "git_diff")]
  GitDiff {
    #[serde(flatten)]
    place: Place,
    path: String,
    side: crate::GitSide,
  },
  /// Stages an unstaged change or unstages a staged one, the whole file or the hunks at these positions, while the diff still
  /// has the revision that was read.
  #[serde(rename = "git_stage")]
  GitStage {
    #[serde(flatten)]
    place: Place,
    path: String,
    side: crate::GitSide,
    revision: String,
    #[serde(default)]
    hunks: Vec<usize>,
  },
  /// Starts a commit, fetch, pull, push or message under an id of the phone's own; sending it again starts nothing more.
  #[serde(rename = "git_run")]
  GitRun {
    #[serde(flatten)]
    place: Place,
    task: String,
    #[serde(flatten)]
    action: crate::GitAction,
  },
  /// How such a task stands.
  #[serde(rename = "git_task")]
  GitTask { task: String },
  /// Where to tell this phone about waiting requests and finished work: its delivery token, and that of a running Live Activity.
  #[serde(rename = "push_register")]
  PushRegister {
    device: String,
    token: String,
    environment: ws_push::Environment,
    tag: String,
    #[serde(default)]
    activity: Option<String>,
  },
  /// Stops telling this phone.
  #[serde(rename = "push_revoke")]
  PushRevoke { device: String },
  /// Where the event of a notification leads. It only reads: nothing in a notification can answer a request.
  #[serde(rename = "push_event")]
  PushEvent { event: String },
  /// The terminals of a listed project; an empty one means those of the home folder.
  Terminals { project: String },
  /// What one of those terminals shows.
  Screen { project: String, terminal: String },
  /// The terminals of a listed project (or the home folder) with their tabs, and what can be started there.
  Shells { project: String },
  /// Opens a terminal. `request` is an id of the phone's own: sending it again answers with the same terminal.
  #[serde(rename = "open_shell")]
  OpenShell {
    project: String,
    request: String,
    #[serde(flatten)]
    what: ShellKind,
  },
  /// Ends a terminal and what runs in it.
  #[serde(rename = "close_shell")]
  CloseShell { project: String, terminal: String },
  /// Keys or text for a terminal.
  #[serde(rename = "shell_input")]
  ShellInput {
    project: String,
    terminal: String,
    #[serde(flatten)]
    typed: Typed,
  },
  /// The rows of a terminal with up to `history` rows above its screen, followed by what changes until the phone closes the
  /// connection. With `columns` and `lines` the terminal takes the phone's size while it is followed.
  Console {
    project: String,
    terminal: String,
    #[serde(default)]
    history: u32,
    #[serde(default)]
    columns: Option<u16>,
    #[serde(default)]
    lines: Option<u16>,
  },
  /// The simulators and emulators of the computer and what is missing for them.
  Devices,
  /// Does something with one device.
  Device {
    device: String,
    #[serde(flatten)]
    action: DeviceAction,
  },
  /// The picture of a connected device's screen, its longer side at most `max` pixels.
  Frame { device: String, max: u32, quality: u8 },
  /// A finger on a device's screen. `x` and `y` are ten-thousandths across and down the picture of `width` by `height` pixels.
  Touch { device: String, stroke: TouchStroke, x: u16, y: u16, width: u32, height: u32 },
  /// The browser tabs the user shares with the phone.
  #[serde(rename = "browser_tabs")]
  BrowserTabs,
  /// Navigates, selects or closes one of them.
  Browser {
    tab: String,
    #[serde(flatten)]
    action: BrowserAction,
  },
  /// The picture of a shared tab's page, its longer side at most `max` pixels.
  #[serde(rename = "browser_frame")]
  BrowserFrame { tab: String, max: u32, quality: u8 },
  /// A touch or key on the picture named `view`.
  #[serde(rename = "browser_input")]
  BrowserInput {
    tab: String,
    view: String,
    #[serde(flatten)]
    input: BrowserInput,
  },
  /// The development servers the user shared with the phone. The server answers this itself.
  Previews,
  /// Turns the connection into a pipe to one shared server. The server answers this itself.
  Tunnel { port: u16 },
  /// A message with a picture, such as an annotated screenshot; `image` is a JPEG or PNG in base64.
  Attach { thread: String, text: String, image: String },
  /// Starts sending a file to attach, or asks how far an earlier try got. The phone names the upload.
  #[serde(rename = "upload_begin")]
  UploadBegin { upload: String, name: String, size: u64 },
  /// The bytes of an upload from `offset` on, in base64.
  #[serde(rename = "upload_chunk")]
  UploadChunk { upload: String, offset: u64, data: String },
  /// Removes an upload that will not be sent.
  #[serde(rename = "upload_cancel")]
  UploadCancel { upload: String },
  /// A message with finished uploads and files of the place: for the conversation `thread`, or a new one in `project`, which
  /// may name what it is started with.
  Submit {
    #[serde(flatten)]
    place: Place,
    text: String,
    #[serde(default)]
    uploads: Vec<String>,
    /// Paths relative to the place.
    #[serde(default)]
    references: Vec<String>,
    #[serde(default)]
    choice: Option<StartChoice>,
  },
  /// What the accounts of a profile have used: their limits now, and the tokens and cost of the last `days` days. Without a
  /// profile, the one the computer used last.
  Usage {
    #[serde(default)]
    profile: Option<String>,
    days: u32,
  },
  /// The settings of the computer that are in force for a profile. Nothing secret is among them.
  Settings {
    #[serde(default)]
    profile: Option<String>,
  },
  /// Changes one of the settings the application offers a phone, if the user lets phones change settings.
  #[serde(rename = "change_setting")]
  ChangeSetting {
    #[serde(default)]
    profile: Option<String>,
    setting: String,
    value: serde_json::Value,
  },
  /// Trusts a listed project, as the computer's own dialog does; `full_access` also confirms full access for it.
  #[serde(rename = "trust_project")]
  TrustProject {
    project: String,
    #[serde(default)]
    full_access: bool,
  },
  /// The files of a place whose path matches `query`, the best first.
  #[serde(rename = "find_files")]
  FindFiles {
    #[serde(flatten)]
    place: Place,
    query: String,
  },
  /// How the computer's backups stand, and whether one is being made.
  #[serde(rename = "backup_status")]
  BackupStatus,
  /// Makes a backup on the computer now, unless one is already under way. The file stays there.
  #[serde(rename = "back_up_now")]
  BackUpNow,
  /// The scheduled tasks with their runs, and what a new one can be made of.
  Automations,
  /// Changes the automation of this id, or makes a new one without it.
  #[serde(rename = "save_automation")]
  SaveAutomation {
    #[serde(default)]
    automation: Option<String>,
    draft: AutomationDraft,
  },
  /// Pauses or resumes one.
  #[serde(rename = "switch_automation")]
  SwitchAutomation { automation: String, enabled: bool },
  /// Starts one run now, on the computer.
  #[serde(rename = "run_automation")]
  RunAutomation { automation: String },
  /// Removes an automation. The conversations of its runs stay.
  #[serde(rename = "delete_automation")]
  DeleteAutomation { automation: String },
  /// The listed projects whose repository a connected account serves, and the connected services.
  Repositories,
  /// The issues of a listed project's repository: `open`, `closed` or `all`, matching `search`, `pages` pages of them.
  Issues {
    project: String,
    state: String,
    #[serde(default)]
    search: String,
    pages: u32,
  },
  /// One issue with its comments.
  Issue { project: String, number: u64 },
  /// Opens an issue.
  #[serde(rename = "create_issue")]
  CreateIssue {
    project: String,
    title: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    labels: Vec<String>,
  },
  /// Changes the parts that are named, of an issue whose words are still those of the revision `seen`.
  #[serde(rename = "edit_issue")]
  EditIssue {
    project: String,
    number: u64,
    seen: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    labels: Option<Vec<String>>,
  },
  /// Adds a comment to an issue.
  #[serde(rename = "comment_issue")]
  CommentIssue { project: String, number: u64, text: String },
  /// Closes an issue, with a reason where the service keeps one, or opens it again.
  #[serde(rename = "set_issue_state")]
  SetIssueState {
    project: String,
    number: u64,
    open: bool,
    #[serde(default)]
    reason: Option<String>,
  },
  /// The open pull requests of a listed project's repository.
  Pulls { project: String },
  /// The branches a new pull request of the project would start with.
  #[serde(rename = "pull_draft")]
  PullDraft { project: String },
  /// Opens a pull request. The branch has to be on the service already; the phone cannot push it.
  #[serde(rename = "open_pull")]
  OpenPull {
    project: String,
    title: String,
    #[serde(default)]
    body: String,
    source: String,
    target: String,
    #[serde(default)]
    draft: bool,
  },
  /// The commit, reviews, checks and merge check of one pull request.
  Pull { project: String, number: u64 },
  /// Its changes and the comments on their lines.
  #[serde(rename = "pull_diff")]
  PullDiff { project: String, number: u64 },
  /// A review of the commit `head`, which is refused when the pull request has moved past it.
  #[serde(rename = "pull_review")]
  PullReview {
    project: String,
    number: u64,
    head: String,
    verdict: Verdict,
    #[serde(default)]
    body: String,
    #[serde(default)]
    comments: Vec<LineNote>,
  },
  /// Merges a pull request while its branch is still at `head`, if the user lets phones merge.
  #[serde(rename = "merge_pull")]
  MergePull { project: String, number: u64, head: String },
  /// The newest workflow runs, `pages` pages of them.
  Runs { project: String, pages: u32 },
  /// One run as it is now, with its jobs.
  #[serde(rename = "run_jobs")]
  RunJobs { project: String, run: u64 },
  /// The part of a job's log that ends before the byte `before`, or its end.
  #[serde(rename = "job_log")]
  JobLog {
    project: String,
    job: u64,
    #[serde(default)]
    before: Option<u64>,
  },
  /// Starts a finished run again, or one job of it. `attempt` is the one that was confirmed.
  #[serde(rename = "rerun_run")]
  RerunRun {
    project: String,
    run: u64,
    attempt: u64,
    #[serde(default)]
    job: Option<u64>,
  },
  /// The extensions of the computer, with the ones `project` recommends marked.
  Extensions {
    #[serde(default)]
    project: Option<String>,
  },
  /// Switches an extension on or off.
  Toggle { extension: String, enabled: bool },
  /// The notes of a listed project that have `query`.
  Notes {
    project: String,
    #[serde(default)]
    query: String,
  },
  /// One note of a listed project, with its revision.
  Note { project: String, note: String },
  /// A new note. The phone names its id, so that sending the request again does not make a second one.
  CreateNote { project: String, note: String, title: String, text: String },
  /// New words for a note that still has this revision.
  EditNote { project: String, note: String, revision: String, title: String, text: String },
  /// Pins or unpins a note.
  PinNote { project: String, note: String, pinned: bool },
  /// Deletes a note that still has this revision.
  DeleteNote { project: String, note: String, revision: String },
  /// One file to show or edit; `page` picks a part of a large or binary one.
  Buffer {
    #[serde(flatten)]
    place: Place,
    path: String,
    #[serde(default)]
    page: u64,
  },
  /// New contents for a file, refused as a conflict when it is no longer what the phone saw.
  Save {
    #[serde(flatten)]
    place: Place,
    path: String,
    #[serde(flatten)]
    edit: Edit,
  },
  /// The earlier versions of a file that saves replaced.
  History {
    #[serde(flatten)]
    place: Place,
    path: String,
  },
  /// The text of one of them.
  Version {
    #[serde(flatten)]
    place: Place,
    path: String,
    saved: u64,
  },
  /// The projects with their favorites and recent ones, what a new one can be made of and the work of making one.
  Projects,
  /// Stars or unstars a listed project.
  Favorite { project: String, favorite: bool },
  /// Says that the phone switched to a listed project, which puts it among the recent ones. The computer's windows stay as they are.
  #[serde(rename = "open_project")]
  OpenProject { project: String },
  /// Clones a repository into an approved folder. The phone names the task, so that sending the request again starts no second one.
  #[serde(rename = "clone_project")]
  CloneProject {
    destination: String,
    url: String,
    task: String,
    /// The profile that lists the new project; the first open one without it.
    #[serde(default)]
    profile: Option<String>,
  },
  /// Makes a new project in an approved folder, empty or copied from one of the computer's templates.
  #[serde(rename = "create_project")]
  CreateProject {
    destination: String,
    name: String,
    task: String,
    #[serde(default)]
    template: Option<String>,
    /// The profile that lists the new project, as for a clone.
    #[serde(default)]
    profile: Option<String>,
  },
  /// Lists a repository that `projects` offered for import.
  #[serde(rename = "import_project")]
  ImportProject {
    path: String,
    /// The profile that lists the project, as for a clone.
    #[serde(default)]
    profile: Option<String>,
  },
  /// Stops a running clone.
  #[serde(rename = "cancel_task")]
  CancelTask { task: String },
  /// The actions of a listed project and how their last runs stand.
  Actions { project: String },
  /// Runs an action. The command is the one the phone showed; an action that changed since is not run.
  #[serde(rename = "run_action")]
  RunAction { project: String, name: String, command: String },
  /// Stops a running action.
  #[serde(rename = "stop_action")]
  StopAction { project: String, name: String },
  /// The projects the computer trusts.
  #[serde(rename = "trust_list")]
  TrustList,
  /// Takes a project's trust back, which any paired phone may.
  Distrust { project: String },
  /// The environment profiles of a listed project. Values are written and never sent.
  Environment {
    project: String,
    #[serde(flatten)]
    action: EnvironmentAction,
  },
  /// The computer's named secrets. Values are written and never sent.
  Secrets {
    #[serde(flatten)]
    action: SecretAction,
  },
  /// The profiles of the app on the computer.
  Profiles {
    #[serde(flatten)]
    action: ProfileAction,
  },
  /// The skills the assistants find on the computer.
  Skills,
  /// What the app's data takes on the disk, and removing what it can make again.
  Storage {
    #[serde(default)]
    clean: Option<String>,
  },
  /// Checking, previewing, restoring and undoing the computer's backups.
  Backup {
    #[serde(flatten)]
    action: BackupAction,
  },
  /// The project list as a text that another computer imports.
  #[serde(rename = "workspace_export")]
  WorkspaceExport,
  #[serde(rename = "workspace_import")]
  WorkspaceImport { text: String },
  /// The Git hosting accounts of the profile in front. A token only travels towards the computer.
  #[serde(rename = "hosting_accounts")]
  HostingAccounts {
    #[serde(flatten)]
    action: HostingAccountAction,
  },
  /// The sign-ins of the assistants.
  #[serde(rename = "agent_accounts")]
  AgentAccounts {
    #[serde(flatten)]
    action: AgentAccountAction,
  },
  /// The computer's own terminal, where sign-ins and downloads ask their questions.
  #[serde(rename = "computer_terminal")]
  ComputerTerminal {
    #[serde(flatten)]
    action: ComputerTerminalAction,
  },
  /// Making simulators and emulators and downloading what they run on.
  #[serde(rename = "device_setup")]
  DeviceSetup {
    #[serde(flatten)]
    action: DeviceSetupAction,
  },
  /// The designs of a listed project and pictures of their boards.
  Design {
    project: String,
    #[serde(flatten)]
    action: DesignAction,
  },
  /// What the computer's Spotify player plays, and its buttons.
  Spotify {
    #[serde(flatten)]
    action: SpotifyAction,
  },
  /// Something about the debugger of a listed project.
  Debug {
    project: String,
    #[serde(flatten)]
    action: DebugAction,
  },
  /// The packages of a listed project and what they depend on.
  Packages { project: String },
  /// The terminals of every window that run a command.
  #[serde(rename = "running_commands")]
  RunningCommands,
  /// Stops the command of one listed terminal; `force` ends its shell.
  #[serde(rename = "stop_command")]
  StopCommand {
    terminal: u64,
    #[serde(default)]
    force: bool,
  },
  /// The failures the computer showed, newest first.
  Notices,
  /// Removes one notification, named by its time and words, or all of them.
  #[serde(rename = "dismiss_notice")]
  DismissNotice {
    #[serde(default)]
    time: Option<u64>,
    #[serde(default)]
    message: Option<String>,
  },
  /// The snippets of a language.
  Snippets { language: String },
  /// The address where feedback about this build is written.
  Feedback,
  /// The tests a listed project's files declare, with how their runs stand.
  #[serde(rename = "project_tests")]
  ProjectTests { project: String },
  /// Runs one test as the list showed it, in a trusted project.
  #[serde(rename = "run_test")]
  RunTest { project: String, file: String, name: String, line: usize },
  /// Asks the language server about a file as it was read: `version` is the one the `file` answer named.
  Language {
    #[serde(flatten)]
    place: Place,
    path: String,
    version: String,
    #[serde(flatten)]
    action: LanguageAction,
  },
  /// Writes a previewed rename or fix, unless one of its files changed since.
  #[serde(rename = "apply_edit")]
  ApplyEdit { plan: String },
  /// Looks for text below a place. The server sends what it finds on this connection, which the phone closes to stop.
  Search {
    #[serde(flatten)]
    place: Place,
    #[serde(flatten)]
    query: SearchQuery,
  },
  /// What replacing the matches would change, with the revision of every file.
  #[serde(rename = "replace_preview")]
  ReplacePreview {
    #[serde(flatten)]
    place: Place,
    #[serde(flatten)]
    query: SearchQuery,
    replacement: String,
    #[serde(default)]
    preserve_case: bool,
  },
  /// Writes the replacement into the previewed files that still have their revision.
  Replace {
    #[serde(flatten)]
    place: Place,
    #[serde(flatten)]
    query: SearchQuery,
    replacement: String,
    #[serde(default)]
    preserve_case: bool,
    files: Vec<Reviewed>,
  },
  /// What making, moving or deleting an entry would meet.
  #[serde(rename = "plan_change")]
  PlanChange {
    #[serde(flatten)]
    place: Place,
    change: FileChange,
  },
  /// Does it, while the entry still has the planned revision.
  #[serde(rename = "change_file")]
  ChangeFile {
    #[serde(flatten)]
    place: Place,
    change: FileChange,
    #[serde(default)]
    revision: String,
  },
  /// The conversations as parallel work, newest first, the ones that wait for the user among them. `before` is the cursor of
  /// an earlier page.
  Tasks {
    #[serde(default)]
    before: Option<String>,
  },
  /// The linked worktrees of a listed project's repository.
  Worktrees { project: String },
  /// What the branch of a conversation would bring into its base, with the patch of `file` when one is named.
  #[serde(rename = "task_review")]
  TaskReview {
    thread: String,
    #[serde(default)]
    file: Option<String>,
  },
  /// Has the pull request of a conversation merged, while its branch is still at the reviewed commit.
  #[serde(rename = "task_merge")]
  TaskMerge { thread: String, revision: String },
  /// Reviews a conversation's work and approves, restores or discards what was reviewed. Merging stays `task_merge`.
  Work {
    thread: String,
    #[serde(flatten)]
    action: crate::WorkAction,
  },
  /// Looks at or changes whether a conversation goes on in the chat or in a terminal.
  Continuation {
    #[serde(flatten)]
    action: crate::ContinuationAction,
  },
  /// The tool servers a listed project's assistants would find, with what can be shown of each.
  #[serde(rename = "tool_servers")]
  ToolServers { project: String },
  /// Adds, changes, removes or switches one of them, while the list is still at `revision`. Needs the switch on the computer.
  #[serde(rename = "change_tool_server")]
  ChangeToolServer {
    project: String,
    revision: String,
    #[serde(flatten)]
    change: crate::ToolChange,
  },
}

// Sorting requests.
impl Method {
  /// The project whose hosting service a request is about.
  pub fn hosted_project(&self) -> Option<&str> {
    match self {
      Self::Pulls { project }
      | Self::PullDraft { project }
      | Self::OpenPull { project, .. }
      | Self::Pull { project, .. }
      | Self::PullDiff { project, .. }
      | Self::PullReview { project, .. }
      | Self::MergePull { project, .. }
      | Self::Runs { project, .. }
      | Self::RunJobs { project, .. }
      | Self::JobLog { project, .. }
      | Self::RerunRun { project, .. }
      | Self::Issues { project, .. }
      | Self::Issue { project, .. }
      | Self::CreateIssue { project, .. }
      | Self::EditIssue { project, .. }
      | Self::CommentIssue { project, .. }
      | Self::SetIssueState { project, .. } => Some(project),
      _ => None,
    }
  }
}

/// A request waiting for the application's answer.
pub struct Call {
  pub method: Method,
  /// The answer, or a sentence for the user that says why there is none.
  pub reply: Sender<Result<Value, String>>,
  /// With `Watch` and the first `Console` of a connection: what the application raises when what is followed changes.
  pub changes: Option<Signal>,
  /// Raised when the phone stops waiting, for work that can be given up.
  pub cancel: Cancel,
}
