//! The app-wide owner of automatic backups. One entity (not one per window) keeps the timer, runs a backup on a background thread, and tells
//! the windows what happened, so two windows never make two backups and Settings, the status bar and the reminder all read one state.

use crate::strings::{tr, trf};
use gpui_kit::*;
use std::{sync::Arc, time::Duration};
use ws_hosting::{
  backup::{scheduled, Environment, Scheduled},
  r2::Transfer,
  secrets_backup::{points_store, schedule_password, schedule_store, secrets_store},
};
use ws_storage::{data_changed_since, data_dir, due, health, reminder_due, BackupSettings, BackupState, Health, Trigger};

/// How often the service looks at the clock and the data.
const TICK: Duration = Duration::from_secs(60);

/// The longest the app waits for a backup when it quits.
const QUIT_WAIT: Duration = Duration::from_secs(5);

/// How long after start the first look happens, so opening the app is not slowed by it.
const FIRST_LOOK: Duration = Duration::from_secs(20);

/// How often the progress bar of an upload is redrawn; the bar glides between two of these.
const PROGRESS_TICK: Duration = Duration::from_millis(100);

/// How long a finished upload stays on the page, so its full bar is seen even when the file went up at once.
const DONE_SHOWN: Duration = Duration::from_millis(1500);

/// The upload the person asked for, as the Backup page shows it.
#[derive(Clone, Copy)]
pub(crate) struct UploadProgress {
  pub(crate) sent: u64,
  /// Zero while the backup is still being read.
  pub(crate) total: u64,
  /// R2 has confirmed the copy.
  pub(crate) done: bool,
}

/// What the service tells the windows.
#[derive(Clone, Debug)]
pub(crate) enum BackupEvent {
  /// A backup finished: the file written, or why nothing was written.
  Finished(Result<String, String>),
  /// The state changed (a backup ran, or the health was looked at again).
  Changed,
  /// Time to remind the person that backups are missing or stale, with the sentence to show.
  Remind(String),
  /// A copy to Cloudflare R2 that the person is waiting for ended.
  Uploaded(Result<(), String>),
}

/// The service: the timer, the running flag and the last judgement of the health of the backups.
pub(crate) struct BackupService {
  /// Whether a backup is being made right now.
  running: bool,
  /// What the last look at the backups found.
  health: Health,
  /// The upload being shown and whether it has ended well.
  upload: Option<(Arc<Transfer>, bool)>,
  /// Redraws the progress of the upload, then takes it off the page. Kept apart from `work`, which a look may replace.
  upload_shown: Task<()>,
  /// The loop that wakes the service; owned here so it stops with the service.
  _timer: Task<()>,
  /// The backup in progress.
  work: Task<()>,
  /// Runs the backup that is due when the app quits.
  _on_quit: Subscription,
}

impl EventEmitter<BackupEvent> for BackupService {}

/// The entity of the service, kept as an app-wide global.
struct ServiceGlobal(Entity<BackupService>);

impl Global for ServiceGlobal {}

/// The real machine: the data folder, the home folder, the system's credential stores and the time.
fn environment<R>(stores: impl FnOnce(&Environment) -> R) -> R {
  let (store, points) = (secrets_store(), points_store());
  let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(std::path::PathBuf::from).unwrap_or_default();
  let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs());
  stores(&Environment { data_dir: data_dir(), home, store: &store, points: &points, now })
}

/// Whether the system is saving power: Low Power Mode on macOS, the power-saver profile of power-profiles-daemon on Linux, the Power saver plan on
/// Windows. A program that is missing or an answer that is not understood counts as not saving.
fn saving_power() -> bool {
  /// The output of a program, or nothing when it cannot run.
  fn output(program: &str, args: &[&str]) -> String {
    let invocation = ws_process::Invocation::new(program).args(args.iter().copied()).timeout(std::time::Duration::from_secs(3));
    ws_process::run(&invocation, None).map(|output| output.stdout).unwrap_or_default()
  }
  #[cfg(target_os = "macos")]
  {
    output("pmset", &["-g"]).lines().any(|line| line.split_whitespace().eq(["lowpowermode", "1"]))
  }
  #[cfg(target_os = "linux")]
  {
    output("powerprofilesctl", &["get"]).trim() == "power-saver"
  }
  #[cfg(target_os = "windows")]
  {
    // The GUID of the built-in Power saver plan.
    output("powercfg", &["/getactivescheme"]).to_lowercase().contains("a1841308-3541-4fab-bc81-f71556f20b4a")
  }
  #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
  {
    let _ = output;
    false
  }
}

