//! A process that stands between the app and an assistant, so that a turn goes on while the app is replaced by an update.
//!
//! The app and the relay only share files, which behave the same on every system: the app appends to the input file, the assistant
//! writes its output straight into the output file, and file locks tell who is alive. A conversation has one folder:
//!
//! ```text
//! <folder>/owner          locked (shared) by every app with a process in the conversation
//! <folder>/busy           there while a turn runs, for other running apps to show
//! <folder>/handoff*.json  what the next version of the app needs to attach again
//! <folder>/<run>/         input.jsonl, output.jsonl, errors.txt, alive (locked by the relay), started, done, stop
//! ```

use crate::BackgroundTask;
use std::{
  ffi::OsString,
  fs::{self, File, OpenOptions},
  io::{Read as _, Seek as _, SeekFrom, Write as _},
  path::{Path, PathBuf},
  process::{Child, Command, Stdio},
  time::{Duration, Instant},
};

use crate::watch::Watch;

/// The argument that makes the executable run as a relay instead of the app.
pub(crate) const ARGUMENT: &str = "--relay";

/// The file the app appends the assistant's input to.
pub(crate) const INPUT: &str = "input.jsonl";

/// The file the assistant's output is written to.
pub(crate) const OUTPUT: &str = "output.jsonl";

/// The file the assistant's error output is written to.
pub(crate) const ERRORS: &str = "errors.txt";

/// Locked by the relay for as long as it runs.
const ALIVE: &str = "alive";

/// Written once the relay holds its lock, so that a lock that is free afterwards means it is gone.
const STARTED: &str = "started";

/// Written when the relay ends on its own terms.
const DONE: &str = "done";

/// Asks the relay to end the assistant.
const STOP: &str = "stop";

/// The lock of the attached apps, beside the run folders.
const OWNER: &str = "owner";

/// Marks a turn as running, beside the run folders.
const BUSY: &str = "busy";

/// The list of what the assistant left running in the background, beside the run folders. It is absent when nothing runs.
const BACKGROUND: &str = "background.json";

/// How often the relay checks that an app is still attached.
const OWNER_CHECK: Duration = Duration::from_secs(5);

/// How long an assistant goes on with no app attached; an update and even a rolled back one take far less.
const ORPHAN_LIMIT: Duration = Duration::from_secs(10 * 60);

/// How long a relay may take to start before it counts as failed.
const START_LIMIT: Duration = Duration::from_secs(10);

/// Opens a file of the relay for appending, readable by the user only.
pub(crate) fn append(path: &Path) -> std::io::Result<File> {
  let mut options = OpenOptions::new();
  options.create(true).append(true).read(true);
  #[cfg(unix)]
  std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
  options.open(path)
}

/// Says that this app is attached to a conversation, for as long as the file is held. Several may be, and the relay goes on while
/// one of them is.
pub(crate) fn join(folder: &Path) -> std::io::Result<File> {
  fs::create_dir_all(folder)?;
  let file = append(&folder.join(OWNER))?;
  // Only the look of a probe can be in the way, and it lasts an instant.
  file.lock_shared()?;
  Ok(file)
}

/// Whether a lock file is held by somebody.
fn held(path: &Path) -> bool {
  let Ok(file) = OpenOptions::new().read(true).open(path) else { return false };
  // A shared try does not keep another reader from looking at the same moment.
  file.try_lock_shared().is_err()
}

/// Whether any app is attached to the conversation.
fn attached_app(owner: &Path) -> bool {
  let Ok(file) = OpenOptions::new().read(true).open(owner) else { return false };
  // Attached apps hold it shared, so only an exclusive try tells that there is one.
  file.try_lock().is_err()
}

/// Records whether a turn runs, for the other running apps.
pub fn set_busy(folder: &Path, busy: bool) {
  // Only a display depends on it, so a failure is left alone.
  if busy {
    let _ = fs::create_dir_all(folder).and_then(|()| append(&folder.join(BUSY)).map(drop));
  } else {
    let _ = fs::remove_file(folder.join(BUSY));
  }
}

