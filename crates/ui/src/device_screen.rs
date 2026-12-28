//! The screen of an iOS simulator or an Android emulator inside the window: its pictures one after the other, which take clicks and
//! drags as touches, and a strip of buttons for its keys, its look, its text size, a picture to keep and its power.

use crate::menu::MenuButton as _;
use crate::strings::{tr, trf};
use crate::{components::CenteredModal as _, theme::colors};
use futures::StreamExt as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{InputEvent, InputState},
    label::Label,
    menu::PopupMenuItem,
    notification::Notification,
    spinner::Spinner,
    v_flex, ActiveTheme as _, Icon, Sizable as _, WindowExt as _,
  },
  *,
};
use std::{
  cell::Cell,
  hash::{Hash as _, Hasher as _},
  rc::Rc,
  sync::Arc,
  time::Duration,
};
use ws_devices::{Appearance, CancelToken, Device, Finger, Picture, Place, Recording, Stroke, TextSize};

/// How far the pointer may move while pressed before the finger moves with it, in points: a click stays a tap.
const TAP_SLACK: f32 = 8.;

/// How long to wait before looking again at a screen that did not change, and after one that did.
const IDLE: Duration = Duration::from_millis(10);
const BETWEEN: Duration = Duration::from_millis(8);

/// Takes the device's picture and makes it ready to draw; `None` for the picture when it is the one `last` marks.
fn drawn(device: &Device, scratch: &std::path::Path, renderer: SvgRenderer, last: u64) -> Result<(u64, Option<Arc<RenderImage>>), String> {
  let (format, bytes) = match device.frame(scratch)? {
    Picture::Bgra { number, width, height, pixels } => {
      if number == last {
        return Ok((number, None));
      }
      // The pixels are in the order the window draws them, so they go to it as they are.
      let buffer = image::RgbaImage::from_raw(width, height, pixels.as_ref().clone()).ok_or(tr("deviceDeviceSent"))?;
      return Ok((number, Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))));
    }
    Picture::Jpeg(bytes) => (ImageFormat::Jpeg, bytes),
    Picture::Png(bytes) => (ImageFormat::Png, bytes),
  };
  let mut hasher = std::collections::hash_map::DefaultHasher::new();
  bytes.hash(&mut hasher);
  let mark = hasher.finish();
  // A screen that stands still is not decoded or drawn again.
  if mark == last {
    return Ok((mark, None));
  }
  let image = Image::from_bytes(format, bytes).to_image_data(renderer).map_err(|error| error.to_string())?;
  Ok((mark, Some(image)))
}

/// What the screen tells the window that holds it.
pub(crate) enum DeviceScreenEvent {
  /// The device was turned off or the screen could not be kept: the window goes back to the list of devices.
  Back,
  /// The user closed the whole device pane.
  Close,
  /// The user wants a second device beside this one, or one alone again.
  Split,
  /// The device started, so the list of devices is out of date.
  Started,
  /// The user wants to follow the device's log: the command that prints it, and a name for where it is shown.
  Log { command: (String, Vec<String>), title: SharedString },
}

/// Where the screen is in its life.
enum Phase {
  /// The device is being started.
  Booting,
  /// Pictures arrive.
  Live,
  /// The device could not be started or its screen can no longer be taken; the text says why.
  Failed(SharedString),
}

