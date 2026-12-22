//! The panel at the right of a conversation, or of one being written: its row of tabs, and the browser there and in the drawer.

use super::*;
use crate::browser::{Browser, BrowserEvent};
use crate::menu::{Menu, MenuButton as _};
use gpui_kit::component::menu::PopupMenuItem;
use std::collections::HashSet;

/// One open page and where it is shown: a native view can only be in one place.
pub(super) struct BrowserTab {
  /// The page.
  pub view: Entity<Browser>,
  /// It is a tab of the drawer under the conversation, not of the panel at the right.
  pub drawer: bool,
  /// Hears what the page asks of the window.
  _heard: Subscription,
  /// The shells that were already open when the page was: their tabs stand before its tab.
  before: HashSet<EntityId>,
}

/// The tabs of one row in the order they were opened. Each shell tab comes with its shells and every other tab with what was open
/// before it, so that a shell opened later stands after it, however the shell was opened.
fn in_opening_order<T>(shells: Vec<(Vec<EntityId>, T)>, others: Vec<(&HashSet<EntityId>, T)>) -> Vec<T> {
  let mut shells: Vec<Option<(Vec<EntityId>, T)>> = shells.into_iter().map(Some).collect();
  let mut row = Vec::new();
  for (before, tab) in others {
    for slot in &mut shells {
      if slot.as_ref().is_some_and(|(ids, _)| ids.iter().any(|id| before.contains(id))) {
        row.extend(slot.take().map(|(_, shell)| shell));
      }
    }
    row.push(tab);
  }
  row.extend(shells.into_iter().flatten().map(|(_, shell)| shell));
  row
}

/// One tab of the panel or of the drawer: a mark, a name and whatever closes it. The caller adds what a click does.
pub(super) fn surface_tab(id: impl Into<ElementId>, icon: &'static str, title: SharedString, active: bool, close: Button, cx: &App) -> Stateful<Div> {
  let palette = colors(cx);
  h_flex()
    .id(id)
    .flex_none()
    .h_7()
    .max_w_48()
    .px_2p5()
    .gap_2()
    .items_center()
    .rounded_md()
    .cursor_pointer()
    .when(active, |tab| tab.bg(crate::theme::raised(palette.surface_alt, cx)))
    .when(!active, |tab| tab.hover(|tab| tab.bg(palette.hover)))
    .child(Icon::empty().path(icon).size_4().flex_none())
    .child(div().min_w_0().truncate().child(title))
    .child(close)
}

impl Workspace {
  /// Shows `url` in the panel at the right: the tab that has it already, else a new one.
  pub(super) fn open_browser(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
    let open = self.browsers.iter().find(|tab| !tab.drawer && tab.view.read(cx).url() == url).map(|tab| tab.view.entity_id());
    match open {
      Some(id) => self.select_browser(id, false, cx),
      None => self.new_browser_tab(url, false, window, cx),
    }
  }

  /// Opens another tab of the browser on `url`, in the drawer or the panel, beside whatever is open there.
  fn new_browser_tab(&mut self, url: String, drawer: bool, window: &mut Window, cx: &mut Context<Self>) {
    let placed = if drawer { self.drawer_shown(cx) } else { self.open_side(cx) };
    // Without a place for it, or without a web view, the address still opens, outside.
    if !placed || !cfg!(target_os = "macos") {
      cx.open_url(&url);
      return;
    }
    let browser = cx.new(|cx| Browser::new(url, window, cx));
    let heard = cx.subscribe_in(&browser, window, |this, _, event: &BrowserEvent, window, cx| {
      let BrowserEvent::Attach(path, note) = event;
      this.attach_to_message(path.clone(), note.clone(), window, cx);
    });
    let id = browser.entity_id();
    self.browsers.push(BrowserTab { view: browser, drawer, _heard: heard, before: self.open_shells() });
    self.select_browser(id, drawer, cx);
  }

  /// Every shell that has a tab, in the panel or the drawer.
  pub(super) fn open_shells(&self) -> HashSet<EntityId> {
    let drawer = self.terminal_tabs.values().flat_map(|arrangement| &arrangement.tabs).flat_map(|tab| tab.panes());
    self.side_shells.iter().map(|(_, terminal)| terminal).chain(drawer).map(|terminal| terminal.entity_id()).collect()
  }