/// Makes one backup with the saved settings and the password kept for scheduled backups.
fn make_backup(env: &Environment) -> Scheduled {
  let settings = BackupSettings::load(&env.data_dir);
  let password = if settings.include_secrets { schedule_password(&schedule_store()) } else { None };
  scheduled(env, &settings, password.as_deref())
}

/// Copies the newest backup to Cloudflare R2 when that is set up and due, or when `asked`. Runs on a background thread.
fn copy_to_r2(env: &Environment, asked: bool, transfer: &Transfer) -> Option<Result<(), String>> {
  let newest = BackupState::load(&env.data_dir).last_destination;
  ws_hosting::r2::mirror(&env.data_dir, &schedule_store(), newest.as_deref(), env.now, asked, transfer)
}

/// The outcome of one look: the health and whether a reminder was due (with its text).
struct Look {
  health: Health,
  reminder: Option<String>,
  /// What the copy to R2 did, when one was due.
  upload: Option<Result<(), String>>,
}

/// Looks at the clock and the data for `trigger`, makes the backup that is due and decides on the reminder. Runs on a background thread.
fn look(trigger: Trigger) -> Look {
  environment(|env| {
    let mut settings = BackupSettings::load(&env.data_dir);
    let state = BackupState::load(&env.data_dir);
    let has_secrets = std::fs::metadata(ws_storage::data_file(&env.data_dir, "secrets.json")).is_ok();
    let changed = state.last_backup.is_none_or(|last| data_changed_since(&env.data_dir, last));
    // A scheduled backup waits while the system saves power, if the settings say so; the button and the command do not wait.
    if due(&settings, &state, env.now, trigger, changed) && !(settings.skip_on_battery_saver && saving_power()) {
      make_backup(env);
    }
    // A backup made here or while quitting reaches R2 from this look.
    let upload = copy_to_r2(env, false, &Transfer::default());
    // The state after the backup decides what the status bar and the reminder say.
    let state = BackupState::load(&env.data_dir);
    let health = health(&settings, &state, env.now, has_secrets);
    let reminder = reminder_due(&settings, &state, env.now, has_secrets).then(|| match &health {
      Health::Missing => tr("backupServiceSecretsSettings").to_owned(),
      Health::Stale(days) => trf("commonLastBackupDays", &[&days]),
      _ => String::new(),
    });
    // One reminder per period: the time is written before the reminder is shown.
    if reminder.is_some() {
      settings.last_reminder = Some(env.now);
      if let Err(error) = settings.save(&env.data_dir) {
        ws_activity::error("backup", || format!("Could not note the time of the reminder: {error}"));
      }
    }
    Look { health, reminder, upload }
  })
}

impl BackupService {
  /// Creates the service and starts it for the whole app; later calls find it again.
  pub(crate) fn start(cx: &mut App) {
    if cx.has_global::<ServiceGlobal>() {
      return;
    }
    let service = cx.new(|cx: &mut Context<Self>| {
      let timer = cx.spawn(async move |this: WeakEntity<Self>, cx| {
        cx.background_executor().timer(FIRST_LOOK).await;
        loop {
          let _ = this.update(cx, |this, cx| this.tick(Trigger::Timer, cx));
          cx.background_executor().timer(TICK).await;
        }
      });
      // Quitting makes the backup that is due; a write that is cut short leaves no partial file because it is renamed when complete.
      let on_quit = cx.on_app_quit(|this, cx| {
        let work = if this.running {
          None
        } else {
          Some(cx.background_spawn(async {
            environment(|env| {
              let settings = BackupSettings::load(&env.data_dir);
              let state = BackupState::load(&env.data_dir);
              let changed = state.last_backup.is_none_or(|last| data_changed_since(&env.data_dir, last));
              if due(&settings, &state, env.now, Trigger::Quit, changed) {
                make_backup(env);
              }
            })
          }))
        };
        // The wait is bounded, so a slow destination (a network folder) never holds the app open; the write is renamed only when complete.
        let limit = cx.background_executor().timer(QUIT_WAIT);
        async move {
          if let Some(work) = work {
            futures::future::select(Box::pin(work), Box::pin(limit)).await;
          }
        }
      });
      Self {
        running: false,
        health: Health::Fine,
        upload: None,
        upload_shown: Task::ready(()),
        _timer: timer,
        work: Task::ready(()),
        _on_quit: on_quit,
      }
    });
    cx.set_global(ServiceGlobal(service));
  }

  /// The service of the app, once started.
  pub(crate) fn global(cx: &App) -> Option<Entity<Self>> {
    cx.try_global::<ServiceGlobal>().map(|global| global.0.clone())
  }

