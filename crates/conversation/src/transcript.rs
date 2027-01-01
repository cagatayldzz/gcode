//! What a conversation holds. It is kept in one JSON file per conversation (see `store`).

use crate::{Event, IssueReport, Items, Limits, Request, Submission, SubmissionState, Unreadable};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::{
  path::{Path, PathBuf},
  time::{SystemTime, UNIX_EPOCH},
};

/// Seconds since the epoch.
pub(crate) fn now() -> u64 {
  SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}

/// Where a conversation stands on its way from a first draft to merged work. It follows from what happened, except that talk is only
/// done once the user says so.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Status {
  /// Something was written, but nothing was sent yet.
  Draft,
  /// The assistant is at work.
  Working,
  /// The assistant asks for permission and goes on once the user answered.
  Approval,
  /// It changed code, and the user's approval is awaited.
  Changed,
  /// Its branch is on the remote: a pull request brings it to the base once the user approves that too.
  PullRequest,
  /// Its work was merged or taken back, or the user marked its talk as done. A new message starts over.
  Done,
  /// It was only talk: no code was changed. It stays open until the user marks it as done.
  Chat,
}

// The statuses in their order and with their names.
impl Status {
  /// The statuses the user is told apart and can filter by, in the order a conversation goes through them.
  pub const SHOWN: [Self; 5] = [Self::Working, Self::Approval, Self::Changed, Self::Chat, Self::Done];

  /// The status as the user is told it. A question for permission holds the assistant up, so it is told apart from work to be
  /// reviewed, whether that is changed code or its pull request. Talk that changed no code stays open, and a draft stays apart,
  /// since nothing was sent yet.
  pub fn shown(self) -> Self {
    match self {
      Self::Draft => Self::Draft,
      Self::Working => Self::Working,
      Self::Approval => Self::Approval,
      Self::Changed | Self::PullRequest => Self::Changed,
      Self::Done => Self::Done,
      Self::Chat => Self::Chat,
    }
  }

  /// The name shown to the user.
  pub fn title(self) -> &'static str {
    match self.shown() {
      Self::Draft => "Draft",
      Self::Working => "Working",
      Self::Done => "Done",
      Self::Chat => "Open",
      Self::Approval => "Waiting for you",
      _ => "Review",
    }
  }

  /// One sentence on what the status means, for where only its icon is shown.
  pub fn description(self) -> &'static str {
    match self.shown() {
      Self::Draft => "Nothing was sent yet.",
      Self::Working => "The assistant is at work.",
      Self::Done => "The work is finished. A new message starts it again.",
      Self::Chat => "Mark it as done once you are finished with it.",
      Self::Approval => "The assistant goes on once you answer.",
      _ => "Its work waits for your review.",
    }
  }

  /// Whether nothing is left to happen until the user writes again.
  pub fn finished(self) -> bool {
    self == Self::Done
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
  /// Its commits are on the remote, where it waits to be merged. A further commit clears this.
  #[serde(default)]
  pub pushed: bool,
  /// The pull request that brings it to the base, once one is open.
  #[serde(default)]
  pub pull_request: Option<u64>,
  /// Its work was taken out of the folder, which shows the base without it; it is brought back before the next turn.
  #[serde(default)]
  pub aside: bool,
}

/// How far the work on the issue a conversation was started from has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum IssueStage {
  InProgress,
  InReview,
  Done,
}

/// The tools that write a file; their one-line summary is the file's path.
const WRITERS: [&str; 4] = ["Write", "Edit", "MultiEdit", "NotebookEdit"];

/// The tools that change no file, so that the folder need not be looked at after them. Any other tool may have run a command.
const READERS: [&str; 9] = ["Read", "Grep", "Glob", "LS", "WebFetch", "WebSearch", "TodoWrite", "ToolSearch", "AskUserQuestion"];

/// Where a finished tool call may have changed files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reach {
  /// In this file (absolute) only.
  File(PathBuf),
  /// Anywhere: it ran a command or another assistant.
  Folder,
}

/// The path a tool call wrote to, as the tool named it; `None` for anything else, also a call that failed or never ended.
pub(crate) fn written_path(item: &Item) -> Option<&str> {
  match item {
    Item::Tool { name, summary, output: Some(_), failed: false, .. } if WRITERS.contains(&name.as_str()) => Some(summary),
    _ => None,
  }
}

/// The files written by the tool calls among these items, each once; `folder` is where the conversation works.
pub fn written_in(items: &[Item], folder: &Path) -> Vec<PathBuf> {
  let mut found: Vec<PathBuf> = Vec::new();
  for path in items.iter().filter_map(written_path).map(|path| folder.join(path)) {
    if !found.contains(&path) {
      found.push(path);
    }
  }
  found
}

/// Tells the assistant about a message the user took back.
const WITHDRAWN_NOTE: &str = "(The user sent their previous message by mistake and took it back. Disregard it and anything you answered to it.)";

/// Tells the assistant that the files it changed are not as it left them.
const DISCARDED_NOTE: &str = "(The user discarded the work of this conversation: your earlier changes were removed from the folder and their \
branch was deleted. Read files again before you rely on them.)";

/// The most of one message that is handed over, so that a long one does not crowd out the rest.
const HANDOFF_MESSAGE: usize = 600;

/// The most that all joined conversations add to one message, in characters.
const HANDOFF_LIMIT: usize = 12_000;

/// The most messages and the most files of one joined conversation that are named; the latest messages are kept.
const HANDOFF_ENTRIES: usize = 30;

/// What a joined conversation asked for and which files it changed, for the assistant of the one it was joined into.
fn handoff_of(other: &Conversation, title: &str, files: &[PathBuf]) -> String {
  let asked: Vec<String> = other
    .items
    .iter()
    .filter_map(|item| match item {
      Item::User { text, .. } => Some(format!("- {}", text.chars().take(HANDOFF_MESSAGE).collect::<String>())),
      _ => None,
    })
    .collect();
  // What is left out is counted, so that the assistant knows the list is not whole.
  let earlier = asked.len().saturating_sub(HANDOFF_ENTRIES);
  let mut asked = asked[earlier..].to_vec();
  if earlier > 0 {
    asked.insert(0, format!("- ({earlier} earlier messages left out)"));
  }
  let mut changed: Vec<String> = files.iter().take(HANDOFF_ENTRIES).map(|file| format!("- {}", file.display())).collect();
  if files.len() > HANDOFF_ENTRIES {
    changed.push(format!("- ({} more files)", files.len() - HANDOFF_ENTRIES));
  }
  format!("Thread \"{title}\" asked:\n{}\nIt changed:\n{}", asked.join("\n"), changed.join("\n"))
}

/// The items of two transcripts with their turns, each begun by a message of the user, in the order they happened.
fn interleaved(first: Vec<Item>, second: Vec<Item>) -> Vec<Item> {
  // Each turn keeps the time of the message that began it; what stands before the first message stays at the front.
  let turns = |items: Vec<Item>| {
    let mut turns: Vec<(u64, Vec<Item>)> = Vec::new();
    for item in items {
      match &item {
        Item::User { at, .. } => turns.push((*at, vec![item])),
        _ => match turns.last_mut() {
          Some((_, turn)) => turn.push(item),
          None => turns.push((0, vec![item])),
        },
      }
    }
    turns
  };
  let mut all = turns(first);
  all.extend(turns(second));
  // The sort is stable, so turns of one second stay in the order of their own transcript.
  all.sort_by_key(|(at, _)| *at);
  all.into_iter().flat_map(|(_, turn)| turn).collect()
}

