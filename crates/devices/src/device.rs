//! One device the window shows, iOS or Android, behind the same calls. Positions are given as a place in its picture, from 0 to 1
//! across and down, with the size of that picture.

use super::{Android, Appearance, Axe, CancelToken, Geometry, Hardware, Live, Shot, Simctl, Stream, TextSize, Toolbox};
use std::{
  path::Path,
  sync::{Arc, OnceLock},
};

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

/// What the touch program told of a simulator's screen, and the live picture started from it.
#[derive(Debug)]
pub struct Shown {
  /// The size of the screen in points.
  points: (u32, u32),
  /// The live picture; without it screenshots are taken one by one, which is much slower.
  stream: Option<Stream>,
}

impl Shown {
  /// A screen of `points` without a live picture, so that tests can stand in for the program's answer.
  pub fn new(points: (u32, u32)) -> Shown {
    Shown { points, stream: None }
  }
}

/// A running device and the tools that reach it.
#[derive(Clone, Debug)]
pub enum Device {
  Ios {
    tool: Simctl,
    id: String,
    /// What sends touches; `None` while it is not installed.
    touch: Option<Axe>,
    /// The screen as the touch program told it, empty until it has answered; every copy of the device shares it.
    shown: Arc<OnceLock<Shown>>,
  },
  Android {
    tool: Android,
    serial: String,
    /// The live pictures and touches of the emulator; without them its console is used, which is much slower.
    live: Option<Arc<Live>>,
    /// The size of the screen in pixels, upright.
    screen: (u32, u32),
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
      let (live, screen) = tool.live(&serial).map_or((None, (0, 0)), |(live, screen)| (Some(Arc::new(live)), screen));
      return Ok(Device::Android { tool, serial, live, screen });
    }
    let tool = tools.simctl.clone().ok_or("iOS Simulator requires macOS and Xcode.")?;
    tool.boot(id, cancel, progress)?;
    let (slimmed, device_id) = (tool.clone(), id.to_owned());
    std::thread::spawn(move || {
      let _ = slimmed.slim(&device_id);
    });
    let device = Device::Ios { tool, id: id.to_owned(), touch: tools.axe.clone(), shown: Arc::default() };
    // Asked here so that the live picture already runs when the screen is first read.
    device.shown();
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

  /// Looks for the touch program again, after it was installed. The screen is asked for when it is next needed, so this returns at
  /// once.
  pub fn find_touch(&mut self) {
    if let Device::Ios { touch, shown, .. } = self {
      *touch = Axe::find();
      *shown = Arc::default();
    }
  }

  /// The screen of a simulator as the touch program tells it. A simulator that has just started may not answer yet, so it is asked
  /// again until it does: without the size, every touch would land in a corner of the screen.
  fn shown(&self) -> Option<&Shown> {
    let Device::Ios { id, touch: Some(axe), shown, .. } = self else { return None };
    if shown.get().is_none() {
      let (width, height, scale) = axe.screen(id)?;
      // Only the first answer starts a live picture.
      shown.get_or_init(|| Shown { points: (width, height), stream: Stream::start(axe.program(), id, Geometry::of(width, height, scale)) });
    }
    shown.get()
  }

  /// A picture of the screen.
  pub fn frame(&self, scratch: &Path) -> Result<Picture, String> {
    match self {
      Device::Ios { tool, id, .. } => {
        match self.shown().and_then(|shown| shown.stream.as_ref()).and_then(|stream| Some((stream.geometry(), stream.latest()?))) {
          Some((shape, (number, pixels))) => Ok(Picture::Bgra { number, width: shape.width, height: shape.height, pixels }),
          None => tool.frame(id, scratch).map(Picture::Jpeg),
        }
      }
      Device::Android { tool, serial, live, .. } => match live.as_ref().and_then(|live| live.latest()) {
        Some(Shot { number, width, height, pixels }) => Ok(Picture::Bgra { number, width, height, pixels }),
        None => tool.frame(serial, scratch).map(Picture::Png),
      },
    }
  }

