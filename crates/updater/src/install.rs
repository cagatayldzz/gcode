//! Stages a downloaded app bundle, checks its signature, and starts the installer.

use crate::{
  process::{download, get, run},
  release::checksum_for,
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

/// The `.app` bundle the running executable lives in.
pub fn current_app_bundle() -> Result<PathBuf, UpdateError> {
  let exe = std::env::current_exe().map_err(|e| UpdateError::new(format!("Could not locate {}: {e}", ws_product::NAME)))?;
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
  let expected = checksum_for(&listing, &release.archive_name).ok_or_else(|| UpdateError::new("The release checksums do not list the download."))?;
  let actual = run("/usr/bin/shasum", &["-a", "256", &archive.to_string_lossy()])?;
  if actual.split_whitespace().next().map(str::to_ascii_lowercase).as_deref() != Some(expected.as_str()) {
    return Err(UpdateError::new("The download does not match its published checksum."));
  }
  let extracted = directory.join("extracted");
  run("/usr/bin/ditto", &["-x", "-k", &archive.to_string_lossy(), &extracted.to_string_lossy()])?;
  let app = extracted.join(app_name());
  if !app.is_dir() {
    return Err(UpdateError::new(format!("The download does not contain {}.", app_name())));
  }
  verify_app(&app, current_app, &release.version)?;
  let replacement = directory.join(app_name());
  fs::rename(&app, &replacement).map_err(|e| UpdateError::new(format!("Could not stage the update: {e}")))?;
  Ok(Staged { app: replacement, directory: directory.to_path_buf(), version: release.version.clone() })
}

/// Check the staged bundle's version and signing identity against the installed application.
fn verify_app(app: &Path, current_app: &Path, version: &str) -> Result<(), UpdateError> {
  let path = app.to_string_lossy();
  run("/usr/bin/codesign", &["--verify", "--deep", "--strict", &path])
    .map_err(|e| UpdateError::new(format!("The update's code signature is invalid. {e}")))?;
  run("/usr/sbin/spctl", &["--assess", "--type", "execute", &path]).map_err(|e| UpdateError::new(format!("macOS rejected the update. {e}")))?;
  let new_team = team_identifier(&run("/usr/bin/codesign", &["-dv", "--verbose=2", &path])?);
  let current_team = team_identifier(&run("/usr/bin/codesign", &["-dv", "--verbose=2", &current_app.to_string_lossy()])?);
  if current_team.is_some() && current_team != new_team {
    return Err(UpdateError::new("The update is signed by a different developer than the installed app."));
  }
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
fn failed_file(launch_marker: &Path) -> PathBuf {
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

/// The installer script: waits for the app to quit, swaps the verified app in and reopens it, keeping the old app as the previous
/// one. A failed swap restores the old app. Then it watches the launch marker (written when the new version starts, removed once
/// its window has stayed up): a marker that appears and goes means the version works. A version that never starts, dies, or does
/// not finish within `WATCH_STEPS` half seconds (120 unless set) is replaced by the previous app, and its version is written to
/// `update-failed` next to the marker.
pub const SWAP_SCRIPT: &str = r#"#!/bin/bash
pid="$1"; current="$2"; replacement="$3"; staging="$4"; previous="$5"; marker="$6"; version="$7"
steps="${WATCH_STEPS:-120}"
failed="$(dirname "$marker")/update-failed"
for _ in $(seq 1 150); do kill -0 "$pid" 2>/dev/null || break; sleep 0.2; done
backup="$staging/previous.app"
if ! { mv "$current" "$backup" && mv "$replacement" "$current"; }; then
  # The swap did not happen: put the old app back. The staging folder holds the download and the old app, so it goes once the app is
  # in place, and stays only when even the restore failed.
  if [ -d "$backup" ] && [ ! -d "$current" ]; then
    mv "$backup" "$current"
  fi
  [ -d "$current" ] && rm -rf "$staging"
  open "$current"
  exit 0
fi
# The replaced app becomes the previous one, in place of the one before it; the staging folder is not needed any more.
rm -rf "$previous"
mv "$backup" "$previous"
rm -rf "$staging"
# A leftover marker of an earlier launch must not pass for the new version's.
rm -f "$marker" "$failed"
open "$current"
started=0
for _ in $(seq 1 "$steps"); do
  sleep 0.5
  if [ -e "$marker" ]; then
    started=1
  elif [ "$started" = 1 ]; then
    # The marker appeared and was removed: the window has been up, the version works.
    exit 0
  fi
  # The version started and is gone without removing the marker: it crashed.
  if [ "$started" = 1 ] && ! pgrep -f "$current/Contents/MacOS/" >/dev/null 2>&1; then
    break
  fi
done
# The new version did not start, or did not finish starting: bring the previous app back.
pkill -f "$current/Contents/MacOS/" >/dev/null 2>&1
sleep 0.5
if [ -d "$previous" ]; then
  broken="$(dirname "$current")/.broken-$$.app"
  if mv "$current" "$broken" && mv "$previous" "$current"; then
    rm -rf "$broken"
    printf '%s' "$version" > "$failed"
  elif [ ! -d "$current" ] && [ -d "$broken" ]; then
    mv "$broken" "$current"
  fi
fi
# The previous app must not start in safe mode because of the failed launch of the version that was undone.
rm -f "$marker"
open "$current"
"#;
