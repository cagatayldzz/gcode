//! What a conversation holds and how it is kept: one JSON file per conversation.

use crate::{Event, Limits, Request};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::{
  path::{Path, PathBuf},
  time::{SystemTime, UNIX_EPOCH},
};

/// Seconds since the epoch.
fn now() -> u64 {
  SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}

/// Where a conversation stands on its way to the user's approval. The serde aliases read the statuses of earlier versions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
  /// Nothing was sent yet.
  #[serde(alias = "todo", alias = "backlog")]
  Draft,
  /// The assistant is at work.
  #[serde(alias = "in-progress")]
  Working,
  /// The assistant answered after it changed code: the user's turn, with work to review.
  Changed,
  /// The assistant answered, or asks for permission: the user's turn.
  #[serde(alias = "in-review")]
  Approval,
  /// Its work is committed to a branch of its own, for the user to review before it is merged.
  Branched,
  /// The user approved the branch and it was merged.
  Merged,
  /// The user approved it.
  Done,
}

// The statuses in their order and with their names.
impl Status {
  /// Every status, in the order a conversation goes through them.
  pub const ALL: [Self; 7] = [Self::Draft, Self::Working, Self::Changed, Self::Approval, Self::Branched, Self::Merged, Self::Done];

  /// The name shown to the user.
  pub fn title(self) -> &'static str {
    match self {
      Self::Draft => "Draft",
      Self::Working => "Working",
      Self::Changed => "Code changed",
      Self::Approval => "Needs approval",
      Self::Branched => "On branch",
      Self::Merged => "Merged",
      Self::Done => "Done",
    }
  }

  /// Whether the conversation waits for the user to look at it.
  pub fn awaits_user(self) -> bool {
    matches!(self, Self::Changed | Self::Approval | Self::Branched)
  }

  /// Where the user's approval takes a conversation that stands here: work on a branch is merged, anything else is done.
  pub fn approved(self) -> Self {
    if self == Self::Branched {
      Self::Merged
    } else {
      Self::Done
    }
  }
}

/// The branch the work of a conversation was committed to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkBranch {
  pub name: String,
  /// The branch it is merged into: the one that was checked out when the work was committed.
  pub base: String,
  /// It was merged, so further work gets a new branch.
  #[serde(default)]
  pub merged: bool,
}

/// The tools that write a file; their one-line summary is the file's path.
const WRITERS: [&str; 4] = ["Write", "Edit", "MultiEdit", "NotebookEdit"];

/// The files written by the tool calls among these items, each once; `folder` is where the conversation works.
pub fn written_in(items: &[Item], folder: &Path) -> Vec<PathBuf> {
  let mut found: Vec<PathBuf> = Vec::new();
  for item in items {
    let Item::Tool { name, summary, output: Some(_), failed: false, .. } = item else { continue };
    let path = folder.join(summary);
    if WRITERS.contains(&name.as_str()) && !found.contains(&path) {
      found.push(path);
    }
  }
  found
}

/// Tells the assistant about a message the user took back.
const WITHDRAWN_NOTE: &str = "(The user sent their previous message by mistake and took it back. Disregard it and anything you answered to it.)";

/// The name a conversation takes from its first message.
fn title_of(message: &str) -> String {
  message.lines().next().unwrap_or_default().chars().take(80).collect()
}

/// One entry of the transcript.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Item {
  User { text: String, at: u64 },
  Reply { text: String, at: u64 },
  Thought { text: String },
  Tool { id: String, name: String, summary: String, output: Option<String>, failed: bool },
  Worked { milliseconds: u64 },
  Notice { text: String },
}

/// A conversation: what is saved, and what only lasts while its process runs.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Conversation {
  pub id: String,
  /// The project it is listed under.
  pub project: PathBuf,
  /// Where it works: the project's folder or a worktree of it.
  pub folder: PathBuf,
  pub title: String,
  pub assistant: String,
  /// The assistant's own id for it, to go on with later.
  pub session: Option<String>,
  /// The names of the chosen model and mode; `None` leaves them to the assistant.
  pub model: Option<String>,
  pub mode: Option<String>,
  /// The effort asked for, and the added account it runs on (its sessions live in that account's folder).
  #[serde(default)]
  pub effort: Option<String>,
  #[serde(default)]
  pub account: Option<String>,
  /// The model the assistant said it uses.
  pub reported_model: String,
  pub context_used: u64,
  pub context_window: u64,
  pub items: Vec<Item>,
  pub updated: u64,
  /// The assistant changed code at some point in this conversation.
  pub changed: bool,
  /// The status the user chose; `None` follows what the conversation is doing.
  pub status: Option<Status>,
  /// The branch its work was last committed to.
  pub branch: Option<WorkBranch>,
  /// Set aside by the user: hidden from the active list and the board, and listed under Archived.
  pub archived: bool,
  /// A message was taken back after the assistant may have heard it: the next one says so.
  pub withdrawn: bool,
  /// Tools the user chose to always allow here; their requests are answered without asking.
  pub allowed_tools: BTreeSet<String>,
  #[serde(skip)]
  pub working: bool,
  /// The reply as far as it has arrived.
  #[serde(skip)]
  pub writing: String,
  /// The summary of the thinking as far as it has arrived.
  #[serde(skip)]
  pub pondering: String,
  #[serde(skip)]
  pub waiting: Vec<Request>,
  #[serde(skip)]
  pub limits: Limits,
  /// A turn ended and nobody has looked since.
  #[serde(skip)]
  pub unseen: bool,
}

