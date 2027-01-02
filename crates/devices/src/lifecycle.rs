//! Starting and stopping Android virtual devices: a device that runs already is used as it is, a start reports how far it is and
//! why it failed, only an emulator started here is ever ended by a start that is given up, and nothing about the device is written.

use super::Android;
use std::{
  collections::HashMap,
  fs,
  path::{Path, PathBuf},
  process::{Child, Command, Stdio},
  sync::{Mutex, PoisonError},
  thread,
  time::{Duration, Instant},
};
use ws_process::{CancelToken, CANCELLED};

/// How long a device may take to turn off.
const STOP: Duration = Duration::from_secs(60);

/// How often a starting or stopping device is looked at.
const POLL: Duration = Duration::from_millis(500);

/// The most lines of the emulator's messages that are told as the reason of a failure.
const REASON_LINES: usize = 3;

/// The emulators this process started and that still run, by device name, so that a second start never makes a second one.
static OWNED: Mutex<Option<HashMap<String, u32>>> = Mutex::new(None);

/// Runs `change` on the list of started emulators.
fn owned<T>(change: impl FnOnce(&mut HashMap<String, u32>) -> T) -> T {
  change(OWNED.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_default())
}

/// How one start goes.
#[derive(Clone, Debug)]
pub struct Boot {
  /// The arguments after `-avd <name>`.
  pub arguments: Vec<String>,
  /// How long the device may take to be ready.
  pub limit: Duration,
  /// Whether an emulator started here is ended when it is not ready in time.
  pub stop_when_late: bool,
}

impl Android {
  /// Whether the virtual device runs or is on its way up, also when it was started elsewhere.
  pub fn is_running(&self, name: &str) -> bool {
    owned(|started| started.contains_key(name)) || self.serial_of(name).is_some() || self.locked(name)
  }

  /// The names of the virtual devices whose emulators answer.
  pub fn running_names(&self) -> Vec<String> {
    self.emulators().iter().filter_map(|serial| self.name_of(serial)).collect()
  }

  /// Whether an emulator holds the device's lock: one that was just started is not known to `adb` yet, but has written it. A
  /// lock left behind by an emulator that crashed names a process that is gone.
  fn locked(&self, name: &str) -> bool {
    let Some(folder) = self.avd_home.as_ref() else { return false };
    let lock = folder.join(format!("{name}.avd/hardware-qemu.ini.lock"));
    let text = fs::read_to_string(&lock).or_else(|_| fs::read_to_string(lock.join("pid")));
    text.ok().and_then(|text| text.trim_matches(|c: char| !c.is_ascii_digit()).parse::<u32>().ok()).is_some_and(alive)
  }

  /// Makes sure the device runs and has booted, and answers its serial; `None` where there is no `adb` to ask. `progress` is told
  /// each new stage.
  pub fn boot(&self, name: &str, boot: &Boot, cancel: &CancelToken, progress: &dyn Fn(&str)) -> Result<Option<String>, String> {
    super::android::check_name(name)?;
    if cancel.is_cancelled() {
      return Err(CANCELLED.into());
    }
    let has_adb = self.adb.is_file();
    let mut started = None;
    if self.is_running(name) {
      progress("The device is already running. Waiting for it…");
    } else {
      progress("Starting the emulator…");
      started = Some(Emulator::spawn(&self.emulator, name, &boot.arguments)?);
    }
    if !has_adb {
      // Older SDK layouts without `adb` still report a failure that happens at once.
      thread::sleep(Duration::from_millis(200));
      return match started.as_mut().and_then(Emulator::ended) {
        Some(Ended { success: false, reason }) => Err(format!("Android Emulator closed before it had started. {reason}")),
        _ => {
          started.into_iter().for_each(Emulator::keep);
          Ok(None)
        }
      };
    }
    let deadline = Instant::now() + boot.limit;
    let mut booting = false;
    loop {
      if let Some(serial) = self.serial_of(name) {
        if !booting {
          progress("Android is booting…");
          booting = true;
        }
        if self.booted(&serial, cancel) {
          started.into_iter().for_each(Emulator::keep);
          return Ok(Some(serial));
        }
      }
      if let Some(Ended { reason, .. }) = started.as_mut().and_then(Emulator::ended) {
        return Err(format!("Android Emulator closed before it had started. {reason}"));
      }
      if cancel.is_cancelled() {
        // Only what this start launched is ended; a device that ran before stays.
        started.into_iter().for_each(Emulator::end);
        return Err(CANCELLED.into());
      }
      if Instant::now() >= deadline {
        let reason = started.as_ref().map(|emulator| reason_in(&emulator.log)).unwrap_or_default();
        match started {
          Some(emulator) if boot.stop_when_late => emulator.end(),
          other => other.into_iter().for_each(Emulator::keep),
        }
        return Err(format!("The virtual device did not start in time. {reason}").trim_end().to_owned());
      }
      thread::sleep(POLL);
    }
  }

