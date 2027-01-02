//! The device pane: the simulator's device list in the second editor group, and the one-time setup that comes before it.

use super::browser_pane::BrowserPlace;
use super::*;
use crate::components::KeyboardStop as _;
use crate::strings::{tr, trf};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::component::stepper::{Stepper, StepperItem};

/// What a check of one platform found: still running, available (with a line to show), or missing (with the reason).
#[derive(Clone, PartialEq)]
enum Support {
  Checking,
  Ready(SharedString),
  Missing(SharedString),
}

/// The steps of the setup, in order.
const STEPS: [&str; 3] = ["Device hub", "Simulators", "Ready"];

/// The setup of the devices, as a dialog of three steps: the hub is switched on, the platforms are checked, and the pane opens.
struct DeviceSetup {
  workspace: WeakEntity<Workspace>,
  /// The step on screen, from 0.
  step: usize,
  /// Whether the device hub is switched on; the setup cannot go on while it is off.
  hub: bool,
  ios: Support,
  android: Support,
}

impl DeviceSetup {
  /// A setup at its first step, with the platforms not checked yet.
  fn new(workspace: WeakEntity<Workspace>) -> Self {
    Self { workspace, step: 0, hub: true, ios: Support::Checking, android: Support::Checking }
  }

  /// Looks for Xcode's simulator tool and the Android emulator off the interface thread, and shows what was found.
  fn check(&mut self, cx: &mut Context<Self>) {
    self.ios = Support::Checking;
    self.android = Support::Checking;
    cx.notify();
    let work = cx.background_executor().spawn(async { (ios_support(), android_support()) });
    cx.spawn(async move |this, cx| {
      let (ios, android) = work.await;
      let _ = this.update(cx, |this, cx| {
        (this.ios, this.android) = (ios, android);
        cx.notify();
      });
    })
    .detach();
  }

  /// Moves to another step; the platforms are checked when their step comes up.
  fn go(&mut self, step: usize, cx: &mut Context<Self>) {
    self.step = step;
    if step == 1 {
      self.check(cx);
    }
    cx.notify();
  }

  /// The steps of the setup: a check stands for the number of a step that is behind.
  fn steps(&self) -> Stepper {
    Stepper::new("device-setup-steps").small().selected_index(self.step).items(STEPS.iter().enumerate().map(|(position, name)| {
      let item = StepperItem::new().child(tr(name));
      if position < self.step {
        item.icon(IconName::Check)
      } else {
        item
      }
    }))
  }

  /// A platform's card: a mark for what the check found, its name and the line under it.
  fn platform_card(&self, name: &'static str, support: &Support, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    let (mark, line, tone) = match support {
      Support::Checking => (Spinner::new().xsmall().into_any_element(), SharedString::from(tr("commonChecking")), theme.muted_foreground),
      Support::Ready(line) => {
        (Icon::new(IconName::Check).size_4().text_color(theme.success).into_any_element(), line.clone(), theme.muted_foreground)
      }
      Support::Missing(line) => {
        (Icon::empty().path("icons/circle-alert.svg").size_4().text_color(theme.warning).into_any_element(), line.clone(), theme.muted_foreground)
      }
    };
    h_flex()
      .w_full()
      .gap_3()
      .p_3()
      .items_start()
      .rounded_md()
      .border_1()
      .border_color(colors(cx).border)
      .child(div().pt_0p5().flex_none().child(mark))
      .child(v_flex().min_w_0().child(Label::new(name).font_weight(FontWeight::SEMIBOLD)).child(div().text_sm().text_color(tone).child(line)))
  }
}

