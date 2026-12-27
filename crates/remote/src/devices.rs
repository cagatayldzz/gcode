//! The simulators and emulators a paired phone views and controls. A request names its device and reaches only that one, so
//! that switching devices on the phone cannot send input to the wrong one. A screen is read when the phone asks for it, which
//! paces the pictures to what the network carries, and the connection to a device is given up when the phone stops asking.
//! Everything that can take long runs on a thread of its own and is reported by the list of devices.

use crate::{DeviceAction, TouchStroke};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value};
use std::{
  collections::{hash_map::DefaultHasher, HashMap},
  fs,
  hash::{Hash as _, Hasher as _},
  path::{Path, PathBuf},
  sync::{
    atomic::{AtomicU64, Ordering},
    Arc, Mutex, MutexGuard, PoisonError, Weak,
  },
  thread,
  time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use ws_devices::{CancelToken, Device, Finger, Picture, Place, Recording, Stroke, Toolbox, ANDROID_PREFIX, CANCELLED};

/// The largest video that is sent to the phone. A larger one stays on the computer.
pub const VIDEO_LIMIT: u64 = 10 * 1024 * 1024;

/// The smallest and largest longer side of a picture, and the range of its quality.
const SIDES: (u32, u32) = (240, 1600);
const QUALITIES: (u8, u8) = (20, 90);

/// The largest side a phone can name for the picture it touched.
const SCREEN_LIMIT: u32 = 10_000;

/// How long things may be left alone.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
  /// The connection to a device whose screen was not asked for is given up.
  pub idle: Duration,
  /// A finger that did not move is lifted, in case the phone left while it was down.
  pub finger: Duration,
  /// A recording is finished.
  pub recording: Duration,
}

impl Default for Limits {
  /// A phone in front asks several times a second, and a computer's recorder is not meant for long videos.
  fn default() -> Self {
    Self { idle: Duration::from_secs(15), finger: Duration::from_secs(10), recording: Duration::from_secs(300) }
  }
}

/// The finger on a device, with where it is while it is down.
struct Hand {
  finger: Finger,
  down: Option<(Place, (u32, u32), Instant)>,
}

/// A device the phone is connected to.
struct Open {
  device: Device,
  used: Mutex<Instant>,
  /// Held while a picture is taken, which one device can do once at a time; it keeps the last answer for a screen that stands
  /// still.
  picture: Mutex<Option<(u64, Value)>>,
  hand: Mutex<Option<Hand>>,
}

/// Something that takes a while and holds the device meanwhile.
struct Busy {
  state: &'static str,
  step: String,
  cancel: CancelToken,
  /// Tells this work from a later one for the same device.
  number: u64,
}

/// What the last long work of a device ended with.
#[derive(Clone)]
struct Note {
  message: String,
  failed: bool,
}

/// Everything the hub knows about the devices, each named by its id.
#[derive(Default)]
struct State {
  open: HashMap<String, Arc<Open>>,
  busy: HashMap<String, Busy>,
  notes: HashMap<String, Note>,
  recordings: HashMap<String, (Recording, Instant)>,
  videos: HashMap<String, PathBuf>,
}

/// What the hub and its threads share.
struct Inner {
  tools: Box<dyn Fn() -> Toolbox + Send + Sync>,
  /// Where pictures are written while they are read.
  scratch: PathBuf,
  /// Where recordings are kept.
  recordings: PathBuf,
  limits: Limits,
  state: Mutex<State>,
  counter: AtomicU64,
}

/// The devices of this computer as a phone sees them. Dropping it gives up every connection.
pub struct Hub {
  inner: Arc<Inner>,
}

/// A device as it is listed before the hub's own knowledge is added.
struct Listed {
  id: String,
  name: String,
  detail: String,
  platform: &'static str,
  on: bool,
}

/// The value behind a lock, whatever happened to another holder of it.
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
  value.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The devices the tools know, and what is missing.
