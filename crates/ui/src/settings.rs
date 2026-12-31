//! The Settings dialog, built with the Kit's `Settings` component, and the model that holds the settings.

use crate::strings::{tr, trf};
use crate::updates::{UpdateState, UPDATES_ENABLED};
use gpui_kit::{component::resizable::ResizableState, *};
use std::collections::HashMap;
use ws_commitgen::Config;
use ws_hosting::Accounts;
use ws_storage::{Preferences, PreferencesFile, Profile, ProfileList, SchedulerLock};

/// The settings of one profile, shared by every window that shows it. Changing `preferences` and notifying makes each of those
/// windows save them and redraw.
pub(crate) struct SettingsModel {
  /// The profile whose files these settings are read from and saved to.
  pub profile: Profile,
  /// Read the current settings from the profile that owns the view.
  pub preferences: Preferences,
  /// The settings file as last seen, against which this copy's changes are told apart from another's.
  pub file: PreferencesFile,
  /// Held while this copy of the app is the one that runs the profile's scheduled automations, with the time it was taken.
  pub scheduler: Option<(SchedulerLock, u64)>,
  /// Looks for settings written by another running copy of the app; ends with the model.
  _watch: Task<()>,
  /// The commit message settings (`commit.json`) that commit message generation uses.
  pub commitgen: Config,
  /// The connected hosting accounts (`accounts.json`); their tokens are in the Keychain.
  pub accounts: Accounts,
  /// The trusted projects and credential grants of the profile (`trust.json`); everything is denied until the user allows it.
  pub trust: ws_storage::Trust,
  /// The app's own updates.
  pub updates: UpdateState,
  /// Newer versions of the assistant programs.
  pub tools: crate::tool_updates::ToolState,
  /// The accounts whose permissions are being checked, by key.
  pub rechecking: Vec<String>,
}

/// How often the settings file is checked for changes made by another copy of the app.
const SETTINGS_CHECK: std::time::Duration = std::time::Duration::from_secs(2);

/// Initial sidebar width before the user drags the divider.
pub(crate) const SIDEBAR_WIDTH: Pixels = px(280.);

/// How narrow the sidebar can be dragged.
pub(crate) const SIDEBAR_MIN_WIDTH: Pixels = px(260.);

/// How wide the sidebar can be dragged.
pub(crate) const SIDEBAR_MAX_WIDTH: Pixels = px(960.);

/// The width of the sidebar the user chose, kept inside the range the panel allows. The left column has this one width in every view
/// of the rail (files, Git, search, threads, the computer's terminals, extensions, notes): widening it in one widens it in the others. The menus of the settings views and the activity
/// row over them have the same width, so the vertical lines stay in one place when the view changes.
pub(crate) fn sidebar_width(model: &Entity<SettingsModel>, cx: &App) -> Pixels {
  model.read(cx).preferences.sidebar_width.map_or(SIDEBAR_WIDTH, |width| px(width as f32)).clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH)
}

/// Keeps the width the user dragged a left column to, so that every view has it and it comes back at the next start. The column is
/// the first panel of the split whose drag has ended.
pub(crate) fn remember_sidebar_width(model: &Entity<SettingsModel>, split: &Entity<ResizableState>, cx: &mut App) {
  let Some(width) = split.read(cx).sizes().first().map(|width| f32::from(*width).round() as u32) else { return };
  if model.read(cx).preferences.sidebar_width != Some(width) {
    model.update(cx, |model, cx| {
      model.preferences.sidebar_width = Some(width);
      cx.notify();
    });
  }
}

/// The id an extension's button has in the activity bar.
pub(crate) fn contributed_id(extension: &str, button: &str) -> String {
  format!("{extension}:{button}")
}

/// The settings models by profile id: windows of one profile share a model, windows of different profiles do not.
#[derive(Default)]
pub(crate) struct SettingsRegistry {
  models: HashMap<String, Entity<SettingsModel>>,
}

impl Global for SettingsRegistry {}

/// Where a profile's account tokens are kept. Simulator accounts have a namespace of their own, as their files do.
pub(crate) fn keychain_namespace_of(profile: &Profile, cx: &App) -> Option<String> {
  match ws_simulations::is_active(cx) {
    true => Some(format!("simulator:{}:{}", ws_storage::data_dir().display(), profile.id)),
    false => profile.keychain_namespace(),
  }
}

