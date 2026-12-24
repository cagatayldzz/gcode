//! Stages a downloaded app bundle, checks its signature, and starts the installer.

use crate::{
  archive,
  portable::{install_portable, verify_portable},
  process::{download, get, run},
  release::checksum_for,
  signature::{verify_signature, RELEASE_KEY},
  Release, UpdateError,
};
use std::{
  fs,
  path::{Path, PathBuf},
  process::{Command, Stdio},
  time::Duration,
};

/// The file name of the app bundle.
fn app_name() -> String {
  format!("{}.app", ws_product::NAME)
}

/// The steps of preparing an update, reported to the interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
  Downloading,
  Verifying,
}

/// A verified replacement app waiting to be swapped in.
#[derive(Clone, Debug)]
pub struct Staged {
  pub app: PathBuf,
  pub directory: PathBuf,
  /// The version of the staged app, remembered if it turns out not to start.
  pub version: String,
}

/// What an update replaces: on macOS the `.app` bundle the running executable lives in, elsewhere the executable itself.
pub fn current_app_bundle() -> Result<PathBuf, UpdateError> {
  let exe = std::env::current_exe().map_err(|e| UpdateError::new(format!("Could not locate {}: {e}", ws_product::NAME)))?;
  if !cfg!(target_os = "macos") {
    return Ok(exe);
  }
  bundle_of(&exe).ok_or_else(|| UpdateError::new(format!("Updates are available when {} runs from {}.", ws_product::NAME, app_name())))
}

/// The `.app` bundle an executable at `…/<name>.app/Contents/MacOS/<name>` lives in; `None` for any other location.
pub fn bundle_of(executable: &Path) -> Option<PathBuf> {
  let bundle = executable.parent()?.parent()?.parent()?;
  (bundle.extension()? == "app" && executable.parent()?.file_name()? == "MacOS").then(|| bundle.to_path_buf())
}

/// Whether a process with this id is running, asked with `kill -0` (which sends no signal).
fn process_alive(pid: u32) -> bool {
  Command::new("/bin/kill").args(["-0", &pid.to_string()]).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|status| status.success())
}

/// Removes the staging folders (`.<name>-update-<pid>`) that earlier runs left beside the app. A download that was never installed,
/// a crash, or a failed swap leaves one behind, and each holds a whole copy of the app. A folder is kept when its process still
/// runs or when it changed less than `older_than` ago, so an installer that is still swapping is not disturbed.
pub fn remove_stale_staging(current_app: &Path, older_than: Duration) {
  let Some(parent) = current_app.parent() else { return };
  let prefix = format!(".{}-update-", ws_product::NAME);
  for entry in fs::read_dir(parent).into_iter().flatten().flatten() {
    let name = entry.file_name();
    let Some(pid) = name.to_string_lossy().strip_prefix(&prefix).and_then(|rest| rest.parse::<u32>().ok()) else { continue };
    // The folder of this run, or of another run that is alive, is in use.
    if pid == std::process::id() || process_alive(pid) {
      continue;
    }
    let idle = entry.metadata().and_then(|metadata| metadata.modified()).ok().and_then(|modified| modified.elapsed().ok());
    if idle.is_some_and(|idle| idle >= older_than) {
      let _ = fs::remove_dir_all(entry.path());
    }
  }
}

/// How long a staging folder must have been untouched before it is considered abandoned.
pub const STALE_AFTER: Duration = Duration::from_secs(60 * 60);

/// Downloads the release next to the running app, verifies it, and returns the
/// replacement. Staging beside the app keeps the final swap an atomic rename.
pub fn prepare(release: &Release, current_app: &Path, mut on_stage: impl FnMut(Stage)) -> Result<Staged, UpdateError> {
  let parent = current_app.parent().ok_or_else(|| UpdateError::new(format!("Could not locate the {} folder.", ws_product::NAME)))?;
  let directory = parent.join(format!(".{}-update-{}", ws_product::NAME, std::process::id()));
  let _ = fs::remove_dir_all(&directory);
  // Earlier attempts that were never installed are removed before another full copy is downloaded.
  remove_stale_staging(current_app, STALE_AFTER);
  // Restrict staging permissions on Unix, where the bundle installer runs.
  let builder = fs::DirBuilder::new();
  #[cfg(unix)]
  let builder = {
    use std::os::unix::fs::DirBuilderExt as _;

    let mut builder = builder;
    builder.mode(0o700);
    builder
  };
  builder.create(&directory).map_err(|_| {
    UpdateError::new(format!("{} cannot write to {}. Move it to Applications or fix the folder permissions.", ws_product::NAME, parent.display()))
  })?;
  let result = stage(release, current_app, &directory, &mut on_stage);
  if result.is_err() {
    let _ = fs::remove_dir_all(&directory);
  }
  result
}

