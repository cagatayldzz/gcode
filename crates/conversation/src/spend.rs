//! What the turns of conversations used, as their assistants report it, and the limits the user put on starting more. The limits
//! only decide whether the app sends another message: a turn that runs is not stopped, and what a provider does inside it (its
//! reasoning and tool loops) cannot be capped from here.

use serde::{Deserialize, Serialize};

/// How far back the turns of an automation's runs count towards one workflow, in seconds.
pub const AUTOMATION_WINDOW: u64 = 86_400;

/// Tokens by kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TokenUse {
  /// Input that was neither read from nor written to the cache.
  pub input: u64,
  pub cache_write: u64,
  pub cache_read: u64,
  pub output: u64,
  /// A part of `output`, not counted again.
  pub reasoning: u64,
}

// Adding up.
impl TokenUse {
  /// All tokens, each counted once.
  pub fn total(&self) -> u64 {
    self.input + self.cache_write + self.cache_read + self.output
  }

  /// Takes another count in.
  pub fn add(&mut self, other: &TokenUse) {
    self.input += other.input;
    self.cache_write += other.cache_write;
    self.cache_read += other.cache_read;
    self.output += other.output;
    self.reasoning += other.reasoning;
  }
}

/// What one turn was and used.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TurnUse {
  pub assistant: String,
  pub account: Option<String>,
  /// The model the assistant said it uses.
  pub model: String,
  /// The app's name for the message that began the turn.
  pub submission: String,
  /// `None` when the program reported nothing, which is unknown and not zero.
  pub tokens: Option<TokenUse>,
  /// The user chose to go on although this turn's use is unknown.
  pub accepted: bool,
}

/// The most tokens the user allows before the app asks; 0 means no limit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Caps {
  /// What one message and what the app adds to it may be estimated at.
  pub turn: u64,
  /// What one conversation may have used.
  pub thread: u64,
  /// What a conversation and those its assistant opened, or the runs of an automation, may have used together.
  pub workflow: u64,
}

/// What a conversation or a workflow has used so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Used {
  /// Reported by the programs, with what is reserved for turns that run.
  pub tokens: u64,
  /// A turn reported nothing and the user has not said to go on regardless.
  pub unknown: bool,
}

// Adding up.
impl Used {
  /// Takes another amount in.
  pub fn add(&mut self, other: Used) {
    self.tokens += other.tokens;
    self.unknown |= other.unknown;
  }
}

/// Which limit a message would pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
  Turn,
  Thread,
  Workflow,
}

/// Why a message is not sent without asking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
  /// The estimate passes the limit: `tokens` is what would be reached.
  Over { scope: Scope, tokens: u64, cap: u64 },
  /// A limit is set, and what was used of it is not fully known.
  Unknown { scope: Scope },
}

/// Whether a message may be sent: `added` is the estimate of the message with what the app adds, which the limit of a turn is
/// about, and `planned` what the turn is likely to take of the other two. The narrowest limit that stands in the way is named.
pub fn check(caps: Caps, added: u64, planned: u64, thread: Used, workflow: Used) -> Option<Refusal> {
  if caps.turn > 0 && added > caps.turn {
    return Some(Refusal::Over { scope: Scope::Turn, tokens: added, cap: caps.turn });
  }
  [(Scope::Thread, caps.thread, thread), (Scope::Workflow, caps.workflow, workflow)].into_iter().filter(|(_, cap, _)| *cap > 0).find_map(
    |(scope, cap, used)| {
      let tokens = used.tokens.saturating_add(planned);
      if tokens > cap {
        Some(Refusal::Over { scope, tokens, cap })
      } else {
        used.unknown.then_some(Refusal::Unknown { scope })
      }
    },
  )
}
