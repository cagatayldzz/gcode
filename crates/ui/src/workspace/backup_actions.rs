//! The backup commands of a window: back up now, verify a backup, open its settings, and what the window says when the backup service reports
//! (a finished backup, a failed one in the status bar, the quiet reminder). The backup itself runs in the app-wide `BackupService`.

use super::*;
use crate::backup_service::{BackupEvent, BackupService};
use ws_hosting::backup::verify;
use ws_storage::Archive;

impl Workspace {
  /// Connects the window to the backup service: its events become notifications here, and a change redraws the status bar.
  pub(super) fn listen_to_backups(window: &mut Window, cx: &mut Context<Self>) -> Option<Subscription> {
    let service = BackupService::global(cx)?;
    Some(cx.subscribe_in(&service, window, |this, _, event: &BackupEvent, window, cx| match event {
      // Only the window the person is looking at speaks, so two windows do not say the same thing twice.
      BackupEvent::Finished(result) if window.is_window_active() => match result {
        Ok(path) => window.push_notification(
          Notification::success(format!("Backup written to {}.", crate::components::display_path(std::path::Path::new(path)))),
          cx,
        ),
        Err(message) => this.backup_failed(message.clone(), window, cx),
      },
      BackupEvent::Remind(text) if window.is_window_active() => this.remind_to_back_up(text.clone(), window, cx),
      BackupEvent::Changed => cx.notify(),
      _ => {}
    }))
  }

  /// Says why a backup failed, with a way to try again.
  fn backup_failed(&mut self, message: String, window: &mut Window, cx: &mut Context<Self>) {
    let note = crate::failure(format!("The backup failed: {message}")).action(|_, _, _| {
      Button::new("backup-retry").label("Try again").on_click(|_, window, cx| window.dispatch_action(Box::new(crate::BackUpNow), cx))
    });
    window.push_notification(note, cx);
  }

  /// A quiet reminder with the button that makes the backup; the service shows it at most once in a period.
  fn remind_to_back_up(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
    let note = Notification::info(format!("{text} Back up your settings and secrets so you do not lose them.")).action(|_, _, _| {
      Button::new("backup-remind-now").label("Back up now").on_click(|_, window, cx| window.dispatch_action(Box::new(crate::BackUpNow), cx))
    });
    window.push_notification(note, cx);
  }

  /// Makes a backup now. Without a destination the person is taken to the settings page where one is chosen.
  pub(super) fn back_up_now(&mut self, _: &crate::BackUpNow, window: &mut Window, cx: &mut Context<Self>) {
    if ws_storage::BackupSettings::load(&ws_storage::data_dir()).destination.is_none() {
      window.push_notification(Notification::info("Choose a destination folder for backups first."), cx);
      self.open_settings_page("Backup", window, cx);
      return;
    }
    let Some(service) = BackupService::global(cx) else { return };
    if service.read(cx).running() {
      window.push_notification(Notification::info("A backup is already running."), cx);
      return;
    }
    window.push_notification(Notification::info("Backing up…"), cx);
    service.update(cx, |service, cx| service.back_up_now(cx));
  }

  /// Opens Settings on the Backup page.
  pub(super) fn show_backup_settings(&mut self, _: &crate::ShowBackupSettings, window: &mut Window, cx: &mut Context<Self>) {
    self.open_settings_page("Backup", window, cx);
  }

  /// Asks for a backup file and checks its manifest and hashes in the background. The secrets are not opened here; Restore asks for the password.
  pub(super) fn verify_backup(&mut self, _: &crate::VerifyBackup, window: &mut Window, cx: &mut Context<Self>) {
    let picked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Verify".into()) });
    cx.spawn_in(window, async move |this, cx| {
      let Ok(Ok(Some(paths))) = picked.await else { return };
      let Some(file) = paths.into_iter().next() else { return };
      let checked = cx
        .background_spawn(async move {
          let has_secrets = Archive::read(&file)?.section(ws_storage::SECRETS_SECTION).is_some();
          verify(&file, None).map(|verified| (verified, has_secrets))
        })
        .await;
      let _ = this.update_in(cx, |_, window, cx| match checked {
        Ok((verified, has_secrets)) if verified.problems.is_empty() => {
          let secrets = if has_secrets { " The sealed secrets were not opened; Restore asks for the password." } else { "" };
          window.push_notification(
            Notification::success(format!("The backup is intact: {} section(s) match their hashes.{secrets}", verified.sections.len())),
            cx,
          );
        }
        Ok((verified, _)) => window.push_notification(crate::failure(format!("The backup is damaged: {}", verified.problems.join(" "))), cx),
        Err(message) => window.push_notification(crate::failure(message), cx),
      });
    })
    .detach();
  }

  /// The status bar button that shows a failed, missing or stale backup; `None` while all is well.
  pub(super) fn backup_status_button(&self, cx: &App) -> Option<(&'static str, String)> {
    let service = BackupService::global(cx)?;
    match service.read(cx).health() {
      ws_storage::Health::Fine => None,
      ws_storage::Health::Failed(reason) => Some(("Backup failed", format!("The last backup failed: {reason} Click to open the backup settings."))),
      ws_storage::Health::Missing => Some(("No backup", "You store secrets and have no backup. Click to set one up.".to_owned())),
      ws_storage::Health::Stale(days) => Some(("Backup is old", format!("The last backup is {days} day(s) old. Click to open the backup settings."))),
    }
  }
}