/// The model of a profile, loaded from its files the first time a window shows the profile.
pub(crate) fn settings_for(profile: &Profile, cx: &mut App) -> Entity<SettingsModel> {
  if let Some(model) = cx.try_global::<SettingsRegistry>().and_then(|registry| registry.models.get(&profile.id)) {
    return model.clone();
  }
  let first = !cx.has_global::<SettingsRegistry>();
  // The Keychain is read in the background so the first terminal starts without waiting for it.
  if first {
    ws_hosting::warm_secrets(crate::secrets_list::secrets_path());
    // Accounts that other profiles added for themselves become everybody's before any profile is read.
    gather_agent_accounts(cx);
    // Copies nothing names any more are cleared away once per start.
    cx.background_executor()
      .spawn(async {
        let data = ws_storage::data_dir();
        // Without the text of the conversations nothing can be called unused.
        let conversations = data.join("conversations");
        let removed = ws_storage::remove_old_attachments(&data, ws_storage::UNUSED_ATTACHMENT_AGE, |visit| {
          ws_conversation::visit_saved_texts(&conversations, visit)
        });
        if let Err(error) = removed {
          ws_activity::error("attachments", || format!("unused attachments were not removed: {error}"));
        }
      })
      .detach();
  }
  let simulated = ws_simulations::is_active(cx);
  let keychain_namespace = keychain_namespace_of(profile, cx);
  // Approvals of language servers given before workspace trust existed become trust, so that nobody is asked again.
  if let Err(error) = ws_storage::migrate_language_approvals(&profile.preferences_path(), &profile.trust_path()) {
    crate::failures::report(trf("settingsMoveLanguageFailed", &[&error]), cx);
  }
  let (file, mut preferences) = PreferencesFile::open(profile.preferences_path());
  // The appearance and the agents are the same in every profile: a profile other than the default takes them from the default one,
  // which keeps them.
  if !profile.is_default() {
    let default = Profile::default_profile();
    let shared = cx
      .try_global::<SettingsRegistry>()
      .and_then(|registry| registry.models.get(&default.id))
      .map(|model| model.read(cx).preferences.clone())
      .unwrap_or_else(|| Preferences::load(&default.preferences_path()));
    preferences.adopt_appearance(&shared);
    preferences.agents.adopt_shared(&shared.agents);
  }
  let model = cx.new(|cx| SettingsModel {
    profile: profile.clone(),
    preferences,
    file,
    scheduler: None,
    // A release and a development build may be open at once, so what one changes has to reach the other.
    _watch: cx.spawn(async move |this, cx| loop {
      cx.background_executor().timer(SETTINGS_CHECK).await;
      let refreshed = this.update(cx, |model: &mut SettingsModel, cx| {
        if model.file.refresh(&mut model.preferences) {
          cx.notify();
        }
      });
      if refreshed.is_err() {
        return;
      }
    }),
    commitgen: if simulated { Config::default() } else { Config::load_or_import(&ws_hosting::KeychainStore::new(None)) },
    accounts: Accounts::load_in(&profile.accounts_path(), keychain_namespace),
    trust: ws_storage::Trust::load(&profile.trust_path()),
    updates: UpdateState::new(simulated),
    tools: Default::default(),
    rechecking: Vec::new(),
  });
  publish_trust(&profile.id, &model.read(cx).trust);
  if first {
    cx.set_global(SettingsRegistry::default());
  }
  cx.global_mut::<SettingsRegistry>().models.insert(profile.id.clone(), model.clone());
  // The first window asks GitHub for a newer release, unless that is turned off.
  if first && UPDATES_ENABLED && model.read(cx).preferences.check_updates {
    model.update(cx, |model, cx| model.check_update(cx));
  }
  // The assistant programs are looked at in development builds too: they are not part of the app.
  if model.read(cx).preferences.check_updates {
    model.update(cx, |model, cx| model.watch_tools(cx));
  }
  model
}

// Git runs a repository's own programs and receives a stored login only in the projects this list names.
fn publish_trust(profile_id: &str, trust: &ws_storage::Trust) {
  ws_git::set_trusted_projects(profile_id, trust.projects.clone());
}

/// Lists in the default profile every account that another profile's file still holds, so that it is offered everywhere.
fn gather_agent_accounts(cx: &mut App) {
  let default = Profile::default_profile();
  let mut stored = Preferences::load(&default.preferences_path());
  let before = stored.agents.accounts.len();
  for profile in ProfileList::load(&ProfileList::default_path()).profiles.iter().filter(|profile| !profile.is_default()) {
    let other = Preferences::load(&profile.preferences_path());
    stored.agents.gather_accounts(&other.agents, |account| account.folder().is_dir());
  }
  // The file is only written when there was something to take over.
  if stored.agents.accounts.len() != before {
    if let Err(error) = stored.save(&default.preferences_path()) {
      crate::failures::save_failed(tr("settingsSharedAgent"), error, cx);
    }
  }
}

