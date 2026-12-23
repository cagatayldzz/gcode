//! What the user chose for the coding agents: how a new conversation starts, changes to each agent, extra sign-ins and the
//! prompts that run on a schedule. Everything but the schedule is the same in every profile; the default profile's preferences
//! keep it for profiles that open later.

use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};

/// All the choices about agents. Every field has a default, so an older or partial file still loads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentPreferences {
  /// The id of the agent a new conversation starts with; empty takes the first one that is on.
  pub default_agent: String,
  /// The permission mode new conversations ask for, by name; empty leaves it to the agent's own settings.
  pub mode: String,
  /// Start in plan mode with the agents that have one.
  pub plan: bool,
  /// Show an agent that can talk as a conversation instead of running it in a terminal.
  pub chat: bool,
  /// The models starred in the model picker, as `agent/model`.
  pub favorites: Vec<String>,
  /// What was changed on single agents, by id.
  pub providers: BTreeMap<String, AgentProvider>,
  /// The sign-ins added besides each agent's own.
  pub accounts: Vec<AgentAccount>,
  /// The account new conversations of an agent use, by agent id; none means the agent's own sign-in.
  pub selected: BTreeMap<String, String>,
  /// The prompts that start on a schedule.
  pub automations: Vec<Automation>,
  /// The program versions the user chose not to be offered, by agent id; a newer version is offered again.
  pub skipped_updates: BTreeMap<String, String>,
}

impl Default for AgentPreferences {
  /// A conversation, with everything else left to the agent.
  fn default() -> Self {
    Self {
      default_agent: String::new(),
      mode: String::new(),
      plan: false,
      chat: true,
      favorites: Vec::new(),
      providers: BTreeMap::new(),
      accounts: Vec::new(),
      selected: BTreeMap::new(),
      automations: Vec::new(),
      skipped_updates: BTreeMap::new(),
    }
  }
}

impl AgentPreferences {
  /// The changes made to one agent; the defaults when there are none.
  pub fn provider(&self, agent: &str) -> AgentProvider {
    self.providers.get(agent).cloned().unwrap_or_default()
  }

  /// The added account new conversations of `agent` use, if one is chosen and still there.
  pub fn selected_account(&self, agent: &str) -> Option<&AgentAccount> {
    let id = self.selected.get(agent)?;
    self.account(id).filter(|account| account.agent == agent)
  }

  /// An added account by its id.
  pub fn account(&self, id: &str) -> Option<&AgentAccount> {
    self.accounts.iter().find(|account| account.id == id)
  }

  /// Takes over everything profiles have in common from `other`. The automations stay: they name projects of one profile, and a
  /// copy in every profile would start each of them once per open window.
  pub fn adopt_shared(&mut self, other: &AgentPreferences) {
    let automations = std::mem::take(&mut self.automations);
    *self = other.clone();
    self.automations = automations;
  }

  /// Whether everything profiles have in common is already the same as in `other`.
  pub fn same_shared(&self, other: &AgentPreferences) -> bool {
    let mut adopted = self.clone();
    adopted.adopt_shared(other);
    adopted == *self
  }

  /// Adds the accounts `other` has and these do not, for accounts a profile added while each profile kept its own. Only those
  /// `signed_in_here` accepts are taken: a removed account can still be listed in a profile's file, but its folder is gone.
  /// The account in use is not taken over, so that nobody's conversations move to another account by themselves.
  pub fn gather_accounts(&mut self, other: &AgentPreferences, signed_in_here: impl Fn(&AgentAccount) -> bool) {
    for account in &other.accounts {
      if self.account(&account.id).is_none() && signed_in_here(account) {
        self.accounts.push(account.clone());
      }
    }
  }
}

