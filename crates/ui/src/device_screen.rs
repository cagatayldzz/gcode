//! The screen of an iOS simulator inside the window: its pictures one after the other, and a strip of buttons for its look, its text
//! size, a picture to keep and its power, and the home button and a turn of the device. Touches are not forwarded: `simctl` cannot send them.

use crate::theme::colors;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    label::Label,
    menu::{DropdownMenu as _, PopupMenuItem},
    notification::Notification,
    spinner::Spinner,
    v_flex, ActiveTheme as _, Icon, Sizable as _, WindowExt as _,
  },
  *,
};
use std::{cell::Cell, rc::Rc, sync::Arc};
use ws_devices::{Appearance, Hardware, Simctl, TextSize};

/// What the screen tells the window that holds it.
pub(crate) enum DeviceScreenEvent {
  /// The device was turned off or the screen could not be kept: the window goes back to the list of devices.
  Back,
  /// The user closed the whole device pane.
  Close,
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
  name: SharedString,
  detail: SharedString,
  phase: Phase,
  /// The latest picture of the screen.
  frame: Option<Arc<RenderImage>>,
  appearance: Appearance,
  text_size: TextSize,
  /// The room the screen has, measured while drawing; the picture is fitted into it by hand.
  room: Rc<Cell<Bounds<Pixels>>>,
  /// The reading loop; it ends with the screen.
  _frames: Task<()>,
}

impl EventEmitter<DeviceScreenEvent> for DeviceScreen {}

impl DeviceScreen {
  /// Starts the device and then shows its screen again and again.
  pub(crate) fn new(id: String, name: SharedString, detail: SharedString, window: &Window, cx: &mut Context<Self>) -> Self {
    let renderer = cx.svg_renderer();
    let device = id.clone();
    let scratch = std::env::temp_dir().join("device-frames");
    let frames = cx.spawn_in(window, async move |this, cx| {
      let tool = Simctl::default();
      let booted = {
        let (tool, device) = (tool.clone(), device.clone());
        cx.background_executor().spawn(async move { tool.boot(&device) }).await
      };
      let look = {
        let (tool, device) = (tool.clone(), device.clone());
        cx.background_executor().spawn(async move { (tool.appearance(&device), tool.text_size(&device)) }).await
      };
      let alive = this.update(cx, |this, cx| {
        match booted {
          Ok(()) => this.phase = Phase::Live,
          Err(message) => this.phase = Phase::Failed(message.into()),
        }
        if let Ok(appearance) = look.0 {
          this.appearance = appearance;
        }
        if let Ok(size) = look.1 {
          this.text_size = size;
        }
        cx.notify();
        matches!(this.phase, Phase::Live)
      });
      if !matches!(alive, Ok(true)) {
        return;
      }
      let _ = std::fs::create_dir_all(&scratch);
      loop {
        // The picture is taken and decoded off the interface thread; the loop ends when the screen goes away or the device does.
        let (tool, device, scratch, renderer) = (tool.clone(), device.clone(), scratch.clone(), renderer.clone());
        let picture = cx
          .background_executor()
          .spawn(async move {
            let bytes = tool.frame(&device, &scratch)?;
            Image::from_bytes(ImageFormat::Jpeg, bytes).to_image_data(renderer).map_err(|error| error.to_string())
          })
          .await;
        let kept = this.update_in(cx, |this, window, cx| {
          match picture {
            Ok(image) => {
              // The picture that was replaced leaves the graphics memory.
              if let Some(old) = this.frame.replace(image) {
                let _ = window.drop_image(old);
              }
              cx.notify();
              true
            }
            Err(message) => {
              this.phase = Phase::Failed(message.into());
              cx.notify();
              false
            }
          }
        });
        if !matches!(kept, Ok(true)) {
          break;
        }
      }
    });
    Self {
      id,
      name,
      detail,
      phase: Phase::Booting,
      frame: None,
      appearance: Appearance::Dark,
      text_size: TextSize::Default,
      room: Rc::new(Cell::new(Bounds::default())),
      _frames: frames,
    }
  }

  /// The name of the device, for the tab.
  pub(crate) fn name(&self) -> SharedString {
    self.name.clone()
  }

  /// Switches the device between its light and its dark look.
  fn toggle_appearance(&mut self, cx: &mut Context<Self>) {
    let next = self.appearance.other();
    self.appearance = next;
    cx.notify();
    self.run(cx, "change the look of the device", move |tool, id| tool.set_appearance(id, next));
  }

  /// Gives the device a size of text.
  fn set_text_size(&mut self, size: TextSize, cx: &mut Context<Self>) {
    self.text_size = size;
    cx.notify();
    self.run(cx, "change the text size of the device", move |tool, id| tool.set_text_size(id, size));
  }

  /// Turns the device off, and goes back to the list when it is.
  fn power_off(&mut self, cx: &mut Context<Self>) {
    let id = self.id.clone();
    let work = cx.background_executor().spawn(async move { Simctl::default().shutdown(&id) });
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
    let name = format!("{}.png", self.name);
    let choice = cx.prompt_for_new_path(&std::env::temp_dir(), Some(&name));
    let id = self.id.clone();
    cx.spawn_in(window, async move |_, cx| {
      let Ok(Ok(Some(path))) = choice.await else { return };
      let result = cx.background_executor().spawn(async move { Simctl::default().save_screenshot(&id, &path) }).await;
      let _ = cx.update(|window, cx| match result {
        Ok(()) => window.push_notification(Notification::info("Screenshot saved."), cx),
        Err(message) => window.push_notification(crate::failure(message), cx),
      });
    })
    .detach();
  }

