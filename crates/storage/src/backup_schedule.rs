//! The rules of automatic backups, kept free of the clock and the screen so a test can drive them: when a backup is due, which old ones
//! are removed, when the person is reminded, and how an archive reaches a destination folder without a sync client ever seeing half of it.

use crate::{backup::Archive, BackupSettings, BackupState};
use std::{
  fs, io,
  path::{Path, PathBuf},
  time::UNIX_EPOCH,
};

/// Seconds in a day.
const DAY: u64 = 86_400;

/// How long after a change a backup waits, so a burst of edits makes one backup.
pub const CHANGE_DEBOUNCE: u64 = 300;

/// How long after a failed attempt the next one waits, so an unmounted disk is not tried again every minute.
pub const RETRY_AFTER_FAILURE: u64 = 3_600;

/// What made the app consider a backup.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Trigger {
  /// The app is quitting.
  Quit,
  /// The timer of the schedule.
  Timer,
  /// Settings, projects or secrets changed.
  Change,
}

/// The name of an automatic backup made at `now`: readable time, then the seconds that retention reads back.
pub fn auto_name(slug: &str, now: u64) -> String {
  format!("{slug}-auto-{}-{now}.json", crate::file_stamp(now))
}

/// The time an automatic backup was made, read from its file name; `None` for a file the app did not name.
pub fn parse_auto_name(slug: &str, name: &str) -> Option<u64> {
  let rest = name.strip_prefix(&format!("{slug}-auto-"))?.strip_suffix(".json")?;
  let (stamp, seconds) = rest.rsplit_once('-')?;
  let seconds: u64 = seconds.parse().ok()?;
  // The readable part must agree with the seconds, so a renamed or copied file is not taken for one of ours.
  (stamp == crate::file_stamp(seconds)).then_some(seconds)
}

/// Whether a backup of `reason` is due at `now`. The clock is a parameter, so a test can set it.
pub fn due(settings: &BackupSettings, state: &BackupState, now: u64, reason: Trigger, changed: bool) -> bool {
  if settings.destination.is_none() {
    return false;
  }
  // After a failure the next try waits, whatever asked for it.
  if state.last_error.is_some() && state.last_attempt.is_some_and(|attempt| now < attempt.saturating_add(RETRY_AFTER_FAILURE)) {
    return false;
  }
  let since = state.last_backup.map_or(u64::MAX, |last| now.saturating_sub(last));
  match reason {
    Trigger::Quit => settings.on_quit && changed,
    Trigger::Timer => settings.interval.is_some_and(|interval| since >= interval.seconds()),
    Trigger::Change => settings.after_changes && changed && since >= CHANGE_DEBOUNCE,
  }
}

/// The automatic backups to remove from `times` (the seconds each was made), as indexes. Kept: the newest `keep_newest`; the newest of each
/// of the latest `keep_weekly` weeks that have one; the newest of each of the latest `keep_monthly` 30-day months that have one.
pub fn prune_plan(times: &[u64], settings: &BackupSettings) -> Vec<usize> {
  let mut order: Vec<usize> = (0..times.len()).collect();
  order.sort_by_key(|&index| std::cmp::Reverse(times[index]));
  let mut keep = vec![false; times.len()];
  for &index in order.iter().take(settings.keep_newest.max(1)) {
    keep[index] = true;
  }
  // The newest backup of each period, for the most recent periods that have any.
  let mut keep_periods = |length: u64, count: usize| {
    let mut seen: Vec<u64> = Vec::new();
    for &index in &order {
      let period = times[index] / length;
      if !seen.contains(&period) && seen.len() < count {
        seen.push(period);
        keep[index] = true;
      }
    }
  };
  keep_periods(7 * DAY, settings.keep_weekly);
  keep_periods(30 * DAY, settings.keep_monthly);
  (0..times.len()).filter(|&index| !keep[index]).collect()
}

/// The automatic backups in `dir`, newest first, as `(path, seconds, bytes)`. Files the app did not name are not listed.
pub fn list_automatic(dir: &Path, slug: &str) -> Vec<(PathBuf, u64, u64)> {
  let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
  let mut found: Vec<(PathBuf, u64, u64)> = entries
    .flatten()
    .filter_map(|entry| {
      let seconds = parse_auto_name(slug, &entry.file_name().to_string_lossy())?;
      let metadata = entry.metadata().ok().filter(|metadata| metadata.is_file())?;
      Some((entry.path(), seconds, metadata.len()))
    })
    .collect();
  found.sort_by_key(|(_, seconds, _)| std::cmp::Reverse(*seconds));
  found
}

/// Removes the automatic backups in `dir` that the retention rules do not keep; returns the files removed. Nothing else is touched.
pub fn prune_automatic(dir: &Path, slug: &str, settings: &BackupSettings) -> io::Result<Vec<PathBuf>> {
  // A temporary file left by a write that was cut short (the app quit mid-backup) is removed once it is an hour old.
  for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
    let name = entry.file_name().to_string_lossy().into_owned();
    let stale = entry
      .metadata()
      .ok()
      .and_then(|metadata| metadata.modified().ok())
      .and_then(|time| time.elapsed().ok())
      .is_some_and(|age| age.as_secs() >= 3_600);
    if name.starts_with(&format!(".{slug}-auto-")) && name.ends_with(".partial") && stale {
      let _ = fs::remove_file(entry.path());
    }
  }
  let found = list_automatic(dir, slug);
  let times: Vec<u64> = found.iter().map(|(_, seconds, _)| *seconds).collect();
  let mut removed = Vec::new();
  for index in prune_plan(&times, settings) {
    fs::remove_file(&found[index].0)?;
    removed.push(found[index].0.clone());
  }
  Ok(removed)
}

