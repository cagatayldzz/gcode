//! The browser beside a conversation: the system's own web view under a row with its address and tools. The view is a native one
//! laid over the window, so it is hidden whenever something of the app has to be drawn over it, and its menu is a native menu.
//! Only macOS has it; elsewhere an address opens in the system's browser.

use crate::menu::{Menu, MenuButton as _};
use crate::strings::{tr, trf};
use crate::theme::{colors, FONT_SIZE_SM};
use futures::{
  channel::mpsc::{unbounded, UnboundedSender},
  StreamExt as _,
};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{InputEvent, InputState},
    v_flex, ActiveTheme as _, Icon, IconName, Selectable as _, Sizable as _, WindowExt as _,
  },
  prelude::*,
  *,
};
use std::{path::PathBuf, rc::Rc};

/// What a paired phone sees of a tab and does on its page.
mod phone;

/// Keeping the sign-ins of pages across restarts.
#[cfg(target_os = "macos")]
pub mod sign_ins;

/// Run in the page to go back, forward and load again.
const BACK: &str = include_str!("browser/back.js");
const FORWARD: &str = include_str!("browser/forward.js");
const RELOAD: &str = include_str!("browser/reload.js");

/// A function that finds the next place of the words it is called with.
const FIND: &str = include_str!("browser/find.js");

/// Lays the drawing surface for marks over the page, or takes it away.
const ANNOTATE: &str = include_str!("browser/annotate.js");

/// A function that does what an assistant asks of the page: reading it and acting on its elements.
#[cfg(target_os = "macos")]
const AGENT: &str = include_str!("browser/agent.js");

/// How long a script of an assistant may take to answer.
#[cfg(target_os = "macos")]
const SCRIPT_LIMIT: std::time::Duration = std::time::Duration::from_secs(10);

/// Takes the toolbar of the marks out of the picture.
const HIDE_MARKS_BAR: &str = include_str!("browser/hide-marks-bar.js");

/// How often the sign-ins of the page on screen are kept, for a site that signs in without loading a page.
const KEEP_EVERY: std::time::Duration = std::time::Duration::from_secs(5);

/// The widths of the device toolbar: a phone and a tablet held upright.
const PHONE_WIDTH: f32 = 390.;
const TABLET_WIDTH: f32 = 820.;

actions!(
  browser,
  [
    FindOnPage,
    ReloadPage,
    OpenDevTools,
    OpenInNewWindow,
    MoveIntoApp,
    OpenInSystemBrowser,
    ZoomIn,
    ZoomOut,
    ActualSize,
    PhoneWidth,
    TabletWidth,
    FullWidth,
    ClearBrowsingData
  ]
);

/// What the window does for the browser.
pub(crate) enum BrowserEvent {
  /// A picture of the page is to go with the next message, with the words written about it.
  Attach(PathBuf, Option<String>),
  /// The page is to move into a window of its own.
  PopOut,
  /// The page is to move from its own window back into the app.
  PopIn,
  /// A change asked for in a design is to go into the message being written.
  Ask(String),
}

/// What the page tells about itself.
// Only the macOS web view reports these; without one the variants are matched but never made.
#[cfg_attr(not(target_os = "macos"), expect(dead_code))]
enum PageEvent {
  Address(String),
  Title(String),
  /// A page started to load.
  Loading,
  /// The page asked for a window of its own, for this address.
  NewWindow(String),
  /// The page was pressed.
  Pressed,
  /// A design asked for a change.
  Ask(String),
}

/// One tab of the browser.
pub(crate) struct Browser {
  address: Entity<InputState>,
  finder: Entity<InputState>,
  url: String,
  title: SharedString,
  zoom: f64,
  /// The width the page is shown at, as on a device; `None` fills the panel.
  width: Option<f32>,
  finding: bool,
  annotating: bool,
  /// What is written about the marks, to go with their picture.
  note: Entity<InputState>,
  /// The screenshot just taken, while the row that says what to do with it is shown.
  shot: Option<PathBuf>,
  focus: FocusHandle,
  view: Option<Rc<View>>,
  /// A page is on its way, so a script would still see the one before.
  loading: bool,
  /// Nothing listens at the address on this computer; said in place of the blank page the view would show.
  unreachable: bool,
  /// The tab fills a window of its own, which its menu no longer offers.
  pub(crate) own_window: bool,
  _probe: Task<()>,
  _page: Task<()>,
  _keeper: Task<()>,
  _typed: [Subscription; 3],
}

impl EventEmitter<BrowserEvent> for Browser {}

