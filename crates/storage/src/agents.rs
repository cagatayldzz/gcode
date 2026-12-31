//! What the user chose for the coding agents: how a new conversation starts, changes to each agent, extra sign-ins and the
//! prompts that run on a schedule. Everything but the schedule is the same in every profile; the default profile's preferences
//! keep it for profiles that open later.

use jiff::{tz::TimeZone, Timestamp, ToSpan as _, ZonedDateTime};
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
  /// The automations the user deleted. A copy of the app that still holds one would write it back without this record.
  pub deleted_automations: Vec<DeletedAutomation>,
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
      deleted_automations: Vec::new(),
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

  /// The account a run of `automation` uses, with `None` for the agent's own sign-in. It is an error when the account chosen
  /// for it is gone, so that a run never spends another account's limits unasked.
  pub fn automation_account(&self, automation: &Automation) -> Result<Option<&AgentAccount>, MissingAccount> {
    match automation.account.as_str() {
      "" => Ok(self.selected_account(&automation.agent)),
      OWN_SIGN_IN => Ok(None),
      id => self.account(id).filter(|account| account.agent == automation.agent).map(Some).ok_or(MissingAccount),
    }
  }

  /// An added account by its id.
  pub fn account(&self, id: &str) -> Option<&AgentAccount> {
    self.accounts.iter().find(|account| account.id == id)
  }

  /// Takes over everything profiles have in common from `other`. The automations stay: they name projects of one profile, and a
  /// copy in every profile would start each of them once per open window.
  pub fn adopt_shared(&mut self, other: &AgentPreferences) {
    // The record of what was deleted belongs to the same profile as the automations.
    let automations = std::mem::take(&mut self.automations);
    let deleted = std::mem::take(&mut self.deleted_automations);
    *self = other.clone();
    self.automations = automations;
    self.deleted_automations = deleted;
  }

  /// Removes the automation `id` and notes that it was deleted at `now`, in seconds since the epoch.
  pub fn delete_automation(&mut self, id: &str, now: u64) {
    let Some(at) = self.automations.iter().position(|automation| automation.id == id) else { return };
    let automation = self.automations.remove(at);
    self.merge_deleted(&[DeletedAutomation { id: automation.id, name: automation.name, deleted: now }]);
  }

  /// Adds the deletions another copy of the app noted and drops every automation that any of them names. The history is never
  /// trimmed: an entry that was forgotten could let its automation come back.
  pub fn merge_deleted(&mut self, deleted: &[DeletedAutomation]) {
    for entry in deleted {
      if !self.deleted_automations.iter().any(|known| known.id == entry.id) {
        self.deleted_automations.push(entry.clone());
      }
    }
    let deleted = &self.deleted_automations;
    self.automations.retain(|automation| !deleted.iter().any(|entry| entry.id == automation.id));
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

/// What is kept of an automation the user deleted.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeletedAutomation {
  /// The id the automation had.
  pub id: String,
  /// The name it had when it was deleted.
  pub name: String,
  /// When it was deleted, in seconds since the epoch.
  pub deleted: u64,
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
  Minute,
  FiveMinutes,
  TenMinutes,
  FifteenMinutes,
  ThirtyMinutes,
  Hour,
  #[default]
  Day,
  Week,
}

impl Every {
  /// Every choice, in the order it is offered.
  pub const ALL: [Self; 8] =
    [Self::Minute, Self::FiveMinutes, Self::TenMinutes, Self::FifteenMinutes, Self::ThirtyMinutes, Self::Hour, Self::Day, Self::Week];

  /// The words shown for the choice.
  pub fn label(self) -> &'static str {
    match self {
      Self::Minute => "Every minute",
      Self::FiveMinutes => "Every 5 minutes",
      Self::TenMinutes => "Every 10 minutes",
      Self::FifteenMinutes => "Every 15 minutes",
      Self::ThirtyMinutes => "Every 30 minutes",
      Self::Hour => "Every hour",
      Self::Day => "Every day",
      Self::Week => "Every week",
    }
  }

  /// The time between two runs, in seconds.
  pub fn seconds(self) -> u64 {
    match self {
      Self::Minute => 60,
      Self::FiveMinutes => 5 * 60,
      Self::TenMinutes => 10 * 60,
      Self::FifteenMinutes => 15 * 60,
      Self::ThirtyMinutes => 30 * 60,
      Self::Hour => 60 * 60,
      Self::Day => 24 * 60 * 60,
      Self::Week => 7 * 24 * 60 * 60,
    }
  }

  /// Whether it repeats within a day: such a schedule counts real time from when it was set and has no time of day.
  pub fn within_day(self) -> bool {
    self.seconds() < Self::Day.seconds()
  }
}