  /// Turns the emulator with this serial off and waits until it is gone.
  pub fn stop(&self, serial: &str, cancel: &CancelToken) -> Result<(), String> {
    let name = self.name_of(serial);
    self.adb_text(&["-s", serial, "emu", "kill"], Some(cancel))?;
    let deadline = Instant::now() + STOP;
    // It saves its state before it goes, so the answer to `kill` is not the end of it.
    while self.emulators().iter().any(|running| running == serial) || name.as_deref().is_some_and(|name| self.locked(name)) {
      if cancel.is_cancelled() {
        return Err(CANCELLED.into());
      }
      if Instant::now() >= deadline {
        return Err("The virtual device did not turn off in time.".into());
      }
      thread::sleep(POLL);
    }
    Ok(())
  }

  /// Turns the virtual device with this name off.
  pub fn stop_named(&self, name: &str, cancel: &CancelToken) -> Result<(), String> {
    let serial = self.serial_of(name).ok_or("This device is not running, or does not answer yet.")?;
    self.stop(&serial, cancel)
  }
}

/// Whether a process with this id runs.
fn alive(id: u32) -> bool {
  Command::new("kill").args(["-0", &id.to_string()]).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|status| status.success())
}

/// How an emulator that was started here ended.
struct Ended {
  success: bool,
  reason: String,
}

/// An emulator this start launched, and the file its messages go to.
struct Emulator {
  name: String,
  child: Child,
  log: PathBuf,
}

impl Emulator {
  /// Launches the emulator of a device. Its messages go to a file, so that a failure can say why.
  fn spawn(program: &Path, name: &str, arguments: &[String]) -> Result<Self, String> {
    let log = std::env::temp_dir().join(format!("emulator-{name}-{}.log", std::process::id()));
    let output = fs::File::create(&log).map_err(|error| format!("Could not start Android Emulator: {error}"))?;
    let errors = output.try_clone().map_err(|error| format!("Could not start Android Emulator: {error}"))?;
    let mut command = Command::new(program);
    // The emulator draws its own window; a console beside it is of no use.
    ws_process::hide_console(&mut command);
    let child = command
      .args(["-avd", name])
      .args(arguments)
      .stdin(Stdio::null())
      .stdout(output)
      .stderr(errors)
      .spawn()
      .map_err(|error| format!("Could not start Android Emulator: {error}"))?;
    owned(|started| started.insert(name.to_owned(), child.id()));
    Ok(Self { name: name.to_owned(), child, log })
  }

  /// How it ended, once it has.
  fn ended(&mut self) -> Option<Ended> {
    let status = self.child.try_wait().ok().flatten()?;
    let said = reason_in(&self.log);
    forget(&self.name, self.child.id(), &self.log);
    let reason = if said.is_empty() { format!("It ended with {status}. Check the virtual device.") } else { said };
    Some(Ended { success: status.success(), reason })
  }

  /// Leaves it running; it is collected when it ends.
  fn keep(mut self) {
    thread::spawn(move || {
      let _ = self.child.wait();
      forget(&self.name, self.child.id(), &self.log);
    });
  }

  /// Ends it.
  fn end(mut self) {
    let _ = self.child.kill();
    self.keep();
  }
}

/// Takes an emulator that ended off the list, with its messages.
fn forget(name: &str, id: u32, log: &Path) {
  owned(|started| {
    if started.get(name) == Some(&id) {
      started.remove(name);
      let _ = fs::remove_file(log);
    }
  });
}

/// The lines of the emulator's messages that say what went wrong: its errors, or else its last words.
fn reason_in(log: &Path) -> String {
  let bytes = fs::read(log).unwrap_or_default();
  // Only the end matters, and a long run writes a lot.
  let text = String::from_utf8_lossy(&bytes[bytes.len().saturating_sub(16 * 1024)..]).into_owned();
  let lines: Vec<&str> = text.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
  let errors: Vec<&str> = lines.iter().copied().filter(|line| ["ERROR", "FATAL", "PANIC", "error:"].iter().any(|mark| line.contains(mark))).collect();
  let told = if errors.is_empty() { &lines } else { &errors };
  told[told.len().saturating_sub(REASON_LINES)..].join(" ")
}
