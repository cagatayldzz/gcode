//! The app's own record of the requests it makes to a model in the background: a title, a commit message, an automation. These
//! keep no session log, so without this record they would be missing from every total. A request is written down before it is
//! made and again when it answers, so one that never answered stays visible with unknown usage. Only counts, names and ids are
//! kept, never text.

use crate::{Agent, Entry, Tokens};
use serde::{Deserialize, Serialize};
use std::{
  collections::{HashMap, HashSet},
  io::Write as _,
  path::{Path, PathBuf},
  sync::Mutex,
};

/// The file of the record, below the data folder.
const FILE: &str = "helper_calls.jsonl";

/// How large the record may grow before it is cut down.
const LARGEST: u64 = 2 * 1024 * 1024;

/// How many of the newest requests stay when it is cut down.
pub const KEPT_CALLS: usize = 3_000;

/// The longest name or id that is kept; what a service sends is not trusted to be short.
const LONGEST_WORD: usize = 200;

/// Writers of one process take turns, so that cutting the record down never loses a line written meanwhile.
static WRITING: Mutex<()> = Mutex::new(());

/// What a background request was made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
  Title,
  CommitMessage,
  Automation,
}

/// Marks an [`Entry`] that stands for a background request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Helper {
  pub purpose: Purpose,
  /// Whether this is the one entry the request is counted by.
  pub first: bool,
}

/// What one model used for a request.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Observation {
  /// Empty when the program does not say which model answered.
  pub model: String,
  pub input: u64,
  pub cache_write: u64,
  pub cache_write_long: u64,
  pub cache_read: u64,
  pub output: u64,
  /// A part of `output`.
  pub thinking: u64,
  /// The program left out part of the usage.
  pub incomplete: bool,
}

/// A program's answer to a background request, taken apart.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reply {
  /// The words asked for, or what the program said went wrong.
  pub text: String,
  /// The program said the request failed.
  pub failed: bool,
  /// The session or response the program names the request by.
  pub request: Option<String>,
  /// Empty when no usage was reported, which is unknown and not zero.
  pub used: Vec<Observation>,
}

// An answer of a program that reports nothing else.
impl Reply {
  /// Only words, with unknown usage.
  pub fn plain(text: &str) -> Self {
    Self { text: text.to_string(), ..Self::default() }
  }
}

/// What is known of a request before it is made.
#[derive(Clone, Copy, Debug)]
pub struct Request<'a> {
  pub purpose: Purpose,
  /// The id of the assistant, or `api` for a chat service.
  pub agent: &'a str,
  pub account: Option<&'a str>,
  /// The model asked for; empty when the program chooses.
  pub model: &'a str,
  /// The conversation it was made for.
  pub conversation: Option<&'a str>,
}

/// One line of the record.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum Record {
  Started { call: String, at: u64, purpose: Purpose, agent: String, account: Option<String>, model: String, conversation: Option<String> },
  Finished { call: String, request: Option<String>, used: Vec<Observation> },
}

/// One request as the record tells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
  pub id: String,
  /// Seconds since 1970.
  pub at: u64,
  pub purpose: Purpose,
  pub agent: String,
  pub account: Option<String>,
  pub model: String,
  pub conversation: Option<String>,
  pub request: Option<String>,
  pub used: Vec<Observation>,
}

/// The record kept in one data folder.
#[derive(Clone, Debug)]
pub struct Ledger {
  path: PathBuf,
}

/// A request that was written down and not yet answered. Dropping it leaves its usage unknown.
#[derive(Debug)]
pub struct Open {
  ledger: Ledger,
  id: String,
}

// Writing down the answer.
impl Open {
  /// Writes down what the request used.
  pub fn finish(self, reply: &Reply) {
    let used = reply.used.iter().map(|used| Observation { model: short(&used.model), ..used.clone() }).collect();
    let request = reply.request.as_deref().map(short);
    self.ledger.append(&Record::Finished { call: self.id, request, used });
  }
}

/// Writing requests down and reading them back.
impl Ledger {
  /// The record of the data folder `data`.
  pub fn in_folder(data: &Path) -> Self {
    Self { path: ws_storage::data_file(data, FILE) }
  }

  /// Writes a request down before it is made. A record that cannot be written does not stop the request.
  pub fn start(&self, request: Request) -> Open {
    let mut bytes = [0; 12];
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let id = match getrandom::fill(&mut bytes) {
      Ok(()) => bytes.iter().map(|byte| format!("{byte:02x}")).collect(),
      // The time tells requests apart well enough when the system gives no randomness.
      Err(_) => format!("{:x}", at.as_nanos()),
    };
    self.append(&Record::Started {
      call: id.clone(),
      at: at.as_secs(),
      purpose: request.purpose,
      agent: short(request.agent),
      account: request.account.map(short),
      model: short(request.model),
      conversation: request.conversation.map(short),
    });
    Open { ledger: self.clone(), id }
  }