/// Whether two profiles show the same of everything they have in common.
fn same_shared(one: &Preferences, other: &Preferences) -> bool {
  one.same_appearance(other) && one.agents.same_shared(&other.agents)
}

/// Gives `preferences` everything profiles have in common, as `source` has it.
fn adopt_shared(preferences: &mut Preferences, source: &Preferences) {
  preferences.adopt_appearance(source);
  preferences.agents.adopt_shared(&source.agents);
}

/// Makes every other profile's settings show the appearance and the agents that `source` has: a change of theme, colors, fonts,
/// opacity, agents or their accounts in one profile is a change in all. The default profile has its file written here when it is
/// not shown, since no window will save it.
pub(crate) fn share_across_profiles(source: &Entity<SettingsModel>, cx: &mut App) {
  let (shown, source_id) = {
    let model = source.read(cx);
    (model.preferences.clone(), model.profile.id.clone())
  };
  let others: Vec<Entity<SettingsModel>> = cx
    .try_global::<SettingsRegistry>()
    .map(|registry| registry.models.iter().filter(|(id, _)| **id != source_id).map(|(_, model)| model.clone()).collect())
    .unwrap_or_default();
  for model in others {
    if !same_shared(&model.read(cx).preferences, &shown) {
      // The window of that profile saves and applies it, as it does for any change of its settings.
      model.update(cx, |model, cx| {
        adopt_shared(&mut model.preferences, &shown);
        cx.notify();
      });
    }
  }
  // The default profile keeps the shared settings for profiles that open later; when no window has it, its file is written here.
  let default = Profile::default_profile();
  let loaded = cx.try_global::<SettingsRegistry>().is_some_and(|registry| registry.models.contains_key(&default.id));
  if source_id != default.id && !loaded {
    let mut stored = Preferences::load(&default.preferences_path());
    if !same_shared(&stored, &shown) {
      adopt_shared(&mut stored, &shown);
      if let Err(error) = stored.save(&default.preferences_path()) {
        crate::failures::save_failed(tr("settingsSharedSettings"), error, cx);
      }
    }
  }
}

/// Forgets a profile's model, once no window shows the profile any more, so that it is read from disk again next time.
pub(crate) fn release_settings(profile_id: &str, cx: &mut App) {
  if cx.has_global::<SettingsRegistry>() {
    cx.global_mut::<SettingsRegistry>().models.remove(profile_id);
  }
}

/// One profile's settings, for the Kit's setting fields (which only get an `App`).
#[derive(Clone)]
pub(crate) struct Store(pub Entity<SettingsModel>);

impl Store {
  /// Read the current settings from the profile that owns the view.
  pub(crate) fn preferences(&self, cx: &App) -> Preferences {
    self.0.read(cx).preferences.clone()
  }

  /// Changes one setting and tells the windows.
  pub(crate) fn update(&self, cx: &mut App, change: impl FnOnce(&mut Preferences)) {
    self.0.update(cx, |model, cx| {
      change(&mut model.preferences);
      cx.notify();
    });
  }
}

/// The size of code in the editor and in changes.
pub(crate) fn code_font_size(model: &Entity<SettingsModel>, cx: &App) -> Pixels {
  px(model.read(cx).preferences.code_font_size as f32)
}

/// Asks for a folder and makes it the projects folder.
pub(crate) fn choose_projects_folder(store: Store, cx: &mut App) {
  let picked = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: None });
  cx.spawn(async move |cx| {
    let Ok(Ok(Some(paths))) = picked.await else { return };
    let Some(path) = paths.into_iter().next() else { return };
    cx.update(|cx| store.update(cx, |preferences| preferences.projects_dir = Some(path)));
  })
  .detach();
}

impl SettingsModel {
  /// The trust and grants as `trust.json` holds them now, so an edit made outside the app counts without restarting it.
  pub(crate) fn trust_from_disk(&self) -> ws_storage::Trust {
    let trust = ws_storage::Trust::load(&self.profile.trust_path());
    publish_trust(&self.profile.id, &trust);
    trust
  }

  /// Applies `change` to the profile's trust and grants and saves them at once, so a revocation takes effect for the next process
  /// that starts. The error says why the file could not be written; the change still holds for this run.
  pub(crate) fn change_trust(&mut self, change: impl FnOnce(&mut ws_storage::Trust), cx: &mut Context<Self>) -> std::io::Result<()> {
    // The file is read again first: a grant added by another program (a script or an editor) while the app runs would otherwise be
    // overwritten by this save.
    self.trust = self.trust_from_disk();
    change(&mut self.trust);
    publish_trust(&self.profile.id, &self.trust);
    cx.notify();
    self.trust.save(&self.profile.trust_path())
  }
}