/// An issue a message names: a line `Issue #N: <address>`, followed by the line with its title.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NamedIssue<'a> {
  pub number: u64,
  pub address: &'a str,
  /// Empty when no line follows.
  pub title: &'a str,
}

/// The issues `message` names, in order. It also reads a message that is still being written.
pub fn named_issues(message: &str) -> impl Iterator<Item = NamedIssue<'_>> {
  let mut lines = message.lines().peekable();
  std::iter::from_fn(move || {
    while let Some(line) = lines.next() {
      let Some((number, address)) = line.strip_prefix("Issue #").and_then(|rest| rest.split_once(": ")) else { continue };
      let Ok(number) = number.parse() else { continue };
      let title = lines.peek().map_or("", |title| title.trim());
      return Some(NamedIssue { number, address: address.trim(), title });
    }
    None
  })
}

/// The number of the issue a conversation was started from: the first one its first message names whose address ends in
/// `/issues/N` within `repository` (such as `owner/name`).
pub fn linked_issue(items: &[Item], repository: &str) -> Option<u64> {
  let first = items.iter().find_map(|item| match item {
    Item::User { text, .. } => Some(text),
    _ => None,
  })?;
  named_issues(first).find_map(|issue| {
    let address = issue.address.to_lowercase();
    let own = address.contains(&format!("/{}/", repository.to_lowercase())) && address.ends_with(&format!("/issues/{}", issue.number));
    own.then_some(issue.number)
  })
}

/// The description of a commit or pull request that delivers the work on `issue`: the hosting service closes the issue once
/// that reaches its default branch, also when it is pushed outside the app. The line is added only once.
pub fn closing_description(description: &str, issue: Option<u64>) -> String {
  let Some(line) = issue.map(|number| format!("Closes #{number}")) else { return description.to_string() };
  if description.lines().any(|written| written.trim() == line) {
    return description.to_string();
  }
  format!("{description}\n\n{line}").trim().to_string()
}

/// The addresses of the issues and pull requests a conversation was started about: those its first message names on a line
/// `Issue #N: <address>` or `Pull request #N: <address>`. Unlike [`linked_issue`] it needs no repository, since the whole
/// address tells one item from another.
pub fn linked_addresses(items: &[Item]) -> impl Iterator<Item = &str> {
  let first = items.iter().find_map(|item| match item {
    Item::User { text, .. } => Some(text.as_str()),
    _ => None,
  });
  first.into_iter().flat_map(str::lines).filter_map(|line| {
    // Only a numbered line counts, so that an address merely mentioned in talk links nothing.
    let rest = line.strip_prefix("Issue #").or_else(|| line.strip_prefix("Pull request #"))?;
    let (number, address) = rest.split_once(": ")?;
    number.parse::<u64>().ok().map(|_| address.trim())
  })
}

/// The first line of a conversation started from an issue. It is the same for every issue, so it names none of them.
pub const ISSUE_ASK: &str = "Work on this issue.";

/// The first line of a conversation started from a pull request.
pub const PULL_REQUEST_ASK: &str = "Review this pull request.";

/// The name a conversation takes from its first message: its first line, or the item's number and title when that line is only
/// the stock request in front of an item.
pub(crate) fn title_of(message: &str) -> String {
  let mut lines = message.lines();
  // Blank lines before the text would leave the conversation without a name.
  let first = lines.find(|line| !line.trim().is_empty()).unwrap_or_default();
  // Only behind the stock request: a message the user wrote keeps its own first line, whatever it names further down.
  let item = if first == ISSUE_ASK || first == PULL_REQUEST_ASK { item_title(lines) } else { None };
  // Indents, tabs and runs of spaces do not belong in a title.
  let words = item.as_deref().unwrap_or(first).split_whitespace().collect::<Vec<_>>().join(" ");
  words.chars().take(80).collect()
}

/// `#N Title` of the first item the lines name; `None` when they name none with a title.
fn item_title<'a>(mut lines: impl Iterator<Item = &'a str>) -> Option<String> {
  let number = lines.find_map(|line| {
    let rest = line.strip_prefix("Issue #").or_else(|| line.strip_prefix("Pull request #"))?;
    rest.split_once(": ")?.0.parse::<u64>().ok()
  })?;
  let title = lines.next()?.trim();
  (!title.is_empty()).then(|| format!("#{number} {title}"))
}

/// One entry of the transcript.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Item {
  User {
    text: String,
    at: u64,
  },
  Reply {
    text: String,
    at: u64,
  },
  Thought {
    text: String,
  },
  Tool {
    id: String,
    name: String,
    summary: String,
    output: Option<String>,
    failed: bool,
  },
  Worked {
    milliseconds: u64,
  },
  Notice {
    text: String,
    // What the notice tells of; `None` is something that went wrong. Saved files from before it was kept read as that, and the
    // field is left out then, so that other versions of the app read the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    event: Option<NoticeEvent>,
  },
}

impl Item {
  /// A notice of something that went wrong.
  pub fn failure(text: impl Into<String>) -> Self {
    Self::Notice { text: text.into(), event: None }
  }

  /// A notice of something that happened to the conversation on purpose or in the ordinary run of things.
  pub fn event(event: NoticeEvent, text: impl Into<String>) -> Self {
    Self::Notice { text: text.into(), event: Some(event) }
  }
}

/// What a notice that is no failure tells of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NoticeEvent {
  /// The conversation was moved to another project.
  Moved,
  /// It was joined with another conversation.
  Joined,
  /// It goes on with another assistant or account.
  Continued,
  /// Its work was taken back.
  Discarded,
  /// Its session is gone, so the next message starts a new one.
  Restarted,
}

/// What an assistant says of a turn that was stopped before it finished, when it gives no words of its own.
pub const INTERRUPTED: &str = "error_during_execution";

/// What stands in the message box of a conversation and was not sent.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Unsent {
  /// The text as it stands in the box, with the marks of what is attached and pasted.
  pub text: String,
  pub attachments: Vec<PathBuf>,
  /// The long pastes behind their marks.
  pub pasted: Vec<String>,
  /// The answer the message replies to.
  pub reply: Option<String>,
  /// Passages picked from answers, each with the comment on it.
  pub quotes: Vec<(String, String)>,
}

