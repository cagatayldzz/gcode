//! The part of an Android emulator the window shows and controls itself. The emulator runs without a window of its own; its screen is
//! read and touched through `adb`, with arguments fixed here.

use super::{lifecycle::Boot, run::within, Appearance, Console, TextSize};
use std::{
  path::PathBuf,
  process::Command,
  sync::{Arc, Mutex},
  time::{Duration, Instant},
};
use ws_process::CancelToken;

/// How long a virtual device may take to start.
const BOOT: Duration = Duration::from_secs(240);

/// How long one question to `adb` may take.
const ASK: Duration = Duration::from_secs(20);

/// What the emulator is started without: a window, sound, the boot animation and cameras. None of them shows in the app's panel, and
/// each costs time or power.
const SLIM_ARGUMENTS: [&str; 10] =
  ["-no-window", "-no-audio", "-no-boot-anim", "-camera-back", "none", "-camera-front", "none", "-gpu", "host", "-no-metrics"];

/// The widest screen an emulator started here gets. A phone's full screen takes twice as long to picture and shows no more in the
/// panel.
const WIDTH: u32 = 720;

/// The snapshot that quick start loads and saves for the smaller screen, so that the one Android Studio uses is left alone.
const SNAPSHOT: &str = "panel";

/// The Android SDK programs of this machine.
#[derive(Clone, Debug)]
pub struct Android {
  pub(crate) adb: PathBuf,
  pub(crate) emulator: PathBuf,
  /// Where the virtual devices are defined.
  pub(crate) avd_home: Option<PathBuf>,
  /// The console of the emulator that was used last, kept open and shared by every copy.
  console: Arc<Mutex<Option<Console>>>,
}

impl Android {
  /// The SDK under `ANDROID_HOME`, `ANDROID_SDK_ROOT` or the folder Android Studio uses; an error says what is missing.
  pub fn find() -> Result<Android, String> {
    let root = std::env::var_os("ANDROID_HOME")
      .or_else(|| std::env::var_os("ANDROID_SDK_ROOT"))
      .map(PathBuf::from)
      .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Android/sdk")))
      .ok_or("The Android SDK was not found.")?;
    let android = Android::at(root.join("platform-tools/adb"), root.join("emulator/emulator"), avd_home());
    if android.adb.is_file() && android.emulator.is_file() {
      Ok(android)
    } else {
      Err("The Android SDK is not complete. Set up the Android Emulator from the device list.".into())
    }
  }

  /// The tools at these places, with the virtual devices defined in `avd_home`.
  pub fn at(adb: PathBuf, emulator: PathBuf, avd_home: Option<PathBuf>) -> Android {
    Android { adb, emulator, avd_home, console: Arc::default() }
  }

  /// Runs `adb` and answers the bytes it printed. It is called many times a second for pictures, so it does not write to the
  /// activity log.
  fn adb(&self, arguments: &[&str]) -> Result<Vec<u8>, String> {
    self.adb_within(arguments, None)
  }

  /// Like [`Self::adb`], and stops when asked to.
  fn adb_within(&self, arguments: &[&str], cancel: Option<&CancelToken>) -> Result<Vec<u8>, String> {
    within(Command::new(&self.adb).args(arguments), ASK, cancel).map_err(|error| format!("adb failed: {error}"))
  }

  /// Runs `adb` and answers its text.
  pub(crate) fn adb_text(&self, arguments: &[&str], cancel: Option<&CancelToken>) -> Result<String, String> {
    self.adb_within(arguments, cancel).map(|bytes| String::from_utf8_lossy(&bytes).trim().to_owned())
  }

  /// Runs a command of the emulator's console: over the open connection, and through `adb` where that cannot be made.
  fn console(&self, serial: &str, command: &str) -> Result<(), String> {
    if let Some(port) = serial.strip_prefix("emulator-").and_then(|port| port.parse::<u16>().ok()) {
      let mut held = self.console.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
      if held.as_ref().is_none_or(|console| console.port() != port) {
        let token = std::env::var_os("HOME").and_then(|home| std::fs::read_to_string(PathBuf::from(home).join(".emulator_console_auth_token")).ok());
        *held = Console::connect(port, token.as_deref().map_or("", str::trim)).ok();
      }
      if let Some(console) = held.as_mut() {
        let done = console.run(command);
        // A connection that failed is made again next time.
        if done.is_err() {
          *held = None;
        }
        return done;
      }
    }
    let words: Vec<&str> = ["-s", serial, "emu"].into_iter().chain(command.split(' ')).collect();
    self.adb(&words).map(|_| ())
  }