fn listed(tools: &Toolbox) -> (Vec<Listed>, Vec<String>) {
  let (mut devices, mut problems) = (Vec::new(), Vec::new());
  match tools.simctl.as_ref().map(|simctl| simctl.devices()) {
    Some(Ok(found)) => {
      if tools.axe.is_none() {
        problems.push("Install AXe on your computer to touch iOS simulators. Without it their screens can only be watched.".to_string());
      }
      devices.extend(found.into_iter().map(|one| Listed { id: one.id, name: one.name, detail: one.runtime, platform: "ios", on: one.booted }));
    }
    Some(Err(error)) => problems.push(error),
    None => problems.push("iOS simulators need a Mac with Xcode.".to_string()),
  }
  match &tools.android {
    Ok(android) => match android.virtual_devices() {
      Ok(names) => {
        let running = android.running_names();
        devices.extend(names.into_iter().map(|name| Listed {
          id: ws_devices::Android::device_id(&name),
          detail: "Android".to_string(),
          platform: "android",
          on: running.contains(&name),
          name: name.replace('_', " "),
        }));
      }
      Err(error) => problems.push(error),
    },
    Err(error) => problems.push(error.clone()),
  }
  (devices, problems)
}

impl Hub {
  /// A hub with this computer's tools. `scratch` holds pictures while they are read, `recordings` the videos that are kept.
  pub fn new(scratch: PathBuf, recordings: PathBuf) -> Hub {
    Self::with(Toolbox::system, scratch, recordings, Limits::default())
  }

  /// A hub with the tools `tools` answers each time, for tests that stand in for them.
  pub fn with(tools: impl Fn() -> Toolbox + Send + Sync + 'static, scratch: PathBuf, recordings: PathBuf, limits: Limits) -> Hub {
    let inner = Arc::new(Inner { tools: Box::new(tools), scratch, recordings, limits, state: Mutex::default(), counter: AtomicU64::new(0) });
    // What the phone left alone is given up even when nothing more is asked. The thread ends with the hub.
    let weak = Arc::downgrade(&inner);
    let pause = (limits.idle.min(limits.finger) / 4).clamp(Duration::from_millis(10), Duration::from_secs(1));
    thread::spawn(move || tidy(&weak, pause));
    Hub { inner }
  }

  /// The devices with their state, and what is missing for them.
  pub fn list(&self) -> Value {
    let tools = (self.inner.tools)();
    let (devices, problems) = listed(&tools);
    let state = lock(&self.inner.state);
    let devices: Vec<Value> = devices
      .into_iter()
      .map(|one| {
        let open = state.open.get(&one.id);
        let busy = state.busy.get(&one.id);
        let note = state.notes.get(&one.id);
        // Work that changes the power of a device says more than what the tools see meanwhile.
        let power = match busy.map(|busy| busy.state) {
          Some(power @ ("starting" | "stopping")) => power,
          _ if one.on || open.is_some() => "on",
          _ => "off",
        };
        let touch = open.map_or(one.platform == "android" || tools.axe.is_some(), |open| open.device.touchable());
        json!({
          "id": one.id,
          "name": one.name,
          "detail": one.detail,
          "platform": one.platform,
          "state": power,
          "step": busy.map(|busy| busy.step.clone()),
          "attached": open.is_some(),
          "touch": touch,
          "recording": state.recordings.contains_key(&one.id),
          "video": state.videos.contains_key(&one.id),
          "message": note.map(|note| note.message.clone()),
          "failed": note.is_some_and(|note| note.failed),
        })
      })
      .collect();
    json!({ "devices": devices, "problems": problems })
  }