/// How many runs of an automation are remembered.
const KEPT_RUNS: usize = 10;

/// How often one due run is tried before it is given up.
const ATTEMPTS: u32 = 3;

/// How long after a failure the next try waits, for each try made so far.
const RETRY_DELAY: u64 = 5 * 60;

/// A run that has said nothing for this long no longer holds back the next one: whoever was to report its end is gone.
const RUN_LIMIT: u64 = 6 * 60 * 60;

/// How a run of an automation ended, if it did.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunOutcome {
  #[default]
  Running,
  Succeeded,
  /// With what was said about it.
  Failed(String),
}

/// One run of an automation.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutomationRun {
  /// When it started, in seconds since the epoch.
  pub started: u64,
  pub outcome: RunOutcome,
  /// The id of the conversation it runs in; empty when it could not start.
  pub conversation: String,
  /// Which try for its due time it is, counted from 1.
  pub attempt: u32,
  /// When it ended, in seconds since the epoch; zero while it runs, or when nobody saw it end.
  pub ended: u64,
}

/// When an automation runs, as it is written in a form on the desktop or the phone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Schedule {
  /// A single run; `every` is not looked at then.
  pub once: bool,
  pub every: Every,
  /// The time of day on the zone's clock; a schedule that repeats within a day counts from now instead.
  pub hour: i8,
  pub minute: i8,
  /// The day of a weekly schedule, Monday being 0.
  pub weekday: i8,
  /// An IANA time zone name; empty follows the computer's clock.
  pub zone: String,
}

/// The account chosen for an automation is no longer there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MissingAccount;

/// Why a written schedule cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScheduleError {
  /// The computer does not know the time zone.
  Zone,
  /// The time of day or the weekday is out of range, or no first run follows from them.
  Time,
}

/// The zone of a name, the computer's own for an empty one.
fn named_zone(name: &str) -> Option<TimeZone> {
  if name.is_empty() {
    Some(TimeZone::system())
  } else {
    TimeZone::get(name).ok()
  }
}

/// A moment on the clock of a zone.
fn zoned(seconds: u64, zone: &TimeZone) -> Option<ZonedDateTime> {
  Some(Timestamp::from_second(i64::try_from(seconds).ok()?).ok()?.to_zoned_datetime(zone.clone()))
}

/// What an automation keeps as its account when it runs on the agent's own sign-in, which has no id.
pub const OWN_SIGN_IN: &str = "builtin";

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
  /// The account its runs use: the id of an added one, [`OWN_SIGN_IN`] for the agent's own, or empty for the one new
  /// conversations use.
  pub account: String,
  /// Later runs go on in the conversation of the earlier ones.
  pub same_conversation: bool,
  /// The id of the conversation of the last run.
  pub conversation: String,
  /// The latest runs, the newest last.
  pub runs: Vec<AutomationRun>,
  /// When a failed run is tried again, in seconds since the epoch; zero when none is waiting.
  pub retry_at: u64,
  /// The IANA time zone its time of day is meant in; empty follows the computer's clock.
  pub zone: String,
  /// The written time of a daily or weekly run, in minutes of the day. It brings the time back after a day that skips it when
  /// clocks are put forward. Automations saved without it keep the time of their last period.
  pub at: Option<u16>,
}

impl Automation {
  /// Whether it should start at `now`. A time missed while the app was closed counts once.
  pub fn due(&self, now: u64) -> bool {
    !self.running(now) && (self.scheduled(now) || self.retry_due(now))
  }

  /// Whether the schedule itself asks for a run at `now`.
  fn scheduled(&self, now: u64) -> bool {
    self.enabled && !self.completed && now >= self.next_run()
  }

  /// Whether a failed run waits to be tried again at `now`. A single run is switched off once started, but its retries still happen;
  /// pausing a repeating one calls them off.
  fn retry_due(&self, now: u64) -> bool {
    self.retry_at != 0 && now >= self.retry_at && (self.enabled || self.completed)
  }