/// The screen of one device.
pub(crate) struct DeviceScreen {
  id: String,
  /// The running device and its tools, once it has started.
  device: Option<Device>,
  /// Where the picture is, measured while drawing, to tell where on the device a click was.
  picture: Rc<Cell<Bounds<Pixels>>>,
  /// Where the pointer was pressed on the picture, while it is held, and whether it has moved far enough to be a drag.
  pressed: Option<(Point<Pixels>, bool)>,
  /// The finger on the device, made at the first press; it goes away with the device it belongs to.
  finger: Option<Finger>,
  /// Where the finger says that a touch did not arrive.
  refused: futures::channel::mpsc::UnboundedSender<String>,
  /// Shows those failures; it ends with the screen.
  _refusals: Task<()>,
  /// Whether two devices stand side by side, which puts the buttons above the screen to leave it the width.
  paired: bool,
  name: SharedString,
  detail: SharedString,
  phase: Phase,
  /// The latest picture of the screen.
  frame: Option<Arc<RenderImage>>,
  appearance: Appearance,
  text_size: TextSize,
  /// The room the screen has, measured while drawing; the picture is fitted into it by hand.
  room: Rc<Cell<Bounds<Pixels>>>,
  /// What the start of the device is doing, as it last said.
  step: SharedString,
  /// Stops a start that is still under way.
  cancel: CancelToken,
  /// The recording under way.
  recording: Option<Recording>,
  /// Opens the typed link when Return is pressed in the link dialog.
  _link: Option<Subscription>,
  /// The reading loop; it ends with the screen.
  _frames: Task<()>,
}

/// A screen that goes away gives up its start.
impl Drop for DeviceScreen {
  fn drop(&mut self) {
    self.cancel.cancel();
  }
}

impl EventEmitter<DeviceScreenEvent> for DeviceScreen {}

impl DeviceScreen {
  /// Starts the device and then shows its screen again and again.
  pub(crate) fn new(id: String, name: SharedString, detail: SharedString, window: &Window, cx: &mut Context<Self>) -> Self {
    let cancel = CancelToken::default();
    let frames = Self::run(id.clone(), None, cancel.clone(), window, cx);
    // The finger works on a thread of its own, so its failures come back to the window over a channel.
    let (refused, mut failures) = futures::channel::mpsc::unbounded::<String>();
    let refusals = cx.spawn_in(window, async move |_, cx| {
      while let Some(message) = failures.next().await {
        if cx.update(|window, cx| window.push_notification(crate::failure(message), cx)).is_err() {
          break;
        }
      }
    });
    Self {
      id,
      device: None,
      picture: Rc::new(Cell::new(Bounds::default())),
      pressed: None,
      finger: None,
      refused,
      _refusals: refusals,
      paired: false,
      name,
      detail,
      phase: Phase::Booting,
      frame: None,
      appearance: Appearance::Dark,
      text_size: TextSize::Default,
      room: Rc::new(Cell::new(Bounds::default())),
      step: tr("deviceOpeningDevice").into(),
      cancel,
      recording: None,
      _link: None,
      _frames: frames,
    }
  }