  /// The screen of a connected device. `{"detached": true}` says that there is no connection, which starting it makes.
  pub fn frame(&self, id: &str, longest: u32, quality: u8) -> Result<Value, String> {
    let Some(open) = self.open(id) else { return Ok(json!({ "detached": true })) };
    let (longest, quality) = (longest.clamp(SIDES.0, SIDES.1), quality.clamp(QUALITIES.0, QUALITIES.1));
    let mut last = lock(&open.picture);
    let picture = fs::create_dir_all(&self.inner.scratch)
      .map_err(|error| format!("Could not take a picture of the screen: {error}"))
      .and_then(|()| open.device.frame(&self.inner.scratch));
    let picture = match picture {
      Ok(picture) => picture,
      Err(error) => {
        // Turned off or gone: the phone reads the list again and connects anew.
        drop(last);
        lock(&self.inner.state).open.remove(id);
        return Err(error);
      }
    };
    let mut hasher = DefaultHasher::new();
    match &picture {
      Picture::Jpeg(bytes) | Picture::Png(bytes) => bytes.hash(&mut hasher),
      Picture::Bgra { number, .. } => number.hash(&mut hasher),
    }
    (longest, quality).hash(&mut hasher);
    let mark = hasher.finish();
    // A screen that stands still is not encoded again.
    if let Some((_, answer)) = last.as_ref().filter(|(known, _)| *known == mark) {
      return Ok(answer.clone());
    }
    let (bytes, (width, height)) = picture.jpeg(longest, quality)?;
    let answer = json!({ "width": width, "height": height, "image": STANDARD.encode(bytes) });
    *last = Some((mark, answer.clone()));
    Ok(answer)
  }

  /// Puts a finger down on a connected device, moves it or lifts it.
  pub fn touch(&self, id: &str, stroke: TouchStroke, x: u16, y: u16, width: u32, height: u32) -> Result<Value, String> {
    let open = self.open(id).ok_or(NOT_CONNECTED)?;
    if !open.device.touchable() {
      return Err("Install AXe on your computer to touch the simulator.".into());
    }
    let at = (f32::from(x.min(10_000)) / 10_000., f32::from(y.min(10_000)) / 10_000.);
    let size = (width.clamp(1, SCREEN_LIMIT), height.clamp(1, SCREEN_LIMIT));
    let mut held = lock(&open.hand);
    let hand = held.get_or_insert_with(|| Hand { finger: Finger::new(open.device.clone(), self.refused(id)), down: None });
    match stroke {
      TouchStroke::Down => {
        // A lift that never arrived is made up for first.
        if let Some((at, size, _)) = hand.down.take() {
          hand.finger.touch(Stroke::Up, at, size);
        }
        hand.finger.touch(Stroke::Down, at, size);
        hand.down = Some((at, size, Instant::now()));
      }
      // A move or lift without a press before it belongs to a finger that is up already.
      TouchStroke::Move if hand.down.is_some() => {
        hand.finger.touch(Stroke::Move, at, size);
        hand.down = Some((at, size, Instant::now()));
      }
      TouchStroke::Up if hand.down.is_some() => {
        hand.finger.touch(Stroke::Up, at, size);
        hand.down = None;
      }
      TouchStroke::Move | TouchStroke::Up => {}
    }
    Ok(json!({}))
  }

  /// Does one thing with a device. A project named by the action has to be one the computer lists, which the caller checks.
  pub fn act(&self, id: &str, action: DeviceAction) -> Result<Value, String> {
    match action {
      DeviceAction::Start => self.start(id),
      DeviceAction::Stop => self.stop(id),
      DeviceAction::Release => {
        lock(&self.inner.state).open.remove(id);
        Ok(json!({}))
      }
      // A simulator with AXe takes Home by its id; turning one goes through Apple's menu in any case.
      DeviceAction::Home => self.hardware(id, |device| !device.touchable(), Device::home),
      DeviceAction::Back => self.android_key(id, "KEYCODE_BACK"),
      DeviceAction::Recents => self.android_key(id, "KEYCODE_APP_SWITCH"),
      DeviceAction::Rotate => self.hardware(id, |_| true, Device::rotate),
      DeviceAction::Link { url } => {
        let url = url.trim();
        ws_devices::check_link(url)?;
        self.connected(id)?.device.open_link(url).map(|()| json!({}))
      }
      DeviceAction::Logs => Ok(json!({ "text": self.connected(id)?.device.log_tail()? })),
      DeviceAction::Screenshot => self.screenshot(id),
      DeviceAction::Record => self.record(id),
      DeviceAction::Finish => self.finish(id),
      DeviceAction::Video => self.video(id),
      DeviceAction::Builds { project } => {
        let builds = ws_devices::builds(Path::new(&project), id.starts_with(ANDROID_PREFIX));
        let builds: Vec<Value> = builds.into_iter().map(|build| json!({ "path": build.path })).collect();
        Ok(json!({ "builds": builds }))
      }
      DeviceAction::Install { project, build } => self.install(id, Path::new(&project), &build),
    }
  }

