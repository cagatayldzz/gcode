//! The part of an Android emulator the window shows and controls itself. The emulator runs without a window of its own; its screen is
//! read and touched through `adb`, with arguments fixed here.

use super::{Appearance, TextSize};
use std::{
  path::PathBuf,
  process::{Command, Stdio},
  time::{Duration, Instant},
};

/// How long a virtual device may take to start.
const BOOT: Duration = Duration::from_secs(240);

/// What the emulator is started without: a window, sound, the boot animation and cameras. None of them shows in the app's panel, and
/// each costs time or power.
const SLIM_ARGUMENTS: [&str; 7] = ["-no-window", "-no-audio", "-no-boot-anim", "-camera-back", "none", "-camera-front", "none"];

/// The Android SDK programs of this machine.
#[derive(Clone, Debug)]
pub struct Android {
  adb: PathBuf,
  emulator: PathBuf,
}

impl Android {
  /// The SDK under `ANDROID_HOME`, `ANDROID_SDK_ROOT` or the folder Android Studio uses; an error says what is missing.
  pub fn find() -> Result<Android, String> {
    let root = std::env::var_os("ANDROID_HOME")
      .or_else(|| std::env::var_os("ANDROID_SDK_ROOT"))
      .map(PathBuf::from)
      .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Android/sdk")))
      .ok_or("The Android SDK was not found.")?;
    let android = Android { adb: root.join("platform-tools/adb"), emulator: root.join("emulator/emulator") };
    if android.adb.is_file() && android.emulator.is_file() {
      Ok(android)
    } else {
      Err("The Android SDK is not complete. Set up the Android Emulator from the device list.".into())
    }
  }

  /// Runs `adb` and answers the bytes it printed. It is called many times a second for pictures, so it does not write to the
  /// activity log.
  fn adb(&self, arguments: &[&str]) -> Result<Vec<u8>, String> {
    let output = Command::new(&self.adb).args(arguments).stdin(Stdio::null()).output().map_err(|error| format!("Could not run adb: {error}"))?;
    if output.status.success() {
      Ok(output.stdout)
    } else {
      Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
  }

  /// Runs a command on one device and answers its text.
  fn shell(&self, serial: &str, arguments: &[&str]) -> Result<String, String> {
    let words: Vec<&str> = ["-s", serial, "shell"].into_iter().chain(arguments.iter().copied()).collect();
    self.adb(&words).map(|bytes| String::from_utf8_lossy(&bytes).trim().to_owned())
  }

  /// The serial of the running emulator of a virtual device.
  fn serial_of(&self, name: &str) -> Option<String> {
    let listing = String::from_utf8_lossy(&self.adb(&["devices"]).ok()?).into_owned();
    listing.lines().filter_map(|line| line.split_once('\t')).filter(|(serial, _)| serial.starts_with("emulator-")).map(|(serial, _)| serial).find_map(
      |serial| {
        let answer = self.adb(&["-s", serial, "emu", "avd", "name"]).ok()?;
        (String::from_utf8_lossy(&answer).lines().next().map(str::trim) == Some(name)).then(|| serial.to_owned())
      },
    )
  }

  /// Makes sure the virtual device runs and has booted, and answers its serial. An emulator that is already running is used as it is.
  pub fn start(&self, name: &str) -> Result<String, String> {
    check_name(name)?;
    let deadline = Instant::now() + BOOT;
    let mut child = None;
    if self.serial_of(name).is_none() {
      let started = Command::new(&self.emulator)
        .args(["-avd", name])
        .args(SLIM_ARGUMENTS)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("Could not start Android Emulator: {error}"))?;
      child = Some(started);
    }
    let serial = loop {
      if let Some(serial) = self.serial_of(name) {
        if self.shell(&serial, &["getprop", "sys.boot_completed"]).is_ok_and(|answer| answer == "1") {
          break serial;
        }
      }
      if let Some(status) = child.as_mut().and_then(|child| child.try_wait().ok().flatten()) {
        return Err(format!("Android Emulator closed before it had started ({status}). Check the virtual device."));
      }
      if Instant::now() >= deadline {
        return Err("The virtual device did not start in time.".into());
      }
      std::thread::sleep(Duration::from_secs(1));
    };
    // The emulator outlives this call; it is collected when it ends.
    if let Some(mut child) = child {
      std::thread::spawn(move || {
        let _ = child.wait();
      });
    }
    Ok(serial)
  }

  /// A picture of the screen, as a PNG. The emulator's own console writes it on this computer, which is several times faster than
  /// having the device capture and send its screen.
  pub fn frame(&self, serial: &str, scratch: &std::path::Path) -> Result<Vec<u8>, String> {
    let folder = scratch.join(serial);
    std::fs::create_dir_all(&folder).map_err(|error| format!("Could not take a picture of the screen: {error}"))?;
    let at = folder.to_string_lossy();
    self
      .adb(&["-s", serial, "emu", "screenrecord", "screenshot", &at])
      .map_err(|error| format!("Could not take a picture of the screen: {error}"))?;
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

  /// Touches one point, in pixels.
  pub fn tap(&self, serial: &str, x: u32, y: u32) -> Result<(), String> {
    self.shell(serial, &["input", "tap", &x.to_string(), &y.to_string()]).map(|_| ())
  }

  /// Drags from one point to another over `millis` milliseconds, in pixels.
  pub fn swipe(&self, serial: &str, from: (u32, u32), to: (u32, u32), millis: u64) -> Result<(), String> {
    let words = ["input", "swipe", &from.0.to_string(), &from.1.to_string(), &to.0.to_string(), &to.1.to_string(), &millis.to_string()];
    self.shell(serial, &words).map(|_| ())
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

  /// Turns the device off.
  pub fn shutdown(&self, serial: &str) -> Result<(), String> {
    self.adb(&["-s", serial, "emu", "kill"]).map(|_| ())
  }
}

/// A name of a virtual device as the SDK writes them; anything else could be read as an option.
fn check_name(name: &str) -> Result<(), String> {
  if !name.is_empty() && !name.starts_with('-') && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')) {
    Ok(())
  } else {
    Err("This is not the name of a virtual device.".into())
  }
}