  /// Whether the latest run has not ended yet.
  pub fn running(&self, now: u64) -> bool {
    self.runs.last().is_some_and(|run| run.outcome == RunOutcome::Running && now.saturating_sub(run.started) < RUN_LIMIT)
  }

  /// Takes the run that is due at `now`, so that nothing else starts it: the schedule moves on and the retry is used up.
  pub fn claim(&mut self, now: u64) -> bool {
    // A repeating one whose run is still going lets this time pass, so that the next run starts at a scheduled time and not the
    // moment the long one ends. A single run has no later time, so it waits.
    if !self.once && self.running(now) && self.scheduled(now) {
      self.advance(now);
      return false;
    }
    if !self.due(now) {
      return false;
    }
    if self.scheduled(now) {
      // A new due time starts its tries over.
      self.retry_at = 0;
      self.advance(now);
    }
    true
  }

  /// Notes that a run started in `conversation`.
  pub fn begin_run(&mut self, now: u64, conversation: impl Into<String>) {
    let waiting = self.runs.last().filter(|run| self.retry_at != 0 && matches!(run.outcome, RunOutcome::Failed(_)));
    let attempt = waiting.map_or(1, |run| run.attempt + 1);
    self.retry_at = 0;
    self.push_run(AutomationRun { started: now, outcome: RunOutcome::Running, conversation: conversation.into(), attempt, ended: 0 });
  }

  /// Notes a run that could not start at all. It is not tried again: what stops it does not pass by itself.
  pub fn refused_run(&mut self, now: u64, reason: impl Into<String>) {
    self.retry_at = 0;
    let outcome = RunOutcome::Failed(reason.into());
    self.push_run(AutomationRun { started: now, outcome, conversation: String::new(), attempt: 1, ended: now });
  }

  /// Notes how the run in `conversation` ended, and plans the next try of a failed one. Returns whether such a run was going.
  pub fn finish_run(&mut self, now: u64, conversation: &str, failure: Option<String>) -> bool {
    let Some(run) = self.runs.iter_mut().rev().find(|run| run.outcome == RunOutcome::Running && run.conversation == conversation) else {
      return false;
    };
    let attempt = run.attempt;
    run.ended = now;
    match failure {
      None => run.outcome = RunOutcome::Succeeded,
      Some(reason) => {
        run.outcome = RunOutcome::Failed(reason);
        if attempt < ATTEMPTS {
          self.retry_at = now + RETRY_DELAY * u64::from(attempt);
        }
      }
    }
    true
  }

  /// Ends the runs that were going before `since`, when the app started: nothing is left to report on them.
  pub fn interrupt_runs(&mut self, since: u64) -> bool {
    self.interrupt_runs_except(since, |_| false)
  }

  /// Like `interrupt_runs`, but leaves alone the runs whose conversation is `alive`: a copy of the app that takes over the
  /// schedule later must not end the runs it started itself before that.
  pub fn interrupt_runs_except(&mut self, since: u64, alive: impl Fn(&str) -> bool) -> bool {
    let mut any = false;
    let ended = self.runs.iter_mut().filter(|run| run.outcome == RunOutcome::Running && run.started < since);
    for run in ended.filter(|run| !alive(&run.conversation)) {
      // Nobody saw it end, so no end is noted.
      run.outcome = RunOutcome::Failed("The app closed during the run.".into());
      any = true;
    }
    any
  }

  /// Adds a run, forgetting the oldest beyond what is kept.
  fn push_run(&mut self, run: AutomationRun) {
    self.runs.push(run);
    let beyond = self.runs.len().saturating_sub(KEPT_RUNS);
    self.runs.drain(..beyond);
  }

  /// The zone its time of day is meant in. A name this computer does not know falls back to its own clock.
  pub fn time_zone(&self) -> TimeZone {
    named_zone(&self.zone).unwrap_or_else(TimeZone::system)
  }

  /// When it starts next, in seconds since the epoch.
  pub fn next_run(&self) -> u64 {
    // Days are counted on the calendar, so that 09:00 stays 09:00 when the clocks change. Shorter periods are real time.
    let calendar = (!self.every.within_day()).then(|| self.periods_from(self.last_run, 1)).flatten();
    calendar.unwrap_or_else(|| self.last_run.saturating_add(self.every.seconds()))
  }