  /// Runs a command on one device and answers its text.
  fn shell(&self, serial: &str, arguments: &[&str]) -> Result<String, String> {
    let words: Vec<&str> = ["-s", serial, "shell"].into_iter().chain(arguments.iter().copied()).collect();
    self.adb(&words).map(|bytes| String::from_utf8_lossy(&bytes).trim().to_owned())
  }

  /// The serials of the emulators `adb` knows.
  pub(crate) fn emulators(&self) -> Vec<String> {
    let listing = self.adb_text(&["devices"], None).unwrap_or_default();
    listing
      .lines()
      .filter_map(|line| line.split_once('\t'))
      .map(|(serial, _)| serial)
      .filter(|serial| serial.starts_with("emulator-"))
      .map(str::to_owned)
      .collect()
  }

  /// The virtual device an emulator runs.
  pub(crate) fn name_of(&self, serial: &str) -> Option<String> {
    let answer = self.adb_text(&["-s", serial, "emu", "avd", "name"], None).ok()?;
    answer.lines().next().map(|line| line.trim().to_owned())
  }

  /// The serial of the running emulator of a virtual device.
  pub(crate) fn serial_of(&self, name: &str) -> Option<String> {
    self.emulators().into_iter().find(|serial| self.name_of(serial).as_deref() == Some(name))
  }

  /// Whether Android has finished starting.
  pub(crate) fn booted(&self, serial: &str, cancel: &CancelToken) -> bool {
    self.adb_text(&["-s", serial, "shell", "getprop", "sys.boot_completed"], Some(cancel)).is_ok_and(|answer| answer == "1")
  }

  /// Makes sure the virtual device runs and has booted, and answers its serial. An emulator that is already running is used as it is.
  pub fn start(&self, name: &str, cancel: &CancelToken, progress: &dyn Fn(&str)) -> Result<String, String> {
    let arguments = SLIM_ARGUMENTS.iter().map(|argument| (*argument).to_owned()).chain(screen_arguments(self.avd_home.as_deref(), name)).collect();
    // Nobody sees an emulator without a window, so one that does not come up is ended.
    let boot = Boot { arguments, limit: BOOT, stop_when_late: true };
    self.boot(name, &boot, cancel, progress)?.ok_or_else(|| "The Android SDK has no adb.".to_owned())
  }

  /// A picture of the screen, as a PNG. The emulator's own console writes it on this computer, which is several times faster than
  /// having the device capture and send its screen.
  pub fn frame(&self, serial: &str, scratch: &std::path::Path) -> Result<Vec<u8>, String> {
    let folder = scratch.join(serial);
    std::fs::create_dir_all(&folder).map_err(|error| format!("Could not take a picture of the screen: {error}"))?;
    let at = folder.to_string_lossy();
    self.console(serial, &format!("screenrecord screenshot {at}")).map_err(|error| format!("Could not take a picture of the screen: {error}"))?;
    // The console names the file after the time, so what is in the folder is the picture.
    let mut picture = None;
    for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
      picture = std::fs::read(entry.path()).ok().or(picture);
      let _ = std::fs::remove_file(entry.path());
    }
    picture.ok_or_else(|| "The device gave no picture. It may have been turned off.".to_owned())
  }

  /// Saves a picture of the screen, as a PNG, to `target`.
  pub fn save_screenshot(&self, serial: &str, target: &std::path::Path) -> Result<(), String> {
    let png = self.adb(&["-s", serial, "exec-out", "screencap", "-p"])?;
    std::fs::write(target, png).map_err(|error| format!("Could not save the screenshot: {error}"))
  }

  /// Moves the finger through the emulator's console, which is many times faster than asking the device to make a touch.
  fn finger(&self, serial: &str, (x, y): (u32, u32), down: bool) -> Result<(), String> {
    let state = if down { "1" } else { "0" };
    self.console(serial, &format!("event mouse {x} {y} 0 {state}"))
  }

  /// Keeps a finger on one point for `millis` milliseconds, in pixels; a short time is a tap. The console counts from the upright
  /// screen, so a turned device is touched by its own command.
  pub fn hold(&self, serial: &str, at: (u32, u32), millis: u64, turned: bool) -> Result<(), String> {
    if turned {
      return self.swipe(serial, at, at, millis, turned);
    }
    self.finger(serial, at, true)?;
    std::thread::sleep(Duration::from_millis(millis));
    self.finger(serial, at, false)
  }

  /// Drags from one point to another over `millis` milliseconds, in pixels.
  pub fn swipe(&self, serial: &str, from: (u32, u32), to: (u32, u32), millis: u64, turned: bool) -> Result<(), String> {
    if turned {
      let words = ["input", "swipe", &from.0.to_string(), &from.1.to_string(), &to.0.to_string(), &to.1.to_string(), &millis.to_string()];
      return self.shell(serial, &words).map(|_| ());
    }
    // A point about every 16 ms, as a finger is read.
    let steps = (millis / 16).clamp(4, 40) as u32;
    let began = Instant::now();
    for step in 0..=steps {
      let along = |from: u32, to: u32| (from as i64 + (to as i64 - from as i64) * i64::from(step) / i64::from(steps)) as u32;
      self.finger(serial, (along(from.0, to.0), along(from.1, to.1)), true)?;
      // Each point has its own time, so that slow sends do not make the drag longer.
      let due = Duration::from_millis(millis * u64::from(step + 1) / u64::from(steps));
      std::thread::sleep(due.saturating_sub(began.elapsed()));
    }
    self.finger(serial, to, false)
  }

  /// Presses a key by Android's name for it, such as `KEYCODE_HOME`.
  pub fn key(&self, serial: &str, key: &str) -> Result<(), String> {
    self.shell(serial, &["input", "keyevent", key]).map(|_| ())
  }

  /// Turns the device a quarter.
  pub fn rotate(&self, serial: &str) -> Result<(), String> {
    self.adb(&["-s", serial, "emu", "rotate"]).map(|_| ())
  }

  /// The look the device has now.
  pub fn appearance(&self, serial: &str) -> Result<Appearance, String> {
    let answer = self.shell(serial, &["cmd", "uimode", "night"])?;
    Ok(if answer.ends_with("yes") { Appearance::Dark } else { Appearance::Light })
  }

  /// Gives the device a look.
  pub fn set_appearance(&self, serial: &str, appearance: Appearance) -> Result<(), String> {
    let night = if appearance == Appearance::Dark { "yes" } else { "no" };
    self.shell(serial, &["cmd", "uimode", "night", night]).map(|_| ())
  }

  /// Gives the device a size of text.
  pub fn set_text_size(&self, serial: &str, size: TextSize) -> Result<(), String> {
    let scale = match size {
      TextSize::Small => "0.85",
      TextSize::Default => "1.0",
      TextSize::Large => "1.15",
      TextSize::ExtraLarge => "1.3",
    };
    self.shell(serial, &["settings", "put", "system", "font_scale", scale]).map(|_| ())
  }

  /// Turns the device off and waits until it is gone.
  pub fn shutdown(&self, serial: &str) -> Result<(), String> {
    self.stop(serial, &CancelToken::default())
  }
}

