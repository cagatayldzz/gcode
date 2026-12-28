//! Updates on Linux and Windows, where the app is one executable: the archive is verified against the signed checksum list and
//! unpacked beside the app, the executable is replaced by two renames, and the replaced one stays to watch the new version start and
//! to bring the old one back if it does not.

use crate::{archive, install::failed_file, process::run, release::checksum_for, signature::verify_signature, Release, Staged, UpdateError};
use ring::digest;
use std::{
  ffi::OsString,
  fs, io,
  io::Read as _,
  path::{Path, PathBuf},
  process::{Command, Stdio},
  time::{Duration, Instant},
};

/// The argument that makes the replaced executable watch the new one instead of opening a window.
pub const WATCH_ARGUMENT: &str = "--watch-update";

/// How long a new version has to finish starting.
const START_LIMIT: Duration = Duration::from_secs(60);

/// The name of the executable inside an archive and on disk.
fn executable_name() -> String {
  format!("{}{}", ws_product::NAME, std::env::consts::EXE_SUFFIX)
}

/// Where the replaced executable is kept, beside the installed one.
pub fn previous_executable(current: &Path) -> PathBuf {
  current.with_file_name(format!(".{}-previous{}", ws_product::NAME, std::env::consts::EXE_SUFFIX))
}

/// The SHA-256 of a file as lowercase hex.
fn file_digest(path: &Path) -> io::Result<String> {
  let mut file = fs::File::open(path)?;
  let mut hash = digest::Context::new(&digest::SHA256);
  let mut buffer = [0; 64 * 1024];
  loop {
    let count = file.read(&mut buffer)?;
    if count == 0 {
      return Ok(hash.finish().as_ref().iter().map(|byte| format!("{byte:02x}")).collect());
    }
    hash.update(&buffer[..count]);
  }
}

/// Checks the archive downloaded into `directory`: the checksum list must be signed by the publisher and must name exactly these
/// bytes, and the archive must hold nothing but the product's folder. The installed app is not touched.
pub fn verify_portable(release: &Release, directory: &Path, listing: &str, signature: &str, public_key: &str) -> Result<Staged, UpdateError> {
  // The signed list names each archive with its version, so a signed list of an older release does not fit a newer download.
  verify_signature(public_key, listing.as_bytes(), signature)?;
  let downloaded = directory.join(&release.archive_name);
  let expected = checksum_for(listing, &release.archive_name).ok_or_else(|| UpdateError::new("The release checksums do not list the download."))?;
  let actual = file_digest(&downloaded).map_err(|error| UpdateError::new(format!("Could not read the download: {error}")))?;
  if actual != expected {
    return Err(UpdateError::new("The download does not match its published checksum."));
  }
  let extracted = directory.join("extracted");
  fs::create_dir(&extracted).map_err(|error| UpdateError::new(format!("Could not stage the update: {error}")))?;
  let (archive_text, extracted_text) = (downloaded.to_string_lossy().into_owned(), extracted.to_string_lossy().into_owned());
  archive::check_members(&run("tar", &["-tf", &archive_text])?.replace("\r\n", "\n"), ws_product::NAME)?;
  run("tar", &["-xf", &archive_text, "-C", &extracted_text])?;
  archive::check_extracted(&extracted, ws_product::NAME)?;
  let folder = extracted.join(ws_product::NAME);
  if !folder.join(executable_name()).is_file() {
    return Err(UpdateError::new("The download does not contain the application."));
  }
  Ok(Staged { app: folder, directory: directory.to_path_buf(), version: release.version.clone() })
}

/// Puts `replacement` where `current` is and keeps `current` as `previous`. When the second rename fails the first is undone, so
/// there is always an executable at `current`. A running executable may be renamed on every system.
pub fn swap(current: &Path, replacement: &Path, previous: &Path) -> io::Result<()> {
  match fs::remove_file(previous) {
    Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
    _ => {}
  }
  fs::rename(current, previous)?;
  if let Err(error) = fs::rename(replacement, current) {
    fs::rename(previous, current)?;
    return Err(error);
  }
  Ok(())
}