  /// Runs one change of the device off the interface thread and says so when it fails.
  fn run(&self, cx: &mut Context<Self>, doing: &'static str, change: impl FnOnce(&Simctl, &str) -> Result<(), String> + Send + 'static) {
    let id = self.id.clone();
    let work = cx.background_executor().spawn(async move { change(&Simctl::default(), &id) });
    cx.spawn(async move |_, cx| {
      if let Err(message) = work.await {
        cx.update(|_| ws_activity::error("device", || format!("Could not {doing}: {message}")));
      }
    })
    .detach();
  }

  /// Presses a hardware control of the device and shows a notification when that fails; the permission to control the computer is the
  /// usual reason, and the message says where it is given.
  fn press(&self, hardware: Hardware, window: &mut Window, cx: &mut Context<Self>) {
    let work = cx.background_executor().spawn(async move { ws_devices::press(hardware) });
    cx.spawn_in(window, async move |_, cx| {
      if let Err(message) = work.await {
        let _ = cx.update(|window, cx| window.push_notification(crate::failure(message), cx));
      }
    })
    .detach();
  }

  /// One round button of the strip beside the screen.
  fn strip_button(id: &'static str, icon: &'static str, tooltip: &'static str) -> Button {
    Button::new(id).ghost().small().size_8().rounded_full().icon(Icon::empty().path(icon)).tooltip(tooltip)
  }
}

impl Render for DeviceScreen {
  /// The screen in the middle and the strip of buttons at its right.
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
        let picture = img(frame.clone()).w(width).h(height).flex_none().object_fit(ObjectFit::Contain);
        picture.into_any_element()
      }
      (_, None) => v_flex()
        .gap_2()
        .items_center()
        .child(div().p_3().rounded_xl().bg(palette.surface_alt).child(Icon::empty().path("icons/smartphone.svg").size_6()))
        .child(Label::new(self.name.clone()).font_weight(FontWeight::SEMIBOLD))
        .child(div().text_sm().text_color(theme.muted_foreground).child(self.detail.clone()))
        .child(h_flex().gap_2().items_center().text_sm().text_color(theme.muted_foreground).child(Spinner::new().xsmall()).child("Opening device…"))
        .into_any_element(),
    };
    let light = self.appearance == Appearance::Light;
    let current = self.text_size;
    let sizes = this.clone();
    let off = this.clone();
    let back = this.clone();
    let strip = v_flex()
      .gap_1()
      .p_1()
      .items_center()
      .rounded_full()
      .border_1()
      .border_color(palette.border)
      .bg(theme.background)
      // The hardware: the home button and a turn of the device.
      .child(Self::strip_button("device-home", "icons/house.svg", "Home").on_click({
        let this = this.clone();
        move |_, window, cx| this.update(cx, |this, cx| this.press(Hardware::Home, window, cx))
      }))
      .child(Self::strip_button("device-rotate", "icons/rotate-ccw.svg", "Rotate device").on_click({
        let this = this.clone();
        move |_, window, cx| this.update(cx, |this, cx| this.press(Hardware::RotateLeft, window, cx))
      }))
      .child(div().w_5().h_px().my_1().bg(palette.border))
      .child(
        Self::strip_button(
          "device-appearance",
          if light { "icons/moon.svg" } else { "icons/sun.svg" },
          if light { "Switch device to dark mode" } else { "Switch device to light mode" },
        )
        .on_click({
          let this = this.clone();
          move |_, _, cx| this.update(cx, |this, cx| this.toggle_appearance(cx))
        }),
      )
      .child(Self::strip_button("device-text-size", "icons/type.svg", "Device text size").dropdown_menu(move |menu, _, _| {
        TextSize::ALL.into_iter().fold(menu, |menu, size| {
          let sizes = sizes.clone();
          menu.item(
            PopupMenuItem::new(size.label())
              .checked(size == current)
              .on_click(move |_, _, cx| sizes.update(cx, |this, cx| this.set_text_size(size, cx))),
          )
        })
      }))
      .child(Self::strip_button("device-screenshot", "icons/camera.svg", "Save screenshot").on_click({
        let this = this.clone();
        move |_, window, cx| this.update(cx, |this, cx| this.save_screenshot(window, cx))
      }))
      .child(Self::strip_button("device-more", "icons/ellipsis.svg", "More").dropdown_menu(move |menu, _, _| {
        let (off, back) = (off.clone(), back.clone());
        menu
          .item(
            PopupMenuItem::new("Close device panel")
              .icon(Icon::empty().path("icons/x.svg"))
              .on_click(move |_, _, cx| back.update(cx, |_, cx| cx.emit(DeviceScreenEvent::Close))),
          )
          .separator()
          .item(
            PopupMenuItem::new("Power off device")
              .icon(Icon::empty().path("icons/power.svg"))
              .on_click(move |_, _, cx| off.update(cx, |this, cx| this.power_off(cx))),
          )
      }));
    h_flex()
      .id("device-screen")
      .size_full()
      .bg(palette.background)
      .child(
        div()
          .relative()
          .flex_1()
          .min_w_0()
          .h_full()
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
            .size_full()
          })
          .child(screen),
      )
      .child(div().flex_none().h_full().pr_3().flex().items_center().child(strip))
  }
}