impl Browser {
  /// A tab showing `url`.
  pub fn new(url: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let address = cx.new(|cx| InputState::new(window, cx).placeholder(tr("browserAddress")).default_value(url.clone()));
    let finder = cx.new(|cx| InputState::new(window, cx).placeholder(tr("browserFindOnPage")));
    let entered = cx.subscribe_in(&address, window, |this, address, event: &InputEvent, window, cx| {
      if matches!(event, InputEvent::PressEnter { .. }) {
        let typed = address.read(cx).value().to_string();
        this.open(address_of(&typed), window, cx);
      }
    });
    let found = cx.subscribe_in(&finder, window, |this, finder, event: &InputEvent, window, cx| {
      if matches!(event, InputEvent::PressEnter { .. }) {
        let words = finder.read(cx).value().to_string();
        // The words go in as a quoted text, so that nothing typed here can run in the page.
        let argument = serde_json::Value::String(words).to_string();
        this.run(&format!("{}({argument})", FIND.trim_end()), window, cx);
      }
    });
    let note = cx.new(|cx| InputState::new(window, cx).placeholder(tr("browserDescribeChange")));
    let noted = cx.subscribe_in(&note, window, |this, _, event: &InputEvent, window, cx| {
      if matches!(event, InputEvent::PressEnter { .. }) {
        this.attach_marks(window, cx);
      }
    });
    let (sender, mut receiver) = unbounded();
    let view = View::build(&url, sender, cx.theme().background, window).map(Rc::new);
    let view = match view {
      Ok(view) => Some(view),
      Err(error) => {
        window.push_notification(crate::failure(error), cx);
        None
      }
    };
    let loaded_view = view.clone();
    let page = cx.spawn_in(window, async move |this, cx| {
      while let Some(event) = receiver.next().await {
        let loaded = matches!(event, PageEvent::Address(_));
        let alive = this.update_in(cx, |this, window, cx| {
          match event {
            PageEvent::Loading => this.loading = true,
            // One view is one page here, so a link for another window is followed in place.
            PageEvent::NewWindow(url) => this.open(url, window, cx),
            PageEvent::Address(url) => {
              this.loading = false;
              this.unreachable = false;
              // A new page has no marks on it.
              this.annotating = false;
              this.url.clone_from(&url);
              this.address.update(cx, |input, cx| input.set_value(url, window, cx));
            }
            PageEvent::Title(title) => this.title = title.into(),
            // The page has the keyboard now. Its shortcuts are offered to the focused element of the window first, so the focus
            // leaves any field: with none taking them, they reach the Edit menu and through it the page.
            PageEvent::Pressed => this.focus.focus(window, cx),
            PageEvent::Ask(text) => cx.emit(BrowserEvent::Ask(text)),
          }
          cx.notify();
        });
        if alive.is_err() {
          break;
        }
        // A sign-in usually ends in a page load. Outside the update above, as keeping it runs the main run loop.
        if let Some(view) = loaded_view.as_ref().filter(|_| loaded) {
          view.keep_sign_ins();
        }
      }
    });
    // Some sites sign in without loading a page, so the page on screen is also looked after from time to time. It ends at the first
    // failure: a call that WebKit does not answer holds up the interface for a second.
    let kept_view = view.clone();
    let keeper = cx.spawn(async move |_, cx| {
      let Some(view) = kept_view else { return };
      loop {
        cx.background_executor().timer(KEEP_EVERY).await;
        if view.shown() && !view.keep_sign_ins() {
          break;
        }
      }
    });
    let mut this = Self {
      address,
      finder,
      url,
      title: SharedString::default(),
      zoom: 1.,
      width: None,
      finding: false,
      annotating: false,
      note,
      shot: None,
      focus: cx.focus_handle(),
      view,
      loading: true,
      unreachable: false,
      own_window: false,
      _probe: Task::ready(()),
      _page: page,
      _keeper: keeper,
      _typed: [entered, found, noted],
    };
    this.probe(window, cx);
    this
  }

  /// Looks whether anything listens at an address of this computer. The view shows a failed load as an empty page, which says
  /// nothing about a development server that is not running.
  fn probe(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.unreachable = false;
    let Some(host) = local_address(&self.url) else {
      self._probe = Task::ready(());
      return;
    };
    self._probe = cx.spawn_in(window, async move |this, cx| {
      let listening = cx.background_executor().spawn(async move { listens(&host) }).await;
      let _ = this.update(cx, |this, cx| {
        this.unreachable = !listening;
        if this.unreachable {
          this.loading = false;
          this.set_visible(false);
        }
        cx.notify();
      });
    });
  }

  /// What the tab is called: the page's title, else its address.
  pub fn title(&self) -> SharedString {
    if self.title.is_empty() {
      self.url.clone().into()
    } else {
      self.title.clone()
    }
  }

  /// The address it is on.
  pub fn url(&self) -> &str {
    &self.url
  }

  /// Goes to `url`.
  pub fn open(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(Err(error)) = self.view.as_ref().map(|view| view.load(&url)) {
      window.push_notification(crate::failure(error), cx);
    }
    self.loading = true;
    self.url.clone_from(&url);
    self.address.update(cx, |input, cx| input.set_value(url, window, cx));
    self.probe(window, cx);
    cx.notify();
  }