impl Render for DeviceSetup {
  /// The dialog's whole body: heading, stepper, the step's content and the buttons.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let theme = cx.theme().clone();
    let muted = theme.muted_foreground;
    let this = cx.entity();
    let body = match self.step {
      0 => v_flex()
        .gap_3()
        .child(Label::new(tr("deviceEnableDeviceHub")).font_weight(FontWeight::SEMIBOLD))
        .child(
          h_flex()
            .gap_4()
            .items_start()
            .justify_between()
            .child(
              div()
                .flex_1()
                // Without it a flex child is as wide as its text on one line, which ran out of the dialog.
                .min_w_0()
                .text_color(muted)
                .child(tr("deviceOpenSimulators")),
            )
            .child(Switch::new("device-hub").accessibility_label(tr("devicePaneDeviceHub")).checked(self.hub).on_change({
              let this = this.clone();
              move |value, _, cx| {
                this.update(cx, |this, cx| {
                  this.hub = *value;
                  cx.notify();
                })
              }
            })),
        )
        .when(self.hub, |body| {
          body.child(
            h_flex()
              .gap_2()
              .items_center()
              .child(Icon::new(IconName::Check).size_4().text_color(theme.success))
              .child(div().text_sm().text_color(muted).child(tr("deviceDeviceHubReady"))),
          )
        })
        .into_any_element(),
      1 => {
        // A check in flight locks the button, so a second one cannot be started over it.
        let checking = self.ios == Support::Checking || self.android == Support::Checking;
        v_flex()
          .gap_3()
          // Checking again is a minor action on this section: it sits with the heading and leaves the footer's buttons the weight.
          .child(
            h_flex().gap_2().items_center().justify_between().child(Label::new(tr("deviceCheckSimulator")).font_weight(FontWeight::SEMIBOLD)).child(
              Button::new("device-check-again")
                .ghost()
                .small()
                .icon(Icon::empty().path("icons/rotate-cw.svg"))
                .label(tr("commonCheckAgain"))
                .loading(checking)
                .disabled(checking)
                .on_click({
                  let this = this.clone();
                  move |_, _, cx| this.update(cx, |this, cx| this.check(cx))
                }),
            ),
          )
          .child(self.platform_card("iOS", &self.ios, cx))
          .child(self.platform_card(tr("commonAndroid"), &self.android, cx))
          .child(div().text_sm().text_color(muted).child(tr("deviceCanUseEither")))
          .into_any_element()
      }
      _ => v_flex()
        .gap_3()
        .child(Label::new(tr("deviceEverythingSetUp")).font_weight(FontWeight::SEMIBOLD))
        .child(div().text_color(muted).child(tr("deviceDevicesOpen")))
        .into_any_element(),
    };
    let last = self.step + 1 == STEPS.len();
    let workspace = self.workspace.clone();
    let footer = DialogFooter::new()
      .child(Button::new("device-setup-back").label(if self.step == 0 { tr("commonCancel") } else { tr("commonBack") }).on_click({
        let this = this.clone();
        move |_, window, cx| {
          let step = this.read(cx).step;
          if step == 0 {
            window.close_dialog(cx);
          } else {
            this.update(cx, |this, cx| this.go(step - 1, cx));
          }
        }
      }))
      .child(
        Button::new("device-setup-next")
          .primary()
          .label(if last { tr("devicePaneDone") } else { tr("commonContinue") })
          .disabled(self.step == 0 && !self.hub)
          .on_click(move |_, window, cx| {
            if !last {
              this.update(cx, |this, cx| {
                let step = this.step + 1;
                this.go(step, cx)
              });
              return;
            }
            window.close_dialog(cx);
            // The setup is remembered, and the pane the user asked for opens.
            let _ = workspace.update(cx, |workspace, cx| workspace.finish_device_setup(window, cx));
          }),
      );
    v_flex().gap_4().child(div().text_color(muted).child(tr("deviceReviewRuns"))).child(self.steps()).child(body).child(footer)
  }
}

/// Whether Xcode's simulator tool answers; the line says what was found.
fn ios_support() -> Support {
  if !cfg!(target_os = "macos") {
    return Support::Missing(tr("deviceIosSimulatorsRun").into());
  }
  let invocation = ws_process::Invocation::new("xcrun").args(["--find", "simctl"]).timeout(Duration::from_secs(20));
  match ws_process::run(&invocation, None) {
    Ok(output) if output.success => Support::Ready(tr("deviceXcodeIos").into()),
    Ok(output) => Support::Missing(trf("deviceXcodesSimulator", &[&output.stderr.trim()]).into()),
    Err(failure) => Support::Missing(trf("deviceXcodesSimulatorFailed", &[&failure.detail()]).into()),
  }
}