  /// Every request still kept, oldest first, each once.
  pub fn calls(&self) -> Vec<Call> {
    let Ok(bytes) = std::fs::read(&self.path) else { return Vec::new() };
    let mut calls: Vec<Call> = Vec::new();
    let mut places = HashMap::new();
    // A line cut off by a crash is passed over and does not hide the others.
    for record in String::from_utf8_lossy(&bytes).lines().filter_map(|line| serde_json::from_str::<Record>(line).ok()) {
      match record {
        Record::Started { call, at, purpose, agent, account, model, conversation } => {
          places.entry(call.clone()).or_insert_with(|| {
            calls.push(Call { id: call, at, purpose, agent, account, model, conversation, request: None, used: Vec::new() });
            calls.len() - 1
          });
        }
        Record::Finished { call, request, used } => {
          if let Some(at) = places.get(&call) {
            (calls[*at].request, calls[*at].used) = (request, used);
          }
        }
      }
    }
    calls
  }

  /// Adds a line, cutting the oldest requests off a record that grew too large.
  fn append(&self, record: &Record) {
    let Ok(mut line) = serde_json::to_string(record) else { return };
    line.push('\n');
    let _turn = WRITING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(folder) = self.path.parent() {
      let _ = std::fs::create_dir_all(folder);
    }
    if std::fs::metadata(&self.path).is_ok_and(|metadata| metadata.len() > LARGEST) {
      self.cut();
    }
    let file = std::fs::OpenOptions::new().append(true).create(true).open(&self.path);
    // A line cut off before must not swallow this one.
    let written = file.and_then(|mut file| file.write_all(format!("\n{line}").as_bytes()));
    if let Err(error) = written {
      eprintln!("Could not record a background request: {error}");
    }
  }

  /// Rewrites the record with the newest requests only.
  fn cut(&self) {
    let calls = self.calls();
    let kept = &calls[calls.len().saturating_sub(KEPT_CALLS)..];
    let records = kept.iter().flat_map(|call| {
      let started = Record::Started {
        call: call.id.clone(),
        at: call.at,
        purpose: call.purpose,
        agent: call.agent.clone(),
        account: call.account.clone(),
        model: call.model.clone(),
        conversation: call.conversation.clone(),
      };
      let finished = (!call.used.is_empty() || call.request.is_some()).then(|| Record::Finished {
        call: call.id.clone(),
        request: call.request.clone(),
        used: call.used.clone(),
      });
      std::iter::once(started).chain(finished)
    });
    let text: String = records.filter_map(|record| serde_json::to_string(&record).ok()).map(|line| line + "\n").collect();
    if let Err(error) = ws_storage::write_atomic(&self.path, text.as_bytes()) {
      eprintln!("Could not shorten the record of background requests: {error}");
    }
  }
}

/// A name or id cut to a length that keeps the record bounded.
fn short(word: &str) -> String {
  word.chars().take(LONGEST_WORD).collect()
}

/// Adds the requests since `since` to the replies of the session logs. A request whose session has a log is left to the log,
/// so that nothing is counted twice.
pub fn add_calls(entries: &mut Vec<Entry>, calls: &[Call], since: u64) {
  let logged: HashSet<&str> = entries.iter().map(|entry| entry.session.as_str()).collect();
  let mut added = Vec::new();
  for call in calls.iter().filter(|call| call.at >= since) {
    // A log names its session in its file name, with more around it for some programs.
    if call.request.as_deref().is_some_and(|request| !request.is_empty() && logged.iter().any(|session| session.contains(request))) {
      continue;
    }
    let agent = match call.agent.as_str() {
      "claude" => Agent("claude"),
      "codex" => Agent("codex"),
      _ => Agent("api"),
    };
    let unknown = [Observation { model: call.model.clone(), incomplete: true, ..Observation::default() }];
    let used = if call.used.is_empty() { &unknown[..] } else { &call.used[..] };
    added.extend(used.iter().enumerate().map(|(index, used)| Entry {
      at: call.at,
      agent,
      model: if used.model.is_empty() { call.model.clone() } else { used.model.clone() },
      session: call.request.clone().unwrap_or_else(|| call.id.clone()),
      tokens: Tokens {
        input: used.input,
        cache_write: used.cache_write,
        cache_write_long: used.cache_write_long,
        cache_read: used.cache_read,
        output: used.output,
        thinking: used.thinking,
      },
      key: Some(format!("call/{}/{index}", call.id)),
      incomplete: used.incomplete,
      helper: Some(Helper { purpose: call.purpose, first: index == 0 }),
    }));
  }
  entries.append(&mut added);
}