  /// Shows or hides the native view. The window says when it is covered or off screen.
  pub fn set_visible(&self, visible: bool) {
    if let Some(view) = &self.view {
      view.set_visible(visible && !self.unreachable);
    }
  }

  /// Whether a page is still on its way.
  #[cfg(target_os = "macos")]
  pub(crate) fn loading(&self) -> bool {
    self.loading
  }

  /// Whether nothing listens at the address.
  #[cfg(target_os = "macos")]
  pub(crate) fn unreachable(&self) -> bool {
    self.unreachable
  }

  /// Runs a script in the page and gives its value as JSON; empty when the script failed.
  #[cfg(target_os = "macos")]
  fn evaluate(&self, script: &str, cx: &App) -> Task<Result<String, String>> {
    let Some(view) = &self.view else { return Task::ready(Err(tr("browserPageShownFailed").to_string())) };
    let answer = view.evaluate(script);
    let timer = cx.background_executor().timer(SCRIPT_LIMIT);
    cx.foreground_executor().spawn(async move {
      let answer = answer?;
      match futures::future::select(answer, timer).await {
        futures::future::Either::Left((Ok(value), _)) => Ok(value),
        _ => Err("The page did not answer; it may still be loading.".to_string()),
      }
    })
  }

  /// Does one thing an assistant asked of the page (see `browser/agent.js`) and gives its answer.
  #[cfg(target_os = "macos")]
  pub(crate) fn act(&self, request: &serde_json::Value, cx: &App) -> Task<Result<String, String>> {
    let answer = self.evaluate(&format!("{}({request})", AGENT.trim_end()), cx);
    cx.foreground_executor().spawn(async move {
      let value: serde_json::Value = serde_json::from_str(&answer.await?).map_err(|_| "The page could not be read.".to_string())?;
      match value.get("error").and_then(serde_json::Value::as_str) {
        Some(error) => Err(error.to_string()),
        None => Ok(value.get("ok").and_then(serde_json::Value::as_str).unwrap_or_default().to_string()),
      }
    })
  }

  /// Goes back, forward or loads the page again.
  #[cfg(target_os = "macos")]
  pub(crate) fn travel(&mut self, action: &str, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
    let script = match action {
      "back" => BACK,
      "forward" => FORWARD,
      "reload" => RELOAD,
      _ => return Err(format!("Unknown action: {action}")),
    };
    self.run(script, window, cx);
    Ok(())
  }

  /// Saves a picture of the page for an assistant and gives its path. Only what is on screen can be pictured, and only with the
  /// window in front: otherwise the picture would be of whatever covers it.
  #[cfg(target_os = "macos")]
  pub(crate) fn picture(&self, window: &Window, cx: &App) -> Task<Result<String, String>> {
    let view = self.view.as_ref().filter(|view| view.shown() && window.is_window_active());
    let Some(page) = view.and_then(|view| view.on_screen(window, cx)) else {
      return Task::ready(Err("The tab is not on screen in front. Use `snapshot` or `read`, or ask the user to show it.".into()));
    };
    let (folder, file) = picture_file();
    cx.background_executor().spawn(async move {
      capture_region(page, &folder, &file)?;
      Ok(file.display().to_string())
    })
  }

  /// Takes the keyboard back from the page. A click the application receives is outside the page, so typing belongs to it again.
  pub fn release_keyboard(&self) {
    if let Some(view) = &self.view {
      view.release_keyboard();
    }
  }

  /// Runs a script in the page, and says when it cannot.
  fn run(&mut self, script: &str, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(Err(error)) = self.view.as_ref().map(|view| view.run(script)) {
      window.push_notification(crate::failure(error), cx);
    }
  }

  /// Changes the size of the page's text and pictures.
  fn zoom_to(&mut self, zoom: f64, window: &mut Window, cx: &mut Context<Self>) {
    self.zoom = zoom.clamp(0.5, 3.);
    if let Some(Err(error)) = self.view.as_ref().map(|view| view.zoom(self.zoom)) {
      window.push_notification(crate::failure(error), cx);
    }
  }

  /// Takes a picture of the page as it is on screen, marks included, and then does `then` with its file.
  fn capture(
    &mut self,
    window: &mut Window,
    cx: &mut Context<Self>,
    then: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
  ) {
    let Some(view) = self.view.clone() else { return };
    let (folder, file) = picture_file();
    cx.spawn_in(window, async move |this, cx| {
      // The page draws the change to its marks before its picture is taken.
      cx.background_executor().timer(std::time::Duration::from_millis(120)).await;
      let Ok(Some(page)) = this.update_in(cx, |_, window, cx| view.on_screen(window, cx)) else { return };
      let target = file.clone();
      let taken = cx.background_executor().spawn(async move { capture_region(page, &folder, &target) }).await;
      let _ = this.update_in(cx, |this, window, cx| match taken {
        Ok(()) => then(this, file, window, cx),
        Err(error) => window.push_notification(crate::failure(error), cx),
      });
    })
    .detach();
  }