/// Download and unpack the release into a scratch directory, then verify the staged bundle.
fn stage(release: &Release, current_app: &Path, directory: &Path, on_stage: &mut impl FnMut(Stage)) -> Result<Staged, UpdateError> {
  on_stage(Stage::Downloading);
  let archive = directory.join(&release.archive_name);
  download(&release.archive_url, &archive)?;
  let (status, listing) = get(&release.checksums_url)?;
  if status != 200 {
    return Err(UpdateError::new("Could not download the release checksums."));
  }

  on_stage(Stage::Verifying);
  // A build that knows the publisher's key requires the signature on every system: see `check_listing`.
  let signature = match (RELEASE_KEY, &release.signature_url) {
    (Some(_), Some(url)) => match get(url)? {
      (200, body) => Some(body),
      _ => return Err(UpdateError::new("Could not download the release signature.")),
    },
    (Some(_), None) => return Err(UpdateError::new("The release is not signed with the publisher's key.")),
    (None, _) => None,
  };
  if !cfg!(target_os = "macos") {
    let (Some(key), Some(signature)) = (RELEASE_KEY, signature) else {
      return Err(UpdateError::new("This build cannot verify updates. Download the new version from the release page."));
    };
    return verify_portable(release, directory, &listing, &signature, key);
  }
  check_listing(RELEASE_KEY, listing.as_bytes(), signature.as_deref())?;
  verify_download(release, current_app, directory, &listing)
}

/// Checks the archive that was downloaded into `directory` against the published checksums, unpacks it there and verifies what it
/// holds. The installed app is only read.
pub fn verify_download(release: &Release, current_app: &Path, directory: &Path, listing: &str) -> Result<Staged, UpdateError> {
  let archive = directory.join(&release.archive_name);
  let expected = checksum_for(listing, &release.archive_name).ok_or_else(|| UpdateError::new("The release checksums do not list the download."))?;
  let actual = run("/usr/bin/shasum", &["-a", "256", &archive.to_string_lossy()])?;
  if actual.split_whitespace().next().map(str::to_ascii_lowercase).as_deref() != Some(expected.as_str()) {
    return Err(UpdateError::new("The download does not match its published checksum."));
  }
  let extracted = directory.join("extracted");
  // The checksum only says the archive is the one that was published; what it holds is checked before anything is written, and the
  // folder it was unpacked into after.
  archive::check_members(&run("/usr/bin/unzip", &["-Z1", &archive.to_string_lossy()])?, &app_name())?;
  run("/usr/bin/ditto", &["-x", "-k", &archive.to_string_lossy(), &extracted.to_string_lossy()])?;
  archive::check_extracted(&extracted, &app_name())?;
  let app = extracted.join(app_name());
  if !app.is_dir() {
    return Err(UpdateError::new(format!("The download does not contain {}.", app_name())));
  }
  verify_app(&app, current_app, &release.version)?;
  let replacement = directory.join(app_name());
  fs::rename(&app, &replacement).map_err(|e| UpdateError::new(format!("Could not stage the update: {e}")))?;
  Ok(Staged { app: replacement, directory: directory.to_path_buf(), version: release.version.clone() })
}

/// The developer team that releases are signed by, built into the release build from the signing secrets.
const RELEASE_TEAM: Option<&str> = option_env!("UPDATE_TEAM_ID");

/// Refuses a checksum list that is not signed by the publisher, when the build knows the publisher's key. A build without a key
/// accepts any list here; on macOS the code signature of the app is checked after it, and elsewhere such a build does not update.
pub fn check_listing(public_key: Option<&str>, listing: &[u8], signature: Option<&str>) -> Result<(), UpdateError> {
  let Some(key) = public_key else { return Ok(()) };
  let signature = signature.ok_or_else(|| UpdateError::new("The release is not signed with the publisher's key."))?;
  verify_signature(key, listing, signature)
}

/// Requires the update to be signed by the expected team: the one built into this app, or else the one that signed the installed
/// app. With neither there is nothing to compare with, and an update is refused rather than trusted.
pub fn check_team(built_in: Option<&str>, installed: Option<&str>, update: Option<&str>) -> Result<(), UpdateError> {
  let expected = built_in
    .filter(|team| !team.is_empty())
    .or(installed)
    .ok_or_else(|| UpdateError::new("This copy of the app has no developer signature to check an update against. Install the release by hand."))?;
  if update != Some(expected) {
    return Err(UpdateError::new("The update is not signed by the expected developer."));
  }
  Ok(())
}

