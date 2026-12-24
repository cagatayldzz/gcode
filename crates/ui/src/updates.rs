//! The app's own updates: the state every window shares, and the panel in Settings that shows it.

use crate::strings::{tr, trf};
use crate::{
  settings::SettingsModel,
  theme::{colors, FONT_SIZE_SM},
};
use futures::{channel::mpsc, StreamExt};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    label::Label,
    scroll::ScrollableElement as _,
    spinner::Spinner,
    v_flex, ActiveTheme as _, Sizable as _,
  },
  *,
};
use std::time::SystemTime;
use ws_updater::{Release, Stage, Staged};

/// The version of the running application.
pub(crate) const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Development builds never check for or install published releases.
pub(crate) const UPDATES_ENABLED: bool = !cfg!(debug_assertions) && (cfg!(target_os = "macos") || ws_updater::RELEASE_KEY.is_some());

/// How tall the release notes get before they scroll.
const NOTES_MAX_HEIGHT: Pixels = px(160.);

/// Tracks release lookup and installation state across the settings view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AppUpdate {
  Idle,
  Checking,
  UpToDate,
  Available(Release),
  /// Preparing the update; the release is kept so a failure can offer a retry.
  Working(Release, Stage),
  /// Downloaded and verified; restarting installs it.
  Ready(Release),
  Failed(String),
}

impl AppUpdate {
  /// Report whether checking or installing an update is still in progress.
  fn is_working(&self) -> bool {
    matches!(self, Self::Checking | Self::Working(..))
  }
}

/// The update state of the shared settings model.
pub(crate) struct UpdateState {
  pub update: AppUpdate,
  pub checked: Option<SystemTime>,
  /// The release a window already announced, so each is announced once.
  pub announced: Option<String>,
  /// Tracks a sidebar update request until the workspace can report its result.
  pub report_rail_result: bool,
  /// The version that was installed, did not start and was undone by the installer; announced once, in the first window.
  pub undone: Option<String>,
  last_release: Option<Release>,
  staged: Option<Staged>,
  /// Owns the in-memory update timer so dropping the settings model cancels it.
  simulated_download: Option<Task<()>>,
}

impl UpdateState {
  /// Initialize the profile's release state before any lookup is attempted.
  pub fn new(simulated: bool) -> Self {
    Self {
      update: if simulated { AppUpdate::Available(ws_simulations::update_release()) } else { AppUpdate::Idle },
      checked: None,
      announced: None,
      report_rail_result: false,
      // A real run reads what the installer noted when it put the previous version back.
      undone: if simulated || !UPDATES_ENABLED { None } else { ws_updater::failed_version(&ws_storage::launch_marker()) },
      last_release: None,
      staged: None,
      simulated_download: None,
    }
  }
}

/// The update status text shown by the settings panel.
enum Message<T> {
  Stage(Stage),
  Done(T),
}

impl SettingsModel {
  /// Looks for a newer release.
  pub(crate) fn check_update(&mut self, cx: &mut Context<Self>) {
    if self.updates.update.is_working() || matches!(self.updates.update, AppUpdate::Ready(_)) {
      return;
    }
    // A manual check replays the sample release after a simulated install.
    if ws_simulations::is_active(cx) {
      self.updates.update = AppUpdate::Available(ws_simulations::update_release());
      self.updates.checked = Some(SystemTime::now());
      cx.notify();
      return;
    }
    if !UPDATES_ENABLED {
      return;
    }
    self.updates.update = AppUpdate::Checking;
    cx.notify();
    Self::run_update_task(
      cx,
      |_| {
        // Every check also clears the leftovers of updates that were downloaded but never installed (on this background thread).
        if let Ok(app) = ws_updater::current_app_bundle() {
          ws_updater::remove_stale_staging(&app, ws_updater::STALE_AFTER);
        }
        // A release that was installed before and did not start is not offered again; the next one is.
        let failed = ws_updater::failed_version(&ws_storage::launch_marker());
        ws_updater::check(APP_VERSION).map(|found| found.filter(|release| failed.as_deref() != Some(release.version.as_str())))
      },
      |_, _, _| {},
      |model, result, _| {
        model.updates.checked = Some(SystemTime::now());
        model.updates.update = match result {
          Ok(Some(release)) => AppUpdate::Available(release),
          Ok(None) => AppUpdate::UpToDate,
          Err(error) => AppUpdate::Failed(error.to_string()),
        };
      },
    );
  }