  /// Keeps a screenshot and asks what to do with it.
  fn take_screenshot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.shot = None;
    self.capture(window, cx, |this, file, _, cx| {
      this.shot = Some(file);
      cx.notify();
    });
  }

  /// Sends a picture of the marked page, with what was written about it, to the message being written, and takes the marks away.
  fn attach_marks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let note = self.note.read(cx).value().trim().to_string();
    self.run(HIDE_MARKS_BAR, window, cx);
    self.capture(window, cx, move |this, file, window, cx| {
      this.stop_marking(window, cx);
      this.note.update(cx, |input, cx| input.set_value("", window, cx));
      cx.emit(BrowserEvent::Attach(file, (!note.is_empty()).then_some(note)));
    });
  }

  /// Takes the marks and their toolbar off the page.
  fn stop_marking(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.annotating {
      self.annotating = false;
      // The script takes away what it laid over the page when it runs again.
      self.run(ANNOTATE, window, cx);
      cx.notify();
    }
  }

  /// The row under the tools that says a screenshot was taken and offers what to do with it.
  fn shot_row(&self, path: PathBuf, cx: &mut Context<Self>) -> Div {
    let (copied, revealed, attached) = (path.clone(), path.clone(), path);
    h_flex()
      .flex_none()
      .flex_wrap()
      .px_2()
      .pb_2()
      .gap_1()
      .items_center()
      .child(Icon::empty().path("icons/circle-check.svg").size_4().flex_none().text_color(cx.theme().success))
      .child(div().flex_1().min_w_24().text_size(FONT_SIZE_SM).child(tr("browserScreenshotSaved")))
      .child(
        Button::new("browser-shot-copy")
          .small()
          .outline()
          .label(tr("commonCopyPath"))
          .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copied.display().to_string()))),
      )
      .child(
        Button::new("browser-shot-reveal").small().outline().label(tr("commonRevealInFinder")).on_click(move |_, _, cx| cx.reveal_path(&revealed)),
      )
      .child(Button::new("browser-shot-attach").small().primary().label(tr("browserAttachToChat")).on_click(cx.listener(move |this, _, _, cx| {
        this.shot = None;
        cx.emit(BrowserEvent::Attach(attached.clone(), None));
        cx.notify();
      })))
      .child(Button::new("browser-shot-close").ghost().xsmall().icon(IconName::Close).accessibility_label(tr("commonDismiss")).on_click(cx.listener(
        |this, _, _, cx| {
          this.shot = None;
          cx.notify();
        },
      )))
  }

  /// The menu of the tab. The system draws it, so that it shows over the page.
  fn tab_menu(&self, menu: Menu) -> Menu {
    let zoom = trf("browserActualSize", &[&((self.zoom * 100.).round())]);
    // Its commands are heard where the keyboard is.
    let mut menu = menu
      .action_context(self.focus.clone())
      .menu(tr("browserFindOnPage2"), Box::new(FindOnPage))
      .menu(tr("browserReload"), Box::new(ReloadPage))
      .menu(tr("browserOpenDevtools"), Box::new(OpenDevTools));
    // The same place in the menu moves the page out, or back from the window it has of its own.
    menu = if self.own_window {
      menu.menu(tr("browserMoveIntoApp"), Box::new(MoveIntoApp))
    } else {
      menu.menu(tr("browserOpenWindow"), Box::new(OpenInNewWindow))
    };
    menu
      .menu(tr("browserOpenSystem"), Box::new(OpenInSystemBrowser))
      .separator()
      .menu_with_check(tr("browserPhoneWidth"), self.width == Some(PHONE_WIDTH), Box::new(PhoneWidth))
      .menu_with_check(tr("browserTabletWidth"), self.width == Some(TABLET_WIDTH), Box::new(TabletWidth))
      .menu_with_check(tr("browserFullWidth"), self.width.is_none(), Box::new(FullWidth))
      .separator()
      .menu(tr("browserZoomIn"), Box::new(ZoomIn))
      .menu(tr("browserZoomOut"), Box::new(ZoomOut))
      .menu(zoom, Box::new(ActualSize))
      .separator()
      .menu(tr("browserClearCookies"), Box::new(ClearBrowsingData))
  }

  /// Whether the tab shows a design canvas, which has no address to type and no history.
  pub(crate) fn is_design(&self) -> bool {
    crate::design::root_of(&self.url).is_some()
  }

  /// The row with the history buttons, the address and the tools.
  fn toolbar(&self, cx: &mut Context<Self>) -> Div {
    let button = |id: &'static str, icon: &'static str, label: &'static str| {
      // No tooltips here: one would open under the row, where the page covers it.
      Button::new(id).ghost().small().size_7().rounded_md().cursor_pointer().icon(Icon::empty().path(icon)).accessibility_label(label)
    };
    // A canvas keeps only the tools that send what is on it to the conversation.
    let design = self.is_design();
    h_flex()
      .flex_none()
      .h_10()
      .px_2()
      .gap_1()
      .items_center()
      .when(design, |row| row.child(div().flex_1().min_w_0().truncate().px_1().child(tr("commonDesign"))))
      .when(!design, |row| {
        row
          .child(
            button("browser-back", "icons/arrow-up.svg", tr("commonBack"))
              .icon(IconName::ArrowLeft)
              .on_click(cx.listener(|this, _, window, cx| this.run(BACK, window, cx))),
          )
          .child(
            button("browser-forward", "icons/arrow-up.svg", tr("browserForward"))
              .icon(IconName::ArrowRight)
              .on_click(cx.listener(|this, _, window, cx| this.run(FORWARD, window, cx))),
          )
          .child(
            button("browser-reload", "icons/rotate-cw.svg", tr("browserReload"))
              .on_click(cx.listener(|this, _, window, cx| this.run(RELOAD, window, cx))),
          )
          .child(div().flex_1().min_w_0().child(crate::components::soft_input(&self.address, cx).small()))
      })
      .child(button("browser-annotate", "icons/pencil.svg", tr("browserMarkUpThePage")).selected(self.annotating).on_click(cx.listener(
        |this, _, window, cx| {
          this.annotating = !this.annotating;
          this.run(ANNOTATE, window, cx);
          cx.notify();
        },
      )))
      .child(
        button("browser-capture", "icons/camera.svg", tr("browserScreenshot"))
          .on_click(cx.listener(|this, _, window, cx| this.take_screenshot(window, cx))),
      )
      .child({
        let browser = cx.entity().downgrade();
        button("browser-menu", "icons/ellipsis.svg", tr("commonMore")).native_dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, cx| {
          let Some(browser) = browser.upgrade() else { return menu };
          browser.read(cx).tab_menu(menu)
        })
      })
  }
}

