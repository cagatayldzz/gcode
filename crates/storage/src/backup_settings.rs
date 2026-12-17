//! What the person chose about automatic backups (`backup_settings.json`): when they run, where they go, how many are kept, what they
//! contain and whether the app reminds them. It describes this machine (a destination folder exists here, not elsewhere), so it is not part
//! of a backup.

use serde_json::{json, Value};
use std::{
  io,
  path::{Path, PathBuf},
};

/// The file in the data folder.
const FILE: &str = "backup_settings.json";

/// How often a scheduled backup runs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Interval {
  Daily,
  Weekly,
}

impl Interval {
  /// The length of the interval in seconds.
  pub fn seconds(self) -> u64 {
    match self {
      Self::Daily => 86_400,
      Self::Weekly => 7 * 86_400,
    }
  }

  /// The name written in the file.
  fn name(self) -> &'static str {
    match self {
      Self::Daily => "daily",
      Self::Weekly => "weekly",
    }
  }
}

/// The choices about automatic backups.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupSettings {
  /// Back up when the app quits (if anything changed since the last backup).
  pub on_quit: bool,
  /// Back up every day or every week; `None` for no timer.
  pub interval: Option<Interval>,
  /// Back up a little after the settings, projects or secrets change.
  pub after_changes: bool,
  /// How many of the newest backups are kept.
  pub keep_newest: usize,
  /// How many more are kept, the newest of each of this many weeks.
  pub keep_weekly: usize,
  /// How many more are kept, the newest of each of this many months.
  pub keep_monthly: usize,
  /// The folder the backups go to; nothing runs on its own without one.
  pub destination: Option<PathBuf>,
  /// Seal the secrets into scheduled backups. Needs a backup password kept in the credential store.
  pub include_secrets: bool,
  /// Include the saved versions of edited files (`local-history`).
  pub include_history: bool,
  /// Include the unsaved editor drafts (`editor-recovery`).
  pub include_recovery: bool,
  /// Include the saved terminal layouts.
  pub include_terminals: bool,
  /// Do not run a scheduled backup while the system is saving power.
  pub skip_on_battery_saver: bool,
  /// Remind the person when there is no backup or it is stale.
  pub remind: bool,
  /// How many days without a backup, while something changed, make it stale.
  pub stale_days: u64,
  /// When the last reminder was shown, in seconds since the epoch.
  pub last_reminder: Option<u64>,
}

impl Default for BackupSettings {
  /// A weekly timer that does nothing until a destination is chosen, keeping the newest 7, one a week for 4 weeks and one a month for 6.
  fn default() -> Self {
    Self {
      on_quit: false,
      interval: Some(Interval::Weekly),
      after_changes: false,
      keep_newest: 7,
      keep_weekly: 4,
      keep_monthly: 6,
      destination: None,
      include_secrets: false,
      include_history: false,
      include_recovery: false,
      include_terminals: false,
      skip_on_battery_saver: true,
      remind: true,
      stale_days: 14,
      last_reminder: None,
    }
  }
}

impl BackupSettings {
  /// Reads the settings; a missing or damaged file gives the defaults, and a value out of range is brought into it.
  pub fn load(data_dir: &Path) -> Self {
    let Some(Value::Object(root)) = crate::read_json(&data_dir.join(FILE)) else { return Self::default() };
    let default = Self::default();
    let flag = |key: &str, fallback: bool| root.get(key).and_then(Value::as_bool).unwrap_or(fallback);
    let count = |key: &str, fallback: usize, max: u64| root.get(key).and_then(Value::as_u64).map_or(fallback, |count| count.min(max) as usize);
    let interval = match root.get("interval") {
      Some(Value::String(name)) => match name.as_str() {
        "daily" => Some(Interval::Daily),
        "weekly" => Some(Interval::Weekly),
        _ => None,
      },
      Some(Value::Null) => None,
      _ => default.interval,
    };
    Self {
      on_quit: flag("on_quit", default.on_quit),
      interval,
      after_changes: flag("after_changes", default.after_changes),
      keep_newest: count("keep_newest", default.keep_newest, 200).max(1),
      keep_weekly: count("keep_weekly", default.keep_weekly, 52),
      keep_monthly: count("keep_monthly", default.keep_monthly, 60),
      destination: root.get("destination").and_then(Value::as_str).filter(|path| !path.is_empty()).map(PathBuf::from),
      include_secrets: flag("include_secrets", default.include_secrets),
      include_history: flag("include_history", default.include_history),
      include_recovery: flag("include_recovery", default.include_recovery),
      include_terminals: flag("include_terminals", default.include_terminals),
      skip_on_battery_saver: flag("skip_on_battery_saver", default.skip_on_battery_saver),
      remind: flag("remind", default.remind),
      stale_days: root.get("stale_days").and_then(Value::as_u64).map_or(default.stale_days, |days| days.clamp(1, 365)),
      last_reminder: root.get("last_reminder").and_then(Value::as_u64),
    }
  }

  /// Writes the settings.
  pub fn save(&self, data_dir: &Path) -> io::Result<()> {
    let value = json!({
      "on_quit": self.on_quit,
      "interval": self.interval.map(Interval::name),
      "after_changes": self.after_changes,
      "keep_newest": self.keep_newest,
      "keep_weekly": self.keep_weekly,
      "keep_monthly": self.keep_monthly,
      "destination": self.destination.as_ref().map(|path| path.to_string_lossy()),
      "include_secrets": self.include_secrets,
      "include_history": self.include_history,
      "include_recovery": self.include_recovery,
      "include_terminals": self.include_terminals,
      "skip_on_battery_saver": self.skip_on_battery_saver,
      "remind": self.remind,
      "stale_days": self.stale_days,
      "last_reminder": self.last_reminder,
    });
    crate::write_json(&data_dir.join(FILE), &value)
  }
}