/// A conversation: what is saved, and what only lasts while its process runs.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Conversation {
  pub id: String,
  /// The project it is listed under.
  pub project: PathBuf,
  /// The conversation whose assistant opened this one; `None` when the user did. Such a one opens none itself.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub started_by: Option<String>,
  /// The id of the automation that started it; empty when the user or an assistant did. Such a one is listed among the threads and
  /// on the page of its automation, which keeps listing it once the automation has forgotten the run.
  #[serde(skip_serializing_if = "String::is_empty")]
  pub automation: String,
  /// Where it works: the project's folder or a worktree of it.
  pub folder: PathBuf,
  pub title: String,
  pub assistant: String,
  /// The assistant's own id for it, to go on with later.
  pub session: Option<String>,
  /// The sessions it had before the current one, so that what they used is still counted as the app's.
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub past_sessions: Vec<String>,
  /// The names of the chosen model and mode; `None` leaves them to the assistant.
  pub model: Option<String>,
  pub mode: Option<String>,
  /// The effort asked for, and the added account it runs on (its sessions live in that account's folder).
  #[serde(default)]
  pub effort: Option<String>,
  #[serde(default)]
  pub account: Option<String>,
  /// The assistant and account chosen for the app when this one was started on others, as from a phone. While the app's choice
  /// stays that, the conversation keeps its own instead of moving to it.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub kept_from: Option<(String, Option<String>)>,
  /// The model the assistant said it uses.
  pub reported_model: String,
  pub context_used: u64,
  pub context_window: u64,
  /// The app stopped the last turn for its account's limit, so the work waits to be taken up again. It is saved, so that the
  /// choice is still offered after a restart.
  #[serde(skip_serializing_if = "std::ops::Not::not")]
  pub held: bool,
  /// What the current session cost in US dollars, as the assistant last reported it; `None` when it reports none.
  pub session_cost: Option<f64>,
  /// What the earlier sessions of this conversation were reported to cost.
  pub earlier_cost: f64,
  pub items: Items,
  /// The messages of the user, by their position in `items`, before which the files were saved so that they can be put back.
  pub checkpoints: BTreeSet<usize>,
  pub updated: u64,
  /// The assistant changed code that was not merged yet.
  pub changed: bool,
  /// It changed code at some time. It is noted when work stops waiting, so that a finished conversation is not read as talk.
  pub coded: bool,
  /// Files that changed while its commands ran, which no writing tool named.
  pub touched: Vec<PathBuf>,
  /// The files each turn changed, by the time of the message that began it.
  pub turn_changes: BTreeMap<u64, crate::TurnChanges>,
  /// Its files (absolute) with changes that are not on its branch yet. `None` before anybody kept count: then it is all of them.
  pub loose: Option<Vec<PathBuf>>,
  /// The stage its issue belongs in; `None` until its work on an issue began. `issue_sync` says whether the service has it.
  pub issue_stage: Option<IssueStage>,
  /// Whether that stage still has to be sent, and which one the service confirmed.
  #[serde(skip_serializing_if = "crate::IssueSync::is_empty")]
  pub issue_sync: crate::IssueSync,
  /// The commit that brought its work to the base on the remote. Set when a push or a merge did, and cleared once its issue is in
  /// progress again; work that only stopped waiting has none.
  pub delivered: Option<String>,
  /// Whether the pushed base resolves its issue, as far as the assistant was asked.
  #[serde(skip_serializing_if = "crate::IssueCheck::is_empty")]
  pub issue_check: crate::IssueCheck,
  /// What was done about the issues its replies name as solved.
  #[serde(skip_serializing_if = "crate::SolvedIssues::is_empty")]
  pub solved: crate::SolvedIssues,
  /// The message being written; none while the box is empty.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub unsent: Option<Unsent>,
  /// The message whose turn has not ended, or that was never confirmed; see [`Submission`].
  #[serde(skip_serializing_if = "Option::is_none")]
  pub submission: Option<Submission>,
  /// The status versions before saved, which the user could choose. It is only read, to tell work they had merged.
  #[serde(rename = "status", skip_serializing)]
  pub earlier_status: Option<String>,
  /// The branch its work was last committed to.
  pub branch: Option<WorkBranch>,
  /// The name kept for the branch of its work, from the start on; Git gets the branch with the first commit to it.
  pub branch_name: Option<String>,
  /// The user chose that name, so Git has the branch from then on and the branch lists show it.
  pub branch_named: bool,
  /// The commit its branch was at before this conversation's work went onto it, for a branch that was there before: such a branch
  /// is never deleted with the conversation.
  pub adopted_at: Option<String>,
  /// What the next message hands the assistant about conversations joined into this one.
  pub handoff: Vec<String>,
  /// It moved to another assistant or account, whose session has not heard what was said before: messages carry it along until a
  /// turn completes.
  pub carried: bool,
  /// What was added to messages of the user, by the time of the message, so that it can be shown.
  #[serde(skip_serializing_if = "BTreeMap::is_empty")]
  pub additions: BTreeMap<u64, crate::Added>,
  /// What each turn used, by the time of the message that began it.
  #[serde(skip_serializing_if = "BTreeMap::is_empty")]
  pub spent: BTreeMap<u64, crate::TurnUse>,
  /// What the running turn has reported so far, and the mark of the last report that was counted.
  #[serde(skip)]
  pub spending: Option<crate::TokenUse>,
  #[serde(skip)]
  pub spent_mark: Option<u64>,
  /// Whether this conversation's assistant gets the app's tools; `None` follows the setting.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub app_tools: Option<bool>,
  /// Referenced conversations the session has been given, each with a stamp of what it held, so that they are not sent again.
  #[serde(skip_serializing_if = "BTreeMap::is_empty")]
  pub given: BTreeMap<String, u64>,
  /// Those of the message under way; they count as given once its turn completes.
  #[serde(skip)]
  pub giving: BTreeMap<String, u64>,
  /// The user marked it as done, whether it was talk or work not merged. A new message opens it again.
  pub marked_done: bool,
  /// Set aside by the user: hidden from the active list and the board, and listed under Archived.
  pub archived: bool,
  /// Kept at the top of the sessions list.
  pub pinned: bool,
  /// Its row in the sessions list takes one line. Off until the user chooses it.
  pub compact: bool,
  /// The user discarded its work. It is marked so until the next message, which tells the assistant.
  pub discarded: bool,
  /// A message was taken back after the assistant may have heard it: the next one says so.
  pub withdrawn: bool,
  /// The user named its branch: the next message tells the assistant, which may have heard of another name.
  pub branch_renamed: bool,
  /// Tools the user chose to always allow here; their requests are answered without asking.
  pub allowed_tools: BTreeSet<String>,
  #[serde(skip)]
  pub working: bool,
  /// The user approved the work and it is on its way to the remote.
  #[serde(skip)]
  pub pushing: bool,
  /// The reply as far as it has arrived.
  #[serde(skip)]
  pub writing: String,
  /// The summary of the thinking as far as it has arrived.
  #[serde(skip)]
  pub pondering: String,
  /// What the assistant said its commands are for, by the id of the tool call. They name the steps of the transcript better
  /// than the commands themselves do.
  #[serde(skip_serializing_if = "BTreeMap::is_empty")]
  pub about: BTreeMap<String, String>,
  #[serde(skip)]
  pub waiting: Vec<Request>,
  #[serde(skip)]
  pub limits: Limits,
  /// When `limits` were reported, in seconds since 1970; of several conversations on one account the newest report counts.
  #[serde(skip)]
  pub limits_at: u64,
  /// A turn ended and nobody has looked since. Saved, so that an answer is still marked as unread after a restart.
  #[serde(skip_serializing_if = "std::ops::Not::not")]
  pub unseen: bool,
}

impl Conversation {
  /// Whether `other` differs at most in how the conversation is listed: its title and whether it is pinned, compact, archived or
  /// marked as done. Its assistant knows nothing of those, so its session can go on. What is not saved is not compared.
  pub fn differs_in_listing_only(&self, other: &Self) -> bool {
    // A new entry is the common change and tells without writing both transcripts out.
    self.items.len() == other.items.len() && {
      let unlisted = |conversation: &Self| {
        let mut copy = conversation.clone();
        copy.title = String::new();
        (copy.pinned, copy.compact, copy.archived, copy.marked_done) = (false, false, false, false);
        serde_json::to_value(copy).ok()
      };
      unlisted(self).is_some_and(|mine| Some(mine) == unlisted(other))
    }
  }

  /// An empty conversation in `folder` of `project`.
  pub fn new(project: PathBuf, folder: PathBuf, assistant: &str) -> Self {
    Self { id: new_id(), project, folder, assistant: assistant.to_string(), updated: now(), ..Self::default() }
  }

