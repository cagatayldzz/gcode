//! Waiting for the files of a relay to change. The system says when they do, so that an idle process hardly wakes, and a look on a
//! timer stays behind it for what it does not say.

use std::{path::Path, time::Duration};

/// The first wait after something happened: a streamed reply is shown as it comes, and what was announced a moment before it could
/// be read is found quickly.
const BUSY_POLL: Duration = Duration::from_millis(5);

/// The longest wait without notifications, so that an idle process wakes only a few times a second.
const POLL_LIMIT: Duration = Duration::from_millis(200);

/// The longest wait with notifications. It bounds the delay of what none arrives for: a relay that was killed, a lost event or a
/// file system that reports nothing.
const NOTIFIED_LIMIT: Duration = Duration::from_secs(1);

/// The wait between two looks at the files of a run. It is short right after something happened and doubles while nothing does.
pub(crate) struct Watch {
  /// `None` where the system cannot be asked, which leaves the timer alone.
  signals: Option<backend::Signals>,
  pause: Duration,
}

// Waiting.
impl Watch {
  /// Watches what is written to `files` of the run folder and what is created in it, and the end of the process `child`. It has to
  /// be made before the first look at the files, so that nothing falls between the two.
  pub(crate) fn new(run: &Path, files: &[&'static str], child: Option<u32>) -> Self {
    Self { signals: backend::Signals::new(run, files, child), pause: BUSY_POLL }
  }

  /// Whether changes end a wait. Without that, the caller has to look for signs that more is coming soon.
  pub(crate) fn notifies(&self) -> bool {
    self.signals.is_some()
  }

  /// Something arrived, so more is likely to follow soon.
  pub(crate) fn arrived(&mut self) {
    self.pause = BUSY_POLL;
  }

  /// Sleeps until the next look: until a change, and no longer than `limit`.
  pub(crate) fn wait(&mut self, limit: Duration) {
    let pause = self.pause.min(limit);
    let changed = match &mut self.signals {
      Some(signals) => signals.wait(pause),
      None => {
        std::thread::sleep(pause);
        Some(false)
      }
    };
    match changed {
      // A change is followed by short waits again: a process that ends may be announced before it can be collected.
      Some(true) => self.pause = BUSY_POLL,
      Some(false) => self.pause = (self.pause * 2).min(if self.notifies() { NOTIFIED_LIMIT } else { POLL_LIMIT }),
      // Notifications that failed are given up, so that the failure cannot turn into a busy loop.
      None => self.signals = None,
    }
  }
}

/// kqueue reports every write to a file that stays open. FSEvents, which `notify` uses on macOS by default, does not.
#[cfg(target_os = "macos")]
mod backend {
  use kqueue::{EventData, EventFilter, FilterFlag, Watcher};
  use std::{path::Path, time::Duration};

  /// The queue the kernel puts the changes of one run into.
  pub(super) struct Signals(Watcher);

  // Registering and waiting.
  impl Signals {
    /// Registers the folder, the files and the process; `None` when the files cannot be watched.
    pub(super) fn new(run: &Path, files: &[&'static str], child: Option<u32>) -> Option<Self> {
      let mut watcher = Watcher::new().ok()?;
      // A write to a folder is a file made or removed in it, such as the request to stop.
      for path in std::iter::once(run.to_path_buf()).chain(files.iter().map(|name| run.join(name))) {
        watcher.add_filename(path, EventFilter::EVFILT_VNODE, FilterFlag::NOTE_WRITE).ok()?;
      }
      watcher.watch().ok()?;
      // Registered on its own: a process that already ended is refused, which must not cost the files their watch.
      if let Some(child) = child.and_then(|id| i32::try_from(id).ok()) {
        if watcher.add_pid(child, EventFilter::EVFILT_PROC, FilterFlag::NOTE_EXIT).is_ok() {
          let _ = watcher.watch();
        }
      }
      Some(Self(watcher))
    }

    /// Whether something changed before `limit` passed; `None` when the queue no longer works.
    pub(super) fn wait(&mut self, limit: Duration) -> Option<bool> {
      let Some(first) = self.0.poll(Some(limit)) else { return Some(false) };
      // What else is waiting is covered by the same look at the files.
      let mut next = Some(first);
      while let Some(event) = next {
        if matches!(event.data, EventData::Error(_)) {
          return None;
        }
        next = self.0.poll(Some(Duration::ZERO));
      }
      Some(true)
    }
  }
}

/// inotify reports writes and, as it cannot watch a process, the closing of the files the assistant wrote into when it ends.
#[cfg(target_os = "linux")]
mod backend {
  use notify::{
    event::{AccessKind, AccessMode},
    Config, Event, EventKind, EventKindMask, RecursiveMode, Watcher as _,
  };
  use std::{
    path::Path,
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    time::Duration,
  };

  /// The watcher of one run, and the changes it reported.
  pub(super) struct Signals {
    changes: Receiver<()>,
    _watcher: notify::RecommendedWatcher,
  }

  // Registering and waiting.
  impl Signals {
    /// Watches the run folder, which covers its files; `None` when the system has no watch left.
    pub(super) fn new(run: &Path, files: &[&'static str], _child: Option<u32>) -> Option<Self> {
      // Room for one: a second change before the first is taken says nothing new.
      let (changed, changes) = mpsc::sync_channel(1);
      let files = files.to_vec();
      let report = move |event: notify::Result<Event>| {
        // A failure or an overflow may hide a change, so it counts as one.
        if event.map_or(true, |event| event.need_rescan() || matters(&event, &files)) {
          let _ = changed.try_send(());
        }
      };
      // Without the opening of files, which the looks at them do and which would wake the watcher's thread every time.
      let kinds = EventKindMask::CREATE | EventKindMask::MODIFY_DATA | EventKindMask::ACCESS_CLOSE;
      let mut watcher = notify::RecommendedWatcher::new(report, Config::default().with_event_kinds(kinds)).ok()?;
      watcher.watch(run, RecursiveMode::NonRecursive).ok()?;
      Some(Self { changes, _watcher: watcher })
    }

    /// Whether something changed before `limit` passed; `None` when the watcher is gone.
    pub(super) fn wait(&mut self, limit: Duration) -> Option<bool> {
      match self.changes.recv_timeout(limit) {
        Ok(()) => Some(true),
        Err(RecvTimeoutError::Timeout) => Some(false),
        Err(RecvTimeoutError::Disconnected) => None,
      }
    }
  }

  /// Whether an event says there may be something to do.
  fn matters(event: &Event, files: &[&str]) -> bool {
    let watched = || event.paths.iter().any(|path| path.file_name().is_some_and(|name| files.iter().any(|file| name == *file)));
    match event.kind {
      EventKind::Create(_) | EventKind::Access(AccessKind::Close(AccessMode::Write)) => true,
      EventKind::Modify(_) => watched(),
      _ => false,
    }
  }
}

/// Elsewhere (Windows) writes to a file that stays open are not reported in time, so only the timer is used.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod backend {
  use std::{path::Path, time::Duration};

  /// Never made here.
  pub(super) enum Signals {}

  // The same calls as the other systems have.
  impl Signals {
    /// There are no notifications to register for.
    pub(super) fn new(_run: &Path, _files: &[&'static str], _child: Option<u32>) -> Option<Self> {
      None
    }

    /// Cannot be called, as there is no value.
    pub(super) fn wait(&mut self, _limit: Duration) -> Option<bool> {
      match *self {}
    }
  }
}