/// Checks that a destination folder can take a backup: it exists (a disk that is not mounted is never created in its place), is a folder
/// and accepts a new file. The error says what to do.
pub fn check_destination(dir: &Path) -> Result<(), String> {
  match fs::metadata(dir) {
    Ok(metadata) if metadata.is_dir() => {}
    Ok(_) => return Err(format!("{} is not a folder.", dir.display())),
    Err(error) if error.kind() == io::ErrorKind::NotFound => {
      return Err(format!("{} is not available. Connect the disk or the network folder, or choose another destination.", dir.display()))
    }
    Err(error) => return Err(format!("{} cannot be used: {error}", dir.display())),
  }
  // A file that is made and removed shows whether the folder is writable and has room for it.
  let probe = dir.join(format!(".backup-check-{}", std::process::id()));
  match fs::write(&probe, b"ok") {
    Ok(()) => {
      let _ = fs::remove_file(&probe);
      Ok(())
    }
    Err(error) => Err(format!("{} cannot be written to: {error}", dir.display())),
  }
}

/// Checks that `dir` has room for a file of `needed` bytes (with a margin for the temporary copy a rename needs on some file systems). The error says
/// how much is needed and how much is free, so a full disk is reported before the write starts instead of as a half written file.
pub fn ensure_space(dir: &Path, needed: u64) -> Result<(), String> {
  let unreadable = |error: io::Error| format!("Could not read the free space of {}: {error}", dir.display());
  // Windows reports the free space of the volume even for a folder that does not exist, so the folder is looked up first.
  fs::metadata(dir).map_err(unreadable)?;
  let free = fs4::available_space(dir).map_err(unreadable)?;
  let wanted = needed.saturating_add(needed / 10).saturating_add(1024 * 1024);
  if free < wanted {
    return Err(format!(
      "{} has {} free and the backup needs about {}. Free some space or choose another destination.",
      dir.display(),
      human(free),
      human(wanted)
    ));
  }
  Ok(())
}

/// A size in bytes as a short text for a message.
fn human(bytes: u64) -> String {
  const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
  let (mut value, mut unit) = (bytes as f64, 0);
  while value >= 1024.0 && unit < UNITS.len() - 1 {
    value /= 1024.0;
    unit += 1;
  }
  format!("{value:.1} {}", UNITS[unit])
}

/// Writes `archive` into `dir` as `name`: first to a hidden temporary file, then by renaming it, so a sync client never sees half an
/// archive. `between` runs after the temporary file is complete and before the rename (a test removes the folder there). A failure
/// removes the temporary file.
pub fn write_atomically(dir: &Path, name: &str, archive: &Archive, between: &dyn Fn()) -> io::Result<()> {
  let temporary = dir.join(format!(".{name}.partial"));
  let result = archive.write(&temporary).and_then(|()| {
    between();
    fs::rename(&temporary, dir.join(name))
  });
  if result.is_err() {
    let _ = fs::remove_file(&temporary);
  }
  result
}

/// Whether anything a backup carries changed after `since` (seconds since the epoch): a document of the data folder or of a profile's folder,
/// or the list of secrets. Folders of caches and logs are not looked at.
pub fn data_changed_since(data_dir: &Path, since: u64) -> bool {
  let newer = |path: &Path| {
    fs::metadata(path)
      .ok()
      .and_then(|metadata| metadata.modified().ok())
      .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
      .is_some_and(|age| age.as_secs() > since)
  };
  let documents = |dir: &Path| {
    fs::read_dir(dir).into_iter().flatten().flatten().any(|entry| {
      let name = entry.file_name().to_string_lossy().into_owned();
      name.ends_with(".json")
        && name != "backup_state.json"
        && name != "backup_settings.json"
        && entry.file_type().is_ok_and(|kind| kind.is_file())
        && newer(&entry.path())
    })
  };
  if documents(data_dir) {
    return true;
  }
  fs::read_dir(data_dir.join("profiles")).into_iter().flatten().flatten().any(|entry| documents(&entry.path()))
}

/// What the status bar and the reminder say about the state of backups.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Health {
  /// A backup is recent, or there is nothing to lose yet.
  Fine,
  /// There are secrets and no backup has ever been made.
  Missing,
  /// The last backup is older than the limit of the settings, in days.
  Stale(u64),
  /// The last attempt failed, with the reason.
  Failed(String),
}

/// Judges the backups of this machine at `now`. `has_secrets` says whether the person stores any secret.
pub fn health(settings: &BackupSettings, state: &BackupState, now: u64, has_secrets: bool) -> Health {
  if let Some(reason) = &state.last_error {
    return Health::Failed(reason.clone());
  }
  match state.last_backup {
    None if has_secrets => Health::Missing,
    None => Health::Fine,
    Some(last) if now.saturating_sub(last) >= settings.stale_days * DAY => Health::Stale(now.saturating_sub(last) / DAY),
    Some(_) => Health::Fine,
  }
}

/// Whether to show the quiet reminder now: only when backups are missing or stale (not when they failed, which the status bar shows),
/// the person has not turned reminders off, and none was shown during the last period.
pub fn reminder_due(settings: &BackupSettings, state: &BackupState, now: u64, has_secrets: bool) -> bool {
  if !settings.remind {
    return false;
  }
  if settings.last_reminder.is_some_and(|shown| now.saturating_sub(shown) < settings.stale_days * DAY) {
    return false;
  }
  matches!(health(settings, state, now, has_secrets), Health::Missing | Health::Stale(_))
}
