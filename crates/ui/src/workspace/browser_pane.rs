//! The panel at the right of a conversation, or of one being written: its row of tabs, and the browser there, in the drawer and in the
//! second editor group.

use super::beside::Beside;
use super::side_panel::SideOwner;
use super::*;
use crate::browser::{Browser, BrowserEvent};
use crate::menu::{Menu, MenuButton as _, MenuOnRightClick as _};
use crate::strings::tr;
use gpui_kit::component::menu::PopupMenuItem;
use std::collections::HashSet;

/// The places that can have pages. A page is a tab of one of them only.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum BrowserPlace {
  /// The panel at the right of a conversation.
  Side,
  /// The drawer under a conversation.
  Drawer,
  /// The second editor group.
  Split,
  /// A window of its own.
  Window(AnyWindowHandle),
}

/// One open page and where it is shown: a native view can only be in one place.
pub(super) struct BrowserTab {
  /// The page.
  pub view: Entity<Browser>,
  /// The place it is a tab of.
  pub place: BrowserPlace,
  /// Where the tab was before it got a window of its own, which is where it goes back to; otherwise the same as `place`.
  pub home: BrowserPlace,
  /// The conversation or draft whose panel it is in; `None` in the drawer and the second group, which are the window's.
  pub owner: Option<SideOwner>,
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
    let owner = self.side_owner(cx);
    let open = self.browsers.iter().find(|tab| tab.place == BrowserPlace::Side && tab.owner == owner && tab.view.read(cx).url() == url);
    let open = open.map(|tab| tab.view.entity_id());
    match open {
      Some(id) => self.select_browser(id, BrowserPlace::Side, cx),
      None => self.new_browser_tab(url, BrowserPlace::Side, window, cx),
    }
  }

  /// Shows the design canvas of the project in view in the panel at the right.
  pub(super) fn open_side_design(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.surface_project(cx) else {
      window.push_notification(Notification::info(tr("sideViewsChooseProject")), cx);
      return;
    };
    // Without a panel the canvas has nowhere to go: its address means nothing to the system's browser.
    if self.open_side(cx) {
      self.open_browser(crate::design::url_of(&root), window, cx);
    }
  }

  /// Opens another tab of the browser on `url`, in one of its places, beside whatever is open there.
  fn new_browser_tab(&mut self, url: String, place: BrowserPlace, window: &mut Window, cx: &mut Context<Self>) {
    let placed = match place {
      BrowserPlace::Side => self.open_side(cx),
      BrowserPlace::Drawer => self.drawer_shown(),
      BrowserPlace::Split => self.split_open && self.split_editor.is_some(),
      // A tab only moves to a window of its own; none is opened there.
      BrowserPlace::Window(_) => false,
    };
    // Without a place for it, or without a web view, the address still opens, outside.
    if !placed || !cfg!(target_os = "macos") {
      cx.open_url(&url);
      return;
    }
    let owner = self.side_owner(cx).filter(|_| place == BrowserPlace::Side);
    let browser = cx.new(|cx| Browser::new(url, window, cx));
    let id = self.add_browser(browser, place, owner, window, cx);
    self.select_browser(id, place, cx);
  }

  /// Makes a page a tab of `place`, without putting it on screen.
  pub(super) fn add_browser(
    &mut self,
    browser: Entity<Browser>,
    place: BrowserPlace,
    owner: Option<SideOwner>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> EntityId {
    let heard = cx.subscribe_in(&browser, window, |this, browser, event: &BrowserEvent, window, cx| match event {
      BrowserEvent::Attach(path, note) => this.attach_to_message(path.clone(), note.clone(), window, cx),
      BrowserEvent::PopOut => this.pop_out(browser.entity_id(), window, cx).detach(),
      BrowserEvent::PopIn => this.pop_in(browser.entity_id(), window, cx),
      BrowserEvent::Ask(text) => this.add_to_open_message(text, window, cx),
    });
    let id = browser.entity_id();
    self.browsers.push(BrowserTab { view: browser, place, home: place, owner, _heard: heard, before: self.open_shells() });
    id
  }

  /// Every shell that has a tab, in the panel or the drawer.
  pub(super) fn open_shells(&self) -> HashSet<EntityId> {
    let drawer = self.terminal_tabs.values().flat_map(|arrangement| &arrangement.tabs).flat_map(|tab| tab.panes());
    self.side_shells.iter().map(|shell| &shell.terminal).chain(drawer).map(|terminal| terminal.entity_id()).collect()
  }

  /// The row of tabs of one of the places. The devices stand among the pages where they were opened.
  pub(super) fn surface_row(
    &self,
    shells: Vec<(Vec<EntityId>, AnyElement)>,
    place: BrowserPlace,
    page: Option<EntityId>,
    device: Option<AnyElement>,
    cx: &mut Context<Self>,
  ) -> Vec<AnyElement> {
    // The panel shows the pages of the conversation on screen; the other places are the window's.
    let owner = self.side_owner(cx).filter(|_| place == BrowserPlace::Side);
    // What moved into the second panel has its tab there.
    let beside = if place == BrowserPlace::Side { self.beside(cx) } else { None };
    let pages: Vec<&BrowserTab> =
      self.browsers.iter().filter(|tab| tab.place == place && tab.owner == owner && beside != Some(Beside::Page(tab.view.entity_id()))).collect();
    let device_before = match place {
      BrowserPlace::Side => self.side(cx).map(|side| side.device_before.clone()).unwrap_or_default(),
      _ => self.device_before.clone(),
    };
    let mut others: Vec<(&HashSet<EntityId>, AnyElement)> =
      pages.iter().map(|tab| (&tab.before, self.browser_tab(tab, page == Some(tab.view.entity_id()), cx))).collect();
    if let Some(device) = device {
      let at = pages.iter().rposition(|tab| device_before.contains(&tab.view.entity_id())).map_or(0, |last| last + 1);
      others.insert(at, (&device_before, device));
    }
    in_opening_order(shells, others)
  }

  /// Opens the panel at the right; `false` where there is no conversation to have one.
  pub(super) fn open_side(&mut self, cx: &mut Context<Self>) -> bool {
    if self.shown_chat.is_none() && self.composer.is_none() {
      return false;
    }
    self.set_side_open(true, cx);
    true
  }

  /// Puts one page on screen in the place its tab belongs to.
  pub(super) fn select_browser(&mut self, id: EntityId, place: BrowserPlace, cx: &mut Context<Self>) {
    match place {
      BrowserPlace::Side => {
        if let Some(side) = self.side_mut(cx) {
          (side.browser, side.shell) = (Some(id), None);
        }
        self.open_side(cx);
      }
      BrowserPlace::Drawer => self.drawer_browser = Some(id),
      BrowserPlace::Split => self.split_browser = Some(id),
      BrowserPlace::Window(handle) => {
        // Deferred: the window may be the one whose event is being handled.
        cx.defer(move |cx| {
          let _ = handle.update(cx, |_, window, _| window.activate_window());
        });
      }
    }
    cx.notify();
  }

  /// Closes one tab; a neighbor in the same place comes up, and without any that place shows what else is open.
  pub(super) fn close_browser(&mut self, which: EntityId, cx: &mut Context<Self>) {
    let Some(at) = self.browsers.iter().position(|tab| tab.view.entity_id() == which) else { return };
    // The native view goes off screen at once, not when the entity is dropped.
    let closed = self.browsers.remove(at);
    closed.view.read(cx).set_visible(false);
    let neighbor = self.browsers.iter().rev().find(|tab| tab.place == closed.place && tab.owner == closed.owner).map(|tab| tab.view.entity_id());
    let shown = match closed.place {
      BrowserPlace::Side => closed.owner.as_ref().and_then(|owner| self.side_panels.get_mut(owner)).map(|side| &mut side.browser),
      BrowserPlace::Drawer => Some(&mut self.drawer_browser),
      BrowserPlace::Split => Some(&mut self.split_browser),
      BrowserPlace::Window(handle) => {
        // The window holds nothing but this page. Closing it from its own button has removed it already, which fails here.
        cx.defer(move |cx| {
          let _ = handle.update(cx, |_, window, _| window.remove_window());
        });
        None
      }
    };
    if let Some(shown) = shown.filter(|shown| **shown == Some(which)) {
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
    self.new_browser_tab(self.home_url(), BrowserPlace::Side, window, cx);
  }

  /// Opens a new page in the drawer under the conversation.
  pub(super) fn open_drawer_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.new_browser_tab(self.home_url(), BrowserPlace::Drawer, window, cx);
  }

  /// Adds a page to the second editor group in a conversation's absence, making the group first; a conversation shows its pages in the
  /// panel at its right.
  pub(super) fn show_browser_pane(&mut self, _: &crate::ShowBrowserPane, window: &mut Window, cx: &mut Context<Self>) {
    if self.shown_chat.is_some() || self.composer.is_some() {
      self.open_browser_home(window, cx);
      return;
    }
    if !(self.split_open && self.split_editor.is_some()) {
      self.toggle_editor_split(&crate::ToggleEditorSplit, window, cx);
    }
    // A maximized first group would keep the second one, and the page with it, off screen.
    self.first_maximized = false;
    self.new_browser_tab(self.home_url(), BrowserPlace::Split, window, cx);
  }

  /// The page on screen in the second editor group. With no terminal or device there, a page is shown even if none was chosen, or its
  /// tab could not be reached.
  pub(super) fn split_page(&self) -> Option<EntityId> {
    let mut pages = self.browsers.iter().filter(|tab| tab.place == BrowserPlace::Split).map(|tab| tab.view.entity_id());
    match self.split_browser {
      Some(id) if pages.clone().any(|page| page == id) => Some(id),
      _ if !self.terminal_in_split() && !self.device_in_split() => pages.next_back(),
      _ => None,
    }
  }

  /// The second editor group while a page is on screen in it: the row of its surfaces, and the page under it.
  pub(super) fn render_split_browser(&self, page: EntityId, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let tabs = self.second_surface_tabs(cx);
    let view = self.browsers.iter().find(|tab| tab.view.entity_id() == page).map(|tab| tab.view.clone());
    v_flex()
      .size_full()
      .child(h_flex().flex_none().h_10().px_2().gap_1().items_center().border_b_1().border_color(palette.border).children(tabs))
      .child(div().flex_1().min_h_0().w_full().children(view))
      .into_any_element()
  }

  /// Puts words into the message being written, where the assistant is chosen and the message sent.
  pub(super) fn add_to_open_message(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(chat) = self.shown_chat.clone() {
      chat.update(cx, |chat, cx| chat.add_to_message(text, window, cx));
    } else if self.composer.is_some() {
      self.composer_input.update(cx, |input, cx| {
        let text = crate::components::with_line(&input.value(), text);
        crate::message_box::write(input, text, window, cx);
      });
    } else {
      window.push_notification(Notification::info(tr("browserPaneOpenConversation")), cx);
    }
    cx.notify();
  }

  /// Puts a picture above the message being written, and the words about it into the message.
  pub(super) fn attach_to_message(&mut self, path: PathBuf, note: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(chat) = self.shown_chat.clone() {
      chat.update(cx, |chat, cx| {
        chat.attach(path, window, cx);
        if let Some(note) = note {
          chat.add_to_message(&note, window, cx);
        }
      });
    } else if self.composer.is_some() {
      self.add_composer_attachment(path, window, cx);
      if let Some(note) = note {
        self.composer_input.update(cx, |input, cx| {
          let text = crate::components::with_line(&input.value(), &note);
          crate::message_box::write(input, text, window, cx);
        });
      }
    } else {
      // A page beside the editor has no message on screen to take the picture.
      window.push_notification(Notification::info(tr("browserPaneOpenConversation")), cx);
    }
    cx.notify();
  }

  /// One page's tab, in the panel or the drawer.
  pub(super) fn browser_tab(&self, tab: &BrowserTab, active: bool, cx: &mut Context<Self>) -> AnyElement {
    let (id, place) = (tab.view.entity_id(), tab.place);
    let close =
      Button::new("browser-tab-close").ghost().xsmall().cursor_pointer().icon(IconName::Close).accessibility_label(tr("terminalsCloseTab")).on_click(
        cx.listener(move |this, _, _, cx| {
          cx.stop_propagation();
          this.close_browser(id, cx);
        }),
      );
    let icon = if tab.view.read(cx).is_design() { "icons/palette.svg" } else { "icons/globe.svg" };
    let row = surface_tab(("browser-tab", id), icon, tab.view.read(cx).title(), active, close, cx)
      .on_click(cx.listener(move |this, _, _, cx| this.select_browser(id, place, cx)));
    // Only the panel at the right has a second one to move to.
    match place {
      BrowserPlace::Side => row.native_context_menu(self.beside_menu(Beside::Page(id), cx), cx),
      _ => row.into_any_element(),
    }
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
      .tooltip(tr("commonOpenInThisPane"))
      .accessibility_label(tr("commonOpenInThisPane"))
      .native_dropdown_menu(move |menu: Menu, _, _| {
        let (terminal, browser, diff, code) = (workspace.clone(), workspace.clone(), workspace.clone(), workspace.clone());
        let design = workspace.clone();
        menu
          .item(PopupMenuItem::new("Terminal").icon(Icon::empty().path("icons/terminal.svg")).on_click(move |_, window, cx| {
            let _ = terminal.update(cx, |this, cx| this.open_side_shell(window, cx));
          }))
          .item(PopupMenuItem::new(tr("commonBrowser")).icon(Icon::empty().path("icons/globe.svg")).on_click(move |_, window, cx| {
            let _ = browser.update(cx, |this, cx| this.open_browser_home(window, cx));
          }))
          .item(PopupMenuItem::new(tr("commonDevice")).icon(Icon::empty().path("icons/smartphone.svg")).action(Box::new(crate::ShowSimulatorPane)))
          .item(PopupMenuItem::new(tr("commonDiff")).icon(Icon::empty().path("icons/file-diff.svg")).on_click(move |_, window, cx| {
            let _ = diff.update(cx, |this, cx| this.open_side_diff(window, cx));
          }))
          .item(PopupMenuItem::new(tr("commonCode")).icon(Icon::empty().path("icons/code-xml.svg")).on_click(move |_, window, cx| {
            let _ = code.update(cx, |this, cx| this.open_side_code(window, cx));
          }))
          .item(PopupMenuItem::new(tr("commonDesign")).icon(Icon::empty().path("icons/palette.svg")).on_click(move |_, window, cx| {
            let _ = design.update(cx, |this, cx| this.open_side_design(window, cx));
          }))
      })
  }

  /// The panel at the right: a row with a tab for everything open in it, and under it the one on screen, else the list of what can
  /// open.
  pub(super) fn render_side_panel(&self, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let shell = self.shown_side_shell(cx);
    let page = self.side_page(cx);
    let devices = self.side(cx).is_some_and(|side| side.devices) && self.beside(cx) != Some(Beside::Devices);
    let shells = self.side_shell_tabs(cx);
    let shown = page.and_then(|id| self.browsers.iter().find(|tab| tab.view.entity_id() == id));
    // The panel's own views give way to a shell or a page chosen after them.
    let covering = shell.is_some() || shown.is_some();
    let view = if covering { None } else { self.render_side_view(cx) };
    let device = devices.then(|| {
      let tab = self.split_device_tab(BrowserPlace::Side, !covering && view.is_none(), cx);
      tab.native_context_menu(self.beside_menu(Beside::Devices, cx), cx)
    });
    let mut tabs = self.surface_row(shells, BrowserPlace::Side, page, device, cx);
    tabs.extend(self.side_view_tabs(!covering, cx));
    let content = match (shell, shown) {
      (Some(terminal), _) => self.render_pane(&terminal, false, false, cx),
      (None, Some(tab)) => tab.view.clone().into_any_element(),
      (None, None) => match view {
        Some(view) => view,
        None if devices => self.render_devices(cx),
        None => self.side_picker(cx),
      },
    };
    v_flex()
      .size_full()
      .child(
        h_flex()
          .flex_none()
          .h_10()
          .pl_2()
          // The buttons that maximize and close the panel lie over the end of the row. The room for them is outside the part that
          // scrolls, so that many tabs cannot reach under them.
          .pr(rems(4.5))
          .gap_1()
          .items_center()
          .border_b_1()
          .border_color(palette.border)
          // Only the tabs scroll; the plus button stays in reach however many there are.
          .child(h_flex().id("side-tabs").min_w_0().h_full().gap_1().items_center().overflow_x_scroll().children(tabs))
          .child(self.side_add_button(cx)),
      )
      .child(div().flex_1().min_h_0().w_full().child(content))
      .into_any_element()
  }

  /// Hides every native view but those of the tabs the window shows: they would otherwise lie over dialogs, menus and other pages.
  pub(super) fn sync_browser(&self, split_shown: bool, window: &mut Window, cx: &mut App) {
    let conversation = self.shown_chat.is_some() || self.composer.is_some();
    let (side, drawer) = (self.side_open(cx), conversation && self.drawer_open);
    let (owner, side_page) = (self.side_owner(cx), self.side_page(cx));
    let beside_page = match self.beside(cx) {
      Some(Beside::Page(id)) => Some(id),
      _ => None,
    };
    let covered = window.has_active_dialog(cx) || self.welcome_open || self.app_settings.is_some() || self.video_preview.is_some();
    // A maximized drawer takes the panel's place too, and a shell on screen in the panel replaces its page.
    let side_shown = side && !covered && !(drawer && self.drawer_maximized);
    let drawer_page = self.drawer_page().filter(|_| drawer && !covered);
    let split_page = self.split_page().filter(|_| split_shown && !covered);
    for tab in &self.browsers {
      let id = Some(tab.view.entity_id());
      let visible = match tab.place {
        BrowserPlace::Side => side_shown && tab.owner == owner && (id == side_page || id == beside_page),
        BrowserPlace::Drawer => id == drawer_page,
        BrowserPlace::Split => id == split_page,
        // Its own window decides.
        BrowserPlace::Window(_) => continue,
      };
      tab.view.read(cx).set_visible(visible);
    }
  }
}