  /// Turns `old` off when there is one, starts the device and reads its screen for as long as the screen lives.
  fn run(id: String, old: Option<Device>, cancel: CancelToken, window: &Window, cx: &mut Context<Self>) -> Task<()> {
    let renderer = cx.svg_renderer();
    let (target, token) = (id.clone(), cancel.clone());
    let (said, mut steps) = futures::channel::mpsc::unbounded::<String>();
    let scratch = std::env::temp_dir().join("device-frames");
    cx.spawn_in(window, async move |this, cx| {
      // The device that is being restarted is turned off first.
      if let Some(old) = old {
        let _ = this.update(cx, |this, cx| {
          this.step = tr("deviceTurningDeviceOff").into();
          cx.notify();
        });
        if let Err(message) = cx.background_executor().spawn(async move { old.shutdown() }).await {
          let _ = this.update(cx, |this, cx| {
            this.phase = Phase::Failed(message.into());
            cx.notify();
          });
          return;
        }
      }
      let opened = cx.background_executor().spawn(async move {
        Device::open(&target, &token, &|step| {
          let _ = said.unbounded_send(step.to_owned());
        })
      });
      // The stages arrive until the start is over, which drops the sender.
      while let Some(step) = steps.next().await {
        let _ = this.update(cx, |this, cx| {
          this.step = step.into();
          cx.notify();
        });
      }
      let opened = opened.await;
      let device = match opened {
        Ok(device) => device,
        Err(message) => {
          let _ = this.update(cx, |this, cx| {
            this.phase = Phase::Failed(message.into());
            cx.notify();
          });
          return;
        }
      };
      let look = {
        let device = device.clone();
        cx.background_executor().spawn(async move { (device.appearance(), device.text_size()) }).await
      };
      let alive = this.update(cx, |this, cx| {
        cx.emit(DeviceScreenEvent::Started);
        this.phase = Phase::Live;
        this.device = Some(device.clone());
        if let Ok(appearance) = look.0 {
          this.appearance = appearance;
        }
        if let Ok(size) = look.1 {
          this.text_size = size;
        }
        cx.notify();
      });
      if alive.is_err() {
        return;
      }
      let _ = std::fs::create_dir_all(&scratch);
      let mut last = 0;
      loop {
        // The picture is taken and decoded off the interface thread; the loop ends when the screen goes away or the device does. The
        // device is read again each time, because installing the touch program gives it a faster picture.
        let Ok(Some(device)) = this.update(cx, |this, _| this.device.clone()) else { break };
        let (scratch, renderer) = (scratch.clone(), renderer.clone());
        let picture = cx.background_executor().spawn(async move { drawn(&device, &scratch, renderer, last) }).await;
        let kept = this.update_in(cx, |this, window, cx| match picture {
          Ok((mark, image)) => {
            let still = image.is_none();
            // The picture that was replaced leaves the graphics memory.
            if let Some(old) = image.and_then(|image| this.frame.replace(image)) {
              let _ = window.drop_image(old);
            }
            if !still {
              cx.notify();
            }
            Some((mark, still))
          }
          Err(message) => {
            this.phase = Phase::Failed(message.into());
            cx.notify();
            None
          }
        });
        let Ok(Some((mark, still))) = kept else { break };
        last = mark;
        // Waiting a little between looks keeps the live picture to the screen's own pace.
        cx.background_executor().timer(if still { IDLE } else { BETWEEN }).await;
      }
    })
  }

  /// Turns the device off and on again.
  fn restart(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(old) = self.device.take() else { return };
    self.phase = Phase::Booting;
    // The video of a device that restarts cannot be finished.
    self.recording = None;
    self.finger = None;
    self.pressed = None;
    self.step = tr("commonRestarting").into();
    self.frame = None;
    self.cancel = CancelToken::default();
    self._frames = Self::run(self.id.clone(), Some(old), self.cancel.clone(), window, cx);
    cx.notify();
  }

  /// Says whether the screen shares the pane with a second one.
  pub(crate) fn set_paired(&mut self, paired: bool, cx: &mut Context<Self>) {
    self.paired = paired;
    cx.notify();
  }

  /// Whether the device could not be started or was lost, so that asking for it again should start it anew.
  pub(crate) fn failed(&self) -> bool {
    matches!(self.phase, Phase::Failed(_))
  }

  /// The id of the device shown.
  pub(crate) fn id(&self) -> &str {
    &self.id
  }

  /// Where on the device's picture a point of the window is, across and down from 0 to 1, and the size of that picture.
  fn on_device(&self, at: Point<Pixels>) -> Option<(Place, (u32, u32))> {
    let (bounds, size) = (self.picture.get(), self.frame.as_ref()?.size(0));
    let along = |at: Pixels, from: Pixels, length: Pixels| (f32::from(at - from) / f32::from(length).max(1.)).clamp(0., 1.);
    let place = (along(at.x, bounds.origin.x, bounds.size.width), along(at.y, bounds.origin.y, bounds.size.height));
    Some((place, (size.width.0 as u32, size.height.0 as u32)))
  }

  /// Puts the finger down, moves it or lifts it at a point of the window. Nothing is sent to a device that cannot be touched.
  fn stroke(&mut self, stroke: Stroke, at: Point<Pixels>) {
    let Some(device) = self.device.as_ref().filter(|device| device.touchable()) else { return };
    let Some((place, size)) = self.on_device(at) else { return };
    let refused = &self.refused;
    let finger = self.finger.get_or_insert_with(|| {
      let refused = refused.clone();
      Finger::new(device.clone(), move |message| {
        let _ = refused.unbounded_send(message);
      })
    });
    finger.touch(stroke, place, size);
  }