  /// A new conversation that this one's assistant opens. It works where this one does unless another project is named, with the same assistant, account and
  /// choices, so that it can never do more than the one that asked. Tools allowed here are not carried over.
  pub fn offshoot(&self) -> Self {
    let mut new = Self::new(self.project.clone(), self.folder.clone(), &self.assistant);
    (new.model, new.mode, new.effort, new.account) = (self.model.clone(), self.mode.clone(), self.effort.clone(), self.account.clone());
    new.started_by = Some(self.id.clone());
    new
  }

  /// What the thread list's search looks through besides the title, lowercased: the messages, the answers and what the tools were
  /// used on, such as file names. Thoughts and tool output are left out, as they would match almost any word.
  pub fn search_text(&self) -> String {
    let mut text = String::new();
    for item in self.items.iter() {
      let part = match item {
        Item::User { text, .. } | Item::Reply { text, .. } => text,
        Item::Tool { summary, .. } => summary,
        Item::Thought { .. } | Item::Worked { .. } | Item::Notice { .. } => continue,
      };
      // A line break parts the entries, so that a word is never found across two of them.
      text.push_str(&part.to_lowercase());
      text.push('\n');
    }
    text
  }

  /// What the assistant answered to the last message; empty while it has not said anything.
  pub fn latest_answer(&self) -> String {
    // Walking back stops at the message of the user, so that earlier turns stay out.
    let turn = self.items.iter().rev().take_while(|item| !matches!(item, Item::User { .. }));
    let mut replies: Vec<&str> = turn
      .filter_map(|item| match item {
        Item::Reply { text, .. } => Some(text.as_str()),
        _ => None,
      })
      .collect();
    replies.reverse();
    replies.join("\n\n")
  }

  /// When it began, in seconds since the epoch: the time of its first message, which later work does not move. A conversation
  /// with no such message goes by its last change.
  pub fn started(&self) -> u64 {
    // The first message alone is looked at, since lists ask this of conversations whose entries are not read.
    let first = self.items.opening().iter().find_map(|item| match item {
      Item::User { at, .. } if *at > 0 => Some(*at),
      _ => None,
    });
    first.unwrap_or(self.updated)
  }

  /// Names a conversation after its item if it still goes by the stock request, as one does that was saved before items named
  /// their conversations, or whose title was never written.
  pub fn name_after_item(&mut self) {
    if self.title != ISSUE_ASK && self.title != PULL_REQUEST_ASK {
      return;
    }
    let first = self.items.opening().iter().find_map(|item| match item {
      Item::User { text, .. } => Some(title_of(text)),
      _ => None,
    });
    if let Some(title) = first {
      self.title = title;
    }
  }