/// Brings the previous executable back after the new one failed, and notes `version` so that it is not offered again. A copy is
/// restored, not a rename, because the watcher is running from `previous`.
pub fn roll_back(current: &Path, previous: &Path, marker: &Path, version: &str) -> io::Result<()> {
  if !previous.is_file() {
    return Err(io::Error::new(io::ErrorKind::NotFound, "there is no previous version to restore"));
  }
  let broken = current.with_file_name(format!(".{}-broken", ws_product::NAME));
  fs::rename(current, &broken)?;
  if let Err(error) = fs::copy(previous, current) {
    fs::rename(&broken, current)?;
    return Err(error);
  }
  let _ = fs::remove_file(broken);
  fs::write(failed_file(marker), version)
}

/// Watches a started version: it works once its launch marker has appeared and gone again. It failed when it stops while the marker
/// is there, or when it has not finished starting within `limit`.
pub fn started_well(mut running: impl FnMut() -> bool, marker: &Path, limit: Duration) -> bool {
  let began = Instant::now();
  let mut appeared = false;
  while began.elapsed() < limit {
    if marker.exists() {
      appeared = true;
      if !running() {
        return false;
      }
    } else if appeared {
      return true;
    } else if !running() {
      return false;
    }
    std::thread::sleep(Duration::from_millis(200));
  }
  false
}

/// Replaces the running executable with the staged one and leaves the replaced one behind as the watcher. The caller must quit right
/// after this returns: the watcher waits for that before it starts the new version.
pub(crate) fn install_portable(staged: &Staged, current: &Path, marker: &Path) -> Result<(), UpdateError> {
  let failed = |error: io::Error| UpdateError::new(format!("Could not install the update: {error}"));
  let previous = previous_executable(current);
  swap(current, &staged.app.join(executable_name()), &previous).map_err(failed)?;
  // The notices travel with the version they belong to; failing to copy them does not undo the update.
  if let (Some(folder), Ok(entries)) = (current.parent(), fs::read_dir(staged.app.join("Licenses"))) {
    let licenses = folder.join("Licenses");
    let _ = fs::create_dir_all(&licenses);
    for entry in entries.flatten() {
      let _ = fs::copy(entry.path(), licenses.join(entry.file_name()));
    }
  }
  let _ = fs::remove_dir_all(&staged.directory);
  let watcher = Command::new(&previous)
    .arg(WATCH_ARGUMENT)
    .arg(current)
    .arg(marker)
    .arg(&staged.version)
    .stdin(Stdio::piped())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .spawn();
  match watcher {
    Ok(mut watcher) => {
      // The pipe stays open until this process ends, which is how the watcher learns that it has.
      std::mem::forget(watcher.stdin.take());
      Ok(())
    }
    Err(error) => {
      let _ = fs::rename(&previous, current);
      Err(failed(error))
    }
  }
}

/// Runs the watcher when the program was started as one, and says whether it was. Call it before anything else at startup.
pub fn run_watcher(arguments: impl IntoIterator<Item = OsString>) -> bool {
  let mut arguments = arguments.into_iter().skip(1);
  if arguments.next().is_none_or(|first| first != WATCH_ARGUMENT) {
    return false;
  }
  let (Some(current), Some(marker), Some(version)) = (arguments.next(), arguments.next(), arguments.next()) else { return true };
  let (current, marker, version) = (PathBuf::from(current), PathBuf::from(marker), version.to_string_lossy().into_owned());
  // The end of the input is the end of the app that started the watcher.
  let _ = io::copy(&mut io::stdin().lock(), &mut io::sink());
  let _ = fs::remove_file(&marker);
  let _ = fs::remove_file(failed_file(&marker));
  let child = Command::new(&current).spawn();
  let works = child.is_ok_and(|mut child| {
    let works = started_well(|| matches!(child.try_wait(), Ok(None)), &marker, START_LIMIT);
    if !works {
      let _ = child.kill();
      let _ = child.wait();
    }
    works
  });
  if !works && roll_back(&current, &previous_executable(&current), &marker, &version).is_ok() {
    // The previous version must not start in safe mode because of the failed launch of the one that was undone.
    let _ = fs::remove_file(&marker);
    let _ = Command::new(&current).spawn();
  }
  true
}