/// What was changed on one agent. An empty text keeps what the agent is offered with.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentProvider {
  pub disabled: bool,
  /// The name shown in place of the built-in one.
  pub label: String,
  /// The program's name or path.
  pub command: String,
  /// The names of the model and effort new conversations ask for.
  pub model: String,
  pub effort: String,
  /// The option the first message is given with.
  pub prompt_flag: String,
  /// The option that goes on with an earlier session.
  pub resume_flag: String,
}

/// A second sign-in of an agent: the agent keeps it in a folder of its own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentAccount {
  pub id: String,
  pub agent: String,
  pub name: String,
}

impl AgentAccount {
  /// The folder the agent keeps this sign-in in.
  pub fn folder(&self) -> PathBuf {
    crate::data_dir().join("agent-accounts").join(&self.id)
  }
}

/// How often an automation runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Every {
  Hour,
  #[default]
  Day,
  Week,
}

impl Every {
  /// Every choice, in the order it is offered.
  pub const ALL: [Self; 3] = [Self::Hour, Self::Day, Self::Week];

  /// The words shown for the choice.
  pub fn label(self) -> &'static str {
    match self {
      Self::Hour => "Every hour",
      Self::Day => "Every day",
      Self::Week => "Every week",
    }
  }

  /// The time between two runs, in seconds.
  pub fn seconds(self) -> u64 {
    match self {
      Self::Hour => 60 * 60,
      Self::Day => 24 * 60 * 60,
      Self::Week => 7 * 24 * 60 * 60,
    }
  }
}

/// A prompt an agent is given again and again, or once, while the app is open.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Automation {
  pub id: String,
  pub name: String,
  pub project: PathBuf,
  pub agent: String,
  pub prompt: String,
  pub every: Every,
  pub enabled: bool,
  /// The start of the period now running, in seconds since the epoch: the next run is one period later. It keeps the time of day.
  pub last_run: u64,
  /// It runs a single time instead of every period.
  pub once: bool,
  /// A run that happens once has happened.
  pub completed: bool,
  /// The names of the model and effort its runs ask for; empty means what new conversations ask for.
  pub model: String,
  pub effort: String,
  /// Later runs go on in the conversation of the earlier ones.
  pub same_conversation: bool,
  /// The id of the conversation of the last run.
  pub conversation: String,
}

impl Automation {
  /// Whether it should start at `now`. A time missed while the app was closed counts once.
  pub fn due(&self, now: u64) -> bool {
    self.enabled && !self.completed && now >= self.next_run()
  }

  /// When it starts next, in seconds since the epoch.
  pub fn next_run(&self) -> u64 {
    self.last_run.saturating_add(self.every.seconds())
  }

  /// Notes that the run due at `now` is being started. Whole periods are skipped, so that the time of day stays where it was set.
  pub fn advance(&mut self, now: u64) {
    if self.once {
      (self.enabled, self.completed, self.last_run) = (false, true, now);
    } else {
      self.skip_missed(now);
    }
  }

  /// Moves the schedule past the times that have gone by without starting a run, keeping the time of day.
  pub fn skip_missed(&mut self, now: u64) {
    let period = self.every.seconds();
    self.last_run += now.saturating_sub(self.last_run) / period * period;
  }

  /// The first start of a run at `hour`:`minute` of the zone's clock after `now`, on `weekday` when one is given (Monday is 0).
  pub fn first_run(now: u64, hour: i8, minute: i8, weekday: Option<i8>, zone: &jiff::tz::TimeZone) -> Option<u64> {
    let now = jiff::Timestamp::from_second(i64::try_from(now).ok()?).ok()?;
    let mut date = now.to_zoned_datetime(zone.clone()).date();
    // Today, or one of the seven days that follow.
    for _ in 0..8 {
      let at = date.at(hour, minute, 0, 0).to_zoned_datetime(zone.clone()).ok()?;
      let on_day = weekday.is_none_or(|day| at.weekday().to_monday_zero_offset() == day);
      if on_day && at.timestamp() > now {
        return u64::try_from(at.timestamp().as_second()).ok();
      }
      date = date.tomorrow().ok()?;
    }
    None
  }
}