  /// Downloads and verifies the available release.
  pub(crate) fn download_update(&mut self, cx: &mut Context<Self>) {
    let simulated = ws_simulations::is_active(cx);
    if !UPDATES_ENABLED && !simulated {
      return;
    }
    let release = match &self.updates.update {
      AppUpdate::Available(release) => release.clone(),
      AppUpdate::Failed(_) => match &self.updates.last_release {
        Some(release) => release.clone(),
        None => return,
      },
      _ => return,
    };
    // Drive the actual update state without touching an archive or the running executable.
    if simulated {
      self.simulate_download(release, cx);
      return;
    }
    let current = match ws_updater::current_app_bundle() {
      Ok(path) => path,
      Err(error) => {
        self.updates.update = AppUpdate::Failed(error.to_string());
        cx.notify();
        return;
      }
    };
    self.updates.last_release = Some(release.clone());
    self.updates.update = AppUpdate::Working(release.clone(), Stage::Downloading);
    cx.notify();
    let staged_release = release.clone();
    Self::run_update_task(
      cx,
      move |stage| ws_updater::prepare(&release, &current, stage),
      move |model, stage, _| model.updates.update = AppUpdate::Working(staged_release.clone(), stage),
      |model, result, _| match result {
        Ok(staged) => {
          model.updates.staged = Some(staged);
          model.updates.update = model.updates.last_release.clone().map(AppUpdate::Ready).unwrap_or(AppUpdate::Idle);
        }
        Err(error) => model.updates.update = AppUpdate::Failed(error.to_string()),
      },
    );
  }

  /// Advances the real download UI using only the simulation clock and fixture release.
  fn simulate_download(&mut self, release: Release, cx: &mut Context<Self>) {
    self.updates.update = AppUpdate::Working(release.clone(), Stage::Downloading);
    cx.notify();
    self.updates.simulated_download = Some(cx.spawn(async move |this, cx| {
      // The owner can disappear when the profile closes, so stop if its model is gone.
      for (delay, stage) in ws_simulations::UPDATE_TIMELINE {
        if this
          .update(cx, |model, cx| {
            model.updates.update = AppUpdate::Working(release.clone(), stage);
            cx.notify();
          })
          .is_err()
        {
          return;
        }
        cx.background_executor().timer(delay).await;
      }
      let _ = this.update(cx, |model, cx| {
        model.updates.update = AppUpdate::Ready(release);
        cx.notify();
      });
    }));
  }

  /// Asks before ending running commands, preserves unsaved text from every profile, then installs the verified update.
  /// Every restart button comes through here.
  pub(crate) fn restart_to_update(&mut self, cx: &mut Context<Self>) {
    let simulated = ws_simulations::is_active(cx) && matches!(self.updates.update, AppUpdate::Ready(_));
    if !simulated && !UPDATES_ENABLED {
      return;
    }
    // The click is still updating its own window, which cannot be read until it returns; the checks cover every window.
    let model = cx.entity();
    cx.defer(move |cx| {
      crate::profiles::confirm_ending_commands(cx, move |cx| {
        // Complete the test in place instead of quitting or calling the installer.
        if simulated {
          model.update(cx, |model, cx| model.finish_simulated_restart(cx));
        // Nothing is replaced while an edit could be lost; the staged update stays ready for another try.
        } else if crate::profiles::preserve_unsaved_text("restarting", cx) {
          model.update(cx, |model, cx| model.install_staged(cx));
        }
      });
    });
  }

  /// Ends the simulated update the way a restart into the new version would look.
  fn finish_simulated_restart(&mut self, cx: &mut Context<Self>) {
    self.updates.report_rail_result = false;
    self.updates.update = AppUpdate::UpToDate;
    self.updates.checked = Some(SystemTime::now());
    cx.notify();
  }

  /// Hands the staged update to the installer and quits.
  fn install_staged(&mut self, cx: &mut Context<Self>) {
    let Some(staged) = self.updates.staged.take() else { return };
    match ws_updater::current_app_bundle().and_then(|current| ws_updater::install(&staged, &current, &ws_storage::launch_marker())) {
      Ok(()) => {
        // A deliberate restart is not a failed launch, even when it comes right after startup.
        ws_storage::finish_launch();
        // Deferred: the windows read this model, which is being updated.
        cx.defer(|cx| {
          crate::profiles::hand_over_chats(cx);
          cx.quit();
        });
      }
      Err(error) => {
        ws_updater::discard(&staged);
        self.updates.update = AppUpdate::Failed(error.to_string());
        cx.notify();
      }
    }
  }

  /// Runs `work` on a background thread. `on_stage` receives progress reports on the foreground, then `done` the result.
  fn run_update_task<T: Send + 'static>(
    cx: &mut Context<Self>,
    work: impl FnOnce(&dyn Fn(Stage)) -> T + Send + 'static,
    on_stage: impl Fn(&mut Self, Stage, &mut Context<Self>) + 'static,
    done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
  ) {
    let (sender, mut receiver) = mpsc::unbounded();
    std::thread::spawn(move || {
      let stages = sender.clone();
      let result = work(&|stage| {
        let _ = stages.unbounded_send(Message::Stage(stage));
      });
      let _ = sender.unbounded_send(Message::Done(result));
    });
    cx.spawn(async move |this, cx| {
      let mut done = Some(done);
      while let Some(message) = receiver.next().await {
        let alive = this.update(cx, |model, cx| {
          match message {
            Message::Stage(stage) => on_stage(model, stage, cx),
            Message::Done(result) => {
              if let Some(done) = done.take() {
                done(model, result, cx);
              }
            }
          }
          cx.notify();
        });
        if alive.is_err() {
          break;
        }
      }
    })
    .detach();
  }
}

