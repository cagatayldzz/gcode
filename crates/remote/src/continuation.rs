//! Handing one provider conversation between the chat and a terminal: what a phone asks, when it is refused and how the answer
//! looks. Only the program's own resume is used; nothing is replayed and nothing is asked of a model. There is one writer: the
//! chat, or the terminal that the computer started for it.

use crate::review::fingerprint;
use serde::Deserialize;
use serde_json::{json, Value};

/// What a phone asks about where a conversation goes on.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ContinuationAction {
  /// Who holds the conversation and whether it can change hands. Changes nothing.
  Look { thread: String },
  /// The conversation the computer handed to this terminal, when it did. Changes nothing.
  Find { project: String, terminal: String },
  /// Ends the chat's process and resumes the session in a new terminal.
  #[serde(rename = "to_terminal")]
  ToTerminal { thread: String, revision: String },
  /// Closes the terminal the computer started, so that the chat goes on.
  #[serde(rename = "to_chat")]
  ToChat { thread: String, revision: String },
}

/// Why a conversation cannot change hands now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blocked {
  /// The program cannot resume a session in a terminal.
  Unsupported,
  /// The program has not named a session yet, so there is nothing to resume.
  NoSession,
  /// Phones may not open or close terminals.
  TerminalsOff,
  /// Its project is not one a phone can open terminals in.
  Unlisted,
  /// A turn, a question, a queued message or work in the background is under way.
  Busy,
  /// Another running app drives it.
  Elsewhere,
  /// Trust or full access has to be agreed to at the computer.
  NeedsPermission,
  /// The folder or the added account it works with is gone, or its branch is set aside.
  NotReady,
  /// Another conversation of the computer has the same session, so it is not clear which one goes on.
  Ambiguous,
  /// Another process on the computer was started with this session.
  OtherProcess,
  /// The program in the terminal is at work or asks for something there.
  TerminalBusy,
  /// The program in the terminal does not say whether it is at work, so it is not ended from here.
  TerminalUnknown,
}

// Naming the reasons for the phone.
impl Blocked {
  /// The name the phone knows the reason by.
  pub fn code(self) -> &'static str {
    match self {
      Self::Unsupported => "unsupported",
      Self::NoSession => "no_session",
      Self::TerminalsOff => "terminals_off",
      Self::Unlisted => "unlisted",
      Self::Busy => "busy",
      Self::Elsewhere => "elsewhere",
      Self::NeedsPermission => "needs_permission",
      Self::NotReady => "not_ready",
      Self::Ambiguous => "ambiguous",
      Self::OtherProcess => "other_process",
      Self::TerminalBusy => "terminal_busy",
      Self::TerminalUnknown => "terminal_unknown",
    }
  }
}

/// What the computer knows of a conversation that is in the chat.
#[derive(Clone, Copy, Debug, Default)]
pub struct ChatFacts {
  /// Its program can resume a session in a terminal.
  pub supported: bool,
  /// The program has named a session.
  pub session: bool,
  /// Phones may open and close terminals.
  pub allowed: bool,
  /// Its project is one a phone can open terminals in.
  pub listed: bool,
  /// Something of it is under way or waiting.
  pub busy: bool,
  /// Another running app drives it.
  pub elsewhere: bool,
  /// Trust or full access has to be agreed to first.
  pub needs_permission: bool,
  /// Its folder, branch and account are there.
  pub ready: bool,
  /// Another conversation has the same session.
  pub shared_session: bool,
}

// Deciding about a handoff to a terminal.
impl ChatFacts {
  /// What stands in the way of resuming it in a terminal; what cannot be changed by waiting is named first.
  pub fn blocked(&self) -> Option<Blocked> {
    let checks = [
      (!self.supported, Blocked::Unsupported),
      (!self.session, Blocked::NoSession),
      (!self.allowed, Blocked::TerminalsOff),
      (!self.listed, Blocked::Unlisted),
      (self.elsewhere, Blocked::Elsewhere),
      (self.busy, Blocked::Busy),
      (self.needs_permission, Blocked::NeedsPermission),
      (!self.ready, Blocked::NotReady),
      (self.shared_session, Blocked::Ambiguous),
    ];
    checks.into_iter().find_map(|(holds, reason)| holds.then_some(reason))
  }
}

/// What stands in the way of closing the terminal that holds a conversation. `working` is what the program reports of itself,
/// `asking` whether it says that it waits for an answer.
pub fn terminal_blocked(allowed: bool, working: Option<bool>, asking: bool) -> Option<Blocked> {
  match (allowed, working, asking) {
    (false, ..) => Some(Blocked::TerminalsOff),
    (_, Some(true), _) | (_, _, true) => Some(Blocked::TerminalBusy),
    (_, None, _) => Some(Blocked::TerminalUnknown),
    _ => None,
  }
}

/// Where a conversation is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Holder {
  /// The chat of the app.
  Chat,
  /// The terminal of `project` with the id `terminal`.
  Terminal { project: String, terminal: String },
}

/// The answer to a look. `revision` names what was seen, and is sent only while the conversation can change hands.
pub fn continuation_answer(assistant: &str, holder: &Holder, blocked: Option<(Blocked, &str)>, seen: &str) -> Value {
  let (name, terminal) = match holder {
    Holder::Chat => ("chat", None),
    Holder::Terminal { project, terminal } => ("terminal", Some(json!({ "project": project, "id": terminal }))),
  };
  let mut answer = json!({ "holder": name, "assistant": assistant });
  if let Some(terminal) = terminal {
    answer["terminal"] = terminal;
  }
  match blocked {
    Some((reason, message)) => answer["reason"] = json!({ "code": reason.code(), "message": message }),
    None => answer["revision"] = continuation_revision(seen).into(),
  }
  answer
}

/// The short name of what a look saw, which a change has to repeat.
pub fn continuation_revision(seen: &str) -> String {
  fingerprint(seen)
}

/// Whether a process listing (one command line a line) names `session`, other than the app's own chat processes, which talk
/// in JSON lines. A program that rewrites its command line is not found this way.
pub fn session_in_use(processes: &str, session: &str) -> bool {
  !session.is_empty()
    && processes
      .lines()
      .filter(|line| !line.contains("stream-json") && !line.contains("app-server"))
      .any(|line| line.split_whitespace().any(|word| word == session || word.strip_prefix("--resume=") == Some(session)))
}