  /// The hour, minute and weekday (Monday is 0) of the next run on the clock of its zone.
  pub fn wall(&self) -> Option<(i8, i8, i8)> {
    let next = zoned(self.next_run(), &self.time_zone())?;
    Some((next.hour(), next.minute(), next.weekday().to_monday_zero_offset()))
  }

  /// The run `periods` days or weeks away from the day of `from`, at the written time on the clock of the zone.
  fn periods_from(&self, from: u64, periods: i64) -> Option<u64> {
    let zone = self.time_zone();
    let start = zoned(from, &zone)?;
    let days = periods.checked_mul(i64::try_from(self.every.seconds() / Every::Day.seconds()).ok()?)?;
    let date = start.date().checked_add(days.days()).ok()?;
    let time = match self.at {
      Some(at) => jiff::civil::Time::new(i8::try_from(at / 60).ok()?, i8::try_from(at % 60).ok()?, 0, 0).ok()?,
      None => start.time(),
    };
    u64::try_from(date.to_datetime(time).to_zoned_datetime(zone).ok()?.timestamp().as_second()).ok()
  }

  /// Sets when it runs. A schedule that did not change leaves the next run where it was, so that an edit of the words does not
  /// move it; a changed one, or a finished single run, starts over from `now` and is switched back on if it was finished.
  pub fn set_schedule(&mut self, now: u64, schedule: &Schedule) -> Result<(), ScheduleError> {
    let zone = named_zone(&schedule.zone).ok_or(ScheduleError::Zone)?;
    let every = if schedule.once { Every::Day } else { schedule.every };
    let within_day = every.within_day();
    let weekly = every == Every::Week;
    if (!within_day && !((0..24).contains(&schedule.hour) && (0..60).contains(&schedule.minute))) || (weekly && !(0..7).contains(&schedule.weekday)) {
      return Err(ScheduleError::Time);
    }
    let same_time =
      |(hour, minute, day): (i8, i8, i8)| (within_day || (hour, minute) == (schedule.hour, schedule.minute)) && (!weekly || day == schedule.weekday);
    let unchanged = self.last_run != 0
      && !self.completed
      && self.once == schedule.once
      && self.every == every
      && self.time_zone() == zone
      && self.wall().is_some_and(same_time);
    self.zone.clone_from(&schedule.zone);
    if unchanged {
      return Ok(());
    }
    (self.once, self.every) = (schedule.once, every);
    if within_day {
      (self.at, self.last_run) = (None, now);
    } else {
      self.at = u16::try_from(i16::from(schedule.hour) * 60 + i16::from(schedule.minute)).ok();
      let weekday = weekly.then_some(schedule.weekday);
      let first = Self::first_run(now, schedule.hour, schedule.minute, weekday, &zone).ok_or(ScheduleError::Time)?;
      self.last_run = self.periods_from(first, -1).ok_or(ScheduleError::Time)?;
    }
    if self.completed {
      (self.completed, self.enabled) = (false, true);
    }
    Ok(())
  }

  /// Pauses it or lets it run again. A finished single run stays as it is until it is given a new time.
  pub fn switch(&mut self, enabled: bool, now: u64) {
    if self.completed {
      return;
    }
    self.enabled = enabled;
    // Switching on does not make up for the time it was paused.
    if enabled {
      self.skip_missed(now);
    }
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
    if self.every.within_day() {
      let period = self.every.seconds();
      self.last_run += now.saturating_sub(self.last_run) / period * period;
      return;
    }
    if self.next_run() > now {
      return;
    }
    let zone = self.time_zone();
    let (Some(last), Some(today)) = (zoned(self.last_run, &zone), zoned(now, &zone)) else { return };
    let Ok(days) = last.date().until((jiff::Unit::Day, today.date())) else { return };
    let mut periods = i64::from(days.get_days()) / i64::try_from(self.every.seconds() / Every::Day.seconds()).unwrap_or(1);
    // The run of the last of these days may still be ahead today.
    while periods > 0 {
      match self.periods_from(self.last_run, periods) {
        Some(at) if at <= now => {
          self.last_run = at;
          return;
        }
        _ => periods -= 1,
      }
    }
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
