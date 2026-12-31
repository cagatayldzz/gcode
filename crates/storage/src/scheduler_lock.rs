//! Lets only one of the running copies of the app start the scheduled automations of a profile.

use std::{
  fs::{File, OpenOptions},
  io,
  path::Path,
};

/// The right to run a profile's scheduled automations. The system takes it back when the holder is dropped or its process ends,
/// so a copy that crashed does not keep it.
pub struct SchedulerLock(
  /// The locked file; closing it releases the lock.
  #[allow(dead_code)]
  File,
);

impl SchedulerLock {
  /// Takes the lock of `profile` in the data directory `data`, or returns `None` while another copy holds it.
  pub fn try_take(data: &Path, profile: &str) -> io::Result<Option<Self>> {
    let folder = data.join("state");
    std::fs::create_dir_all(&folder)?;
    let file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(folder.join(format!("automations-{profile}.lock")))?;
    match file.try_lock() {
      Ok(()) => Ok(Some(Self(file))),
      Err(std::fs::TryLockError::WouldBlock) => Ok(None),
      Err(std::fs::TryLockError::Error(error)) => Err(error),
    }
  }
}