  /// Puts a finger down on a place, moves it there or lifts it, so that the device follows the pointer while it is held.
  pub fn touch(&self, stroke: Stroke, at: Place, size: (u32, u32)) -> Result<(), String> {
    match self {
      Device::Ios { id, touch, .. } => {
        let axe = touch.as_ref().ok_or(NO_TOUCH)?;
        let points = self.shown().ok_or(NO_SCREEN)?.points;
        // The places are of the picture. A picture that lies on its side takes the screen's sides the other way round.
        let turned = (size.0 > size.1) != (points.0 > points.1);
        let (x, y) = place(at, if turned { (points.1, points.0) } else { points });
        match stroke {
          Stroke::Down | Stroke::Move => axe.down(id, x, y),
          Stroke::Up => axe.up(id, x, y),
        }
      }
      Device::Android { tool, serial, live, screen } => {
        // The picture of the live link is smaller than the screen, so the place is counted on the screen itself.
        let turned = size.0 > size.1;
        let size = match live {
          Some(_) if turned => (screen.1, screen.0),
          Some(_) => *screen,
          None => size,
        };
        // A turned screen is touched by Android's own command, as the link counts from the upright one.
        match live.as_ref().filter(|live| !turned && live.latest().is_some()) {
          Some(live) => live.touch(place(at, size), stroke != Stroke::Up),
          None => tool.touch(serial, stroke, place(at, size), turned),
        }
      }
    }
  }

  /// Goes to the home screen.
  pub fn home(&self) -> Result<(), String> {
    match self {
      Device::Ios { id, touch: Some(touch), .. } => touch.home(id),
      // Without the touch program the simulator's own menu is used, which shows its application.
      Device::Ios { .. } => super::press(Hardware::Home),
      Device::Android { tool, serial, .. } => tool.key(serial, "KEYCODE_HOME"),
    }
  }

  /// Presses one of Android's navigation keys; an iOS device has none.
  pub fn android_key(&self, key: &str) -> Result<(), String> {
    match self {
      Device::Android { tool, serial, .. } => tool.key(serial, key),
      Device::Ios { .. } => Ok(()),
    }
  }

  /// Turns the device a quarter.
  pub fn rotate(&self) -> Result<(), String> {
    match self {
      Device::Ios { .. } => super::press(Hardware::RotateLeft),
      Device::Android { tool, serial, .. } => tool.rotate(serial),
    }
  }

  /// The look the device has now.
  pub fn appearance(&self) -> Result<Appearance, String> {
    match self {
      Device::Ios { tool, id, .. } => tool.appearance(id),
      Device::Android { tool, serial, .. } => tool.appearance(serial),
    }
  }

  /// Gives the device a look.
  pub fn set_appearance(&self, appearance: Appearance) -> Result<(), String> {
    match self {
      Device::Ios { tool, id, .. } => tool.set_appearance(id, appearance),
      Device::Android { tool, serial, .. } => tool.set_appearance(serial, appearance),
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
      Device::Android { tool, serial, .. } => tool.set_text_size(serial, size),
    }
  }

  /// Saves a picture of the screen as a PNG.
  pub fn save_screenshot(&self, target: &Path) -> Result<(), String> {
    match self {
      Device::Ios { tool, id, .. } => tool.save_screenshot(id, target),
      Device::Android { tool, serial, .. } => tool.save_screenshot(serial, target),
    }
  }

  /// Turns the device off.
  pub fn shutdown(&self) -> Result<(), String> {
    match self {
      Device::Ios { tool, id, .. } => tool.shutdown(id),
      Device::Android { tool, serial, .. } => tool.shutdown(serial),
    }
  }
}

/// The point of a screen of `size` that a place is.
fn place(at: Place, size: (u32, u32)) -> (u32, u32) {
  ((at.0.clamp(0., 1.) * size.0 as f32).round() as u32, (at.1.clamp(0., 1.) * size.1 as f32).round() as u32)
}

/// What is answered to a touch that cannot be sent.
const NO_TOUCH: &str = "Install AXe to touch the simulator.";

/// What is answered to a touch made before the size of the screen is known.
const NO_SCREEN: &str = "AXe has not told the size of the simulator's screen yet. Try again in a moment.";
