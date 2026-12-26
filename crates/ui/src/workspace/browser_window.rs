//! A page of the browser in a window of its own. It stays a tab of its conversation or place, so the assistant still drives it; a
//! native view cannot change windows, so the page is loaded again there, signed in as before.

use super::browser_pane::BrowserPlace;
use super::*;
use crate::browser::Browser;

/// The content of such a window: its title bar and the page.
pub(super) struct BrowserWindow {
  page: Entity<Browser>,
  focus: FocusHandle,
  /// The window the tab is listed in.
  workspace: WeakEntity<Workspace>,
  _changed: Subscription,
}

impl Render for BrowserWindow {
  /// The page under the title bar. The native view gives way to a dialog of the window.
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let covered = window.has_active_dialog(cx);
    let page = self.page.read(cx);
    page.set_visible(!covered);
    let title = page.title();
    v_flex()
      .size_full()
      .bg(cx.theme().background)
      .track_focus(&self.focus)
      // A click that reaches the application is outside the page, so the keyboard comes back for the address field.
      .capture_any_mouse_down(cx.listener(|this, _, _, cx| this.page.read(cx).release_keyboard()))
      // ⌘W closes the window, as it closes a tab elsewhere.
      .on_action(cx.listener(|this, _: &crate::CloseTab, _, cx| {
        let id = this.page.entity_id();
        let _ = this.workspace.update(cx, |workspace, cx| workspace.close_browser(id, cx));
      }))
      .child(gpui_kit::component::TitleBar::new().child(div().min_w_0().truncate().child(title)))
      .child(div().flex_1().min_h_0().w_full().child(self.page.clone()))
  }
}

impl Workspace {
  /// Moves a tab into a window of its own and closes it where it was.
  pub(super) fn pop_out(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) -> Task<()> {
    let Some(tab) = self.browsers.iter().find(|tab| tab.view.entity_id() == id) else { return Task::ready(()) };
    if matches!(tab.place, BrowserPlace::Window(_)) {
      return Task::ready(());
    }
    let (url, owner) = (tab.view.read(cx).url().to_string(), tab.owner.clone());
    let options = WindowOptions {
      window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1100.), px(800.)), cx))),
      window_min_size: Some(size(px(480.), px(360.))),
      titlebar: Some(TitlebarOptions { traffic_light_position: Some(point(px(18.), px(12.))), ..gpui_kit::component::TitleBar::title_bar_options() }),
      ..gpui_kit::component::TitleBar::window_options()
    };
    let workspace = cx.entity().downgrade();
    let listed = workspace.clone();
    let opening = gpui_kit::open_window(options, cx, move |window, cx| {
      cx.new(|cx| {
        let page = cx.new(|cx| {
          let mut page = Browser::new(url, window, cx);
          page.own_window = true;
          page
        });
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let changed = cx.observe(&page, |_, _, cx| cx.notify());
        BrowserWindow { page, focus, workspace: listed, _changed: changed }
      })
    });
    cx.spawn_in(window, async move |this, cx| {
      // A window that does not open leaves the tab where it is.
      let Ok((handle, shown)) = opening.await else { return };
      let page = cx.update(|_, cx| shown.read(cx).page.clone());
      let Ok(page) = page else { return };
      let moved = page.entity_id();
      let added = this.update_in(cx, |this, window, cx| {
        this.add_browser(page, BrowserPlace::Window(handle), owner, window, cx);
        // The assistant goes on with the page where it is now.
        for current in this.agent_tabs.values_mut().filter(|current| **current == id) {
          *current = moved;
        }
        this.close_browser(id, cx);
      });
      if added.is_err() {
        return;
      }
      let _ = handle.update(cx, |_, window, cx| {
        window.on_window_should_close(cx, move |_, cx| {
          let _ = workspace.update(cx, |this, cx| this.close_browser(moved, cx));
          true
        });
      });
    })
  }
}