/// What gives the emulator a smaller screen of the same shape and size in dots, from the virtual device's settings. Nothing is
/// written to the device: the screen is its own again when it is started elsewhere.
fn screen_arguments(avd_home: Option<&std::path::Path>, name: &str) -> Vec<String> {
  let config = avd_home.and_then(|folder| std::fs::read_to_string(folder.join(format!("{name}.avd/config.ini"))).ok());
  // A snapshot of its own in every case: the one the device is quick started from elsewhere is neither loaded nor replaced.
  let mut arguments = vec!["-snapshot".to_owned(), SNAPSHOT.to_owned()];
  if let Some((width, height, density)) = config.as_deref().and_then(smaller_screen) {
    let size = format!("{width}x{height}");
    let density = format!("qemu.sf.lcd_density={density}");
    arguments.extend(["-skin", &size, "-prop", &density].map(str::to_owned));
  }
  arguments
}

/// Where the virtual devices are defined, honouring Android's override variable.
fn avd_home() -> Option<PathBuf> {
  std::env::var_os("ANDROID_AVD_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".android/avd")))
}

/// The screen to start a virtual device with, as width, height and density: its own shape, at most [`WIDTH`] wide. `None` for one
/// that is that small already, or whose settings do not say.
pub fn smaller_screen(config: &str) -> Option<(u32, u32, u32)> {
  let value = |key: &str| config.lines().filter_map(|line| line.split_once('=')).find(|(name, _)| name.trim() == key)?.1.trim().parse::<u32>().ok();
  let (width, height, density) = (value("hw.lcd.width")?, value("hw.lcd.height")?, value("hw.lcd.density")?);
  if width <= WIDTH || height < width {
    return None;
  }
  let scaled = |length: u32| (u64::from(length) * u64::from(WIDTH) / u64::from(width)) as u32;
  // The emulator wants an even height.
  Some((WIDTH, scaled(height) & !1, scaled(density)))
}

/// A name of a virtual device as the SDK writes them; anything else could be read as an option.
pub(crate) fn check_name(name: &str) -> Result<(), String> {
  if !name.is_empty() && !name.starts_with('-') && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')) {
    Ok(())
  } else {
    Err("This is not the name of a virtual device.".into())
  }
}