  /// The row of tabs of the panel or the drawer. The devices stand among the pages where they were opened.
  pub(super) fn surface_row(
    &self,
    shells: Vec<(Vec<EntityId>, AnyElement)>,
    drawer: bool,
    page: Option<EntityId>,
    device: Option<AnyElement>,
    cx: &mut Context<Self>,
  ) -> Vec<AnyElement> {
    let pages: Vec<&BrowserTab> = self.browsers.iter().filter(|tab| tab.drawer == drawer).collect();
    let mut others: Vec<(&HashSet<EntityId>, AnyElement)> =
      pages.iter().map(|tab| (&tab.before, self.browser_tab(tab, page == Some(tab.view.entity_id()), cx))).collect();
    if let Some(device) = device {
      let at = pages.iter().rposition(|tab| self.device_before.contains(&tab.view.entity_id())).map_or(0, |last| last + 1);
      others.insert(at, (&self.device_before, device));
    }
    in_opening_order(shells, others)
  }

  /// Opens the panel at the right; `false` where there is no conversation to have one.
  pub(super) fn open_side(&mut self, cx: &mut Context<Self>) -> bool {
    if let Some(chat) = self.shown_chat.clone() {
      chat.update(cx, |chat, cx| {
        chat.side_open = true;
        cx.notify();
      });
    } else if let Some(composer) = &mut self.composer {
      composer.side_open = true;
    } else {
      return false;
    }
    true
  }

  /// Puts one page on screen in the place its tab belongs to.
  pub(super) fn select_browser(&mut self, id: EntityId, drawer: bool, cx: &mut Context<Self>) {
    if drawer {
      self.drawer_browser = Some(id);
    } else {
      self.side_browser = Some(id);
      self.side_shell = None;
      self.open_side(cx);
    }
    cx.notify();
  }

  /// Closes one tab; a neighbor in the same place comes up, and without any that place shows what else is open.
  pub(super) fn close_browser(&mut self, which: EntityId, cx: &mut Context<Self>) {
    let Some(at) = self.browsers.iter().position(|tab| tab.view.entity_id() == which) else { return };
    // The native view goes off screen at once, not when the entity is dropped.
    let closed = self.browsers.remove(at);
    closed.view.read(cx).set_visible(false);
    let neighbor = self.browsers.iter().rev().find(|tab| tab.drawer == closed.drawer).map(|tab| tab.view.entity_id());
    let shown = if closed.drawer { &mut self.drawer_browser } else { &mut self.side_browser };
    if *shown == Some(which) {
      *shown = neighbor;
    }
    cx.notify();
  }

  /// What a new page opens on: what the project serves, or the usual development port while nothing is found.
  fn home_url(&self) -> String {
    format!("http://localhost:{}/", self.servers.first().map_or(3000, |server| server.port))
  }