  /// The pointer went down on the picture: so does the finger, at once, so that the device answers while the button is still held.
  fn press(&mut self, at: Point<Pixels>) {
    self.pressed = Some((at, false));
    self.stroke(Stroke::Down, at);
  }

  /// The pointer moved while held: the finger goes with it, once it is clear that this is not the shake of a click.
  fn drag(&mut self, at: Point<Pixels>) {
    let Some((from, dragging)) = self.pressed else { return };
    if !dragging && f32::from(at.x - from.x).hypot(f32::from(at.y - from.y)) <= TAP_SLACK {
      return;
    }
    self.pressed = Some((from, true));
    self.stroke(Stroke::Move, at);
  }

  /// The pointer was let go: the finger is lifted where it is, which for a click is where it went down.
  fn release(&mut self, at: Point<Pixels>) {
    let Some((from, dragging)) = self.pressed.take() else { return };
    let end = if dragging { at } else { from };
    self.stroke(Stroke::Up, end);
    if let Some((place, size)) = self.on_device(end) {
      ws_activity::record("device", || {
        format!("{} at {:.2} {:.2} on a {}x{} screen", if dragging { "swipe" } else { "touch" }, place.0, place.1, size.0, size.1)
      });
    }
  }

  /// The name of the device, for the tab.
  pub(crate) fn name(&self) -> SharedString {
    self.name.clone()
  }

