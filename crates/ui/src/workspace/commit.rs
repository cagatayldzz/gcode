//! Update notifications and account connections.

use super::*;
use crate::strings::{tr, trf};
use ws_simulations::{update_control, UpdatePhase};

impl Workspace {
  /// Tells the user once that a newer version is available, in the window they are using.
  pub(super) fn announce_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if !window.is_window_active() {
      return;
    }
    let announce = {
      let state = &self.settings.read(cx).updates;
      match &state.update {
        AppUpdate::Available(release) if state.announced.as_deref() != Some(release.tag.as_str()) => {
          Some((release.tag.clone(), release.version.clone()))
        }
        _ => None,
      }
    };
    // After an update that did not start, the installer put the previous version back; say so once.
    let undone = self.settings.update(cx, |model, _| model.updates.undone.take());
    if let Some(version) = undone {
      window.push_notification(
        crate::failure(trf(
          "{} {version} did not start, so the previous version was restored. {version} is skipped; the next release will be offered.",
          &[&ws_product::NAME, &version, &version],
        )),
        cx,
      );
    }
    if let Some((tag, version)) = announce {
      self.settings.update(cx, |model, _| model.updates.announced = Some(tag));
      window.push_notification(
        Notification::info(trf("{} {version} is available. Use the update button in the sidebar to download it.", &[&ws_product::NAME, &version])),
        cx,
      );
    }
  }

  /// Reports failures from the sidebar control once, even when several windows share the update state.
  pub(super) fn report_rail_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let failure = {
      let state = &self.settings.read(cx).updates;
      if !state.report_rail_result {
        return;
      }
      match &state.update {
        AppUpdate::Ready(_) => None,
        AppUpdate::Failed(message) => Some(message.clone()),
        _ => return,
      }
    };
    self.settings.update(cx, |model, _| model.updates.report_rail_result = false);
    if let Some(message) = failure {
      window.push_notification(crate::failure(trf("The update failed: {message}. Try again in Settings → About.", &[&message])), cx);
    }
  }

  /// Opens the activity log panel at the bottom of the window, or closes it.
  fn toggle_activity_log(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.activity_log.take().is_none() {
      let log = cx.new(|cx| crate::activity_panel::ActivityLog::new(window, cx));
      let subscription = cx.subscribe_in(&log, window, |this, _, _: &crate::activity_panel::ActivityClosed, _, cx| {
        this.activity_log = None;
        cx.notify();
      });
      self.activity_log = Some((log, subscription));
    }
    cx.notify();
  }

  /// The View menu's command: shows or hides the log of Git commands and requests.
  pub(super) fn toggle_activity_log_action(&mut self, _: &crate::ToggleActivityLog, window: &mut Window, cx: &mut Context<Self>) {
    self.toggle_activity_log(window, cx);
  }

  /// Shows one sidebar control from update discovery through verification and restart.
  pub(super) fn render_update_button(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
    // Map real updater phases to the same control the simulator renders.
    let phase = match &self.settings.read(cx).updates.update {
      AppUpdate::Available(_) => UpdatePhase::Available,
      AppUpdate::Working(_, ws_updater::Stage::Downloading) => UpdatePhase::Downloading,
      AppUpdate::Working(_, ws_updater::Stage::Verifying) => UpdatePhase::Verifying,
      AppUpdate::Ready(_) => UpdatePhase::Ready,
      _ => return None,
    };
    Some(update_control(
      phase,
      colors(cx).rail_hover,
      cx,
      cx.listener(|this, _, window, cx| {
        let ready = matches!(this.settings.read(cx).updates.update, AppUpdate::Ready(_));
        // Let the user continue working after verification; the restart itself preserves unsaved text first.
        let simulated = ws_simulations::is_active(cx);
        this.settings.update(cx, |model, cx| {
          model.updates.report_rail_result = true;
          if ready {
            model.restart_to_update(cx);
          } else {
            model.download_update(cx);
          }
        });
        // Make completion visible while keeping the simulated workspace open.
        if ready && simulated {
          window.push_notification(Notification::info(tr("Simulated update installed.")), cx);
        }
      }),
    ))
  }

  /// Opens the dialog that connects a GitHub, GitLab or Azure DevOps account. With `existing`, the service and host are filled
  /// in and only a new token is needed: the account keeps its place in the list and its warning is replaced by the new check.
  pub(crate) fn open_connect_account(&mut self, existing: Option<ws_hosting::Account>, window: &mut Window, cx: &mut Context<Self>) {
    let title = if existing.is_some() { tr("Reconnect the account") } else { tr("Connect an account") };
    let form = {
      let keychain = self.settings.read(cx).accounts.keychain();
      cx.new(|cx| ConnectAccount::new(keychain, existing, window, cx))
    };
    self._dialog_subscription = Some(cx.subscribe_in(&form, window, |this, _, connected: &AccountConnected, window, cx| {
      let (mut account, warnings, unchecked) = (connected.0.clone(), connected.1.clone(), connected.2.clone());
      // A permission the token certainly lacks stays on the account until a check finds it fixed.
      account.issue = (!warnings.is_empty()).then(|| warnings.join(" "));
      let described = describe(&account);
      this.settings.update(cx, |model, cx| {
        model.accounts.add(account);
        if let Err(error) = model.accounts.save(&model.profile.accounts_path()) {
          crate::failures::save_failed(tr("the accounts"), error, cx);
        }
        cx.notify();
      });
      window.close_dialog(cx);
      if !warnings.is_empty() {
        window.push_notification(Notification::warning(trf("Connected {described}, but: {}", &[&described, &(warnings.join(" "))])), cx);
      } else if let Some(note) = unchecked {
        window.push_notification(Notification::info(trf("Connected {described}. {note}", &[&described, &note])), cx);
      } else {
        window.push_notification(Notification::info(trf("Connected {described}.", &[&described])), cx);
      }
    }));
    window.open_dialog(cx, move |dialog, _, _| dialog.centered_modal().title(title).p_5().child(form.clone()));
  }

  /// Disconnects an account: it leaves the list and its token leaves the Keychain.
  pub(crate) fn remove_account(&mut self, key: String, window: &mut Window, cx: &mut Context<Self>) {
    let described = self.settings.read(cx).accounts.items.iter().find(|account| account.key() == key).map(describe);
    let keychain = self.settings.read(cx).accounts.keychain();
    let work = cx.background_executor().spawn({
      let key = key.clone();
      async move { ws_hosting::TokenStore::delete(&keychain, &key) }
    });
    self.settings.update(cx, |model, cx| {
      model.accounts.items.retain(|account| account.key() != key);
      if let Err(error) = model.accounts.save(&model.profile.accounts_path()) {
        crate::failures::save_failed(tr("the accounts"), error, cx);
      }
      cx.notify();
    });
    cx.spawn(async move |_, _| work.await).detach();
    if let Some(described) = described {
      window.push_notification(Notification::info(trf("Disconnected {described}.", &[&described])), cx);
    }
  }
}