/// Whether the Android emulator is where the SDK keeps it: under `ANDROID_HOME`, `ANDROID_SDK_ROOT` or Android Studio's folder.
fn android_support() -> Support {
  let root = std::env::var_os("ANDROID_HOME")
    .or_else(|| std::env::var_os("ANDROID_SDK_ROOT"))
    .map(PathBuf::from)
    .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Android/sdk")));
  match root.filter(|root| root.join("emulator/emulator").is_file()) {
    Some(_) => Support::Ready(tr("deviceAndroidSdk").into()),
    None => Support::Missing(tr("deviceAndroidEmulator").into()),
  }
}

/// The control at the end of the right panel's row that closes the panel; what was open in it stays.
// It has the size and the hover of the buttons over the column of a changed file, which stands right next to it.
pub(super) fn side_close_button(on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Button {
  Button::new("side-panel-close")
    .ghost()
    .xsmall()
    .icon(IconName::Close)
    .tooltip(tr("devicePaneClosePanel"))
    .accessibility_label(tr("devicePaneClosePanel"))
    .on_click(on_click)
}

impl Workspace {
  /// Whether the device list is in the place of the second editor: it was chosen from the plus button while two editors are shown.
  pub(super) fn device_in_split(&self) -> bool {
    self.device_pane && self.split_open && self.split_editor.is_some()
  }

  /// Whether the devices are on screen, in the second editor group or in the panel of the conversation.
  pub(super) fn device_hosted(&self, cx: &App) -> bool {
    self.device_in_split() || self.side(cx).is_some_and(|side| side.open && side.devices)
  }

  /// The simulator extension's page entity, when the extension is on.
  fn device_page(&self) -> Option<Entity<crate::panel_view::PanelPage>> {
    let id = self.simulator_view()?;
    self.contributed.iter().find(|view| view.id == id).map(|view| view.page.clone())
  }

  /// Asks for the one-time setup of the devices, in a dialog.
  pub(super) fn open_device_setup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let workspace = cx.weak_entity();
    let setup = cx.new(|_| DeviceSetup::new(workspace));
    window.open_dialog(cx, move |dialog, _, _| dialog.centered_modal().title(tr("devicePaneSetUpDevices")).p_5().child(setup.clone()));
  }

  /// Remembers that the setup is done and opens the device pane the user asked for.
  fn finish_device_setup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.settings.update(cx, |model, cx| {
      model.preferences.devices_ready = true;
      cx.notify();
    });
    self.show_simulator_pane(&crate::ShowSimulatorPane, window, cx);
  }

  /// Opens the devices in the second editor group, where the terminals open from the plus button; without two editors they stay in the
  /// side panel.
  pub(super) fn open_device_pane(&mut self, id: String, cx: &mut Context<Self>) -> bool {
    if !(self.split_open && self.split_editor.is_some()) && !self.side_open(cx) {
      return false;
    }
    // The terminals stay as a tab beside the devices, which are the one on screen now.
    self.contributed_tab = Some(id);
    self.sync_contributed(cx);
    // The devices' tab stands after what is open now. It goes to the second group when there is one, else to this conversation's
    // panel.
    let open: HashSet<EntityId> = self.open_shells().into_iter().chain(self.browsers.iter().map(|tab| tab.view.entity_id())).collect();
    if self.split_open && self.split_editor.is_some() {
      if !self.device_pane {
        self.device_before = open;
      }
      self.device_pane = true;
      self.second_device_active = true;
      self.split_browser = None;
    } else if let Some(side) = self.side_mut(cx) {
      if !side.devices {
        side.device_before = open;
        // Opened again, they start in the panel.
        side.beside.take_if(|beside| *beside == super::beside::Beside::Devices);
      }
      side.devices = true;
      (side.browser, side.shell, side.view) = (None, None, None);
    }
    cx.notify();
    true
  }

  /// Asks the extension to show the default device, if the user chose one. A screen that is already up stays as it is.
  pub(super) fn open_default_device(&mut self, cx: &mut Context<Self>) {
    if self.device_screen.is_some() {
      return;
    }
    if let Some(page) = self.device_page() {
      page.update(cx, |page, cx| page.open_default_device(cx));
    }
  }

  /// Shows the screen of a device in the place of the list of devices; the list comes back when the screen is left. With two halves,
  /// a device that is not on screen yet takes the empty one, or else the second.
  pub(super) fn show_device(&mut self, id: String, name: SharedString, detail: SharedString, window: &mut Window, cx: &mut Context<Self>) {
    if !self.device_hosted(cx) {
      return;
    }
    // The same screen is never taken twice.
    if [&self.device_screen, &self.device_second].into_iter().flatten().any(|(screen, _)| screen.read(cx).id() == id && !screen.read(cx).failed()) {
      return;
    }
    // One that failed makes way for a new start.
    let failed: Vec<EntityId> = [&self.device_screen, &self.device_second]
      .into_iter()
      .flatten()
      .filter(|(screen, _)| screen.read(cx).id() == id)
      .map(|(screen, _)| screen.entity_id())
      .collect();
    failed.into_iter().for_each(|screen| self.drop_screen(screen));
    let second = self.device_split && self.device_screen.is_some();
    let screen = cx.new(|cx| crate::device_screen::DeviceScreen::new(id, name, detail, window, cx));
    let paired = self.device_split;
    screen.update(cx, |screen, cx| screen.set_paired(paired, cx));
    // The screen says when the device was turned off, the pane closed or a second one asked for; the window follows.
    let subscription = cx.subscribe_in(&screen, window, |this, screen, event: &crate::device_screen::DeviceScreenEvent, window, cx| {
      use crate::device_screen::DeviceScreenEvent as Said;
      // The list of devices and the screens show one state: what a screen changed is read again by the list.
      if matches!(event, Said::Started | Said::Back) {
        if let Some(page) = this.device_page() {
          page.update(cx, |page, cx| page.reload(cx));
        }
      }
      match event {
        Said::Split => {
          this.device_split = !this.device_split;
          // Both screens move their buttons with the layout.
          let paired = this.device_split;
          for (screen, _) in [&this.device_screen, &this.device_second].into_iter().flatten() {
            screen.update(cx, |screen, cx| screen.set_paired(paired, cx));
          }
        }
        Said::Started => {}
        Said::Log { command, title } => this.open_device_log(command.clone(), title.clone(), window, cx),
        Said::Back | Said::Close => {
          if matches!(event, Said::Close) {
            this.device_pane = false;
            if let Some(side) = this.side_mut(cx) {
              side.devices = false;
            }
          }
          this.drop_screen(screen.entity_id());
        }
      }
      // One alone again keeps the first.
      if !this.device_split {
        this.device_second = None;
      }
      cx.notify();
    });
    if second {
      self.device_second = Some((screen, subscription));
    } else {
      self.device_screen = Some((screen, subscription));
    }
    cx.notify();
  }

  /// Takes a screen off; the other one, if any, moves to the first half.
  fn drop_screen(&mut self, which: EntityId) {
    if self.device_second.as_ref().is_some_and(|(screen, _)| screen.entity_id() == which) {
      self.device_second = None;
    } else if self.device_screen.as_ref().is_some_and(|(screen, _)| screen.entity_id() == which) {
      self.device_screen = self.device_second.take();
    }
  }

  /// The tab of the devices chosen into the second group: the mark, the name and a cross. With devices on screen the tab carries
  /// their names, and the cross leaves them first and the pane after them.
  pub(super) fn split_device_tab(&self, place: BrowserPlace, active: bool, cx: &mut Context<Self>) -> Stateful<Div> {
    let muted = cx.theme().muted_foreground;
    // Both halves are named, in the order they stand, so that the tab does not speak for the first device alone.
    let names: Vec<SharedString> =
      [&self.device_screen, &self.device_second].into_iter().flatten().map(|(screen, _)| screen.read(cx).name()).collect();
    let label = if names.is_empty() { SharedString::from(tr("commonDevice")) } else { SharedString::from(names.join(" · ")) };
    let close = Button::new("split-device-close")
      .ghost()
      .xsmall()
      .icon(Icon::new(IconName::Close).text_color(muted))
      .tooltip(tr("deviceCloseDevices"))
      .on_click(cx.listener(move |this, _, _, cx| {
        // The cross leaves the screens first and the pane after them.
        if this.device_screen.is_none() {
          match place {
            BrowserPlace::Side => {
              if let Some(side) = this.side_mut(cx) {
                side.devices = false;
              }
            }
            _ => this.device_pane = false,
          }
        }
        (this.device_screen, this.device_second, this.device_split) = (None, None, false);
        cx.notify();
      }));
    let palette = colors(cx);
    h_flex()
      .id("split-device-tab")
      .keyboard_row(cx)
      .aria_label(label.clone())
      .h_7()
      .px_2p5()
      .gap_2()
      .items_center()
      .rounded_md()
      .cursor_pointer()
      .when(active, |tab| tab.bg(crate::theme::raised(palette.surface_alt, cx)))
      .when(!active, |tab| tab.hover(|tab| tab.bg(palette.hover)))
      .on_click(cx.listener(move |this, _, _, cx| {
        match place {
          BrowserPlace::Side => {
            if let Some(side) = this.side_mut(cx) {
              (side.browser, side.shell, side.view) = (None, None, None);
            }
          }
          _ => {
            this.second_device_active = true;
            this.split_browser = None;
          }
        }
        cx.notify();
      }))
      .child(Icon::empty().path("icons/smartphone.svg").size_4())
      .child(Label::new(label).font_weight(FontWeight::SEMIBOLD))
      .child(close)
  }

  /// The open conversation, and at its right, when its panel is open, the devices under a row of their tabs, as in the second editor
  /// group, or the list of what can open.
  pub(super) fn render_chat_with_side(&self, chat: Entity<crate::chat::Chat>, rem: Pixels, cx: &mut Context<Self>) -> AnyElement {
    let (side_open, maximized) = self.side(cx).map_or((false, false), |side| (side.open, side.maximized));
    if !side_open {
      return chat.into_any_element();
    }
    let content = self.render_side_panel(cx);
    let toggle = cx.entity();
    let icon = if maximized { "icons/minimize-2.svg" } else { "icons/maximize-2.svg" };
    let close = cx.entity();
    let panel = div().relative().size_full().child(content).child(
      // As tall as the row of tabs it lies over, so the buttons are centred in it.
      h_flex()
        .absolute()
        .top_0()
        .right_2()
        .h_10()
        .gap_2()
        .items_center()
        .child(
          Button::new("chat-side-maximize")
            .ghost()
            .xsmall()
            .icon(Icon::empty().path(icon))
            .tooltip(if maximized { tr("devicePaneRestorePanel") } else { tr("commonMaximizePanel") })
            .on_click(move |_, _, cx| {
              toggle.update(cx, |this, cx| {
                if let Some(side) = this.side_mut(cx) {
                  side.maximized = !side.maximized;
                }
                cx.notify();
              })
            }),
        )
        .child(side_close_button(move |_, _, cx| close.update(cx, |this, cx| this.set_side_open(false, cx)))),
    );
    // Maximized, the panel takes the place of the messages; otherwise the line between them can be dragged.
    let beside = self.render_beside(cx);
    if maximized {
      return match (beside, self.side_file_column(cx)) {
        (Some(beside), Some(file)) => h_resizable("chat-side-beside-file-full")
          .child(resizable_panel().size_range(rem * 14.0..Pixels::MAX).child(panel))
          .child(resizable_panel().size_range(rem * 14.0..Pixels::MAX).child(beside))
          .child(resizable_panel().size_range(rem * 18.0..Pixels::MAX).child(file))
          .into_any_element(),
        (Some(beside), None) => h_resizable("chat-side-beside-full")
          .child(resizable_panel().size_range(rem * 14.0..Pixels::MAX).child(panel))
          .child(resizable_panel().size_range(rem * 14.0..Pixels::MAX).child(beside))
          .into_any_element(),
        (None, Some(file)) => h_resizable("chat-side-file-full")
          .child(resizable_panel().size(rem * 22.).size_range(rem * 14.0..Pixels::MAX).child(panel))
          .child(resizable_panel().size_range(rem * 18.0..Pixels::MAX).child(file))
          .into_any_element(),
        (None, None) => panel.into_any_element(),
      };
    }
    if let Some(beside) = beside {
      let split = h_resizable("chat-side-beside-split")
        .child(resizable_panel().size_range(rem * 18.0..Pixels::MAX).child(chat))
        .child(resizable_panel().size(rem * 20.).size_range(rem * 14.0..Pixels::MAX).child(panel))
        .child(resizable_panel().size(rem * 20.).size_range(rem * 14.0..Pixels::MAX).child(beside));
      return match self.side_file_column(cx) {
        Some(file) => split.child(resizable_panel().size(rem * 24.).size_range(rem * 18.0..Pixels::MAX).child(file)).into_any_element(),
        None => split.into_any_element(),
      };
    }
    // A file chosen in the changes opens at the right of the panel. The split has a name of its own then, so that the widths the
    // user dragged in one layout are not given to the other.
    match self.side_file_column(cx) {
      Some(file) => h_resizable("chat-side-file-split")
        .child(resizable_panel().size_range(rem * 18.0..Pixels::MAX).child(chat))
        .child(resizable_panel().size(rem * 20.).size_range(rem * 14.0..Pixels::MAX).child(panel))
        .child(resizable_panel().size(rem * 30.).size_range(rem * 18.0..Pixels::MAX).child(file))
        .into_any_element(),
      None => h_resizable("chat-side-split")
        .child(resizable_panel().size_range(rem * 22.0..Pixels::MAX).child(chat))
        .child(resizable_panel().size(rem * 22.).size_range(rem * 18.0..Pixels::MAX).child(panel))
        .into_any_element(),
    }
  }

  /// The devices in the place of the second editor, under a row that carries their tab.
  pub(super) fn render_split_device(&self, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    // The group has a row of its own for the tabs of its surfaces.
    let tabs = self.second_surface_tabs(cx);
    v_flex()
      .size_full()
      .children(
        (!tabs.is_empty())
          .then(|| h_flex().flex_none().h_10().px_2().gap_1().items_center().border_b_1().border_color(palette.border).children(tabs)),
      )
      .child(div().flex_1().min_h_0().w_full().child(self.render_devices(cx)))
      .into_any_element()
  }

  /// The screens of the devices, or the list to choose one from.
  pub(super) fn render_devices(&self, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let first = self.device_screen.as_ref().map(|(screen, _)| screen.clone());
    let second = self.device_second.as_ref().map(|(screen, _)| screen.clone());
    let content = div().size_full();
    match (first, self.device_split) {
      (Some(screen), false) => content.child(screen),
      (None, _) => content.children(self.device_page()),
      // Side by side: the second half lists the devices until one is chosen for it.
      (Some(screen), true) => content.child(h_flex().size_full().child(div().flex_1().min_w_0().h_full().child(screen)).child(
        div().flex_1().min_w_0().h_full().border_l_1().border_color(palette.border).map(|half| match second {
          Some(screen) => half.child(screen),
          None => half.children(self.device_page()),
        }),
      )),
    }
    .into_any_element()
  }

  /// The tabs of what fills the second group, in the order they were opened: the terminals, the devices and the pages. The one on
  /// screen is filled.
  pub(super) fn second_surface_tabs(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
    let page = self.split_page();
    let devices_on_screen = self.second_device_active;
    let device = self.device_hosted(cx);
    let mut shells = Vec::new();
    if self.terminal_in_split() {
      let ids = self.arrangement().into_iter().flat_map(|arrangement| arrangement.tabs.iter()).flat_map(|tab| tab.panes());
      let ids = ids.map(|terminal| terminal.entity_id()).collect();
      let active = page.is_none() && !(device && devices_on_screen);
      shells.push((ids, self.split_terminal_tab(active, cx).into_any_element()));
    }
    let device_tab = device.then(|| {
      let active = page.is_none() && (devices_on_screen || !self.terminal_in_split());
      self.split_device_tab(BrowserPlace::Split, active, cx).into_any_element()
    });
    let mut tabs = self.surface_row(shells, BrowserPlace::Split, page, device_tab, cx);
    // The plus button ends the tabs, as in the strip of an editor group: another surface opens in a tab of its own.
    if !tabs.is_empty() {
      let simulator = self.simulator_view();
      let menu = super::render_panels::PaneMenu {
        simulating: device && simulator.is_some(),
        has_simulator: simulator.is_some(),
        focus: self.focus_handle.clone(),
      };
      tabs.push(super::render_panels::pane_add_button("group-surface-open", menu).into_any_element());
    }
    tabs
  }
}