impl Conversation {
  /// An empty conversation in `folder` of `project`.
  pub fn new(project: PathBuf, folder: PathBuf, assistant: &str) -> Self {
    Self { id: new_id(), project, folder, assistant: assistant.to_string(), updated: now(), ..Self::default() }
  }

  /// Adds what the user sent; the first message names the conversation.
  pub fn said(&mut self, message: &str) {
    if self.title.is_empty() {
      self.title = title_of(message);
    }
    self.items.push(Item::User { text: message.to_string(), at: now() });
    (self.working, self.unseen, self.updated) = (true, false, now());
    // Going on with it takes it out of the column it was put in.
    self.status = None;
  }

  /// Where the last message of the user stands, while it can still be taken back: once a tool ran for it, what it did stays.
  pub fn withdrawable(&self) -> Option<usize> {
    let at = self.items.iter().rposition(|item| matches!(item, Item::User { .. }))?;
    (!self.items[at..].iter().any(|item| matches!(item, Item::Tool { .. }))).then_some(at)
  }

  /// Takes back the last message of the user with whatever was answered to it, and returns its text. The caller ends the
  /// assistant's process.
  pub fn withdraw(&mut self) -> Option<String> {
    let at = self.withdrawable()?;
    let Some(Item::User { text, .. }) = self.items.drain(at..).next() else { return None };
    self.writing.clear();
    self.pondering.clear();
    self.waiting.clear();
    (self.working, self.unseen, self.updated) = (false, false, now());
    if self.items.is_empty() {
      // Nothing else was said, so the session is dropped and the assistant never hears of the message again.
      self.session = None;
      if self.title == title_of(&text) {
        self.title.clear();
      }
    } else {
      self.withdrawn = true;
    }
    Some(text)
  }

  /// What goes in front of the next message after one was taken back from a session that goes on; said once.
  pub fn take_withdrawn_note(&mut self) -> Option<&'static str> {
    std::mem::take(&mut self.withdrawn).then_some(WITHDRAWN_NOTE)
  }

  /// Where the conversation stands. A question for permission and running work say so themselves; otherwise the user's choice
  /// counts, else a conversation without messages is a draft and an answered one waits for approval.
  pub fn board_status(&self) -> Status {
    if !self.waiting.is_empty() {
      return Status::Approval;
    }
    if self.working {
      return Status::Working;
    }
    match self.status {
      Some(status) => status,
      None if self.items.is_empty() => Status::Draft,
      None if self.changed => Status::Changed,
      None => Status::Approval,
    }
  }

  /// The branch that holds its work and still waits to be merged.
  pub fn open_branch(&self) -> Option<&WorkBranch> {
    self.branch.as_ref().filter(|branch| !branch.merged)
  }

  /// The files the assistant wrote, each once, in the order they were first written.
  pub fn written_files(&self) -> Vec<PathBuf> {
    written_in(&self.items, &self.folder)
  }

  /// Takes in one event of the assistant.
  pub fn apply(&mut self, event: Event) {
    match event {
      Event::Started { session, model } => {
        self.session = Some(session);
        self.reported_model = model;
      }
      Event::Delta(text) => self.writing.push_str(&text),
      Event::Pondering(text) => self.pondering.push_str(&text),
      Event::Thought(text) => {
        self.pondering.clear();
        self.items.push(Item::Thought { text });
      }
      Event::Reply(text) => {
        self.writing.clear();
        self.items.push(Item::Reply { text, at: now() });
      }
      Event::Tool { id, name, summary } => self.items.push(Item::Tool { id, name, summary, output: None, failed: false }),
      Event::Output { id, text, failed: error } => {
        for item in self.items.iter_mut().rev() {
          if let Item::Tool { id: tool, output, failed, .. } = item {
            if *tool == id {
              (*output, *failed) = (Some(text), error);
              break;
            }
          }
        }
      }
      // Kept by whoever offers them; nothing of the conversation changes.
      Event::Commands(_) => return,
      Event::Permission(request) => self.waiting.push(request),
      Event::Withdrawn(id) => self.waiting.retain(|request| request.id != id),
      Event::Context(tokens) => self.context_used = tokens,
      Event::Usage(limits) => self.limits = limits,
      Event::Finished { milliseconds, window, error } => {
        self.stopped();
        self.context_window = window.unwrap_or(self.context_window);
        self.items.push(Item::Worked { milliseconds });
        if let Some(text) = error {
          self.items.push(Item::Notice { text });
        }
        self.unseen = true;
      }
      Event::Closed(said) => {
        // A process that ends between turns was closed on purpose or has nothing left to say.
        if self.working {
          let text = if said.is_empty() { "The assistant stopped before it answered.".to_string() } else { said };
          self.items.push(Item::Notice { text });
          self.unseen = true;
        }
        self.stopped();
      }
    }
    self.updated = now();
  }

  /// Nothing is being written or waited for any more; text that arrived is kept.
  fn stopped(&mut self) {
    if !self.pondering.is_empty() {
      let text = std::mem::take(&mut self.pondering);
      self.items.push(Item::Thought { text });
    }
    if !self.writing.is_empty() {
      let text = std::mem::take(&mut self.writing);
      self.items.push(Item::Reply { text, at: now() });
    }
    self.working = false;
    self.waiting.clear();
    // Only files inside the working folder are code: an assistant also writes notes of its own elsewhere.
    self.changed = self.changed || self.written_files().iter().any(|path| path.starts_with(&self.folder));
  }
}