/// Whether another app is running a turn of this conversation right now.
pub fn busy_elsewhere(folder: &Path) -> bool {
  folder.join(BUSY).exists() && attached_app(&folder.join(OWNER))
}

/// Records what runs in the background, for the other running apps: only the app that drives the assistant is told.
pub fn set_background(folder: &Path, tasks: &[BackgroundTask]) {
  let path = folder.join(BACKGROUND);
  // Only a display depends on it, so a failure is left alone.
  if tasks.is_empty() {
    let _ = fs::remove_file(path);
    return;
  }
  // Written whole under another name first, so that a reader never sees half a list.
  let partial = path.with_extension("partial");
  let _ = serde_json::to_vec(tasks).map_err(std::io::Error::from).and_then(|list| {
    fs::write(&partial, list)?;
    fs::rename(&partial, &path)
  });
}

/// What an attached app's assistant runs in the background for this conversation. A list left by an app that is gone counts for
/// nothing.
pub fn background_elsewhere(folder: &Path) -> Vec<BackgroundTask> {
  let Ok(list) = fs::read(folder.join(BACKGROUND)) else { return Vec::new() };
  if !attached_app(&folder.join(OWNER)) {
    return Vec::new();
  }
  serde_json::from_slice(&list).unwrap_or_default()
}

/// A new folder for one run of the assistant, after the ones of finished runs were removed.
pub(crate) fn new_run(folder: &Path) -> std::io::Result<PathBuf> {
  fs::create_dir_all(folder)?;
  #[cfg(unix)]
  fs::set_permissions(folder, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
  let _ = fs::remove_file(folder.join(BUSY));
  // What an earlier assistant ran ended with it.
  let _ = fs::remove_file(folder.join(BACKGROUND));
  for entry in fs::read_dir(folder)?.filter_map(Result::ok).map(|entry| entry.path()) {
    // A run that is still ending keeps its folder until the next time.
    if entry.is_dir() && !held(&entry.join(ALIVE)) {
      let _ = fs::remove_dir_all(entry);
    }
  }
  // A time in nanoseconds keeps a new run apart from one that was just asked to stop.
  let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.as_nanos());
  let run = folder.join(stamp.to_string());
  fs::create_dir_all(&run)?;
  // Both exist before the relay starts, so that the app can write and read at once.
  append(&run.join(INPUT))?;
  append(&run.join(OUTPUT))?;
  Ok(run)
}

/// The output folders of finished runs below `relays`, the folder that holds one folder per conversation. A conversation that an
/// app is attached to, that runs a turn or that waits for the next version to take it over keeps everything.
pub fn finished_runs(relays: &Path) -> Vec<PathBuf> {
  conversations(relays).filter(|folder| !attached_app(&folder.join(OWNER))).flat_map(|folder| finished_in(&folder)).collect()
}

/// Removes what [`finished_runs`] lists, going on past a failure and returning the first one.
pub fn remove_finished_runs(relays: &Path) -> std::io::Result<()> {
  let mut failure = Ok(());
  for folder in conversations(relays) {
    // Held while removing, so that no app attaches to the conversation in between. Every relayed conversation has this file.
    let Ok(owner) = OpenOptions::new().read(true).write(true).open(folder.join(OWNER)) else { continue };
    if owner.try_lock().is_err() {
      continue;
    }
    for run in finished_in(&folder) {
      failure = failure.and(fs::remove_dir_all(run));
    }
  }
  failure
}

/// The conversation folders below `relays`.
fn conversations(relays: &Path) -> impl Iterator<Item = PathBuf> {
  fs::read_dir(relays).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| path.is_dir())
}

/// The finished runs of one conversation, whoever is attached.
fn finished_in(folder: &Path) -> Vec<PathBuf> {
  let entries: Vec<PathBuf> = fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
  // Output that is still to be read by the next version is not finished with.
  let handed_over = entries.iter().any(|path| path.file_name().is_some_and(|name| name.to_string_lossy().starts_with("handoff")));
  if handed_over || folder.join(BUSY).exists() {
    return Vec::new();
  }
  entries.into_iter().filter(|run| run.is_dir() && run.join(DONE).exists() && !held(&run.join(ALIVE))).collect()
}

