//! What a phone is told about the computer itself: the usage of its accounts and the settings in force. Only what is listed
//! here is sent, so that no token, path of the user's own, command line or environment variable can get into an answer.

use serde::Serialize;
use serde_json::Value;
use ws_conversation::{Limit, Sum, Usage};

/// A profile of the computer. Only one with a window open can be read.
#[derive(Clone, Debug, Default, Serialize)]
pub struct ProfileEntry {
  pub id: String,
  pub name: String,
  pub open: bool,
}

/// The tokens and the estimated cost of a period.
#[derive(Clone, Debug, Serialize)]
pub struct Totals {
  pub tokens: u64,
  pub input: u64,
  /// Input written to the cache.
  pub written: u64,
  /// Input read from the cache.
  pub cached: u64,
  pub output: u64,
  pub thinking: u64,
  /// Dollars at list prices; `None` when no model of the replies has a price.
  pub cost: Option<f64>,
  /// What the cache saved, in dollars at list prices.
  pub saved: f64,
  pub sessions: usize,
  /// The tokens of models without a price, which `cost` leaves out.
  pub unpriced: u64,
}

// Built from the same sums the desktop's page shows.
impl From<&Sum> for Totals {
  fn from(sum: &Sum) -> Self {
    let cost = sum.cost.total();
    Self {
      tokens: sum.tokens.total(),
      input: sum.tokens.input,
      written: sum.tokens.cache_write,
      cached: sum.tokens.cache_read,
      output: sum.tokens.output,
      thinking: sum.tokens.thinking,
      cost: (sum.unpriced == 0 || cost > 0.).then_some(cost),
      saved: sum.cost.saved,
      sessions: sum.sessions(),
      unpriced: sum.unpriced,
    }
  }
}

/// Whether the figures of an account's limits are there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LimitState {
  Known,
  /// The assistant is being asked for the first time.
  #[default]
  Waiting,
  /// It was asked and gave no figures.
  Silent,
}

/// One of the two limit windows of an account.
#[derive(Clone, Debug, Serialize)]
pub struct LimitWindow {
  /// `five_hours` or `week`.
  pub window: &'static str,
  /// The share used, where 1 is all of it.
  pub used: f64,
  /// When it starts again, in seconds since 1970.
  pub resets: Option<u64>,
  /// The assistant's own words for that time, for when they are not understood.
  pub said: Option<String>,
}

/// The windows an answer about an account's limits holds, with the times they start again after `now`.
pub fn limit_windows(usage: &Usage, now: u64) -> Vec<LimitWindow> {
  let window = |window: &'static str, limit: Option<Limit>, said: &Option<String>| {
    let limit = limit?;
    let resets = (limit.resets_at > 0).then_some(limit.resets_at).or_else(|| ws_conversation::reset_time(said.as_deref()?, now));
    Some(LimitWindow { window, used: limit.used, resets, said: said.clone() })
  };
  let windows = [window("five_hours", usage.limits.five_hours, &usage.five_hours_resets), window("week", usage.limits.week, &usage.week_resets)];
  windows.into_iter().flatten().collect()
}

/// One sign-in of an assistant.
#[derive(Clone, Debug, Default, Serialize)]
pub struct AccountUsage {
  /// Stable: the assistant's id, and the added account's after a slash.
  pub id: String,
  pub assistant: String,
  /// The name the desktop shows, which hides the person's full name.
  pub account: String,
  /// Whether new conversations use it.
  pub chosen: bool,
  pub limits: LimitState,
  /// When the assistant last answered, in seconds since 1970; 0 when it has not.
  pub read: u64,
  pub windows: Vec<LimitWindow>,
  /// `None` when this computer has no session logs of the account.
  pub totals: Option<Totals>,
}

/// The totals of one assistant over all its sign-ins.
#[derive(Clone, Debug, Serialize)]
pub struct AssistantTotals {
  pub name: String,
  pub totals: Totals,
}

/// The usage of a profile's accounts over one period.
#[derive(Clone, Debug, Default, Serialize)]
pub struct UsageSummary {
  pub profile: ProfileEntry,
  pub days: u32,
  /// The period, in seconds since 1970.
  pub from: u64,
  pub to: u64,
  /// `None` when the session logs are not read.
  pub total: Option<Totals>,
  pub assistants: Vec<AssistantTotals>,
  pub accounts: Vec<AccountUsage>,
}

/// What new conversations are started with.
#[derive(Clone, Debug, Default, Serialize)]
pub struct AssistantSettings {
  pub name: Option<String>,
  /// Whether assistants talk in conversations instead of terminals.
  pub conversations: bool,
  pub mode: Option<String>,
  pub plan: bool,
}

/// The choices about how the computer behaves. Appearance and shortcuts are not among them: each device has its own.
#[derive(Clone, Debug, Default, Serialize)]
pub struct GeneralSettings {
  pub check_updates: bool,
  pub auto_save: bool,
  pub confirm_quit: bool,
  /// `off`, `agent` or `on`.
  pub keep_awake: &'static str,
  pub persistent_terminals: bool,
  pub shell_integration: bool,
  pub branch_after_turn: bool,
  pub merge_after_turn: bool,
  pub comment_on_issues: bool,
  pub verify_issues: bool,
  /// The most tokens a message, a conversation and a workflow may reach before the computer asks; 0 is no limit.
  pub cap_turn: u64,
  pub cap_thread: u64,
  pub cap_workflow: u64,
}

/// The language server of one family. The path of its program stays on the computer.
#[derive(Clone, Debug, Serialize)]
pub struct LanguageStatus {
  pub family: &'static str,
  pub name: &'static str,
  pub enabled: bool,
  /// `found`, `missing`, or `project` for one that each project may bring itself.
  pub program: &'static str,
  /// Whether the user chose the program.
  pub chosen: bool,
  pub running: usize,
}

/// The settings in force for a profile.
#[derive(Clone, Debug, Default, Serialize)]
pub struct SettingsSummary {
  pub profiles: Vec<ProfileEntry>,
  pub profile: String,
  pub assistant: AssistantSettings,
  pub general: GeneralSettings,
  pub languages: Vec<LanguageStatus>,
  /// Whether the user lets phones change settings.
  pub editable: bool,
}

/// An answer as it is sent.
pub fn encoded(summary: &impl Serialize) -> Value {
  // Plain structures with text keys, which cannot fail to be encoded.
  serde_json::to_value(summary).unwrap_or_default()
}