  /// What the last look found, for the status bar and Settings.
  pub(crate) fn health(&self) -> &Health {
    &self.health
  }

  /// Whether a backup is being made.
  pub(crate) fn running(&self) -> bool {
    self.running
  }

  /// A look at the clock and the data: makes the backup that is due and judges the health. Does nothing while a backup runs.
  fn tick(&mut self, trigger: Trigger, cx: &mut Context<Self>) {
    if self.running {
      return;
    }
    self.running = true;
    cx.notify();
    let job = cx.background_spawn(async move { look(trigger) });
    self.work = cx.spawn(async move |this, cx| {
      let outcome = job.await;
      let _ = this.update(cx, |this, cx| this.finish(outcome, cx));
    });
  }

  /// Makes a backup now, whatever the schedule says (the button and the command). The result comes back as an event.
  pub(crate) fn back_up_now(&mut self, cx: &mut Context<Self>) {
    if self.running {
      return;
    }
    self.running = true;
    cx.notify();
    let job = cx.background_spawn(async move {
      let result = environment(|env| match make_backup(env) {
        Scheduled::Written(created) => Ok(created.path.to_string_lossy().into_owned()),
        Scheduled::Skipped(reason) => Err(reason),
      });
      (result, look(Trigger::Quit))
    });
    self.work = cx.spawn(async move |this, cx| {
      let (result, outcome) = job.await;
      let _ = this.update(cx, |this, cx| {
        this.running = false;
        this.health = outcome.health;
        cx.emit(BackupEvent::Finished(result));
        if let Some(upload) = outcome.upload {
          cx.emit(BackupEvent::Uploaded(upload));
        }
        cx.emit(BackupEvent::Changed);
        cx.notify();
      });
    });
  }

  /// Where the upload asked for stands, while there is one to show.
  pub(crate) fn upload_progress(&self) -> Option<UploadProgress> {
    self.upload.as_ref().map(|(transfer, done)| {
      let (sent, total) = transfer.snapshot();
      UploadProgress { sent, total, done: *done }
    })
  }

  /// Copies the newest backup to R2 now (the button). The result comes back as an event.
  pub(crate) fn upload_now(&mut self, cx: &mut Context<Self>) {
    if self.running {
      return;
    }
    self.running = true;
    let transfer = Arc::new(Transfer::default());
    self.upload = Some((transfer.clone(), false));
    // The count changes on the sending thread, which cannot notify, so the page is woken on a short timer.
    self.upload_shown = cx.spawn(async move |this, cx| loop {
      cx.background_executor().timer(PROGRESS_TICK).await;
      if this.update(cx, |_, cx| cx.notify()).is_err() {
        break;
      }
    });
    cx.notify();
    let job = cx.background_spawn(async move { environment(|env| copy_to_r2(env, true, &transfer)) });
    self.work = cx.spawn(async move |this, cx| {
      let upload = job.await;
      let _ = this.update(cx, |this, cx| {
        this.running = false;
        this.finish_upload(matches!(upload, Some(Ok(()))), cx);
        if let Some(upload) = upload {
          cx.emit(BackupEvent::Uploaded(upload));
        }
        cx.notify();
      });
    });
  }

  /// Ends the progress of an upload: a success is shown complete for a moment, anything else leaves at once.
  fn finish_upload(&mut self, succeeded: bool, cx: &mut Context<Self>) {
    if let Some((_, done)) = &mut self.upload {
      *done = succeeded;
    }
    if !succeeded {
      self.upload = None;
      self.upload_shown = Task::ready(());
      return;
    }
    // Replacing the task also stops the redrawing.
    self.upload_shown = cx.spawn(async move |this, cx| {
      cx.background_executor().timer(DONE_SHOWN).await;
      let _ = this.update(cx, |this, cx| {
        this.upload = None;
        cx.notify();
      });
    });
  }

  /// Takes the outcome of a look: the health, a backup that was made (a failure is shown once, when it first happens) and the reminder.
  fn finish(&mut self, outcome: Look, cx: &mut Context<Self>) {
    self.running = false;
    let changed = self.health != outcome.health;
    self.health = outcome.health;
    // A scheduled backup that fails is not announced: the status bar shows it, and the next try waits an hour.
    if let Some(text) = outcome.reminder.filter(|text| !text.is_empty()) {
      cx.emit(BackupEvent::Remind(text));
    }
    // Like a failed scheduled backup, a failed copy is not announced: the Backup page says why.
    if changed || outcome.upload.is_some() {
      cx.emit(BackupEvent::Changed);
    }
    cx.notify();
  }
}
