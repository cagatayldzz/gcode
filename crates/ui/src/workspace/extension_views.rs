//! The views that extensions with their own code add to this window: one per button of the activity bar. They are made from what is
//! installed and switched on, so switching an extension off or removing it takes its button, its sidebar and its page away.

use super::*;
use crate::script_view::{AndroidSetupRequested, Prepared, ScriptPage, ScriptView};
use crate::settings::contributed_id;

/// A view an extension contributes: its sidebar and its page in the main area.
pub(super) struct ContributedView {
  /// `extension:button`, as the activity bar layout knows it.
  pub id: String,
  pub title: SharedString,
  pub icon: SharedString,
  /// The version it was made from; a newer one replaces it.
  pub version: String,
  pub view: Entity<ScriptView>,
  pub page: Entity<ScriptPage>,
  _observer: Subscription,
  _setup: Subscription,
}

impl Workspace {
  /// Brings the views in line with the extensions that are installed and switched on: new ones are started, the ones whose extension is
  /// gone or switched off are dropped, and a view that was open when its extension went falls back to the Explorer.
  pub(super) fn reconcile_extension_views(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let mut wanted = Vec::new();
    for extension in extensions::scripted(cx) {
      for button in extension.manifest.activity_bar.clone() {
        wanted.push((contributed_id(&extension.manifest.id, &button.id), extension.manifest.clone(), button));
      }
    }
    self.contributed.retain(|view| wanted.iter().any(|(id, manifest, _)| *id == view.id && manifest.version == view.version));
    for (id, manifest, button) in wanted {
      if self.contributed.iter().any(|view| view.id == id) {
        continue;
      }
      let started =
        ws_extensions::script_source(&manifest).map_err(|error| error.to_string()).and_then(|source| Prepared::new(&manifest, &button.id, &source));
      match started {
        Ok(view) => {
          let view = cx.new(|cx| ScriptView::new(view, window, cx));
          let page = cx.new(|cx| ScriptPage::new(view.clone(), cx));
          // A page that appears or goes shows or hides the main area's content.
          let observer = cx.observe(&view, |_, _, cx| cx.notify());
          // Route the installer into this workspace's own terminal.
          let setup = cx.subscribe_in(&view, window, |this, view, _: &AndroidSetupRequested, window, cx| {
            this.start_android_setup(view, window, cx);
          });
          self.contributed.push(ContributedView {
            id,
            title: button.title.into(),
            icon: button.icon.into(),
            version: manifest.version.clone(),
            view,
            page,
            _observer: observer,
            _setup: setup,
          });
        }
        Err(message) => window.push_notification(crate::failure(format!("{} could not start: {message}", manifest.name)), cx),
      }
    }
    if self.sidebar_tab == SidebarTab::Contributed && !self.contributed.iter().any(|view| Some(&view.id) == self.contributed_tab.as_ref()) {
      self.sidebar_tab = SidebarTab::Explorer;
      self.contributed_tab = None;
    }
    cx.notify();
  }

  /// Present Android setup over the Simulator panel and refresh discovery after the installer exits.
  fn start_android_setup(&mut self, view: &Entity<ScriptView>, window: &mut Window, cx: &mut Context<Self>) {
    let dialog = cx.new(|_| crate::android_setup_dialog::AndroidSetupDialog::new(view.downgrade()));
    window.open_dialog(cx, move |surface, window, _| {
      surface
        .centered_modal()
        .title("Set up Android Emulator")
        .width(window.rem_size() * 42.)
        .close_button(false)
        .overlay_closable(false)
        .keyboard(false)
        .child(dialog.clone())
    });
  }

  /// The view whose button is chosen in the activity bar.
  pub(super) fn active_contributed(&self) -> Option<&ContributedView> {
    let id = self.contributed_tab.as_ref()?;
    self.contributed.iter().find(|view| &view.id == id)
  }

  /// Tells the chosen view which repository is open, so that its script shows that repository.
  pub(super) fn sync_contributed(&mut self, cx: &mut Context<Self>) {
    let Some(view) = self.active_contributed().map(|view| view.view.clone()) else { return };
    let remote = self.hosted_remote(cx).map(|(url, _)| url);
    let accounts = self.settings.read(cx).accounts.clone();
    view.update(cx, |view, cx| view.sync(remote, accounts, cx));
  }
}
