//! One device the window shows, iOS or Android, behind the same calls. Positions are given as a place in its picture, from 0 to 1
//! across and down, with the size of that picture.

use super::{Android, Appearance, Axe, CancelToken, Geometry, Hardware, Simctl, Stream, TextSize, Toolbox};
use std::{path::Path, sync::Arc};

/// What the id of an Android virtual device starts with, to tell it from the UDID of an iOS simulator.
pub const ANDROID_PREFIX: &str = "android:";

/// A picture of a screen.
#[derive(Clone, Debug)]
pub enum Picture {
  Jpeg(Vec<u8>),
  Png(Vec<u8>),
  /// Raw pixels, four bytes each, of the live stream; `number` changes when the picture does.
  Bgra {
    number: u64,
    width: u32,
    height: u32,
    pixels: Arc<Vec<u8>>,
  },
}

/// Where a finger is in a picture: across and down, each from 0 to 1.
pub type Place = (f32, f32);

/// What a finger does at one moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stroke {
  Down,
  Move,
  Up,
}

/// A running device and the tools that reach it.
#[derive(Clone, Debug)]
pub enum Device {
  Ios {
    tool: Simctl,
    id: String,
    /// The size of the screen in points, and the pixels in a point.
    points: (u32, u32),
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
  /// Starts the device `id` names and waits until its screen can be taken. A simulator also has the services a development device
  /// does not need stopped, while the screen already shows.
  pub fn open(id: &str, cancel: &CancelToken, progress: &dyn Fn(&str)) -> Result<Device, String> {
    Self::open_with(&Toolbox::system(), id, cancel, progress)
  }

  /// Like [`Self::open`], with the tools given, so that tests can stand in for them.
  pub fn open_with(tools: &Toolbox, id: &str, cancel: &CancelToken, progress: &dyn Fn(&str)) -> Result<Device, String> {
    if let Some(name) = id.strip_prefix(ANDROID_PREFIX) {
      let tool = tools.android.clone()?;
      let serial = tool.start(name, cancel, progress)?;
      return Ok(Device::Android { tool, serial });
    }
    let tool = tools.simctl.clone().ok_or("iOS Simulator requires macOS and Xcode.")?;
    tool.boot(id, cancel, progress)?;
    let (slimmed, device_id) = (tool.clone(), id.to_owned());
    std::thread::spawn(move || {
      let _ = slimmed.slim(&device_id);
    });
    let scale = tool.scale(id).unwrap_or(3.);
    let mut device = Device::Ios { tool, id: id.to_owned(), points: (0, 0), scale, touch: None, stream: None };
    device.use_touch(tools.axe.clone());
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
    self.use_touch(Axe::find());
  }

  /// Takes `found` as the touch program of a simulator and starts the live picture it gives.
  fn use_touch(&mut self, found: Option<Axe>) {
    if let Device::Ios { id, points, scale, touch, stream, .. } = self {
      *touch = found;
      let Some(axe) = touch else { return };
      // The program tells the size of the screen, which the places of touches and the live picture are counted by.
      let Some((width, height, pixels)) = axe.screen(id) else { return };
      (*points, *scale) = ((width, height), pixels);
      *stream = Stream::start(axe.program(), id, Geometry::of(width, height, pixels)).map(Arc::new);
    }
  }

  /// A picture of the screen.
  pub fn frame(&self, scratch: &Path) -> Result<Picture, String> {
    match self {
      Device::Ios { tool, id, stream, .. } => match stream.as_ref().and_then(|stream| Some((stream.geometry(), stream.latest()?))) {
        Some((shape, (number, pixels))) => Ok(Picture::Bgra { number, width: shape.width, height: shape.height, pixels }),
        None => tool.frame(id, scratch).map(Picture::Jpeg),
      },
      Device::Android { tool, serial } => tool.frame(serial, scratch).map(Picture::Png),
    }
  }

  /// Puts a finger down on a place, moves it there or lifts it, so that the device follows the pointer while it is held.
  pub fn touch(&self, stroke: Stroke, at: Place, size: (u32, u32)) -> Result<(), String> {
    match self {
      Device::Ios { id, points, touch, .. } => {
        let axe = touch.as_ref().ok_or(NO_TOUCH)?;
        // The places are of the picture. A picture that lies on its side takes the screen's sides the other way round.
        let turned = (size.0 > size.1) != (points.0 > points.1);
        let (x, y) = place(at, if turned { (points.1, points.0) } else { *points });
        match stroke {
          Stroke::Down | Stroke::Move => axe.down(id, x, y),
          Stroke::Up => axe.up(id, x, y),
        }
      }
      Device::Android { tool, serial } => tool.touch(serial, stroke, place(at, size), size.0 > size.1),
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

/// The point of a screen of `size` that a place is.
fn place(at: Place, size: (u32, u32)) -> (u32, u32) {
  ((at.0.clamp(0., 1.) * size.0 as f32).round() as u32, (at.1.clamp(0., 1.) * size.1 as f32).round() as u32)
}

/// What is answered to a touch that cannot be sent.
const NO_TOUCH: &str = "Install AXe to touch the simulator.";