  /// The connection to a device, marked as in use.
  fn open(&self, id: &str) -> Option<Arc<Open>> {
    let open = lock(&self.inner.state).open.get(id).cloned()?;
    *lock(&open.used) = Instant::now();
    Some(open)
  }

  /// The connection to a device, or why there is none.
  fn connected(&self, id: &str) -> Result<Arc<Open>, String> {
    self.open(id).ok_or_else(|| NOT_CONNECTED.to_string())
  }

  /// What a finger reports a touch that did not arrive to.
  fn refused(&self, id: &str) -> impl Fn(String) + Send + 'static {
    let (inner, id) = (Arc::downgrade(&self.inner), id.to_string());
    move |message| {
      if let Some(inner) = inner.upgrade() {
        lock(&inner.state).notes.insert(id.clone(), Note { message, failed: true });
      }
    }
  }

  /// Runs `work` for a device on a thread of its own, unless something else holds the device. What it answers is noted.
  fn later(
    &self,
    id: &str,
    state: &'static str,
    step: &str,
    work: impl FnOnce(&Inner, &str, &CancelToken, u64) -> Result<Option<String>, String> + Send + 'static,
  ) -> Result<Value, String> {
    let cancel = CancelToken::default();
    let number = self.inner.counter.fetch_add(1, Ordering::Relaxed);
    {
      let mut held = lock(&self.inner.state);
      if let Some(busy) = held.busy.get(id) {
        return if busy.state == state { Ok(json!({})) } else { Err("The device is busy. Try again in a moment.".into()) };
      }
      held.notes.remove(id);
      held.busy.insert(id.to_string(), Busy { state, step: step.to_string(), cancel: cancel.clone(), number });
    }
    let (inner, id) = (self.inner.clone(), id.to_string());
    thread::spawn(move || {
      let result = work(&inner, &id, &cancel, number);
      let mut held = lock(&inner.state);
      // A stop may have taken the place of this work meanwhile, and then nothing of it is told.
      if held.busy.get(&id).is_none_or(|busy| busy.number != number) {
        return;
      }
      held.busy.remove(&id);
      match result {
        Ok(Some(message)) => held.notes.insert(id, Note { message, failed: false }),
        Err(message) if message != CANCELLED => held.notes.insert(id, Note { message, failed: true }),
        _ => None,
      };
    });
    Ok(json!({}))
  }

  /// Starts a listed device or connects to it.
  fn start(&self, id: &str) -> Result<Value, String> {
    if self.open(id).is_some() {
      return Ok(json!({}));
    }
    let tools = (self.inner.tools)();
    let (devices, _) = listed(&tools);
    let device = devices.into_iter().find(|device| device.id == id).ok_or("This device is no longer there.")?;
    let state = if device.on { "connecting" } else { "starting" };
    self.later(id, state, "Opening the device…", move |inner, id, cancel, number| {
      let device = Device::open_with(&tools, id, cancel, &|step| {
        if let Some(busy) = lock(&inner.state).busy.get_mut(id).filter(|busy| busy.number == number) {
          busy.step = step.to_string();
        }
      })?;
      let mut held = lock(&inner.state);
      // A stop that arrived while the device was opened wins.
      if !cancel.is_cancelled() {
        let open = Open { device, used: Mutex::new(Instant::now()), picture: Mutex::new(None), hand: Mutex::new(None) };
        held.open.insert(id.to_string(), Arc::new(open));
      }
      Ok(None)
    })
  }

  /// Turns a device off, giving up a start that is under way.
  fn stop(&self, id: &str) -> Result<Value, String> {
    let tools = (self.inner.tools)();
    let (devices, _) = listed(&tools);
    if !devices.iter().any(|device| device.id == id) {
      return Err("This device is no longer there.".into());
    }
    {
      let mut held = lock(&self.inner.state);
      if let Some(busy) = held.busy.get(id) {
        if busy.state == "stopping" {
          return Ok(json!({}));
        }
        busy.cancel.cancel();
        held.busy.remove(id);
      }
      held.open.remove(id);
      held.recordings.remove(id);
    }
    self.later(id, "stopping", "Turning the device off…", move |_, id, cancel, _| {
      match id.strip_prefix(ANDROID_PREFIX) {
        Some(name) => {
          let android = tools.android?;
          // A start that was just given up may have left nothing to stop.
          if android.is_running(name) {
            android.stop_named(name, cancel)?;
          }
        }
        None => tools.simctl.ok_or("iOS Simulator requires macOS and Xcode.")?.shutdown(id)?,
      }
      Ok(None)
    })
  }

  /// Presses a control of the device. Apple's Simulator menu, which `menu` says is used for this control, acts on the window in
  /// front, so it is refused while there is more than one simulator it could mean.
  fn hardware(&self, id: &str, menu: fn(&Device) -> bool, press: fn(&Device) -> Result<(), String>) -> Result<Value, String> {
    let open = self.connected(id)?;
    let through_menu = !open.device.is_android() && menu(&open.device);
    if through_menu {
      let tools = (self.inner.tools)();
      let booted = tools.simctl.and_then(|simctl| simctl.devices().ok()).map_or(0, |devices| devices.iter().filter(|one| one.booted).count());
      if booted > 1 {
        return Err("Several simulators run, and this button could reach another one. Turn the others off first.".into());
      }
    }
    press(&open.device).map(|()| json!({}))
  }

  /// Presses one of Android's navigation keys.
  fn android_key(&self, id: &str, key: &str) -> Result<Value, String> {
    let open = self.connected(id)?;
    if !open.device.is_android() {
      return Err("An iOS device has no such button.".into());
    }
    open.device.android_key(key).map(|()| json!({}))
  }

  /// The screen as a PNG, at its full size.
  fn screenshot(&self, id: &str) -> Result<Value, String> {
    let open = self.connected(id)?;
    let failed = |error: std::io::Error| format!("Could not save the screenshot: {error}");
    fs::create_dir_all(&self.inner.scratch).map_err(failed)?;
    let file = self.inner.scratch.join(format!("screenshot-{}.png", self.inner.counter.fetch_add(1, Ordering::Relaxed)));
    let result = open.device.save_screenshot(&file).and_then(|()| fs::read(&file).map_err(failed));
    let _ = fs::remove_file(&file);
    Ok(json!({ "name": "screenshot.png", "data": STANDARD.encode(result?) }))
  }

  /// Starts recording a connected device.
  fn record(&self, id: &str) -> Result<Value, String> {
    let open = self.connected(id)?;
    let mut held = lock(&self.inner.state);
    if !held.recordings.contains_key(id) {
      let recording = open.device.record(&self.inner.scratch)?;
      held.notes.remove(id);
      held.recordings.insert(id.to_string(), (recording, Instant::now()));
    }
    Ok(json!({}))
  }

  /// Stops a recording and keeps its video.
  fn finish(&self, id: &str) -> Result<Value, String> {
    let mut held = lock(&self.inner.state);
    if held.busy.contains_key(id) {
      return Err("The device is busy. Try again in a moment.".into());
    }
    let (recording, _) = held.recordings.remove(id).ok_or("Nothing is being recorded.")?;
    drop(held);
    self.later(id, "saving", "Saving the recording…", move |inner, id, _, _| keep(inner, id, recording))
  }

  /// The video that was last recorded, while it is small enough to send.
  fn video(&self, id: &str) -> Result<Value, String> {
    let file = lock(&self.inner.state).videos.get(id).cloned().ok_or("Nothing was recorded.")?;
    let gone = |error: std::io::Error| format!("Could not read the video: {error}");
    if fs::metadata(&file).map_err(gone)?.len() > VIDEO_LIMIT {
      return Err(format!("The video is too large to send. It is on your computer: {}", file.display()));
    }
    Ok(json!({ "name": "recording.mp4", "data": STANDARD.encode(fs::read(&file).map_err(gone)?) }))
  }

  /// Installs a build of a project. Only one that is found there now is taken, so that the phone names no file of its own.
  fn install(&self, id: &str, project: &Path, build: &str) -> Result<Value, String> {
    let open = self.connected(id)?;
    let android = open.device.is_android();
    if !ws_devices::builds(project, android).iter().any(|found| found.path == build) {
      return Err("That build is no longer there.".into());
    }
    let path = project.join(build);
    self.later(id, "installing", "Installing the app…", move |_, _, _, _| open.device.install(&path).map(Some))
  }
}