  /// Opens a new page in the panel at the right.
  pub(super) fn open_browser_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.new_browser_tab(self.home_url(), false, window, cx);
  }

  /// Opens a new page in the drawer under the conversation.
  pub(super) fn open_drawer_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.new_browser_tab(self.home_url(), true, window, cx);
  }

  /// Puts a picture above the message being written, and the words about it into the message.
  fn attach_to_message(&mut self, path: PathBuf, note: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(chat) = self.shown_chat.clone() {
      chat.update(cx, |chat, cx| {
        chat.attach_picture(path, window, cx);
        if let Some(note) = note {
          chat.add_to_message(&note, window, cx);
        }
      });
    } else if self.composer.is_some() {
      self.add_composer_picture(path, window, cx);
      if let Some(note) = note {
        self.composer_input.update(cx, |input, cx| {
          let text = crate::components::with_line(&input.value(), &note);
          input.set_value(text, window, cx);
        });
      }
    }
    cx.notify();
  }

  /// One page's tab, in the panel or the drawer.
  pub(super) fn browser_tab(&self, tab: &BrowserTab, active: bool, cx: &mut Context<Self>) -> AnyElement {
    let (id, drawer) = (tab.view.entity_id(), tab.drawer);
    let close =
      Button::new("browser-tab-close").ghost().xsmall().cursor_pointer().icon(IconName::Close).accessibility_label("Close the tab").on_click(
        cx.listener(move |this, _, _, cx| {
          cx.stop_propagation();
          this.close_browser(id, cx);
        }),
      );
    surface_tab(("browser-tab", id), "icons/globe.svg", tab.view.read(cx).title(), active, close, cx)
      .on_click(cx.listener(move |this, _, _, cx| this.select_browser(id, drawer, cx)))
      .into_any_element()
  }

  /// The button after the tabs of the panel: another terminal, page or device, beside the ones that are open.
  fn side_add_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let workspace = cx.entity().downgrade();
    Button::new("side-add")
      .ghost()
      .small()
      .size_7()
      .flex_none()
      .rounded_md()
      .icon(IconName::Plus)
      .tooltip("Open in this pane")
      .accessibility_label("Open in this pane")
      .native_dropdown_menu(move |menu: Menu, _, _| {
        let (terminal, browser, diff, code) = (workspace.clone(), workspace.clone(), workspace.clone(), workspace.clone());
        menu
          .item(PopupMenuItem::new("Terminal").icon(Icon::empty().path("icons/terminal.svg")).on_click(move |_, window, cx| {
            let _ = terminal.update(cx, |this, cx| this.open_side_shell(window, cx));
          }))
          .item(PopupMenuItem::new("Browser").icon(Icon::empty().path("icons/globe.svg")).on_click(move |_, window, cx| {
            let _ = browser.update(cx, |this, cx| this.open_browser_home(window, cx));
          }))
          .item(PopupMenuItem::new("Device").icon(Icon::empty().path("icons/smartphone.svg")).action(Box::new(crate::ShowSimulatorPane)))
          .item(PopupMenuItem::new("Diff").icon(Icon::empty().path("icons/file-diff.svg")).on_click(move |_, window, cx| {
            let _ = diff.update(cx, |this, cx| this.open_side_diff(window, cx));
          }))
          .item(PopupMenuItem::new("Code").icon(Icon::empty().path("icons/code-xml.svg")).on_click(move |_, window, cx| {
            let _ = code.update(cx, |this, cx| this.open_side_code(window, cx));
          }))
      })
  }

  /// The panel at the right: a row with a tab for everything open in it, and under it the one on screen, else the list of what can
  /// open.
  pub(super) fn render_side_panel(&self, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let shell = self.shown_side_shell(cx);
    let page = self.side_browser.filter(|_| shell.is_none());
    let shells = self.side_shell_tabs(cx);
    let shown = page.and_then(|id| self.browsers.iter().find(|tab| tab.view.entity_id() == id));
    // The panel's own views give way to a shell or a page chosen after them.
    let covering = shell.is_some() || shown.is_some();
    let view = if covering { None } else { self.render_side_view(cx) };
    let device = self.device_pane.then(|| self.split_device_tab(!covering && view.is_none(), cx).into_any_element());
    let mut tabs = self.surface_row(shells, false, page, device, cx);
    tabs.extend(self.side_view_tabs(!covering, cx));
    let content = match (shell, shown) {
      (Some(terminal), _) => self.render_pane(&terminal, false, false, cx),
      (None, Some(tab)) => tab.view.clone().into_any_element(),
      (None, None) => match view {
        Some(view) => view,
        None if self.device_pane => self.render_devices(cx),
        None => self.side_picker(cx),
      },
    };
    v_flex()
      .size_full()
      .child(
        h_flex()
          .id("side-tabs")
          .flex_none()
          .h_10()
          .pl_2()
          // The buttons that maximize and close the panel lie over the end of the row.
          .pr(rems(4.5))
          .gap_1()
          .items_center()
          .overflow_x_scroll()
          .border_b_1()
          .border_color(palette.border)
          .children(tabs)
          .child(self.side_add_button(cx)),
      )
      .child(div().flex_1().min_h_0().w_full().child(content))
      .into_any_element()
  }

  /// Hides every native view but those of the tabs the window shows: they would otherwise lie over dialogs, menus and other pages.
  pub(super) fn sync_browser(&self, window: &mut Window, cx: &mut App) {
    let (side, drawer) = match (&self.shown_chat, &self.composer) {
      (Some(chat), _) => (chat.read(cx).side_open, chat.read(cx).terminal_open),
      (None, Some(composer)) => (composer.side_open, composer.terminal_open),
      (None, None) => (false, false),
    };
    let covered = window.has_active_dialog(cx)
      || self.welcome_open
      || self.app_settings.is_some()
      || self.shown_chat.as_ref().is_some_and(|chat| chat.read(cx).preview.is_some());
    // A maximized drawer takes the panel's place too, and a shell on screen in the panel replaces its page.
    let side_shown = side && !covered && !(drawer && self.drawer_maximized) && self.shown_side_shell(cx).is_none();
    let drawer_page = self.drawer_page().filter(|_| drawer && !covered);
    for tab in &self.browsers {
      let id = Some(tab.view.entity_id());
      let visible = if tab.drawer { id == drawer_page } else { side_shown && id == self.side_browser };
      tab.view.read(cx).set_visible(visible);
    }
  }
}
