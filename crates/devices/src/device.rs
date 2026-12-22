//! One device the window shows, iOS or Android, behind the same calls. Positions are in pixels of its pictures.

use super::{Android, Appearance, Axe, Hardware, Simctl, Stream, TextSize};
use std::{path::Path, sync::Arc};

/// What the id of an Android virtual device starts with, to tell it from the UDID of an iOS simulator.
pub const ANDROID_PREFIX: &str = "android:";

/// The format of a picture of a screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Picture {
  Jpeg,
  Png,
}

/// A running device and the tools that reach it.
#[derive(Clone, Debug)]
pub enum Device {
  Ios {
    tool: Simctl,
    id: String,
    /// Pixels of the screen that make one point.
    scale: f32,
    /// What sends touches; `None` while it is not installed.
    touch: Option<Axe>,
    /// The live picture the touch program gives; without it screenshots are taken one by one, which is much slower.
    stream: Option<Arc<Stream>>,
  },
  Android {
    tool: Android,
    serial: String,
  },
}

impl Device {
  /// Starts the device `id` names and waits until its screen can be taken. A simulator that this starts also has the services a
  /// development device does not need stopped.
  pub fn open(id: &str) -> Result<Device, String> {
    if let Some(name) = id.strip_prefix(ANDROID_PREFIX) {
      let tool = Android::find()?;
      let serial = tool.start(name)?;
      return Ok(Device::Android { tool, serial });
    }
    let tool = Simctl::default();
    // One that was running before is someone else's session and is left as it is.
    let started_here = !tool.booted(id);
    tool.boot(id)?;
    if started_here {
      tool.slim(id)?;
    }
    let scale = tool.scale(id).unwrap_or(3.);
    let mut device = Device::Ios { tool, id: id.to_owned(), scale, touch: None, stream: None };
    device.find_touch();
    Ok(device)
  }

  /// Whether it is an Android device.
  pub fn is_android(&self) -> bool {
    matches!(self, Device::Android { .. })
  }

  /// Whether touches can be sent to it.
  pub fn touchable(&self) -> bool {
    !matches!(self, Device::Ios { touch: None, .. })
  }

  /// Looks for the touch program, at the start and again after it was installed.
  pub fn find_touch(&mut self) {
    if let Device::Ios { id, touch, stream, .. } = self {
      *touch = Axe::find();
      *stream = touch.as_ref().and_then(|axe| Stream::start(axe.program(), id)).map(Arc::new);
    }
  }

  /// A picture of the screen.
  pub fn frame(&self, scratch: &Path) -> Result<(Picture, Vec<u8>), String> {
    match self {
      Device::Ios { tool, id, stream, .. } => match stream.as_ref().and_then(|stream| stream.latest()) {
        Some(bytes) => Ok((Picture::Jpeg, bytes)),
        None => tool.frame(id, scratch).map(|bytes| (Picture::Jpeg, bytes)),
      },
      Device::Android { tool, serial } => tool.frame(serial, scratch).map(|bytes| (Picture::Png, bytes)),
    }
  }

  /// Touches one point.
  pub fn tap(&self, x: f32, y: f32) -> Result<(), String> {
    match self {
      Device::Ios { id, scale, touch, .. } => touch.as_ref().ok_or(NO_TOUCH)?.tap(id, (x / scale).round() as u32, (y / scale).round() as u32),
      Device::Android { tool, serial } => tool.tap(serial, x.round() as u32, y.round() as u32),
    }
  }

  /// Drags from one point to another; `millis` is how long the drag took.
  pub fn swipe(&self, from: (f32, f32), to: (f32, f32), millis: u64) -> Result<(), String> {
    match self {
      Device::Ios { id, scale, touch, .. } => {
        let point = |(x, y): (f32, f32)| ((x / scale).round() as u32, (y / scale).round() as u32);
        touch.as_ref().ok_or(NO_TOUCH)?.swipe(id, point(from), point(to))
      }
      Device::Android { tool, serial } => {
        let point = |(x, y): (f32, f32)| (x.round() as u32, y.round() as u32);
        tool.swipe(serial, point(from), point(to), millis.clamp(50, 2_000))
      }
    }
  }

  /// Goes to the home screen.
  pub fn home(&self) -> Result<(), String> {
    match self {
      Device::Ios { id, touch: Some(touch), .. } => touch.home(id),
      // Without the touch program the simulator's own menu is used, which shows its application.
      Device::Ios { .. } => super::press(Hardware::Home),
      Device::Android { tool, serial } => tool.key(serial, "KEYCODE_HOME"),
    }
  }

  /// Presses one of Android's navigation keys; an iOS device has none.
  pub fn android_key(&self, key: &str) -> Result<(), String> {
    match self {
      Device::Android { tool, serial } => tool.key(serial, key),
      Device::Ios { .. } => Ok(()),
    }
  }

  /// Turns the device a quarter.
  pub fn rotate(&self) -> Result<(), String> {
    match self {
      Device::Ios { .. } => super::press(Hardware::RotateLeft),
      Device::Android { tool, serial } => tool.rotate(serial),
    }
  }

  /// The look the device has now.
  pub fn appearance(&self) -> Result<Appearance, String> {
    match self {
      Device::Ios { tool, id, .. } => tool.appearance(id),
      Device::Android { tool, serial } => tool.appearance(serial),
    }
  }

  /// Gives the device a look.
  pub fn set_appearance(&self, appearance: Appearance) -> Result<(), String> {
    match self {
      Device::Ios { tool, id, .. } => tool.set_appearance(id, appearance),
      Device::Android { tool, serial } => tool.set_appearance(serial, appearance),
    }
  }

  /// The size of text the device has now; the default where it cannot be read.
  pub fn text_size(&self) -> Result<TextSize, String> {
    match self {
      Device::Ios { tool, id, .. } => tool.text_size(id),
      Device::Android { .. } => Ok(TextSize::Default),
    }
  }

  /// Gives the device a size of text.
  pub fn set_text_size(&self, size: TextSize) -> Result<(), String> {
    match self {
      Device::Ios { tool, id, .. } => tool.set_text_size(id, size),
      Device::Android { tool, serial } => tool.set_text_size(serial, size),
    }
  }

  /// Saves a picture of the screen as a PNG.
  pub fn save_screenshot(&self, target: &Path) -> Result<(), String> {
    match self {
      Device::Ios { tool, id, .. } => tool.save_screenshot(id, target),
      Device::Android { tool, serial } => tool.save_screenshot(serial, target),
    }
  }

  /// Turns the device off.
  pub fn shutdown(&self) -> Result<(), String> {
    match self {
      Device::Ios { tool, id, .. } => tool.shutdown(id),
      Device::Android { tool, serial } => tool.shutdown(serial),
    }
  }
}

/// What is answered to a touch that cannot be sent.
const NO_TOUCH: &str = "Install AXe to touch the simulator.";