/// The update status in Settings, with its actions.
pub(crate) struct UpdatePanel {
  model: Entity<SettingsModel>,
  _observe: Subscription,
}

impl UpdatePanel {
  /// Observe the profile model so release status changes update the settings panel.
  pub fn new(model: Entity<SettingsModel>, cx: &mut Context<Self>) -> Self {
    Self { _observe: cx.observe(&model, |_, _, cx| cx.notify()), model }
  }
}

/// `2026-11-17 10:53`, for the time of the last check.
fn local_time(time: SystemTime) -> String {
  let seconds = time.elapsed().map_or(0, |elapsed| elapsed.as_secs());
  match seconds {
    0..=59 => tr("just now").to_string(),
    60..=3599 => trf("{} minutes ago", &[&(seconds / 60)]),
    _ => trf("{} hours ago", &[&(seconds / 3600)]),
  }
}

impl Render for UpdatePanel {
  /// Present update availability, release notes, and the relevant installation controls.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let theme = cx.theme().clone();
    let palette = colors(cx);
    let shared = self.model.clone();
    let (update, checked) = {
      let state = &shared.read(cx).updates;
      (state.update.clone(), state.checked)
    };
    let caption = |text: String| Label::new(text).text_size(FONT_SIZE_SM).text_color(theme.muted_foreground);
    let action = |id: &'static str, label: &'static str, primary: bool, run: fn(&mut SettingsModel, &mut Context<SettingsModel>)| {
      let shared = shared.clone();
      let button = Button::new(id).label(label).small().on_click(move |_, _, cx| shared.update(cx, run));
      if primary {
        button.primary()
      } else {
        button.outline()
      }
    };
    let row = || h_flex().gap_3().items_center().flex_wrap();
    if !UPDATES_ENABLED && !ws_simulations::is_active(cx) {
      return caption(tr("Updates are available in release builds, not in development builds.").to_string()).into_any_element();
    }
    match update {
      AppUpdate::Idle => row()
        .child(caption(trf("Version {APP_VERSION}. Not checked yet.", &[&APP_VERSION])))
        .child(action("check-update", tr("Check for updates"), false, SettingsModel::check_update))
        .into_any_element(),
      AppUpdate::Checking => row().child(Spinner::new().small()).child(Label::new(tr("Checking for updates…"))).into_any_element(),
      AppUpdate::UpToDate => row()
        .child(Label::new(trf("{} is up to date", &[&ws_product::NAME])).font_weight(FontWeight::SEMIBOLD))
        .child(caption(match checked {
          Some(time) => trf("Version {APP_VERSION}, checked {}.", &[&APP_VERSION, &local_time(time)]),
          None => trf("Version {APP_VERSION}.", &[&APP_VERSION]),
        }))
        .child(action("check-update", tr("Check again"), false, SettingsModel::check_update))
        .into_any_element(),
      AppUpdate::Available(release) => {
        let notes = release.plain_notes();
        let url = release.page_url.clone();
        v_flex()
          .gap_2()
          .child(
            row()
              .child(Label::new(trf("{} {} is available", &[&ws_product::NAME, &release.version])).font_weight(FontWeight::SEMIBOLD))
              .child(caption(trf("You have {APP_VERSION}.", &[&APP_VERSION])))
              .when(!url.is_empty(), |line| {
                line.child(Button::new("release-page").ghost().small().label(tr("View on GitHub")).on_click(move |_, _, cx| cx.open_url(&url)))
              })
              .child(action("download-update", tr("Download & Install"), true, SettingsModel::download_update)),
          )
          .when(!notes.is_empty(), |column| {
            column.child(
              v_flex()
                .id("release-notes")
                .max_h(NOTES_MAX_HEIGHT)
                .overflow_y_scrollbar()
                .p_2()
                .rounded_md()
                .bg(palette.surface_alt)
                .child(Label::new(notes).text_size(FONT_SIZE_SM)),
            )
          })
          .into_any_element()
      }
      AppUpdate::Working(release, stage) => row()
        .child(Spinner::new().small())
        .child(Label::new(match stage {
          Stage::Downloading => trf("Downloading {} {}…", &[&ws_product::NAME, &release.version]),
          Stage::Verifying => tr("Verifying the download…").to_string(),
        }))
        .into_any_element(),
      AppUpdate::Ready(release) => row()
        .child(Label::new(trf("{} {} is ready", &[&ws_product::NAME, &release.version])).font_weight(FontWeight::SEMIBOLD))
        .child(caption(tr("Verified: checksum, code signature and developer. Restarting installs it.").to_string()))
        .child(action("restart-update", tr("Restart to Update"), true, SettingsModel::restart_to_update))
        .into_any_element(),
      AppUpdate::Failed(message) => v_flex()
        .gap_2()
        .child(Label::new(message).text_color(theme.danger))
        .child(row().child(action("check-update", tr("Try again"), false, SettingsModel::check_update)))
        .into_any_element(),
    }
  }
}