  /// Switches the device between its light and its dark look.
  fn toggle_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let next = self.appearance.other();
    self.appearance = next;
    cx.notify();
    self.act(window, cx, move |device| device.set_appearance(next));
  }

  /// Gives the device a size of text.
  fn set_text_size(&mut self, size: TextSize, window: &mut Window, cx: &mut Context<Self>) {
    self.text_size = size;
    cx.notify();
    self.act(window, cx, move |device| device.set_text_size(size));
  }

  /// Turns the device off, and goes back to the list when it is.
  fn power_off(&mut self, cx: &mut Context<Self>) {
    let Some(device) = self.device.clone() else { return };
    let work = cx.background_executor().spawn(async move { device.shutdown() });
    cx.spawn(async move |this, cx| {
      let result = work.await;
      let _ = this.update(cx, |this, cx| match result {
        Ok(()) => cx.emit(DeviceScreenEvent::Back),
        Err(message) => this.phase = Phase::Failed(message.into()),
      });
    })
    .detach();
  }

  /// Keeps a picture of the screen where the user chooses.
  fn save_screenshot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(device) = self.device.clone() else { return };
    let name = format!("{}.png", self.name);
    let choice = cx.prompt_for_new_path(&std::env::temp_dir(), Some(&name));
    cx.spawn_in(window, async move |_, cx| {
      let Ok(Ok(Some(path))) = choice.await else { return };
      let result = cx.background_executor().spawn(async move { device.save_screenshot(&path) }).await;
      let _ = cx.update(|window, cx| match result {
        Ok(()) => window.push_notification(Notification::info(tr("deviceScreenshotSaved")), cx),
        Err(message) => window.push_notification(crate::failure(message), cx),
      });
    })
    .detach();
  }

  /// Asks for an app and puts it on the device: an `.apk` for Android, a simulator `.app` for iOS.
  fn install_app(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(device) = self.device.clone() else { return };
    // An `.app` is a folder, though the system shows it as one file.
    let choice = cx.prompt_for_paths(PathPromptOptions { files: true, directories: true, multiple: false, prompt: Some(tr("commonInstall").into()) });
    cx.spawn_in(window, async move |_, cx| {
      let Ok(Ok(Some(paths))) = choice.await else { return };
      let Some(path) = paths.into_iter().next() else { return };
      let _ = cx.update(|window, cx| window.push_notification(Notification::info(tr("deviceInstallingApp")), cx));
      let result = cx.background_executor().spawn(async move { device.install(&path) }).await;
      let _ = cx.update(|window, cx| match result {
        Ok(message) => window.push_notification(Notification::success(message), cx),
        Err(message) => window.push_notification(crate::failure(message), cx),
      });
    })
    .detach();
  }

  /// Asks for a deep link or web address and opens it on the device.
  fn ask_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.device.is_none() {
      return;
    }
    let input = cx.new(|cx| InputState::new(window, cx).placeholder("myapp://path or https://…"));
    self._link = Some(cx.subscribe_in(&input, window, |this, input, event: &InputEvent, window, cx| {
      if let InputEvent::PressEnter { .. } = event {
        let link = input.read(cx).value().trim().to_owned();
        match ws_devices::check_link(&link) {
          Ok(()) => {
            window.close_dialog(cx);
            this.act(window, cx, move |device| device.open_link(&link));
          }
          Err(message) => window.push_notification(crate::failure(message), cx),
        }
      }
    }));
    let field = input.clone();
    window.open_dialog(cx, move |dialog, _, cx| {
      dialog.centered_modal().title(tr("deviceOpenLinkDevice")).p_5().child(crate::components::soft_input(&field, cx))
    });
    let focus = input.read(cx).focus_handle(cx);
    window.defer(cx, move |window, cx| focus.focus(window, cx));
  }

  /// Asks the window to show the device's log as it is written.
  fn show_log(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(device) = &self.device else { return };
    match device.log_command() {
      Ok(command) => cx.emit(DeviceScreenEvent::Log { command, title: trf("deviceScreenLog", &[&self.name]).into() }),
      Err(message) => window.push_notification(crate::failure(message), cx),
    }
  }

  /// Starts a recording, or stops the one under way and keeps its video where the user chooses.
  fn toggle_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(recording) = self.recording.take() else {
      let Some(device) = &self.device else { return };
      match device.record(&std::env::temp_dir().join("device-recordings")) {
        Ok(recording) => self.recording = Some(recording),
        Err(message) => window.push_notification(crate::failure(message), cx),
      }
      cx.notify();
      return;
    };
    cx.notify();
    let name = format!("{}.mp4", self.name);
    let finish = cx.background_executor().spawn(async move { recording.finish() });
    cx.spawn_in(window, async move |_, cx| {
      let result = match finish.await {
        Ok(video) => {
          let Ok(choice) = cx.update(|_, cx| cx.prompt_for_new_path(&std::env::temp_dir(), Some(&name))) else { return };
          let Ok(Ok(Some(path))) = choice.await else { return };
          cx.background_executor()
            .spawn(async move { std::fs::copy(video, path).map(drop).map_err(|error| trf("deviceSaveVideoFailed", &[&error])) })
            .await
        }
        Err(message) => Err(message),
      };
      let _ = cx.update(|window, cx| match result {
        Ok(()) => window.push_notification(Notification::info(tr("deviceRecordingSaved")), cx),
        Err(message) => window.push_notification(crate::failure(message), cx),
      });
    })
    .detach();
  }

  /// Does one thing with the device off the interface thread and says so when it fails; a missing permission to control the computer
  /// is the usual reason for the simulator's hardware buttons, and the message says where it is given.
  fn act(&self, window: &mut Window, cx: &mut Context<Self>, change: impl FnOnce(&Device) -> Result<(), String> + Send + 'static) {
    let Some(device) = self.device.clone() else { return };
    let work = cx.background_executor().spawn(async move { change(&device) });
    cx.spawn_in(window, async move |_, cx| {
      if let Err(message) = work.await {
        let _ = cx.update(|window, cx| window.push_notification(crate::failure(message), cx));
      }
    })
    .detach();
  }

  /// Asks to install the program that sends touches to a simulator, in a dialog that shows how it goes.
  fn install_touch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let this = cx.weak_entity();
    let task: Arc<dyn ws_extensions::Task> = Arc::new(crate::touch_setup::InstallAxe);
    let dialog = cx.new(|_| {
      crate::task_dialog::TaskDialog::new(task.clone(), move |cx| {
        let _ = this.update(cx, |this, cx| {
          if let Some(device) = &mut this.device {
            device.find_touch();
          }
          this.finger = None;
          cx.notify();
        });
      })
    });
    window.open_dialog(cx, move |surface, _, _| {
      surface.centered_modal().title(task.title()).close_button(false).overlay_closable(false).p_5().child(dialog.clone())
    });
  }

  /// One round button of the strip beside the screen.
  fn strip_button(id: &'static str, icon: &'static str, tooltip: &'static str) -> Button {
    Button::new(id).ghost().small().size_8().rounded_md().icon(Icon::empty().path(icon)).tooltip(tooltip)
  }
}

