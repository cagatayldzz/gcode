//! The short log behind the experimental notification center (`feed.json` in the profile's folder): what changed in the connected
//! repositories and which conversations finished, newest first.

use crate::{write_json, InboxRead};
use serde_json::{json, Value};
use std::{io, path::Path};

/// How many entries are kept; the oldest are dropped first.
pub const KEPT_FEED: usize = 100;

/// What an entry tells about.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FeedKind {
  /// An issue that is new or changed.
  Issue,
  /// A pull request that is new or changed.
  Pull,
  /// A conversation whose turn ended with its work done.
  ChatFinished,
  /// A conversation whose turn was cut off.
  ChatStopped,
}

// The names the kinds are saved under.
impl FeedKind {
  /// The saved name.
  fn name(self) -> &'static str {
    match self {
      Self::Issue => "issue",
      Self::Pull => "pull",
      Self::ChatFinished => "chat_finished",
      Self::ChatStopped => "chat_stopped",
    }
  }

  /// The kind saved under `name`; `None` for one this build does not know.
  fn from_name(name: &str) -> Option<Self> {
    [Self::Issue, Self::Pull, Self::ChatFinished, Self::ChatStopped].into_iter().find(|kind| kind.name() == name)
  }
}

/// One line of the log.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FeedEntry {
  /// When it was logged, in seconds since 1970.
  pub time: u64,
  pub kind: FeedKind,
  /// The title of the item or of the conversation.
  pub title: String,
  /// Where it happened: the repository with the item's number, or the conversation's project.
  pub source: String,
  /// The id of the hosting service of an item; empty for a conversation.
  pub provider: String,
  /// What opening the entry goes to: the item's address, or the conversation's id.
  pub target: String,
}

/// The log, how much of it is new, and what was already taken in from the repositories.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Feed {
  /// Newest first.
  pub entries: Vec<FeedEntry>,
  /// How many of the first entries the user has not seen.
  pub unread: usize,
  /// The items as they were last logged, so that one change is logged once, also after the log was cleared.
  pub logged: InboxRead,
}

// Its file, and what changes it.
impl Feed {
  /// Reads the log; a missing or damaged file gives an empty one.
  pub fn load(path: &Path) -> Self {
    let Some(root) = std::fs::read(path).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok()) else { return Self::default() };
    let entries: Vec<FeedEntry> = root["entries"]
      .as_array()
      .into_iter()
      .flatten()
      .filter_map(|item| {
        let text = |key: &str| item[key].as_str().map(str::to_owned);
        Some(FeedEntry {
          time: item["time"].as_u64()?,
          kind: FeedKind::from_name(item["kind"].as_str()?)?,
          title: text("title")?,
          source: text("source")?,
          provider: text("provider")?,
          target: text("target")?,
        })
      })
      .take(KEPT_FEED)
      .collect();
    let unread = root["unread"].as_u64().map_or(0, |unread| unread as usize).min(entries.len());
    let repositories = root["logged"]["repositories"].as_array().into_iter().flatten().filter_map(|name| name.as_str().map(str::to_owned)).collect();
    let seen =
      root["logged"]["seen"].as_object().into_iter().flatten().filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned()))).collect();
    Self { entries, unread, logged: InboxRead { repositories, seen } }
  }

  /// Writes the log.
  pub fn save(&self, path: &Path) -> io::Result<()> {
    let entries: Vec<Value> = self
      .entries
      .iter()
      .map(|entry| {
        json!({
          "time": entry.time,
          "kind": entry.kind.name(),
          "title": entry.title,
          "source": entry.source,
          "provider": entry.provider,
          "target": entry.target,
        })
      })
      .collect();
    let logged = json!({ "repositories": self.logged.repositories, "seen": self.logged.seen });
    write_json(path, &json!({ "entries": entries, "unread": self.unread, "logged": logged }))
  }

  /// Adds an entry at the front as unread and drops what no longer fits. An earlier entry about the same conversation or item
  /// is replaced, so that one with many turns does not push everything else out of view.
  pub fn push(&mut self, entry: FeedEntry) {
    // At most one is there, but a log saved by an earlier version can hold several. An unread one leaves the count with it,
    // and going backwards keeps the places still to be looked at where they were.
    for at in (0..self.entries.len()).rev() {
      if self.entries[at].target == entry.target {
        self.entries.remove(at);
        if at < self.unread {
          self.unread -= 1;
        }
      }
    }
    self.entries.insert(0, entry);
    self.entries.truncate(KEPT_FEED);
    self.unread = (self.unread + 1).min(self.entries.len());
  }

  /// Takes every entry as seen. Says whether that changed anything.
  pub fn mark_read(&mut self) -> bool {
    std::mem::take(&mut self.unread) > 0
  }

  /// Removes every entry; what was logged stays known, so that nothing comes back.
  pub fn clear(&mut self) {
    self.entries.clear();
    self.unread = 0;
  }
}
