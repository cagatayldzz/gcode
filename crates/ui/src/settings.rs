//! The Settings dialog, built with the Kit's `Settings` component, and the model that holds the settings.

use crate::updates::{UpdateState, UPDATES_ENABLED};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    label::Label,
    switch::Switch,
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
  },
  *,
};
use std::collections::HashMap;
use ws_commitgen::Config;
use ws_hosting::Accounts;
use ws_storage::{Preferences, Profile};

/// The settings of one profile, shared by every window that shows it. Changing `preferences` and notifying makes each of those
/// windows save them and redraw.
pub(crate) struct SettingsModel {
  /// The profile whose files these settings are read from and saved to.
  pub profile: Profile,
  /// Read the current settings from the profile that owns the view.
  pub preferences: Preferences,
  /// The commit message settings (`commit.json`) that commit message generation uses.
  pub commitgen: Config,
  /// The connected hosting accounts (`accounts.json`); their tokens are in the Keychain.
  pub accounts: Accounts,
  /// The trusted projects and credential grants of the profile (`trust.json`); everything is denied until the user allows it.
  pub trust: ws_storage::Trust,
  /// The app's own updates.
  pub updates: UpdateState,
  /// The accounts whose permissions are being checked, by key.
  pub rechecking: Vec<String>,
}

/// Initial sidebar width before the user drags the divider.
pub(crate) const SIDEBAR_WIDTH: Pixels = px(280.);

/// How narrow the sidebar can be dragged.
pub(crate) const SIDEBAR_MIN_WIDTH: Pixels = px(200.);

/// How wide the sidebar can be dragged.
pub(crate) const SIDEBAR_MAX_WIDTH: Pixels = px(960.);

/// The menu and the page of a settings view in the same resizable group the sidebar has (the same id, so both share the width): the
/// Kit's divider is the grip, and dragging it saves the width like a drag of the sidebar does.
pub(crate) fn settings_split(model: &Entity<SettingsModel>, menu: impl IntoElement, body: impl IntoElement, cx: &App) -> impl IntoElement {
  let saved = model.clone();
  gpui_kit::component::resizable::h_resizable("sidebar-split")
    .on_resize(move |state, _, cx| {
      let Some(width) = state.read(cx).sizes().first().map(|width| f32::from(*width).round() as u32) else { return };
      if saved.read(cx).preferences.sidebar_width != Some(width) {
        saved.update(cx, |model, cx| {
          model.preferences.sidebar_width = Some(width);
          cx.notify();
        });
      }
    })
    .child(
      gpui_kit::component::resizable::resizable_panel()
        .size(sidebar_width(model, cx))
        .size_range(SIDEBAR_MIN_WIDTH..SIDEBAR_MAX_WIDTH)
        .fixed()
        .child(menu),
    )
    .child(gpui_kit::component::resizable::resizable_panel().child(body))
}

/// The width of the sidebar the user chose, kept inside the range the panel allows. The menus of the settings views and the activity
/// row over them have the same width, so the vertical lines stay in one place when the view changes.
pub(crate) fn sidebar_width(model: &Entity<SettingsModel>, cx: &App) -> Pixels {
  model.read(cx).preferences.sidebar_width.map_or(SIDEBAR_WIDTH, |width| px(width as f32)).clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH)
}

/// The id an extension's button has in the activity bar.
pub(crate) fn contributed_id(extension: &str, button: &str) -> String {
  format!("{extension}:{button}")
}

/// The main navigation buttons in their fixed order, shared by the rail and its visibility settings.
pub(crate) const PRIMARY_ACTIVITY_ITEMS: [(&str, &str); 3] = [("explorer", "Explorer"), ("search", "Search"), ("git", "Git")];

/// The shortcut buttons contributed by enabled extensions, in their default order.
fn extension_activity_items(cx: &App) -> Vec<(String, String)> {
  let mut items = Vec::new();
  for (extension, panel) in crate::extensions::active_panels(cx) {
    items.push((contributed_id(extension, panel.id), panel.title.to_string()));
  }
  items
}

/// The ids whose order can be customized within the extension group.
pub(crate) fn extension_activity_ids(cx: &App) -> Vec<String> {
  extension_activity_items(cx).into_iter().map(|(id, _)| id).collect()
}