impl Render for Browser {
  /// The tools, the find row while it is open, and the room the native view is laid over.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let finder = self.finding.then(|| {
      h_flex()
        .flex_none()
        .px_2()
        .pb_1()
        .gap_1()
        .items_center()
        .child(div().flex_1().child(crate::components::soft_input(&self.finder, cx).small()))
        .child(Button::new("browser-find-close").tooltip(tr("browserCloseFind")).ghost().xsmall().icon(IconName::Close).on_click(cx.listener(
          |this, _, _, cx| {
            this.finding = false;
            cx.notify();
          },
        )))
    });
    let page = match &self.view {
      Some(_) if self.unreachable => v_flex()
        .p_4()
        .gap_2()
        .items_start()
        .text_size(FONT_SIZE_SM)
        .child(div().text_color(muted).child(trf("browserNothingListening", &[&self.url])))
        .child(Button::new("browser-retry").small().outline().label(tr("browserTryAgain")).on_click(cx.listener(|this, _, window, cx| {
          this.open(this.url.clone(), window, cx);
        })))
        .into_any_element(),
      Some(view) => {
        let view = view.clone();
        // The room the page takes is measured each frame, and the native view follows it.
        canvas(move |bounds, _, _| view.set_bounds(bounds), |_, _, _, _| {}).size_full().into_any_element()
      }
      None => div().p_4().text_size(FONT_SIZE_SM).text_color(muted).child(tr("browserPageShownFailed")).into_any_element(),
    };
    v_flex()
      .key_context("Browser")
      .track_focus(&self.focus)
      .size_full()
      .on_action(cx.listener(|this, _: &FindOnPage, window, cx| {
        this.finding = true;
        this.finder.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
      }))
      .on_action(cx.listener(|this, _: &ReloadPage, window, cx| this.run(RELOAD, window, cx)))
      .on_action(cx.listener(|this, _: &OpenDevTools, _, _| {
        if let Some(view) = &this.view {
          view.open_devtools();
        }
      }))
      .on_action(cx.listener(|_, _: &OpenInNewWindow, _, cx| cx.emit(BrowserEvent::PopOut)))
      .on_action(cx.listener(|_, _: &MoveIntoApp, _, cx| cx.emit(BrowserEvent::PopIn)))
      .on_action(cx.listener(|this, _: &OpenInSystemBrowser, _, cx| cx.open_url(&this.url)))
      .on_action(cx.listener(|this, _: &ZoomIn, window, cx| this.zoom_to(this.zoom + 0.1, window, cx)))
      .on_action(cx.listener(|this, _: &ZoomOut, window, cx| this.zoom_to(this.zoom - 0.1, window, cx)))
      .on_action(cx.listener(|this, _: &ActualSize, window, cx| this.zoom_to(1., window, cx)))
      .on_action(cx.listener(|this, _: &PhoneWidth, _, cx| {
        this.width = Some(PHONE_WIDTH);
        cx.notify();
      }))
      .on_action(cx.listener(|this, _: &TabletWidth, _, cx| {
        this.width = Some(TABLET_WIDTH);
        cx.notify();
      }))
      .on_action(cx.listener(|this, _: &FullWidth, _, cx| {
        this.width = None;
        cx.notify();
      }))
      .on_action(cx.listener(|this, _: &ClearBrowsingData, window, cx| {
        if let Some(Err(error)) = this.view.as_ref().map(|view| view.clear()) {
          window.push_notification(crate::failure(error), cx);
        }
        this.run(RELOAD, window, cx);
      }))
      .child(self.toolbar(cx))
      .children(finder)
      .children(self.shot.clone().map(|path| self.shot_row(path, cx)))
      .child(
        h_flex()
          .flex_1()
          .min_h_0()
          .w_full()
          .justify_center()
          .border_t_1()
          .border_color(palette.border)
          // The native view would cover the line that resizes the panel, so the page starts a little inside it.
          .pl_2()
          .child(div().h_full().w_full().when_some(self.width, |page, width| page.max_w(px(width))).child(page)),
      )
      .children(self.annotating.then(|| {
        h_flex()
          .flex_none()
          .p_2()
          .gap_2()
          .items_center()
          .border_t_1()
          .border_color(palette.border)
          .child(div().flex_1().min_w_0().child(crate::components::soft_input(&self.note, cx).small()))
          .child(
            Button::new("browser-marks-attach")
              .small()
              .primary()
              .label(tr("commonAttach"))
              .on_click(cx.listener(|this, _, window, cx| this.attach_marks(window, cx))),
          )
      }))
  }
}