/// Check the staged bundle's version and signing identity against the installed application.
fn verify_app(app: &Path, current_app: &Path, version: &str) -> Result<(), UpdateError> {
  let path = app.to_string_lossy();
  run("/usr/bin/codesign", &["--verify", "--deep", "--strict", &path])
    .map_err(|e| UpdateError::new(format!("The update's code signature is invalid. {e}")))?;
  run("/usr/sbin/spctl", &["--assess", "--type", "execute", &path]).map_err(|e| UpdateError::new(format!("macOS rejected the update. {e}")))?;
  let new_team = team_identifier(&run("/usr/bin/codesign", &["-dv", "--verbose=2", &path])?);
  let current_team = team_identifier(&run("/usr/bin/codesign", &["-dv", "--verbose=2", &current_app.to_string_lossy()])?);
  check_team(RELEASE_TEAM, current_team.as_deref(), new_team.as_deref())?;
  let plist =
    |app: &Path, key: &str| run("/usr/libexec/PlistBuddy", &["-c", &format!("Print :{key}"), &app.join("Contents/Info.plist").to_string_lossy()]);
  if plist(app, "CFBundleIdentifier")?.trim() != plist(current_app, "CFBundleIdentifier")?.trim() {
    return Err(UpdateError::new("The update is for a different application."));
  }
  if plist(app, "CFBundleShortVersionString")?.trim() != version {
    return Err(UpdateError::new("The update's version does not match the release."));
  }
  Ok(())
}

/// The `TeamIdentifier` from `codesign -dv` output; `None` for ad-hoc signatures.
pub fn team_identifier(output: &str) -> Option<String> {
  output
    .lines()
    .find_map(|line| line.strip_prefix("TeamIdentifier="))
    .map(str::trim)
    .filter(|team| *team != "not set" && !team.is_empty())
    .map(str::to_string)
}

/// Removes a staged update that will not be installed.
pub fn discard(staged: &Staged) {
  let _ = fs::remove_dir_all(&staged.directory);
}

/// Where the app that an update replaced is kept, beside the installed app, so that a version that does not start can be undone.
pub fn previous_app(current_app: &Path) -> PathBuf {
  current_app.with_file_name(format!(".{}-previous.app", ws_product::NAME))
}

/// The file in which the installer notes the version it had to undo, next to the launch marker.
pub(crate) fn failed_file(launch_marker: &Path) -> PathBuf {
  launch_marker.with_file_name("update-failed")
}

/// The version that was installed and did not start, so the installer put the previous app back; `None` when there is none. The
/// update check skips that release, and the next release is offered as usual.
pub fn failed_version(launch_marker: &Path) -> Option<String> {
  fs::read_to_string(failed_file(launch_marker)).ok().map(|text| text.trim().to_owned()).filter(|version| !version.is_empty())
}

/// Waits for this process to exit, swaps the staged app into place, and reopens
/// it. The caller must quit right after this returns. A failed swap restores
/// the previous app and reopens it. The app that was replaced is kept (see
/// [`previous_app`]) and the installer watches `launch_marker`: when the new
/// version does not finish starting, the kept app is put back and the version is
/// remembered (see [`failed_version`]).
pub fn install(staged: &Staged, current_app: &Path, launch_marker: &Path) -> Result<(), UpdateError> {
  if !cfg!(target_os = "macos") {
    return install_portable(staged, current_app, launch_marker);
  }
  let script = staged.directory.join("swap.sh");
  fs::write(&script, SWAP_SCRIPT).map_err(|e| UpdateError::new(format!("Could not prepare the installer: {e}")))?;
  let mut installer = Command::new("/bin/bash");
  installer
    .arg(&script)
    .arg(std::process::id().to_string())
    .arg(current_app)
    .arg(&staged.app)
    .arg(&staged.directory)
    .arg(previous_app(current_app))
    .arg(launch_marker)
    .arg(&staged.version)
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null());
  // Give the installer its own Unix process group so it outlives the application.
  #[cfg(unix)]
  {
    use std::os::unix::process::CommandExt as _;

    installer.process_group(0);
  }
  installer.spawn().map(|_| ()).map_err(|e| UpdateError::new(format!("Could not start the installer: {e}")))
}

/// The installer script, `swap.sh`: it is built into the program, written to the staging folder and run from there. It waits for
/// the app to quit, swaps the verified app in and reopens it, keeping the old app as the previous one; a failed swap restores the
/// old app. Then it watches the launch marker (written when the new version starts, removed once its window has stayed up): a
/// marker that appears and goes means the version works. A version that never starts, dies, or does not finish within
/// `WATCH_STEPS` half seconds (120 unless set) is replaced by the previous app, and its version is written to `update-failed`
/// next to the marker.
pub const SWAP_SCRIPT: &str = include_str!("swap.sh");