  /// Adds what the user sent; the first message names the conversation.
  pub fn said(&mut self, message: &str) {
    // A new message takes the work up again.
    self.held = false;
    if self.title.is_empty() {
      self.title = title_of(message);
    }
    self.items.push(Item::User { text: message.to_string(), at: now() });
    // Going on with a conversation takes back that the user was finished with it.
    self.marked_done = false;
    (self.working, self.unseen, self.updated) = (true, false, now());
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
    let Some(Item::User { text, at: said }) = self.items.split_off(at).into_iter().next() else { return None };
    // The assistant is told to disregard the message, so what came with it is sent again when it is asked for.
    self.additions.remove(&said);
    self.given.clear();
    self.giving.clear();
    // Back in the box, it is no longer on its way.
    self.submission = None;
    self.checkpoints.retain(|checkpoint| *checkpoint < at);
    self.writing.clear();
    self.pondering.clear();
    self.waiting.clear();
    (self.working, self.unseen, self.updated) = (false, false, now());
    if self.items.is_empty() {
      // Nothing else was said, so the session is dropped and the assistant never hears of the message again.
      self.drop_session();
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

  /// Its work was taken back: nothing waits for the user any longer, and `notice` says in the transcript what happened. With
  /// `branch_deleted` the branch and its name are let go; otherwise commits that stay are no longer offered for approval.
  pub fn discard(&mut self, notice: String, branch_deleted: bool) {
    if branch_deleted {
      (self.branch, self.branch_name, self.branch_named, self.branch_renamed) = (None, None, false, false);
      self.adopted_at = None;
    } else if let Some(branch) = &mut self.branch {
      branch.merged = true;
    }
    self.note_coded();
    self.changed = false;
    self.touched.clear();
    self.loose = Some(Vec::new());
    // Discarded work must not move its issue later.
    self.issue_sync.pending = false;
    self.items.push(Item::event(NoticeEvent::Discarded, notice));
    (self.discarded, self.updated) = (true, now());
  }

  /// What goes in front of the next message after the work was discarded; said once, and the mark goes with it.
  pub fn take_discard_note(&mut self) -> Option<&'static str> {
    std::mem::take(&mut self.discarded).then_some(DISCARDED_NOTE)
  }

  /// Joins another conversation into this one: both histories in the order their turns happened, with its written files, the files
  /// that still wait, and a summary for the assistant, whose sessions cannot be joined. The other one is archived and lets go of
  /// its branch, which the caller has dealt with.
  pub fn absorb(&mut self, other: &mut Conversation) {
    let title = if other.title.is_empty() { "another thread".to_string() } else { other.title.clone() };
    let loose: Vec<PathBuf> = other.loose_files();
    let theirs = other.own_files();
    self.handoff.push(handoff_of(other, &title, &theirs));
    self.handoff.append(&mut other.handoff);
    self.items = interleaved(std::mem::take(&mut self.items).into_vec(), other.items.clone().into_vec()).into();
    // The turns that came along keep their lists of changed files.
    for (turn, changes) in &other.turn_changes {
      self.turn_changes.entry(*turn).or_insert_with(|| changes.clone());
    }
    self.items.push(Item::event(NoticeEvent::Joined, format!("Joined with the thread \u{201c}{title}\u{201d}.")));
    for (at, turn) in &other.spent {
      self.spent.entry(*at).or_insert_with(|| turn.clone());
    }
    for (at, added) in &other.additions {
      self.additions.entry(*at).or_insert(*added);
    }
    for (id, text) in &other.about {
      self.about.entry(id.clone()).or_insert_with(|| text.clone());
    }
    // Relative summaries of a conversation in another folder would not resolve here, so the files are kept by their full path.
    let written = self.written_files();
    for file in theirs {
      if !written.contains(&file) && !self.touched.contains(&file) {
        self.touched.push(file);
      }
    }
    self.loosen(&loose);
    self.changed |= other.changed || !loose.is_empty();
    self.pinned |= other.pinned;
    self.updated = now();

    let joined = format!("Joined into the thread \u{201c}{}\u{201d}, where its work continues.", self.title);
    other.items.push(Item::event(NoticeEvent::Joined, joined));
    (other.archived, other.pinned, other.changed) = (true, false, false);
    other.loose = Some(Vec::new());
    (other.branch, other.branch_name, other.branch_named, other.adopted_at) = (None, None, false, None);
    other.updated = now();
  }

  /// Lets go of files under `folder` that were only there for a while, such as copies made to resolve conflicts.
  pub fn forget_files(&mut self, folder: &Path) {
    let mut loose = self.loose_files();
    loose.retain(|file| !file.starts_with(folder));
    self.changed &= !loose.is_empty();
    self.loose = Some(loose);
    self.touched.retain(|file| !file.starts_with(folder));
  }

  /// What goes in front of the next message after conversations were joined into this one; said once.
  pub fn take_handoff_note(&mut self) -> Option<String> {
    if self.handoff.is_empty() {
      return None;
    }
    // Joining many conversations must not grow this without end.
    let parts = crate::reference::excerpt(std::mem::take(&mut self.handoff).join("\n\n"), HANDOFF_LIMIT);
    Some(format!(
      "[Other conversations were joined into this one, and their work is now part of it. You did not see them; this is what was asked \
       and changed there. Read files again before you rely on them.\n\n{parts}]"
    ))
  }

  /// Goes on with another assistant or account. No session can be taken along, so the next one starts fresh and is told what was
  /// said here. `mode` is what a different assistant starts in, as models, efforts and modes belong to one assistant; `notice` says
  /// in the transcript where it went.
  pub fn hand_to(&mut self, assistant: &str, account: Option<String>, mode: Option<String>, notice: String) {
    if self.assistant != assistant {
      (self.assistant, self.model, self.effort, self.mode) = (assistant.to_string(), None, None, mode);
    }
    self.account = account;
    self.drop_session();
    self.earlier_cost += self.session_cost.take().unwrap_or_default();
    // What the old session reported does not describe the new one, and limits belong to the account that reported them.
    self.reported_model.clear();
    (self.context_used, self.context_window) = (0, 0);
    (self.limits, self.limits_at) = (Limits::default(), 0);
    self.carried = true;
    self.items.push(Item::event(NoticeEvent::Continued, notice));
    self.updated = now();
  }

  /// Lists the conversation under `project` and goes on in its folder, for one that was started in the wrong project. The session
  /// was tied to the old folder, so a new one is told what was said. Branches, checkpoints, changed files and the issue belong to
  /// the old repository and are let go; the caller makes sure no work still waits there.
  pub fn move_to(&mut self, project: PathBuf, notice: String) {
    // Staying with the same assistant and account, this only starts over the session and carries the history along.
    let (assistant, account) = (self.assistant.clone(), self.account.clone());
    self.hand_to(&assistant, account, None, notice);
    // The notice the handover left is told as the move it is.
    if let Some(Item::Notice { event, .. }) = self.items.len().checked_sub(1).and_then(|last| self.items.modify(last)) {
      *event = Some(NoticeEvent::Moved);
    }
    (self.folder, self.project) = (project.clone(), project);
    (self.branch, self.branch_name, self.adopted_at) = (None, None, None);
    (self.branch_named, self.branch_renamed, self.changed) = (false, false, false);
    (self.delivered, self.issue_stage, self.issue_check) = (None, None, crate::IssueCheck::default());
    // A move still waiting belongs to the old repository.
    self.issue_sync = Default::default();
    self.solved = Default::default();
    // A restore or a list of changes from the old folder must never be applied to the new one.
    self.checkpoints.clear();
    self.turn_changes.clear();
    self.touched.clear();
    self.loose = Some(Vec::new());
    // What was always allowed was allowed for the old project.
    self.allowed_tools.clear();
  }

  /// What goes in front of a message after the conversation moved: everything before the message of the user being sent.
  pub fn carried_note(&self) -> Option<String> {
    let before = self.items.iter().rposition(|item| matches!(item, Item::User { .. }))?;
    let history = crate::reference::transcript(&self.items[..before]);
    (self.carried && !history.is_empty()).then(|| {
      format!(
        "[This conversation was held in another session until now (with another assistant or account, or in another project), and you have \
         not seen it. You now work in {}. What was said and done there follows as history. Read files again before you rely on them.\n\n{history}]",
        self.folder.display()
      )
    })
  }

  /// Gives its work the branch name the user chose. A branch that still waits takes the name; a merged one is let go, so that
  /// further work goes to the new name.
  pub fn name_branch(&mut self, name: &str) {
    match &mut self.branch {
      // The remote only knows the old name, so a pushed branch has to be pushed again and gets a pull request of its own.
      Some(branch) if !branch.merged => (branch.name, branch.pushed, branch.pull_request) = (name.to_string(), false, None),
      _ => self.branch = None,
    }
    self.branch_name = Some(name.to_string());
    self.branch_named = true;
    self.branch_renamed = true;
    self.adopted_at = None;
  }

  /// What goes in front of the next message after the user named the branch; said once.
  pub fn take_branch_note(&mut self) -> Option<String> {
    if !std::mem::take(&mut self.branch_renamed) {
      return None;
    }
    let name = self.own_branch()?;
    Some(format!(
      "[The user named the branch of this conversation `{name}`. The app commits your work to it, so do not create or switch branches; \
       use this name wherever the branch is meant.]"
    ))
  }

  /// Where the conversation stands, from what it is doing and what became of its work.
  pub fn board_status(&self) -> Status {
    // Asked first: the turn goes on while the assistant waits for the answer.
    if !self.waiting.is_empty() {
      Status::Approval
    } else if self.working {
      Status::Working
    } else if self.pushing {
      Status::PullRequest
    } else if self.marked_done && !self.items.is_empty() {
      // The user's word counts over work that waits for approval, which stays where it is and can be opened again. It is only read
      // after what still runs or asks, so that it never hides any of that.
      Status::Done
    } else if self.changed || self.open_branch().is_some_and(|branch| !branch.pushed) {
      Status::Changed
    } else if self.open_branch().is_some() {
      Status::PullRequest
    } else if self.items.is_empty() {
      Status::Draft
    } else if self.worked_on_code() {
      Status::Done
    } else {
      Status::Chat
    }
  }

  /// Whether the user decides about done: nothing runs or asks, and it is talk, or work that was not merged.
  pub fn closable(&self) -> bool {
    match self.board_status() {
      Status::Chat | Status::Changed => true,
      // While pushing, the work is on its way and nothing is to be decided.
      Status::PullRequest => !self.pushing,
      // Merged work is done by itself; only the user's own mark can be taken back.
      Status::Done => self.marked_done && (self.unmerged() || !self.worked_on_code()),
      _ => false,
    }
  }

  /// Whether its first message names an issue. Cheap, so it can be asked before the repository is read for [`linked_issue`].
  pub fn names_issue(&self) -> bool {
    let first = self.items.opening().iter().find_map(|item| match item {
      Item::User { text, .. } => Some(text),
      _ => None,
    });
    first.is_some_and(|text| text.lines().any(|line| line.starts_with("Issue #")))
  }

  /// Whether it still goes by what its first message named it and was not started about an issue or a pull request. Only such a
  /// conversation may be named by a model request: any other already has a name that says what it is.
  pub fn named_by_message(&self) -> bool {
    let first = self.items.opening().iter().find_map(|item| match item {
      Item::User { text, .. } => Some(text),
      _ => None,
    });
    // An automation names its own runs.
    let ordinary = self.automation.is_empty() && linked_addresses(self.items.opening()).next().is_none();
    ordinary && first.is_some_and(|text| title_of(text) == self.title)
  }

  /// The stage its issue is to be moved to now; `None` while the issue is where it belongs.
  pub fn next_issue_stage(&self) -> Option<IssueStage> {
    if !self.names_issue() {
      return None;
    }
    // Closed by a commit that is still on its branch: opening a request or writing on must not move the closed issue.
    let closed = self.named_issue().is_some_and(|number| self.solved.reports.contains_key(&number));
    if self.issue_stage == Some(IssueStage::Done) && closed && self.open_branch().is_some() {
      return None;
    }
    let status = self.board_status();
    let next = match (self.issue_stage, status) {
      // Only a turn at work starts the tracking, so that opening the app moves no issue of an old conversation. A follow-up to
      // merged work must not reopen its issue unless it changes code.
      (None, Status::Working | Status::Approval) if !self.branch.as_ref().is_some_and(|branch| branch.merged) => IssueStage::InProgress,
      (None, _) => return None,
      // New code, also a fix after the review, is work in progress again.
      (_, Status::Changed) => IssueStage::InProgress,
      (_, Status::PullRequest) if self.open_branch().is_some_and(|branch| branch.pull_request.is_some()) => IssueStage::InReview,
      // The assistant found the issue resolved in what was pushed, also when the app did not push it or nothing had to change.
      (_, Status::Done | Status::Chat) if !self.discarded && self.issue_check.resolved.is_some() => IssueStage::Done,
      // Finished means a commit reached the base, with or without a pull request: discarded work also ends as done.
      (_, Status::Done) if !self.discarded && self.delivered.is_some() => IssueStage::Done,
      _ => return None,
    };
    (self.issue_stage != Some(next)).then_some(next)
  }

  /// Which of `solved` no push has reached yet. The issue it was started from is left to its stages while they follow it.
  pub fn unreported_issues(&self, solved: &BTreeSet<u64>) -> Vec<u64> {
    let tracked = self.issue_stage.and_then(|_| self.named_issue());
    solved.iter().copied().filter(|number| Some(*number) != tracked && !self.solved.reports.contains_key(number)).collect()
  }

  /// The issues a commit of the user closes: those the replies name as solved, and the one it was started from when its work is
  /// being committed or was found resolved already. Those closed or being closed are left out.
  pub fn closable_issues(&self, solved: &BTreeSet<u64>, committing: bool) -> Vec<u64> {
    let named = self.named_issue().filter(|_| committing || self.issue_check.resolved.is_some());
    // The stage Done says the issue was closed by its own tracking.
    let named = named.filter(|_| self.issue_stage != Some(IssueStage::Done));
    let mut numbers: BTreeSet<u64> = solved.iter().copied().chain(named).collect();
    numbers.retain(|number| matches!(self.solved.reports.get(number), None | Some(IssueReport::Failed { .. })));
    numbers.into_iter().collect()
  }

  /// Closes `numbers` with `commit`. The issue it was started from is then done, whatever its work does next.
  pub fn close_with_commit(&mut self, numbers: &[u64], commit: &str) {
    if self.named_issue().is_some_and(|named| numbers.contains(&named)) {
      self.issue_stage = Some(IssueStage::Done);
      // The report of the commit closes it; an earlier stage that still waits must not be sent after that.
      self.issue_sync.pending = false;
    }
    self.solved.arm(numbers.iter().copied(), commit, true);
  }

  /// Whether nothing runs, asks or waits to reach the base, so that what it calls solved is what the folder holds.
  pub fn settled_work(&self) -> bool {
    !self.archived && !self.discarded && !self.working && !self.pushing && self.waiting.is_empty() && self.open_branch().is_none()
  }

  /// Whether it ever changed code: that was noted when its work stopped waiting, it has a branch, or its commands or writing
  /// tools changed files in its folder.
  fn worked_on_code(&self) -> bool {
    // The transcript is looked through last, since the status is asked for on every frame.
    self.coded || self.branch.is_some() || !self.touched.is_empty() || self.items.wrote(|path| self.folder.join(path).starts_with(&self.folder))
  }

  /// Sets the conversation aside, or brings it back to the active list.
  pub fn set_archived(&mut self, archived: bool) {
    self.archived = archived;
    // What is set aside no longer stands at the top.
    self.pinned &= !archived;
  }

  /// Whether the user has to act: to approve changed code or its pull request, or to answer a question for permission.
  pub fn awaits_user(&self) -> bool {
    self.board_status() == Status::Approval || self.approvable()
  }

  /// Whether it has work that was not merged.
  pub fn unmerged(&self) -> bool {
    self.changed || self.open_branch().is_some()
  }

  /// Whether the user can approve its work: changed code, which is then pushed, or its pull request, which is then merged.
  pub fn approvable(&self) -> bool {
    !self.pushing && matches!(self.board_status(), Status::Changed | Status::PullRequest)
  }

  /// Its branch is on the remote. What was left out of the commit no longer waits, unless it went on working meanwhile.
  pub fn pushed(&mut self) {
    if let Some(branch) = &mut self.branch {
      branch.pushed = true;
    }
    if !self.working {
      self.note_coded();
      self.changed = false;
      self.loose = Some(Vec::new());
    }
  }

  /// Its work is merged, or there was nothing to push: nothing waits any longer. One that went on meanwhile stays at work, and only
  /// its branch is closed.
  pub fn settle(&mut self) {
    if let Some(branch) = &mut self.branch {
      branch.merged = true;
    }
    if !self.working {
      self.note_coded();
      self.changed = false;
      self.touched.clear();
      self.loose = Some(Vec::new());
    }
  }

  /// Remembers that there was work, before what shows it is cleared: without a branch nothing else may be left to tell.
  fn note_coded(&mut self) {
    self.coded |= self.changed || !self.touched.is_empty();
  }

  /// The files with changes that are not on its branch yet.
  pub fn loose_files(&self) -> Vec<PathBuf> {
    match &self.loose {
      Some(files) => files.clone(),
      // Saved by a version that kept no count, or new: what is on a branch was committed by the user.
      None if self.unmerged() && self.open_branch().is_none() => self.own_files(),
      None => Vec::new(),
    }
  }

  /// Notes that these files wait to be committed.
  fn loosen(&mut self, files: &[PathBuf]) {
    let mut loose = self.loose_files();
    for file in files {
      if !loose.contains(file) {
        loose.push(file.clone());
      }
    }
    self.loose = Some(loose);
  }

  /// Whether a tool that may change files is still running. Only then can a change in the folder that nobody has taken yet be its.
  pub fn changing_files(&self) -> bool {
    self.last_turn().iter().any(|item| matches!(item, Item::Tool { name, output: None, .. } if !READERS.contains(&name.as_str())))
  }

  /// Where the tool call with this id may have changed files; `None` when it cannot have.
  pub fn reach(&self, id: &str) -> Option<Reach> {
    let found = self.items.iter().rev().find_map(|item| match item {
      Item::Tool { id: tool, name, summary, failed, .. } if tool == id => Some((name.as_str(), summary, *failed)),
      _ => None,
    });
    match found? {
      (name, _, _) if READERS.contains(&name) => None,
      // A command that failed may still have changed something before it did.
      (name, file, failed) if WRITERS.contains(&name) => (!failed).then(|| Reach::File(self.folder.join(file))),
      _ => Some(Reach::Folder),
    }
  }

  /// Takes in files (absolute) that changed during a turn without a writing tool naming them.
  pub fn touch(&mut self, files: Vec<PathBuf>) {
    if files.is_empty() {
      return;
    }
    self.changed = true;
    self.loosen(&files);
    for file in files {
      if !self.touched.contains(&file) {
        self.touched.push(file);
      }
    }
  }

  /// The files that are its work: those its tools wrote and those its commands changed.
  pub fn own_files(&self) -> Vec<PathBuf> {
    let mut files = self.written_files();
    files.extend(self.touched.iter().filter(|file| !files.contains(file)).cloned().collect::<Vec<_>>());
    files
  }

  /// What happened since the user's last message, that message included.
  fn last_turn(&self) -> &[Item] {
    let start = self.items.iter().rposition(|item| matches!(item, Item::User { .. })).unwrap_or(0);
    &self.items[start..]
  }

  /// The branch that holds its work and still waits to be merged.
  pub fn open_branch(&self) -> Option<&WorkBranch> {
    self.branch.as_ref().filter(|branch| !branch.merged)
  }

  /// The branch it is shown with: the one its work was committed to, else the one the user named. A conversation is given no
  /// branch by itself, so without either it shows none.
  pub fn own_branch(&self) -> Option<&str> {
    // Older saved conversations kept names the app chose by itself; those are not shown or used.
    let named = || self.branch_name.as_deref().filter(|_| self.branch_named);
    self.branch.as_ref().map(|branch| branch.name.as_str()).or_else(named)
  }

  /// The branch further work can be committed to: the one that still waits, else the one the user named. A merged branch takes
  /// no more work.
  pub fn branch_for_work(&self) -> Option<&str> {
    let named = || {
      let merged = |name: &str| self.branch.as_ref().is_some_and(|branch| branch.merged && branch.name == name);
      self.branch_name.as_deref().filter(|name| self.branch_named && !merged(name))
    };
    self.open_branch().map(|branch| branch.name.as_str()).or_else(named)
  }

  /// The files the assistant wrote, each once, in the order they were first written.
  pub fn written_files(&self) -> Vec<PathBuf> {
    self.items.written_in(&self.folder)
  }

  /// Lets go of the assistant's session, remembering that it was one of this conversation.
  pub fn drop_session(&mut self) {
    // The next session has been given nothing.
    self.given.clear();
    if let Some(session) = self.session.take().filter(|session| !self.past_sessions.contains(session)) {
      self.past_sessions.push(session);
    }
  }

  /// Every session this conversation has had.
  pub fn sessions(&self) -> impl Iterator<Item = &String> {
    self.past_sessions.iter().chain(&self.session)
  }

  /// What the whole conversation cost in US dollars; `None` when the assistant never said.
  pub fn reported_cost(&self) -> Option<f64> {
    let total = self.earlier_cost + self.session_cost.unwrap_or_default();
    (self.session_cost.is_some() || self.earlier_cost > 0.).then_some(total)
  }

  /// The assistant no longer keeps the session, so the next message starts a new one, and the transcript says so.
  pub fn forget_session(&mut self) {
    self.drop_session();
    self.earlier_cost += self.session_cost.take().unwrap_or_default();
    let gone = "The assistant no longer has this session. The next message starts a new one, which does not know what was said before.";
    self.items.push(Item::event(NoticeEvent::Restarted, gone));
  }

  /// The files to put back to how they were before the message at `at`: what its tools wrote since then, and what its
  /// commands changed, which is not told apart by turn.
  pub fn files_since(&self, at: usize) -> Vec<PathBuf> {
    let mut files = written_in(self.items.get(at..).unwrap_or_default(), &self.folder);
    files.extend(self.touched.iter().filter(|file| !files.contains(file)).cloned().collect::<Vec<_>>());
    files
  }

  /// Whether the last turn was cut off with its work unfinished: held for a limit, or interrupted.
  pub fn stopped_short(&self) -> bool {
    let interrupted = matches!(self.items.last(), Some(Item::Notice { text, .. }) if text == INTERRUPTED);
    !self.working && (self.held || interrupted)
  }

  /// The message that may not have reached the assistant, once no turn runs; the user decides whether it goes again. One left
  /// by a run of the app that ended is one of these, whatever it had noted by then.
  pub fn unconfirmed(&self) -> Option<&Submission> {
    self.submission.as_ref().filter(|submission| !self.working && submission.state != SubmissionState::Accepted)
  }

  /// The assistant showed that it has the message of the running turn.
  fn acknowledged(&mut self) {
    if let Some(submission) = &mut self.submission {
      if submission.state == SubmissionState::Dispatched {
        submission.state = SubmissionState::Accepted;
      }
    }
  }

  /// The turn of the message is over. One that was written but never confirmed stays, as unsure; one that was already unsure
  /// stays until the user decides.
  fn close_submission(&mut self) {
    match self.submission.as_mut().map(|submission| &mut submission.state) {
      Some(state @ SubmissionState::Dispatched) => *state = SubmissionState::Uncertain,
      Some(SubmissionState::Uncertain) | None => {}
      Some(SubmissionState::Pending | SubmissionState::Accepted) => self.submission = None,
    }
  }

  /// Takes in one event of the assistant.
  pub fn apply(&mut self, event: Event) {
    match event {
      Event::Started { session, model } => {
        // Each session reports its own running total, so the total of a replaced one is kept apart.
        if self.session.as_ref() != Some(&session) {
          self.earlier_cost += self.session_cost.take().unwrap_or_default();
          // A resumed session may be named anew and still holds what it was given.
          let given = std::mem::take(&mut self.given);
          self.drop_session();
          self.given = given;
        }
        self.session = Some(session);
        self.reported_model = model;
      }
      Event::Delta(text) => {
        self.acknowledged();
        self.writing.push_str(&text);
      }
      Event::Pondering(text) => {
        self.acknowledged();
        self.pondering.push_str(&text);
      }
      Event::Thought(text) => {
        self.acknowledged();
        self.pondering.clear();
        self.items.push(Item::Thought { text });
      }
      Event::Reply(text) => {
        self.acknowledged();
        self.writing.clear();
        self.items.push(Item::Reply { text, at: now() });
      }
      Event::Tool { id, name, summary } => {
        self.acknowledged();
        self.items.push(Item::Tool { id, name, summary, output: None, failed: false });
      }
      Event::About { id, text } => {
        self.about.insert(id, text);
      }
      Event::Output { id, failed: error, .. } => {
        // The call is looked for from the end and only it is marked as changed, so that the turns before it are not read again.
        let call = self.items.iter().rposition(|item| matches!(item, Item::Tool { id: tool, .. } if *tool == id));
        if let Some(Item::Tool { output, failed, .. }) = call.and_then(|at| self.items.modify(at)) {
          // Only that a result arrived is kept: the text is never shown and made up most of a saved conversation. The field
          // stays a string, so that other versions of the app read the file.
          (*output, *failed) = (Some(String::new()), error);
        }
      }
      // The events of one line of a relayed run, taken in together.
      Event::Line(events, _) => {
        events.into_iter().for_each(|event| self.apply(event));
        return;
      }
      // Kept by whoever offers them; nothing of the conversation changes.
      Event::Commands(_) => return,
      // Lives only as long as the process, so it is kept beside it and never saved.
      Event::Background(_) => return,
      // Only the process that reads it needs the name of the running turn; that it has one shows the message arrived.
      Event::Turn(_) => self.acknowledged(),
      Event::Accepted { submission, turn } => {
        if self.submission.as_ref().is_some_and(|current| current.id == submission) {
          self.acknowledged();
          if let Some(current) = &mut self.submission {
            current.turn = turn.or(current.turn.take());
          }
        }
      }
      // Decides whether a message goes again, which is up to whoever runs the process.
      Event::LookedUp { .. } => return,
      // Says how the end that follows is to be read; the end itself is what the transcript keeps.
      Event::Interrupted => return,
      // Answered by whoever keeps the line for the files.
      Event::EditRequest { .. } => return,
      // Turned into the end of the turn by whoever wrote the line, who can say it in the user's words.
      Event::Unwritable(_) => return,
      Event::Permission(request) => {
        self.acknowledged();
        self.waiting.push(request);
      }
      Event::Withdrawn(id) => self.waiting.retain(|request| request.id != id),
      Event::Context(tokens) => {
        // A context that shrank was compacted or cleared, so what was given may be gone and is sent again when asked for.
        if tokens < self.context_used {
          self.given.clear();
        }
        self.context_used = tokens;
      }
      Event::Window(tokens) => self.context_window = tokens,
      Event::Spent { used, mark } => {
        if mark.is_none() || mark != self.spent_mark {
          self.spending.get_or_insert_default().add(&used);
          self.spent_mark = mark;
        }
      }
      // The time is kept, as `updated` also moves for events that say nothing about the limits.
      Event::Usage(limits) => (self.limits, self.limits_at) = (limits, now()),
      Event::Finished { milliseconds, window, error, cost } => {
        // A running total; an older program that starts it over on a resumed session must not lower what was already reported.
        if let Some(cost) = cost {
          self.session_cost = Some(self.session_cost.map_or(cost, |known| known.max(cost)));
        }
        self.stopped();
        self.note_turn();
        // An end the program reports is its answer to the message, so nothing about it is unsure.
        self.acknowledged();
        self.close_submission();
        // A completed turn shows that the session has heard what was carried over; after an error the next message brings it again.
        self.carried &= error.is_some();
        // The same goes for the conversations that came with the message.
        let giving = std::mem::take(&mut self.giving);
        if error.is_none() {
          self.given.extend(giving);
        }
        self.context_window = window.unwrap_or(self.context_window);
        self.items.push(Item::Worked { milliseconds });
        if let Some(text) = error {
          self.items.push(Item::failure(text));
        }
        self.unseen = true;
      }
      Event::Closed(said) => {
        // A process that ends between turns was closed on purpose or has nothing left to say.
        if self.working {
          let text = if said.is_empty() { "The assistant stopped before it answered.".to_string() } else { said };
          self.items.push(Item::failure(text));
          self.unseen = true;
          // Before the message is let go of, whose name the record keeps.
          self.note_turn();
          self.close_submission();
        }
        self.stopped();
      }
    }
    self.updated = now();
  }

  /// Keeps what the turn that ended used, under the message that began it. A program that ends several times for one message
  /// adds up; one that reported nothing leaves the turn's use unknown.
  pub fn note_turn(&mut self) {
    let said = self.items.iter().rev().find_map(|item| match item {
      Item::User { at, .. } => Some(*at),
      _ => None,
    });
    let used = self.spending.take();
    let Some(at) = said else { return };
    let submission = self.submission.as_ref().map(|submission| submission.id.clone());
    let turn = self.spent.entry(at).or_default();
    turn.assistant.clone_from(&self.assistant);
    turn.account.clone_from(&self.account);
    turn.model.clone_from(&self.reported_model);
    turn.submission = submission.unwrap_or_else(|| std::mem::take(&mut turn.submission));
    if let Some(used) = used {
      turn.tokens.get_or_insert_default().add(&used);
    }
  }

  /// What the turns since `since` used, with `reserved` tokens put aside for the one that runs.
  pub fn used(&self, since: u64, reserved: u64) -> crate::Used {
    let mut used = crate::Used::default();
    for turn in self.spent.range(since..).map(|(_, turn)| turn) {
      used.tokens += turn.tokens.map_or(0, |tokens| tokens.total());
      used.unknown |= turn.tokens.is_none() && !turn.accepted;
    }
    if self.working {
      used.tokens += self.spending.map_or(0, |tokens| tokens.total()).max(reserved);
    }
    used
  }

  /// The user goes on although turns have unknown use: they are not asked about again.
  pub fn accept_unknown(&mut self) {
    for turn in self.spent.values_mut() {
      turn.accepted |= turn.tokens.is_none();
    }
  }

  /// What the notes that wait to go with the next message would add, without using them up.
  pub fn pending_additions(&self) -> crate::Added {
    let mut next = self.clone();
    if !(next.withdrawn || next.discarded || next.branch_renamed || next.carried || !next.handoff.is_empty()) {
      return crate::Added::default();
    }
    // Stands in for the message, which the history that is carried over ends before.
    next.items.push(Item::User { text: String::new(), at: 0 });
    let size = |note: Option<String>| note.map_or(0, |note| note.chars().count());
    let notes = size(next.take_withdrawn_note().map(str::to_owned)) + size(next.take_discard_note().map(str::to_owned));
    crate::Added {
      notes: notes + size(next.take_branch_note()),
      joined: size(next.take_handoff_note()),
      history: size(next.carried_note()),
      ..crate::Added::default()
    }
  }

  /// The latest tool call of the current turn that has not returned, as its name and what it does.
  pub fn running_tool(&self) -> Option<(&str, &str)> {
    self.last_turn().iter().rev().find_map(|item| match item {
      Item::Tool { name, summary, output: None, .. } => Some((name.as_str(), summary.as_str())),
      _ => None,
    })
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
    // Only this turn counts, so that work approved or merged before does not ask again.
    let mut written = written_in(self.last_turn(), &self.folder);
    written.retain(|path| path.starts_with(&self.folder));
    if !written.is_empty() {
      self.loosen(&written);
      self.changed = true;
    }
  }
}

/// A new conversation's id: a random UUID (version 4), so that it can be told apart from any other number in a message.
pub(crate) fn new_id() -> String {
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

/// Writes a conversation to the database of `folder`, replacing it whole.
pub fn save(folder: &Path, conversation: &Conversation) -> Result<(), String> {
  crate::store::write(folder, conversation)
}

/// Reads one saved conversation, such as one another running app has just changed.
pub fn load(folder: &Path, id: &str) -> Option<Conversation> {
  crate::store::read(folder, id).ok().flatten()
}

/// Every saved conversation of `folder` that can be read, the latest first. [`load_reporting`] also tells about the others.
pub fn load_all(folder: &Path) -> Vec<Conversation> {
  load_reporting(folder).0
}

/// Every saved conversation of `folder`, the latest first, and those that cannot be read, which are left alone.
pub fn load_reporting(folder: &Path) -> (Vec<Conversation>, Vec<Unreadable>) {
  load_with(folder, false)
}

/// Like [`load_reporting`], but for a list: the entries of a conversation are read when something first looks at them, so
/// that opening the app costs nothing for history nobody opens.
pub fn load_listing(folder: &Path) -> (Vec<Conversation>, Vec<Unreadable>) {
  load_with(folder, true)
}

/// Loads every conversation, whole or as listed.
fn load_with(folder: &Path, listing: bool) -> (Vec<Conversation>, Vec<Unreadable>) {
  // A failure of the database as a whole is reported like a conversation that cannot be read.
  let whole = |reason| (Vec::new(), vec![Unreadable { path: folder.to_path_buf(), reason }]);
  let mut unreadable = match crate::store::take_in_all(folder) {
    Ok(unreadable) => unreadable,
    Err(reason) => return whole(reason),
  };
  let read = match crate::store::read_all(folder, listing) {
    Ok((read, damaged)) => {
      unreadable.extend(damaged);
      read
    }
    Err(reason) => return whole(reason),
  };
  let mut found: Vec<Conversation> = read.into_iter().map(|conversation| renumber(folder, conversation)).collect();
  found.sort_by_key(|conversation| std::cmp::Reverse(conversation.updated));
  unreadable.sort_by(|first, second| first.path.cmp(&second.path));
  (found, unreadable)
}

/// Deletes a saved conversation.
pub fn remove(folder: &Path, id: &str) -> Result<(), String> {
  crate::store::delete(folder, id)
}