/// A new conversation's id: a random UUID (version 4), so that it can be told apart from any other number in a message.
fn new_id() -> String {
  let mut bytes = [0u8; 16];
  // Without the system's random source the time still keeps two conversations of one computer apart.
  if getrandom::fill(&mut bytes).is_err() {
    bytes = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_nanos()).to_le_bytes();
  }
  // The version and variant bits the format asks of a random id.
  bytes[6] = bytes[6] & 0x0f | 0x40;
  bytes[8] = bytes[8] & 0x3f | 0x80;
  let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
  format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

/// Gives a conversation saved under the earlier kind of id, a time in nanoseconds, a UUID. The new file is written before the old one is
/// removed, and if it cannot be written the conversation keeps its id.
fn renumber(folder: &Path, mut conversation: Conversation) -> Conversation {
  if conversation.id.len() < 16 || !conversation.id.bytes().all(|byte| byte.is_ascii_digit()) {
    return conversation;
  }
  let old = std::mem::replace(&mut conversation.id, new_id());
  match save(folder, &conversation) {
    // An old file that stays behind would list the conversation twice, so the new one is taken back.
    Ok(()) if remove(folder, &old).is_ok() => {}
    _ => {
      let _ = remove(folder, &conversation.id);
      conversation.id = old;
    }
  }
  conversation
}

/// Writes a conversation to its file in `folder`, readable by the user only, replacing it whole.
pub fn save(folder: &Path, conversation: &Conversation) -> Result<(), String> {
  let write = || -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    let target = folder.join(format!("{}.json", conversation.id));
    let partial = target.with_extension("partial");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    std::io::Write::write_all(&mut options.open(&partial)?, &serde_json::to_vec(conversation)?)?;
    std::fs::rename(partial, target)
  };
  write().map_err(|error| error.to_string())
}

/// Every saved conversation of `folder`, the latest first. A file that cannot be read is left alone.
pub fn load_all(folder: &Path) -> Vec<Conversation> {
  let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
  let mut found: Vec<Conversation> = entries
    .filter_map(Result::ok)
    .filter(|entry| entry.path().extension().is_some_and(|extension| extension == "json"))
    .filter_map(|entry| serde_json::from_slice(&std::fs::read(entry.path()).ok()?).ok())
    .collect::<Vec<_>>()
    // The folder is read before any file is renamed, so that a renamed one is not met twice.
    .into_iter()
    .map(|conversation| renumber(folder, conversation))
    .collect();
  found.sort_by_key(|conversation| std::cmp::Reverse(conversation.updated));
  found
}

/// Deletes a conversation's file.
pub fn remove(folder: &Path, id: &str) -> Result<(), String> {
  match std::fs::remove_file(folder.join(format!("{id}.json"))) {
    Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.to_string()),
    _ => Ok(()),
  }
}
