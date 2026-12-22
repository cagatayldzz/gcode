//! The panel at the right of a conversation, or of one being written: its row of tabs and the browser there.

use super::*;
use crate::browser::{Browser, BrowserEvent};
use crate::menu::{Menu, MenuButton as _};
use gpui_kit::component::menu::PopupMenuItem;

impl Workspace {
  /// Shows `url` in the panel at the right: the tab that has it already, else a new one.
  pub(super) fn open_browser(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
    match self.browsers.iter().position(|(browser, _)| browser.read(cx).url() == url) {
      Some(at) => self.select_browser(at, cx),
      None => self.new_browser_tab(url, window, cx),
    }
  }

  /// Opens another tab of the browser on `url`, beside whatever is open.
  fn new_browser_tab(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
    if !self.open_side(cx) {
      cx.open_url(&url);
      return;
    }
    // Without a web view the address still opens, outside.
    if !cfg!(target_os = "macos") {
      cx.open_url(&url);
      return;
    }
    let browser = cx.new(|cx| Browser::new(url, window, cx));
    let heard = cx.subscribe_in(&browser, window, |this, _, event: &BrowserEvent, window, cx| {
      let BrowserEvent::Attach(path, note) = event;
      this.attach_to_message(path.clone(), note.clone(), window, cx);
    });
    self.browsers.push((browser, heard));
    self.select_browser(self.browsers.len() - 1, cx);
  }

  /// Opens the panel at the right; `false` where there is no conversation to have one.
  fn open_side(&mut self, cx: &mut Context<Self>) -> bool {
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

  /// Puts one tab of the browser on screen.
  fn select_browser(&mut self, at: usize, cx: &mut Context<Self>) {
    self.browser_shown = at;
    self.browser_on_screen = true;
    self.open_side(cx);
    cx.notify();
  }

  /// Closes one tab; the one before it comes up, and without any the panel shows what else is open.
  fn close_browser(&mut self, which: EntityId, cx: &mut Context<Self>) {
    let Some(at) = self.browsers.iter().position(|(browser, _)| browser.entity_id() == which) else { return };
    // The native view goes off screen at once, not when the entity is dropped.
    let (browser, _) = self.browsers.remove(at);
    browser.read(cx).set_visible(false);
    if at < self.browser_shown || self.browser_shown >= self.browsers.len() {
      self.browser_shown = self.browser_shown.saturating_sub(1);
    }
    if self.browsers.is_empty() {
      self.browser_on_screen = false;
    }
    cx.notify();
  }

  /// Opens a new tab on what the project serves, or on the usual development port while nothing is found.
  pub(super) fn open_browser_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let port = self.servers.first().map_or(3000, |server| server.port);
    self.new_browser_tab(format!("http://localhost:{port}/"), window, cx);
  }

  /// Puts a picture above the message being written, and the words about it into the message.
  fn attach_to_message(&mut self, path: PathBuf, note: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(chat) = self.shown_chat.clone() {
      chat.update(cx, |chat, cx| {
        chat.attach_picture(path, cx);
        if let Some(note) = note {
          chat.add_to_message(&note, window, cx);
        }
      });
    } else if self.composer.is_some() {
      self.composer_images.push(path);
      if let Some(note) = note {
        self.composer_input.update(cx, |input, cx| {
          let text = crate::components::with_line(&input.value(), &note);
          input.set_value(text, window, cx);
        });
      }
    }
    cx.notify();
  }

  /// The browser tab on screen, if one is.
  fn shown_browser(&self) -> Option<&Entity<Browser>> {
    self.browsers.get(self.browser_shown).filter(|_| self.browser_on_screen).map(|(browser, _)| browser)
  }

  /// One tab of the browser in the row: its name and a cross.
  fn browser_tab(&self, at: usize, browser: &Entity<Browser>, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let active = self.browser_on_screen && at == self.browser_shown;
    let title = browser.read(cx).title();
    let close = browser.entity_id();
    h_flex()
      .id(("browser-tab", browser.entity_id()))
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
      .on_click(cx.listener(move |this, _, _, cx| this.select_browser(at, cx)))
      .child(Icon::empty().path("icons/globe.svg").size_4().flex_none())
      .child(div().min_w_0().truncate().child(title))
      .child(Button::new("browser-tab-close").ghost().xsmall().icon(IconName::Close).accessibility_label("Close the tab").on_click(cx.listener(
        move |this, _, _, cx| {
          cx.stop_propagation();
          this.close_browser(close, cx);
        },
      )))
      .into_any_element()
  }

  /// The button after the tabs: another terminal, page or device, beside the ones that are open.
  fn side_add_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let workspace = cx.entity().downgrade();
    Button::new("side-add")
      .ghost()
      .small()
      .size_7()
      .flex_none()
      .rounded_md()
      .icon(IconName::Plus)
      .accessibility_label("Open in this pane")
      .native_dropdown_menu(move |menu: Menu, _, _| {
        let (terminal, browser) = (workspace.clone(), workspace.clone());
        menu
          .item(PopupMenuItem::new("Terminal").icon(Icon::empty().path("icons/terminal.svg")).on_click(move |_, window, cx| {
            let _ = terminal.update(cx, |this, cx| {
              if let Some(chat) = this.shown_chat.clone() {
                chat.update(cx, |chat, cx| chat.open_terminal_drawer(cx));
              } else if this.composer.as_ref().is_some_and(|composer| !composer.terminal_open) {
                this.toggle_composer_terminal(window, cx);
              }
            });
          }))
          .item(PopupMenuItem::new("Browser").icon(Icon::empty().path("icons/globe.svg")).on_click(move |_, window, cx| {
            let _ = browser.update(cx, |this, cx| this.open_browser_home(window, cx));
          }))
          .item(PopupMenuItem::new("Device").icon(Icon::empty().path("icons/smartphone.svg")).action(Box::new(crate::ShowSimulatorPane)))
      })
  }

  /// The panel at the right: a row with a tab for everything open in it, and under it the one on screen, else `picker`, the list of
  /// what can open.
  pub(super) fn render_side_panel(&self, picker: AnyElement, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let browsers: Vec<_> = self.browsers.iter().map(|(browser, _)| browser.clone()).collect();
    let mut tabs: Vec<AnyElement> = browsers.iter().enumerate().map(|(at, browser)| self.browser_tab(at, browser, cx)).collect();
    if self.device_pane {
      tabs.push(self.split_device_tab(!self.browser_on_screen, cx).into_any_element());
    }
    let content = match self.shown_browser() {
      Some(browser) => browser.clone().into_any_element(),
      None if self.device_pane => self.render_devices(cx),
      None => picker,
    };
    v_flex()
      .size_full()
      .child(
        h_flex()
          .id("side-tabs")
          .flex_none()
          .h_10()
          .pl_2()
          // The maximize button lies over the end of the row.
          .pr_10()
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

  /// Hides every native view but that of the tab the window shows: it would otherwise lie over dialogs, menus and other pages.
  pub(super) fn sync_browser(&self, window: &mut Window, cx: &mut App) {
    let panel = match (&self.shown_chat, &self.composer) {
      (Some(chat), _) => chat.read(cx).side_open,
      (None, Some(composer)) => composer.side_open,
      (None, None) => false,
    };
    let covered = window.has_active_dialog(cx)
      || self.welcome_open
      || self.app_settings.is_some()
      || self.shown_chat.as_ref().is_some_and(|chat| chat.read(cx).preview.is_some());
    let shown = self.shown_browser().filter(|_| panel && !covered);
    for (browser, _) in &self.browsers {
      browser.read(cx).set_visible(shown == Some(browser));
    }
  }
}
