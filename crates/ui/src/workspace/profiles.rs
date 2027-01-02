//! The profile picker and profile management in the workspace.

use super::*;
use crate::menu::MenuButton as _;
use crate::profiles::{other_open_profiles, profile_list, show_profile, update_profiles};
use crate::settings::release_settings;
use crate::strings::{tr, trf};
use crate::SwitchProfile;
use ws_hosting::Accounts;
use ws_storage::{delete_profile_files, DEFAULT_PROFILE};

impl Workspace {
  /// The profile this window shows.
  pub(crate) fn profile(&self) -> &Profile {
    &self.profile
  }

  /// The handle that gives the keyboard to the window itself, where its shortcuts are handled.
  pub(crate) fn focus_handle(&self) -> &FocusHandle {
    &self.focus_handle
  }

  /// The profile's round mark at the bottom of the rail: the profiles to switch to, how to manage them, Settings and, for
  /// an added profile, the way out. The menu opens over the button.
  pub(super) fn render_profile_avatar(&self, cx: &App) -> impl IntoElement {
    let current = self.profile.id.clone();
    let focus = self.focus_handle.clone();
    let initial: SharedString = self.profile.name.trim().chars().take(1).flat_map(char::to_uppercase).collect::<String>().into();
    Button::new("rail-profile")
      .ghost()
      // The size of the other buttons of the rail.
      .size_9()
      .p_0()
      .rounded_md()
      // The letter sits in the middle of the ring: a flex box with a line as tall as the text, not the Kit's avatar text box.
      .child(
        div()
          .size_6()
          .flex()
          .items_center()
          .justify_center()
          .rounded_full()
          .border_1()
          .border_color(colors(cx).modified)
          .bg(colors(cx).modified.opacity(0.18))
          .text_color(colors(cx).modified)
          .text_sm()
          .font_weight(FontWeight::SEMIBOLD)
          .line_height(relative(1.))
          .child(initial),
      )
      .tooltip(SharedString::from(trf("profilesProfileSettings", &[&self.profile.name])))
      .accessibility_label(SharedString::from(trf("profilesProfile", &[&self.profile.name])))
      .native_dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, cx| profile_menu(menu, &current, &focus, true, cx))
  }

  /// Leaves the current profile by closing its window after preserving unsaved edits. See [`crate::host::close_window`] for the
  /// window that stays while phones are served.
  pub(super) fn log_out_profile(&mut self, _: &LogOutProfile, window: &mut Window, cx: &mut Context<Self>) {
    if let Err(error) = self.flush_editor_recovery(cx) {
      window.push_notification(crate::failure(trf("profilesPreserveUnsavedEditsFailed", &[&error])), cx);
      return;
    }
    crate::host::close_window(window, cx);
  }

  /// Profiles → Edit…: Settings on the Profiles page.
  pub(super) fn edit_profiles(&mut self, _: &EditProfiles, window: &mut Window, cx: &mut Context<Self>) {
    self.open_settings_page("Profiles", window, cx);
  }

  /// Profiles → Add Profile…: asks for a name, creates the profile and opens a window with it.
  pub(super) fn add_profile(&mut self, _: &AddProfile, window: &mut Window, cx: &mut Context<Self>) {
    self.ask_name(tr("profilesNewProfile"), tr("profilesProfileName"), tr("profilesProfileKeeps"), "", window, cx, |this, name, window, cx| {
      let profile = update_profiles(cx, |list| list.add(name)).ok_or(tr("profilesEnterName"))?;
      this.sync_menus(true, cx);
      // Settings may be open under the dialog; the new window comes forward after this update.
      window.close_all_dialogs(cx);
      let id = profile.id;
      cx.defer(move |cx| show_profile(id, cx));
      Ok(())
    });
  }

  /// Asks for a new name for a profile.
  pub(crate) fn rename_profile(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
    let Some(profile) = profile_list(cx).get(&id).cloned() else { return };
    self.ask_name(tr("profilesRenameProfile"), tr("profilesProfileName"), "", &profile.name, window, cx, move |this, name, window, cx| {
      if name.trim().is_empty() {
        return Err(tr("profilesEnterName").to_string());
      }
      update_profiles(cx, |list| list.rename(&id, name));
      if this.profile.id == id {
        let name = name.trim();
        this.profile.name = name.to_string();
        window.set_window_title(&trf("profilesName", &[&ws_product::NAME, &name]));
      }
      this.sync_menus(true, cx);
      cx.notify();
      Ok(())
    });
  }

  /// Asks before deleting a profile, its settings and its connected accounts' tokens. A profile with an open window stays.
  pub(crate) fn confirm_delete_profile(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
    let Some(profile) = profile_list(cx).get(&id).cloned() else { return };
    if profile.is_default() {
      return;
    }
    if self.profile.id == id || other_open_profiles(cx).contains(&id) {
      window.push_notification(crate::failure(trf("profilesCloseWindows", &[&profile.name])), cx);
      return;
    }
    let (title, workspace) = (SharedString::from(trf("commonDeleteQuestion", &[&profile.name])), cx.entity());
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (workspace, id) = (workspace.clone(), id.clone());
      alert
        .centered_modal()
        .title(title.clone())
        .description(tr("profilesProjectList"))
        .confirm()
        .ok_text(tr("commonDelete"))
        .ok_variant(ButtonVariant::Danger)
        .on_ok(move |_, window, cx| {
          workspace.update(cx, |this, cx| this.delete_profile(&id, window, cx));
          true
        })
    });
  }

  /// Deletes a profile a trusted phone names; the default one and one with an open window stay.
  pub(crate) fn remote_delete_profile(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
    let profile = profile_list(cx).get(id).cloned().filter(|profile| !profile.is_default());
    let profile = profile.ok_or_else(|| tr("remoteNoProject").to_string())?;
    if self.profile.id == id || other_open_profiles(cx).iter().any(|open| open == id) {
      return Err(trf("profilesCloseWindows", &[&profile.name]));
    }
    self.delete_profile(id, window, cx);
    Ok(())
  }

  /// Remove the profile from the registry and release its saved files and credentials.
  fn delete_profile(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
    let Some(removed) = update_profiles(cx, |list| list.remove(id)) else { return };
    release_settings(&removed.id, cx);
    crate::recent::forget_profile(&removed.id, cx);
    self.sync_menus(true, cx);
    cx.notify();
    // Its tokens leave the Keychain with the files, off the interface thread.
    let work = cx.background_executor().spawn(async move {
      let accounts = Accounts::load_in(&removed.accounts_path(), removed.keychain_namespace());
      let keychain = accounts.keychain();
      for account in &accounts.items {
        keychain.delete(&account.key());
      }
      delete_profile_files(&removed).map_err(|error| trf("profilesDeleteFilesFailed", &[&removed.name, &error]))
    });
    cx.spawn_in(window, async move |this, cx| {
      if let Err(message) = work.await {
        let _ = this.update_in(cx, |_, window, cx| window.push_notification(crate::failure(message), cx));
      }
    })
    .detach();
  }
}

/// The entries of the profile menu: the profiles with the current one checked, then the way to manage them and, unless the
/// current profile is the default one, logging out.
fn profile_menu(mut menu: crate::menu::Menu, current: &str, focus: &FocusHandle, with_settings: bool, cx: &mut App) -> crate::menu::Menu {
  menu = menu.action_context(focus.clone());
  for profile in profile_list(cx).profiles {
    let checked = current == profile.id;
    menu = menu.menu_with_check(profile.name, checked, Box::new(SwitchProfile { id: profile.id }));
  }
  menu = menu
    .separator()
    // Editing, adding and removing profiles are on the Profiles page of Settings.
    .menu(tr("profilesManageProfiles"), Box::new(EditProfiles))
    .separator();
  if with_settings {
    menu = menu.menu_with_icon(tr("commonSettings2"), Icon::empty().path("icons/settings.svg"), Box::new(crate::OpenSettings));
  }
  // The default profile is the app's main one: it cannot be removed or left, so only added profiles offer logging out.
  if current != DEFAULT_PROFILE {
    menu = menu.menu_with_icon(tr("profilesLogOut"), Icon::empty().path("icons/log-out.svg"), Box::new(LogOutProfile));
  }
  menu
}