/// Asks the relay of a run to end its assistant.
pub(crate) fn stop(run: &Path) {
  let _ = append(&run.join(STOP));
}

/// Whether the relay of a run will write nothing more; `since` is when the app began to wait for it.
pub(crate) fn ended(run: &Path, since: Instant) -> bool {
  if run.join(DONE).exists() || !run.is_dir() {
    return true;
  }
  if run.join(STARTED).exists() {
    !held(&run.join(ALIVE))
  } else {
    since.elapsed() > START_LIMIT
  }
}

/// Runs as a relay when the arguments ask for it, until the assistant ends; returns whether they did.
pub fn run_relay(mut arguments: impl Iterator<Item = OsString>) -> bool {
  if arguments.nth(1).is_none_or(|argument| argument != ARGUMENT) {
    return false;
  }
  let (Some(run), Some(program)) = (arguments.next().map(PathBuf::from), arguments.next()) else { return true };
  if let Err(error) = relay(&run, &program, arguments) {
    // The app shows what is written here as the reason the assistant ended.
    let _ = append(&run.join(ERRORS)).and_then(|mut file| writeln!(file, "{error}"));
  }
  let _ = append(&run.join(DONE));
  true
}

/// Starts the assistant and passes it what the app writes until it ends, is asked to stop, or is left alone too long.
fn relay(run: &Path, program: &OsString, arguments: impl Iterator<Item = OsString>) -> std::io::Result<()> {
  let alive = append(&run.join(ALIVE))?;
  alive.lock()?;
  append(&run.join(STARTED))?;
  let mut command = Command::new(program);
  command.args(arguments).stdin(Stdio::piped()).stdout(append(&run.join(OUTPUT))?).stderr(append(&run.join(ERRORS))?);
  // The relay may have no console to share, and the assistant must not open one.
  ws_process::hide_console(&mut command);
  let mut child = command.spawn()?;
  let result = pass_input(run, &mut child);
  // Ending a process that already ended is harmless, and nothing may be left running after an error.
  let _ = child.kill();
  let _ = child.wait();
  result
}

/// The loop of the relay.
fn pass_input(run: &Path, child: &mut Child) -> std::io::Result<()> {
  let Some(mut to_child) = child.stdin.take() else { return Ok(()) };
  let mut input = File::open(run.join(INPUT))?;
  let owner = run.parent().map(|folder| folder.join(OWNER));
  let (mut read, mut checked, mut attached) = (0u64, Instant::now(), Instant::now());
  // Made before the first look: input, a request to stop or the end of the assistant wake the loop from here on.
  let mut watch = Watch::new(run, &[INPUT], Some(child.id()));
  let mut written = 0;
  while child.try_wait()?.is_none() && !run.join(STOP).exists() {
    let mut arrived = Vec::new();
    input.seek(SeekFrom::Start(read))?;
    input.read_to_end(&mut arrived)?;
    // Only whole lines go on, so that the assistant never sees half of one.
    if let Some(end) = arrived.iter().rposition(|byte| *byte == b'\n') {
      to_child.write_all(&arrived[..=end])?;
      to_child.flush()?;
      read += end as u64 + 1;
      watch.arrived();
    }
    // Without notifications, input is found sooner while the assistant answers, which is when it is likely to ask for something.
    if !watch.notifies() {
      let size = fs::metadata(run.join(OUTPUT)).map_or(written, |found| found.len());
      if size != written {
        written = size;
        watch.arrived();
      }
    }
    if checked.elapsed() >= OWNER_CHECK {
      checked = Instant::now();
      if owner.as_deref().is_some_and(attached_app) {
        attached = checked;
      } else if attached.elapsed() >= ORPHAN_LIMIT {
        break;
      }
    }
    // No longer than until the next look for an attached app.
    watch.wait(OWNER_CHECK.saturating_sub(checked.elapsed()));
  }
  Ok(())
}
