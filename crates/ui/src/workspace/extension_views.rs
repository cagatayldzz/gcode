//! The views that extensions with a panel add to this window: one per button of the activity bar. They are made from the extensions
//! that are running, so switching an extension off takes its button, its sidebar and its page away.

use super::*;
use crate::panel_view::{PanelPage, PanelView, PanelViewEvent, Place};
use crate::settings::contributed_id;

/// A view an extension contributes: its sidebar and its page in the main area.
pub(super) struct ContributedView {
  /// `extension:button`, as the activity bar layout knows it.
  pub id: String,
  pub title: SharedString,
  pub icon: SharedString,
  pub view: Entity<PanelView>,
  pub page: Entity<PanelPage>,
  _observer: Subscription,
  /// Carries what the view asks of the window, such as opening the Accounts page.
  _requests: Subscription,
}

impl Workspace {
  /// Asks every contributed panel to read its service again, so that the numbers on the activity bar follow changes made elsewhere.
  pub(super) fn refresh_panels(&mut self, cx: &mut Context<Self>) {
    // Trust may have changed in Settings meanwhile; a view whose place changed starts again by itself.
    self.sync_contributed(cx);
    for contributed in &self.contributed {
      contributed.view.update(cx, |view, cx| view.refresh(cx));
    }
  }

  /// Brings the views in line with the extensions that are running: new ones are started, the ones whose extension was switched off are
  /// dropped, and a view that was open when its extension went falls back to the Explorer.
  pub(super) fn reconcile_extension_views(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let wanted: Vec<_> =
      extensions::active_panels(cx).into_iter().map(|(extension, panel)| (contributed_id(extension, panel.id), extension, panel)).collect();
    self.contributed.retain(|view| wanted.iter().any(|(id, ..)| *id == view.id));
    for (id, extension, panel) in wanted {
      if self.contributed.iter().any(|view| view.id == id) {
        continue;
      }
      let view = cx.new(|cx| PanelView::new(extension, &panel, window, cx));
      let page = cx.new(|cx| PanelPage::new(view.clone(), cx));
      // A page that appears or goes shows or hides the main area's content.
      let observer = cx.observe(&view, |_, _, cx| cx.notify());
      // The panel cannot open Settings itself, so the window does it when the view asks.
      let requests = cx.subscribe_in(&view, window, |this, view, event: &PanelViewEvent, window, cx| match event {
        // Only the view the user is looking at, in the window in front, is read this often.
        PanelViewEvent::RefreshDue => {
          let shown = this.sidebar_tab == SidebarTab::Contributed && this.active_contributed().is_some_and(|active| active.view == *view);
          if this.window_active && shown {
            view.update(cx, |view, cx| view.refresh(cx));
          }
        }
        PanelViewEvent::OpenAccounts => this.open_settings_page("Git accounts", window, cx),
        PanelViewEvent::AskTrust => this.trust_project(&TrustProject, window, cx),
        PanelViewEvent::Compose(text) => this.compose_with(text, window, cx),
        PanelViewEvent::ShowDevice { id, name, detail } => this.show_device(id.clone(), name.clone().into(), detail.clone().into(), window, cx),
      });
      self.contributed.push(ContributedView {
        id,
        title: crate::strings::tr(panel.title).to_string().into(),
        icon: panel.icon.into(),
        view,
        page,
        _observer: observer,
        _requests: requests,
      });
    }
    // The Spotify player is not a contributed view either: switching it off stops its sound here.
    if !extensions::is_active(crate::spotify::EXTENSION, cx) {
      self.spotify.update(cx, |player, cx| player.stop(cx));
      self.spotify_open = false;
    }
    if self.sidebar_tab == SidebarTab::Contributed && !self.contributed.iter().any(|view| Some(&view.id) == self.contributed_tab.as_ref()) {
      self.sidebar_tab = SidebarTab::Explorer;
      self.contributed_tab = None;
    }
    // The Automations page is not a contributed view, so it leaves the main area here when its extension goes.
    if !Self::automations_enabled(cx) {
      self.automations_open = false;
    }
    // A view that was just made starts at once, so its count is there before its button is pressed.
    self.sync_contributed(cx);
    cx.notify();
  }

  /// The view whose button is chosen in the activity bar.
  pub(super) fn active_contributed(&self) -> Option<&ContributedView> {
    let id = self.contributed_tab.as_ref()?;
    self.contributed.iter().find(|view| &view.id == id)
  }

  /// Tells every view which project and repository are open. Not only the chosen one: a button's count (open issues, notes) must be
  /// right from the start, without the user having to open the view first.
  pub(super) fn sync_contributed(&mut self, cx: &mut Context<Self>) {
    let views: Vec<_> = self.contributed.iter().map(|view| view.view.clone()).collect();
    let place = Place {
      remote: self.hosted_remote(cx).map(|(url, _)| url),
      project: self.projects.active.clone(),
      data_root: Some(self.profile.dir().join("extension-data")),
      trusted: self.projects.active.as_ref().is_some_and(|project| self.project_trusted(project, cx)),
    };
    let accounts = self.settings.read(cx).accounts.clone();
    for view in views {
      view.update(cx, |view, cx| view.sync(place.clone(), accounts.clone(), cx));
    }
  }
}