/// What was typed as an address: an address as it is, a bare host or port with `http://` in front.
pub(crate) fn address_of(typed: &str) -> String {
  let typed = typed.trim();
  if typed.starts_with("http://") || typed.starts_with("https://") {
    typed.to_string()
  } else if !typed.is_empty() && typed.bytes().all(|byte| byte.is_ascii_digit()) {
    format!("http://localhost:{typed}")
  } else {
    format!("http://{typed}")
  }
}

/// The folder pictures of pages are kept in and a new file there.
fn picture_file() -> (PathBuf, PathBuf) {
  let folder = ws_storage::data_dir().join("attachments");
  let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.as_nanos());
  let file = folder.join(format!("{stamp}-page.png"));
  (folder, file)
}

/// The host and port of an address that points at this computer.
pub fn local_address(url: &str) -> Option<String> {
  let rest = url.strip_prefix("http://").or_else(|| url.strip_prefix("https://"))?;
  let host = rest.split(['/', '?', '#']).next()?;
  let (name, port) = match host.rsplit_once(':') {
    Some((name, port)) if port.parse::<u16>().is_ok() => (name, port),
    _ => (host, if url.starts_with("https://") { "443" } else { "80" }),
  };
  matches!(name, "localhost" | "127.0.0.1" | "0.0.0.0" | "[::1]").then(|| format!("{name}:{port}"))
}

/// Whether a connection to any address of `host` is taken.
fn listens(host: &str) -> bool {
  use std::net::ToSocketAddrs as _;
  let Ok(mut addresses) = host.to_socket_addrs() else { return false };
  addresses.any(|address| std::net::TcpStream::connect_timeout(&address, std::time::Duration::from_secs(1)).is_ok())
}

/// Saves a picture of the given part of the screen with the system's own program.
fn capture_region(region: Bounds<Pixels>, folder: &std::path::Path, file: &std::path::Path) -> Result<(), String> {
  std::fs::create_dir_all(folder).map_err(|error| trf("browserKeepScreenshotFailed", &[&error]))?;
  let numbers = [region.origin.x, region.origin.y, region.size.width, region.size.height].map(|value| f32::from(value).round() as i32);
  let area = format!("-R{},{},{},{}", numbers[0], numbers[1], numbers[2], numbers[3]);
  let invocation = ws_process::Invocation::new("screencapture")
    .args(["-x".to_string(), area, file.display().to_string()])
    .timeout(std::time::Duration::from_secs(10))
    .label(tr("browserTakePicturePage"));
  let output = ws_process::run(&invocation, None).map_err(|error| error.to_string())?;
  match output.success && file.is_file() {
    true => Ok(()),
    false => Err(tr("browserScreenshotNot").to_string()),
  }
}

#[cfg(target_os = "macos")]
use native::View;

/// The system's web view, through `wry`.
#[cfg(target_os = "macos")]
mod native {
  use super::{PageEvent, UnboundedSender};
  use crate::strings::trf;
  use futures::channel::oneshot;
  use gpui_kit::{App, Bounds, Hsla, Pixels, Window};
  use wry::{
    dpi::{LogicalPosition, LogicalSize},
    NewWindowResponse, PageLoadEvent, Rect, WebView, WebViewBuilder,
  };

  /// The white background a page without one of its own expects.
  const CANVAS: &str = include_str!("browser/canvas.js");

