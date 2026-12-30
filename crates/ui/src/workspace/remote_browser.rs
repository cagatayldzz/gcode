//! The browser tabs of a window as a paired phone reaches them: the same pages the window shows, never a second browser.

use super::browser_pane::BrowserPlace;
use super::side_panel::SideOwner;
use super::*;
use crate::browser::Browser;

// The window's pages, for the phone.
impl Workspace {
  /// Every page of this window with the window it is shown in, which is `main` unless it has one of its own.
  pub(crate) fn remote_tabs(&self, main: AnyWindowHandle) -> Vec<(Entity<Browser>, AnyWindowHandle)> {
    let shown = |place: BrowserPlace| match place {
      BrowserPlace::Window(window) => window,
      _ => main,
    };
    self.browsers.iter().map(|tab| (tab.view.clone(), shown(tab.place))).collect()
  }

  /// Puts a page on screen because the user asked for it on the phone: its conversation or draft first, then its tab. `window` is
  /// the window that lists the tab.
  pub(crate) fn remote_show_tab(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
    let Some(tab) = self.browsers.iter().find(|tab| tab.view.entity_id() == id) else { return };
    let (place, owner) = (tab.place, tab.owner.clone());
    match (place, owner) {
      // A panel belongs to a conversation or a draft, which has to be the one on screen.
      (BrowserPlace::Side, Some(SideOwner::Chat(chat))) => {
        if let Some(chat) = self.chats.iter().find(|known| known.read(cx).conversation.id == chat).cloned() {
          self.show_chat(&chat, window, cx);
        }
      }
      (BrowserPlace::Side, Some(SideOwner::Draft(Some(draft)))) if self.side_owner(cx) != Some(SideOwner::Draft(Some(draft.clone()))) => {
        self.open_draft(&draft, window, cx);
      }
      (BrowserPlace::Drawer, _) => self.drawer_open = true,
      _ => {}
    }
    self.select_browser(id, place, cx);
    // A window of its own comes forward by itself.
    if !matches!(place, BrowserPlace::Window(_)) {
      window.activate_window();
    }
  }

  /// Closes a page the user closed on the phone.
  pub(crate) fn remote_close_tab(&mut self, id: EntityId, cx: &mut Context<Self>) {
    self.close_browser(id, cx);
  }
}