impl Render for DeviceScreen {
  /// The screen in the middle and the strip of buttons at its right, or above it when two devices share the pane.
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let theme = cx.theme().clone();
    let palette = colors(cx);
    let this = cx.entity();
    let screen = match (&self.phase, &self.frame) {
      (Phase::Failed(message), _) => v_flex()
        .gap_2()
        .items_center()
        .child(Icon::empty().path("icons/circle-alert.svg").size_6().text_color(theme.warning))
        .child(Label::new(self.name.clone()).font_weight(FontWeight::SEMIBOLD))
        .child(div().max_w(window.rem_size() * 24.).text_center().text_sm().text_color(theme.muted_foreground).child(message.clone()))
        .into_any_element(),
      (_, Some(frame)) => {
        // The picture is fitted into the measured room by its own proportions: a large screenshot must never size the pane.
        let size = frame.size(0);
        let ratio = size.width.0 as f32 / (size.height.0 as f32).max(1.);
        let room = self.room.get().size;
        // The space left around the screen, on each side.
        let (around_x, around_y) = (px(16.), px(32.));
        let (max_w, max_h) = ((room.width - around_x).max(px(0.)), (room.height - around_y).max(px(0.)));
        let (mut width, mut height) = (max_h * ratio, max_h);
        if width > max_w {
          (width, height) = (max_w, max_w / ratio);
        }
        let (bounds, owner) = (self.picture.clone(), cx.entity_id());
        div()
          .id("device-picture")
          .test_support()
          .relative()
          .w(width)
          .h(height)
          .flex_none()
          .cursor_pointer()
          .child(img(frame.clone()).size_full().object_fit(ObjectFit::Contain))
          // Remembers where the picture is, so that a click can be told apart on the device.
          .child(
            canvas(
              |_, _, _| {},
              move |area, _, _, cx| {
                if bounds.get() != area {
                  bounds.set(area);
                  cx.notify(owner);
                }
              },
            )
            // Without its corner named it would be laid out below the picture, and every click would count as one at its top edge.
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
          )
          .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, _, _| this.press(event.position)))
          .on_mouse_up(MouseButton::Left, cx.listener(|this, event: &MouseUpEvent, _, _| this.release(event.position)))
          .on_mouse_up_out(MouseButton::Left, cx.listener(|this, event: &MouseUpEvent, _, _| this.release(event.position)))
          .into_any_element()
      }
      (_, None) => v_flex()
        .gap_2()
        .items_center()
        .child(div().p_3().rounded_md().bg(palette.surface_alt).child(Icon::empty().path("icons/smartphone.svg").size_6()))
        .child(Label::new(self.name.clone()).font_weight(FontWeight::SEMIBOLD))
        .child(div().text_sm().text_color(theme.muted_foreground).child(self.detail.clone()))
        .child(h_flex().gap_2().items_center().text_sm().text_color(theme.muted_foreground).child(Spinner::new().xsmall()).child(self.step.clone()))
        .child(Button::new("device-cancel").small().label(tr("commonCancel")).on_click(cx.listener(|_, _, _, cx| cx.emit(DeviceScreenEvent::Back))))
        .into_any_element(),
    };
    let light = self.appearance == Appearance::Light;
    let android = self.id.starts_with(ws_devices::ANDROID_PREFIX);
    let untouchable = self.device.as_ref().is_some_and(|device| !device.touchable());
    let current = self.text_size;
    let recording = self.recording.is_some();
    let tools = this.clone();
    let sizes = this.clone();
    let off = this.clone();
    let back = this.clone();
    let again = this.clone();
    let paired = self.paired;
    let strip = div()
      .flex()
      // A narrow half breaks the row rather than cutting buttons off.
      .map(|strip| if paired { strip.flex_row().flex_wrap().justify_center() } else { strip.flex_col() })
      .gap_1()
      .p_1()
      .items_center()
      .rounded_md()
      .border_1()
      .border_color(palette.border)
      .bg(theme.background)
      // The hardware: Android's three keys or the home button, and a turn of the device.
      .when(android, |strip| {
        strip.child(Self::strip_button("device-back", "icons/chevron-left.svg", tr("commonBack")).on_click({
          let this = this.clone();
          move |_, window, cx| this.update(cx, |this, cx| this.act(window, cx, |device| device.android_key("KEYCODE_BACK")))
        }))
      })
      .child(Self::strip_button("device-home", "icons/house.svg", tr("deviceScreenHome")).on_click({
        let this = this.clone();
        move |_, window, cx| this.update(cx, |this, cx| this.act(window, cx, Device::home))
      }))
      .when(android, |strip| {
        strip.child(Self::strip_button("device-overview", "icons/square.svg", tr("deviceScreenRecentApps")).on_click({
          let this = this.clone();
          move |_, window, cx| this.update(cx, |this, cx| this.act(window, cx, |device| device.android_key("KEYCODE_APP_SWITCH")))
        }))
      })
      .child(Self::strip_button("device-rotate", "icons/rotate-ccw.svg", tr("deviceRotateDevice")).on_click({
        let this = this.clone();
        move |_, window, cx| this.update(cx, |this, cx| this.act(window, cx, Device::rotate))
      }))
      .child(div().map(|line| if paired { line.w_px().h_5().mx_1() } else { line.w_5().h_px().my_1() }).bg(palette.border))
      .child(
        Self::strip_button(
          "device-appearance",
          if light { "icons/moon.svg" } else { "icons/sun.svg" },
          if light { tr("deviceSwitchDeviceDark") } else { tr("deviceSwitchDevice") },
        )
        .on_click({
          let this = this.clone();
          move |_, window, cx| this.update(cx, |this, cx| this.toggle_appearance(window, cx))
        }),
      )
      .child(Self::strip_button("device-text-size", "icons/type.svg", tr("deviceDeviceTextSize")).native_dropdown_menu(move |menu, _, _| {
        TextSize::ALL.into_iter().fold(menu, |menu, size| {
          let sizes = sizes.clone();
          menu.item(
            PopupMenuItem::new(size.label())
              .checked(size == current)
              .on_click(move |_, window, cx| sizes.update(cx, |this, cx| this.set_text_size(size, window, cx))),
          )
        })
      }))
      .child(Self::strip_button("device-screenshot", "icons/camera.svg", tr("deviceSaveScreenshot")).on_click({
        let this = this.clone();
        move |_, window, cx| this.update(cx, |this, cx| this.save_screenshot(window, cx))
      }))
      .child(
        Self::strip_button(
          "device-record",
          if recording { "icons/square.svg" } else { "icons/video.svg" },
          if recording { tr("deviceStopRecording") } else { tr("deviceRecordScreen") },
        )
        .when(recording, |button| button.danger())
        .on_click({
          let this = this.clone();
          move |_, window, cx| this.update(cx, |this, cx| this.toggle_recording(window, cx))
        }),
      )
      // Following the log is a frequent act while working on an app, so it has a button of its own.
      .child(Self::strip_button("device-log", "icons/terminal.svg", tr("deviceShowDeviceLog")).on_click({
        let this = this.clone();
        move |_, window, cx| this.update(cx, |this, cx| this.show_log(window, cx))
      }))
      .child(Self::strip_button("device-split", "icons/columns-2.svg", tr("deviceShowTwoDevices")).on_click({
        let this = this.clone();
        move |_, _, cx| this.update(cx, |_, cx| cx.emit(DeviceScreenEvent::Split))
      }))
      .child(Self::strip_button("device-more", "icons/ellipsis.svg", tr("commonMore")).native_dropdown_menu(move |menu, _, _| {
        let (off, back, again) = (off.clone(), back.clone(), again.clone());
        let (install, link) = (tools.clone(), tools.clone());
        menu
          .item(
            PopupMenuItem::new(tr("deviceScreenInstallApp"))
              .icon(Icon::empty().path("icons/download.svg"))
              .on_click(move |_, window, cx| install.update(cx, |this, cx| this.install_app(window, cx))),
          )
          .item(
            PopupMenuItem::new(tr("deviceScreenOpenLink"))
              .icon(Icon::empty().path("icons/link.svg"))
              .on_click(move |_, window, cx| link.update(cx, |this, cx| this.ask_link(window, cx))),
          )
          .separator()
          .item(
            PopupMenuItem::new(tr("deviceCloseDevicePanel"))
              .icon(Icon::empty().path("icons/x.svg"))
              .on_click(move |_, _, cx| back.update(cx, |_, cx| cx.emit(DeviceScreenEvent::Close))),
          )
          .separator()
          .item(
            PopupMenuItem::new(tr("deviceRestartDevice"))
              .icon(Icon::empty().path("icons/rotate-cw.svg"))
              .on_click(move |_, window, cx| again.update(cx, |this, cx| this.restart(window, cx))),
          )
          .item(
            PopupMenuItem::new(tr("devicePowerOffDevice"))
              .icon(Icon::empty().path("icons/power.svg"))
              .on_click(move |_, _, cx| off.update(cx, |this, cx| this.power_off(cx))),
          )
      }));
    let strip = if paired {
      div().flex_none().w_full().pt_3().px_2().flex().justify_center().child(strip)
    } else {
      div().flex_none().h_full().pr_3().flex().items_center().child(strip)
    };
    let (above, after) = if paired { (Some(strip), None) } else { (None, Some(strip)) };
    div()
      .flex()
      .map(|screen| if paired { screen.flex_col() } else { screen.flex_row() })
      .id("device-screen")
      .size_full()
      .bg(palette.background)
      // Followed over the whole screen, not only the picture: a swipe often runs past the picture's edge.
      .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, _| {
        if event.pressed_button == Some(MouseButton::Left) {
          this.drag(event.position);
        } else {
          // The button was let go somewhere the release was not heard.
          this.release(event.position);
        }
      }))
      .children(above)
      .child(
        div()
          .relative()
          .flex_1()
          .min_w_0()
          .min_h_0()
          .map(|room| if paired { room.w_full() } else { room.h_full() })
          .overflow_hidden()
          .flex()
          .items_center()
          .justify_center()
          // Measures the room and draws again once it is known or has changed.
          .child({
            let (room, id) = (self.room.clone(), cx.entity_id());
            canvas(
              |_, _, _| {},
              move |bounds, _, _, cx| {
                if room.get() != bounds {
                  room.set(bounds);
                  cx.notify(id);
                }
              },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
          })
          .child(screen)
          // A simulator only shows until the program that sends touches is there.
          .children(untouchable.then(|| {
            h_flex()
              .absolute()
              .bottom_2()
              .gap_2()
              .items_center()
              .px_3()
              .py_1p5()
              .rounded_md()
              .border_1()
              .border_color(palette.border)
              .bg(theme.popover)
              .child(div().text_sm().child(tr("deviceClicksNeedAxe")))
              .child(
                Button::new("device-install-touch")
                  .small()
                  .primary()
                  .label(tr("commonSetUp"))
                  .on_click(cx.listener(|this, _, window, cx| this.install_touch(window, cx))),
              )
          })),
      )
      .children(after)
  }
}