  /// Thin scrollbars for every page, like the window's own.
  const SCROLLBAR: &str = include_str!("browser/scrollbar.js");

  /// Reports each press on the page, so that the window's focus can follow it there.
  const PRESSED: &str = include_str!("browser/pressed.js");

  /// Keeps pages from offering passkeys, which the view cannot complete.
  const PASSKEYS: &str = include_str!("browser/passkeys.js");

  /// The view and where it was last put, in the window's coordinates.
  pub(super) struct View {
    web: WebView,
    at: std::cell::Cell<Bounds<Pixels>>,
    shown: std::cell::Cell<bool>,
  }

  impl View {
    /// A hidden view over `window`, loading `url`; it shows once it has been given its place.
    pub fn build(url: &str, events: UnboundedSender<PageEvent>, background: Hsla, window: &mut Window) -> Result<Self, String> {
      let titled = events.clone();
      let pressed = events.clone();
      let opened = events.clone();
      let color = gpui_kit::Rgba::from(background);
      let byte = |value: f32| (value * 255.).round() as u8;
      // A design is served by a scheme of its own, which no other view has. Its downloads go to the system's folder for them.
      let design = crate::design::root_of(url);
      let canvas = design.is_some();
      let mut builder = WebViewBuilder::new();
      if let Some(root) = design {
        let asked = events.clone();
        builder = builder.with_asynchronous_custom_protocol("design".into(), move |_, request, responder| {
          let (root, asked) = (root.clone(), asked.clone());
          // A design can be many megabytes, so it is not read or written on the interface thread.
          std::thread::spawn(move || {
            let query = request.uri().query().unwrap_or_default();
            let answer = match crate::design::asked(query, request.body()) {
              Some(text) => {
                let _ = asked.unbounded_send(PageEvent::Ask(text));
                crate::design::Answer { status: 200, mime: "text/plain", body: Vec::new() }
              }
              None => crate::design::respond(&root, request.uri().path(), query, request.body()),
            };
            let response = wry::http::Response::builder().status(answer.status).header("Content-Type", answer.mime);
            if let Ok(response) = response.body(std::borrow::Cow::Owned(answer.body)) {
              responder.respond(response);
            }
          });
        });
      }
      let web = builder
        .with_url(url)
        // A tab an assistant opens off screen is laid out like a desktop window until it is given its place.
        .with_bounds(Rect { position: LogicalPosition::new(0., 0.).into(), size: LogicalSize::new(1280., 800.).into() })
        .with_new_window_req_handler(move |url, _| {
          if url.starts_with("http://") || url.starts_with("https://") {
            let _ = opened.unbounded_send(PageEvent::NewWindow(url));
          }
          NewWindowResponse::Deny
        })
        .with_initialization_script(SCROLLBAR)
        .with_initialization_script(CANVAS)
        // In frames too: sign-in forms are often embedded in one.
        .with_initialization_script_for_main_only(PASSKEYS, false)
        // In frames too: a press inside one gives the page the keyboard just the same.
        .with_initialization_script_for_main_only(PRESSED, false)
        // The only message a page can send is that it was pressed, whatever it says.
        .with_ipc_handler(move |_| {
          let _ = pressed.unbounded_send(PageEvent::Pressed);
        })
        // Shown until the page paints and at the edge while the window is resized, instead of white.
        .with_background_color((byte(color.r), byte(color.g), byte(color.b), 255))
        // A view that takes the keyboard when it is made keeps it even while hidden, and nothing else can be typed in.
        .with_focused(false)
        .with_visible(false)
        .with_devtools(true)
        // Pages only: a link must not hand a file or another program's address to the system.
        .with_navigation_handler(move |url| {
          url.starts_with("http://") || url.starts_with("https://") || url == "about:blank" || (canvas && url.starts_with("design://"))
        })
        .with_on_page_load_handler(move |event, url| {
          let _ = events.unbounded_send(match event {
            PageLoadEvent::Started => PageEvent::Loading,
            PageLoadEvent::Finished => PageEvent::Address(url),
          });
        })
        .with_document_title_changed_handler(move |title| {
          let _ = titled.unbounded_send(PageEvent::Title(title));
        })
        .build_as_child(window)
        .map_err(|error| trf("browserOpenBrowserFailed", &[&error]))?;
      ws_activity::record("browser", || format!("opened {url}"));
      Ok(Self { web, at: Default::default(), shown: Default::default() })
    }

    /// Loads an address.
    pub fn load(&self, url: &str) -> Result<(), String> {
      self.web.load_url(url).map_err(|error| error.to_string())
    }

    /// Runs a script in the page.
    pub fn run(&self, script: &str) -> Result<(), String> {
      self.web.evaluate_script(script).map_err(|error| error.to_string())
    }