/// The visibility controls for main navigation and the ordered controls for extension shortcuts.
pub(crate) fn activity_layout(model: &Entity<SettingsModel>, cx: &App) -> Vec<(String, String, bool)> {
  let layout = &model.read(cx).preferences.activity_bar;
  let items = extension_activity_items(cx);
  let ids: Vec<&str> = items.iter().map(|(id, _)| id.as_str()).collect();
  // Keep navigation in rail order and apply saved positions only to extension shortcuts.
  PRIMARY_ACTIVITY_ITEMS
    .into_iter()
    .map(|(id, name)| (id.to_string(), name.to_string(), !layout.is_hidden(id)))
    .chain(layout.arranged(&ids).into_iter().map(|id| {
      let name = items.iter().find(|(known, _)| known == id).map(|(_, name)| name.clone()).unwrap_or_default();
      (id.to_string(), name, !layout.is_hidden(id))
    }))
    .collect()
}

/// One row of the activity bar page: the name, the arrows that move the button and the switch that shows or hides it.
pub(crate) fn activity_row(store: &Store, index: usize, count: usize, id: String, name: String, shown: bool, cx: &App) -> impl IntoElement {
  let muted = cx.theme().muted_foreground;
  // Only extension shortcuts move, and their first position stays below Extensions.
  let first_extension = PRIMARY_ACTIVITY_ITEMS.len();
  h_flex()
    .gap_2()
    .items_center()
    .py_1()
    .child(Label::new(name).flex_1().when(!shown, |label| label.text_color(muted)))
    .child(
      Button::new(SharedString::from(format!("activity-up-{id}")))
        .ghost()
        .xsmall()
        .icon(Icon::new(IconName::ChevronUp))
        .tooltip("Move up")
        .disabled(index <= first_extension)
        .on_click({
          let (store, id) = (store.clone(), id.clone());
          move |_, _, cx| {
            let ids = extension_activity_ids(cx);
            let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
            store.update(cx, |preferences| preferences.activity_bar.move_by(&ids, &id, -1))
          }
        }),
    )
    .child(
      Button::new(SharedString::from(format!("activity-down-{id}")))
        .ghost()
        .xsmall()
        .icon(Icon::new(IconName::ChevronDown))
        .tooltip("Move down")
        .disabled(index < first_extension || index + 1 == count)
        .on_click({
          let (store, id) = (store.clone(), id.clone());
          move |_, _, cx| {
            let ids = extension_activity_ids(cx);
            let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
            store.update(cx, |preferences| preferences.activity_bar.move_by(&ids, &id, 1))
          }
        }),
    )
    .child(Switch::new(SharedString::from(format!("activity-show-{id}"))).checked(shown).on_click({
      let store = store.clone();
      move |checked, _, cx| store.update(cx, |preferences| preferences.activity_bar.set_hidden(&id, !*checked))
    }))
}

/// The settings models by profile id: windows of one profile share a model, windows of different profiles do not.
#[derive(Default)]
pub(crate) struct SettingsRegistry {
  models: HashMap<String, Entity<SettingsModel>>,
}

impl Global for SettingsRegistry {}

/// The model of a profile, loaded from its files the first time a window shows the profile.
pub(crate) fn settings_for(profile: &Profile, cx: &mut App) -> Entity<SettingsModel> {
  if let Some(model) = cx.try_global::<SettingsRegistry>().and_then(|registry| registry.models.get(&profile.id)) {
    return model.clone();
  }
  let first = !cx.has_global::<SettingsRegistry>();
  // The Keychain is read in the background so the first terminal starts without waiting for it.
  if first {
    ws_hosting::warm_secrets(crate::secrets_list::secrets_path());
  }
  // Keep simulator accounts in a separate keychain namespace as well as separate files.
  let simulated = ws_simulations::is_active(cx);
  let keychain_namespace =
    if simulated { Some(format!("simulator:{}:{}", ws_storage::data_dir().display(), profile.id)) } else { profile.keychain_namespace() };
  // Approvals of language servers given before workspace trust existed become trust, so that nobody is asked again.
  if let Err(error) = ws_storage::migrate_language_approvals(&profile.preferences_path(), &profile.trust_path()) {
    eprintln!("Could not move the language server approvals to the trusted projects: {error}");
  }
  let model = cx.new(|_| SettingsModel {
    profile: profile.clone(),
    preferences: Preferences::load(&profile.preferences_path()),
    commitgen: if simulated { Config::default() } else { Config::load_or_import(&ws_hosting::KeychainStore::new(None)) },
    accounts: Accounts::load_in(&profile.accounts_path(), keychain_namespace),
    trust: ws_storage::Trust::load(&profile.trust_path()),
    updates: UpdateState::new(simulated),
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
  model
}

// Git runs a repository's own programs and receives a stored login only in the projects this list names.
fn publish_trust(profile_id: &str, trust: &ws_storage::Trust) {
  ws_git::set_trusted_projects(profile_id, trust.projects.clone());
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