/// What is answered to a request for a device that is not connected.
const NOT_CONNECTED: &str = "The device is not connected.";

/// Finishes a recording and moves its video to where recordings are kept.
fn keep(inner: &Inner, id: &str, recording: Recording) -> Result<Option<String>, String> {
  let video = recording.finish()?;
  let failed = |error: std::io::Error| format!("Could not save the video: {error}");
  fs::create_dir_all(&inner.recordings).map_err(failed)?;
  let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs());
  let file = inner.recordings.join(format!("recording-{seconds}-{}.mp4", inner.counter.fetch_add(1, Ordering::Relaxed)));
  // The folders may lie on different volumes, where a file cannot be renamed.
  fs::copy(&video, &file).map_err(failed)?;
  let _ = fs::remove_file(video);
  lock(&inner.state).videos.insert(id.to_string(), file.clone());
  Ok(Some(format!("The recording is saved on your computer: {}", file.display())))
}

/// Gives up what was left alone, until the hub is gone.
fn tidy(inner: &Weak<Inner>, pause: Duration) {
  loop {
    thread::sleep(pause);
    let Some(inner) = inner.upgrade() else { return };
    let now = Instant::now();
    let mut held = lock(&inner.state);
    for open in held.open.values() {
      // A device in the middle of a request is looked at next time.
      let Ok(mut hand) = open.hand.try_lock() else { continue };
      let Some(hand) = hand.as_mut() else { continue };
      if let Some((at, size, moved)) = hand.down {
        if now.duration_since(moved) >= inner.limits.finger {
          hand.finger.touch(Stroke::Up, at, size);
          hand.down = None;
        }
      }
    }
    // Dropping the connection stops its live picture and lifts its finger.
    held.open.retain(|_, open| now.duration_since(*lock(&open.used)) < inner.limits.idle);
    let long: Vec<String> =
      held.recordings.iter().filter(|(_, (_, started))| now.duration_since(*started) >= inner.limits.recording).map(|(id, _)| id.clone()).collect();
    let long: Vec<(String, Recording)> =
      long.into_iter().filter_map(|id| held.recordings.remove(&id).map(|(recording, _)| (id, recording))).collect();
    drop(held);
    for (id, recording) in long {
      let (message, failed) = match keep(&inner, &id, recording) {
        Ok(message) => (message.unwrap_or_default(), false),
        Err(message) => (message, true),
      };
      lock(&inner.state).notes.insert(id, Note { message, failed });
    }
  }
}
