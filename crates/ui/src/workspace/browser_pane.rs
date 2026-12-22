//! Where the browser shows: the panel at the right of a conversation, or of one being written.

use super::*;
use crate::browser::{Browser, BrowserEvent};

impl Workspace {
  /// Opens the panel at the right and shows `url` in the browser there.
  pub(super) fn open_browser(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(chat) = self.shown_chat.clone() {
      chat.update(cx, |chat, cx| {
        chat.side_open = true;
        cx.notify();
      });
    } else if let Some(composer) = &mut self.composer {
      composer.side_open = true;
    } else {
      cx.open_url(&url);
      return;
    }
    // Without a web view the address still opens, outside.
    if !cfg!(target_os = "macos") {
      cx.open_url(&url);
      return;
    }
    match &self.browser {
      Some((browser, _)) => browser.update(cx, |browser, cx| browser.open(url, window, cx)),
      None => {
        let browser = cx.new(|cx| Browser::new(url, window, cx));
        let heard = cx.subscribe_in(&browser, window, |this, _, event: &BrowserEvent, window, cx| match event {
          BrowserEvent::Captured(path) => this.attach_picture(path.clone(), window, cx),
          BrowserEvent::Close => {
            this.browser = None;
            cx.notify();
          }
        });
        self.browser = Some((browser, heard));
      }
    }
    self.browser_on_screen = true;
    cx.notify();
  }

  /// Opens the browser on what the project serves, or on the usual development port while nothing is found.
  pub(super) fn open_browser_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let port = self.servers.first().map_or(3000, |server| server.port);
    self.open_browser(format!("http://localhost:{port}/"), window, cx);
  }

  /// Puts a picture above the text of the message being written.
  fn attach_picture(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(chat) = self.shown_chat.clone() {
      chat.update(cx, |chat, cx| chat.attach_picture(path, cx));
    } else if self.composer.is_some() {
      self.composer_images.push(path);
    } else {
      return;
    }
    window.push_notification(Notification::info("The screenshot waits with your message."), cx);
    cx.notify();
  }

  /// The browser under the row of its tab, as the panel at the right shows it; `None` while another surface is on screen.
  pub(super) fn render_browser_surface(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let (browser, _) = self.browser.as_ref().filter(|_| self.browser_on_screen)?;
    let palette = colors(cx);
    let title = browser.read(cx).title();
    let close = browser.clone();
    let tab = h_flex()
      .h_7()
      .max_w_48()
      .px_2p5()
      .gap_2()
      .items_center()
      .rounded_md()
      .bg(crate::theme::raised(palette.surface_alt, cx))
      .child(Icon::empty().path("icons/globe.svg").size_4().flex_none())
      .child(div().min_w_0().truncate().child(title))
      .child(
        Button::new("browser-tab-close")
          .ghost()
          .xsmall()
          .icon(IconName::Close)
          .accessibility_label("Close the browser")
          .on_click(move |_, _, cx| close.update(cx, |_, cx| cx.emit(BrowserEvent::Close))),
      );
    let back = Button::new("browser-tab-add").ghost().small().size_7().rounded_md().icon(IconName::Plus).tooltip("Open something else").on_click(
      cx.listener(|this, _, _, cx| {
        this.browser_on_screen = false;
        this.device_pane = false;
        cx.notify();
      }),
    );
    Some(
      v_flex()
        .size_full()
        .child(h_flex().flex_none().h_10().px_2().gap_1().items_center().border_b_1().border_color(palette.border).child(tab).child(back))
        .child(div().flex_1().min_h_0().w_full().child(browser.clone()))
        .into_any_element(),
    )
  }

  /// Hides the native view unless its panel is what the window shows: it would otherwise lie over dialogs, menus and other pages.
  pub(super) fn sync_browser(&self, window: &mut Window, cx: &mut App) {
    let Some((browser, _)) = &self.browser else { return };
    let panel = match (&self.shown_chat, &self.composer) {
      (Some(chat), _) => chat.read(cx).side_open,
      (None, Some(composer)) => composer.side_open,
      (None, None) => false,
    };
    let covered = window.has_active_dialog(cx)
      || self.welcome_open
      || self.app_settings.is_some()
      || self.shown_chat.as_ref().is_some_and(|chat| chat.read(cx).preview.is_some());
    browser.read(cx).set_visible(panel && self.browser_on_screen && !covered);
  }
}