    /// Runs a script in the page; its value arrives as JSON.
    pub fn evaluate(&self, script: &str) -> Result<oneshot::Receiver<String>, String> {
      let (sender, answer) = oneshot::channel();
      // The system calls back once, but the signature allows more.
      let sender = std::sync::Mutex::new(Some(sender));
      self
        .web
        .evaluate_script_with_callback(script, move |value| {
          if let Some(sender) = sender.lock().ok().and_then(|mut sender| sender.take()) {
            let _ = sender.send(value);
          }
        })
        .map_err(|error| error.to_string())?;
      Ok(answer)
    }

    /// Whether the view is on screen.
    pub fn shown(&self) -> bool {
      self.shown.get()
    }

    /// The number the system knows the view's window by, and where in that window the view is.
    pub fn in_window(&self) -> (isize, Bounds<Pixels>) {
      use wry::WebViewExtMacOS as _;
      (self.web.ns_window().windowNumber(), self.at.get())
    }

    /// Scales the page.
    pub fn zoom(&self, factor: f64) -> Result<(), String> {
      self.web.zoom(factor).map_err(|error| error.to_string())
    }

    /// Makes the sign-ins of pages last beyond this run of the app (see `sign_ins`); `false` when that failed. Call it from a task,
    /// outside any update.
    pub fn keep_sign_ins(&self) -> bool {
      super::sign_ins::keep(&self.web).inspect_err(|error| ws_activity::error("browser", || format!("could not keep sign-ins: {error}"))).is_ok()
    }

    /// Forgets cookies, caches and stored data.
    pub fn clear(&self) -> Result<(), String> {
      self.web.clear_all_browsing_data().map_err(|error| error.to_string())
    }

    /// Opens the web inspector.
    pub fn open_devtools(&self) {
      self.web.open_devtools();
    }

    /// Shows or hides the view. A failure leaves it as it was, which the next frame tries again.
    pub fn set_visible(&self, visible: bool) {
      if let Err(error) = self.web.set_visible(visible) {
        ws_activity::error("browser", || format!("could not show or hide the page: {error}"));
        return;
      }
      if self.shown.replace(visible) != visible {
        ws_activity::record("browser", || format!("page {}", if visible { "shown" } else { "hidden" }));
        // A page that had the keyboard does not give it up by being hidden.
        if !visible {
          self.release_keyboard();
        }
      }
    }

    /// Gives the keyboard to the window's own view.
    pub fn release_keyboard(&self) {
      if let Err(error) = self.web.focus_parent() {
        ws_activity::error("browser", || format!("could not take the keyboard back from the page: {error}"));
      }
    }

    /// Puts the view over `bounds` of the window.
    pub fn set_bounds(&self, bounds: Bounds<Pixels>) {
      if self.at.get() == bounds {
        return;
      }
      self.at.set(bounds);
      let _ = self.web.set_bounds(Rect {
        position: LogicalPosition::new(f32::from(bounds.origin.x) as f64, f32::from(bounds.origin.y) as f64).into(),
        size: LogicalSize::new(f32::from(bounds.size.width) as f64, f32::from(bounds.size.height) as f64).into(),
      });
    }

    /// Where the view is on the screen, as `screencapture` counts: from the top left of the main display.
    pub fn on_screen(&self, window: &Window, cx: &App) -> Option<Bounds<Pixels>> {
      let at = self.at.get();
      let display = window.display(cx).map(|display| display.bounds().origin.x).unwrap_or_default();
      let origin = window.bounds().origin;
      Some(Bounds::new(gpui_kit::point(origin.x + display + at.origin.x, origin.y + at.origin.y), at.size))
    }
  }
}

/// Without a web view an address opens in the system's browser.
#[cfg(not(target_os = "macos"))]
struct View;

#[cfg(not(target_os = "macos"))]
impl View {
  /// There is none to build.
  fn build(_: &str, _: UnboundedSender<PageEvent>, _: Hsla, _: &mut Window) -> Result<Self, String> {
    Err(tr("browserBuiltBrowser").to_string())
  }

  /// Nothing to load.
  fn load(&self, _: &str) -> Result<(), String> {
    Ok(())
  }

  /// Nothing to run.
  fn run(&self, _: &str) -> Result<(), String> {
    Ok(())
  }

  /// Nothing to scale.
  fn zoom(&self, _: f64) -> Result<(), String> {
    Ok(())
  }

  /// Never on screen.
  fn shown(&self) -> bool {
    false
  }

  /// Nothing to keep.
  fn keep_sign_ins(&self) -> bool {
    true
  }

  /// Nothing to forget.
  fn clear(&self) -> Result<(), String> {
    Ok(())
  }

  /// No inspector.
  fn open_devtools(&self) {}

  /// Nothing to show.
  fn set_visible(&self, _: bool) {}

  /// No keyboard to give back.
  fn release_keyboard(&self) {}

  /// Nothing to place.
  fn set_bounds(&self, _: Bounds<Pixels>) {}

  /// Nowhere on screen.
  fn on_screen(&self, _: &Window, _: &App) -> Option<Bounds<Pixels>> {
    None
  }
}
