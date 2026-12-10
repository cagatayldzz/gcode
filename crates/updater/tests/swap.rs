//! Checks installer replacement and rollback with scratch application bundles.

use std::{
  fs,
  path::{Path, PathBuf},
  process::Command,
};
use ws_updater::SWAP_SCRIPT;

/// The file name of the app bundle.
fn app_name() -> String {
  format!("{}.app", ws_product::NAME)
}

/// How the fake `open` makes the new version behave on its first launch.
#[derive(Clone, Copy)]
enum Launch {
  /// Starts, writes the launch marker, and removes it a moment later, like a window that stayed up.
  Works,
  /// Starts, writes the launch marker, and dies without removing it.
  Crashes,
  /// Never starts.
  Silent,
}

/// A scratch folder with fake `open`, `pgrep` and `pkill`, so the installer can be watched without starting an app.
struct Scratch {
  dir: PathBuf,
}

impl Scratch {
  fn new(name: &str, launch: Launch) -> Self {
    let dir = std::env::temp_dir().join(format!("ws-updater-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("bin")).unwrap();
    fs::create_dir_all(dir.join("data")).unwrap();
    // The first launch follows `launch`; later ones (the previous app, after an undo) only run.
    let behavior = match launch {
      Launch::Works => "touch \"$D/running\" \"$M\"; (sleep 1.2; rm -f \"$M\") &",
      Launch::Crashes => "touch \"$D/running\" \"$M\"; (sleep 0.3; rm -f \"$D/running\") &",
      Launch::Silent => ":",
    };
    let open = format!(
      "#!/bin/sh\nD=\"{d}\"; M=\"{d}/data/launching\"\necho \"$1\" >> \"$D/opened\"\nif [ \"$(wc -l < \"$D/opened\" | tr -d ' ')\" = 1 ]; then\n{behavior}\nelse\ntouch \"$D/running\"\nfi\n",
      d = dir.display()
    );
    let tools = [
      ("open", open),
      ("pgrep", format!("#!/bin/sh\n[ -e \"{}/running\" ]\n", dir.display())),
      ("pkill", format!("#!/bin/sh\nrm -f \"{}/running\"\n", dir.display())),
    ];
    for (name, text) in tools {
      fs::write(dir.join("bin").join(name), text).unwrap();
      Command::new("chmod").arg("+x").arg(dir.join("bin").join(name)).status().unwrap();
    }
    Self { dir }
  }

  /// The launch marker the installer watches.
  fn marker(&self) -> PathBuf {
    self.dir.join("data/launching")
  }

  /// The place where the replaced app is kept.
  fn previous(&self) -> PathBuf {
    ws_updater::previous_app(&self.dir.join(app_name()))
  }

  /// Runs the installer script for a process that is already gone, so it does not wait, and watches for `steps` half seconds.
  fn run(&self, current: &Path, replacement: &Path, staging: &Path, steps: u32) {
    let script = self.dir.join("swap.sh");
    fs::write(&script, SWAP_SCRIPT).unwrap();
    let path = format!("{}:{}", self.dir.join("bin").display(), std::env::var("PATH").unwrap_or_default());
    let status = Command::new("/bin/bash")
      .arg(&script)
      .arg("999999")
      .arg(current)
      .arg(replacement)
      .arg(staging)
      .arg(ws_updater::previous_app(current))
      .arg(self.marker())
      .arg("2.0.0")
      .env("PATH", path)
      .env("WATCH_STEPS", steps.to_string())
      .status()
      .unwrap();
    assert!(status.success());
  }

  /// The apps the installer asked to open, one per line.
  fn opened(&self) -> Vec<String> {
    fs::read_to_string(self.dir.join("opened")).unwrap_or_default().lines().map(str::to_owned).collect()
  }
}

impl Drop for Scratch {
  fn drop(&mut self) {
    let _ = fs::remove_dir_all(&self.dir);
  }
}

fn app(dir: &Path, name: &str, version: &str) -> PathBuf {
  let app = dir.join(name);
  fs::create_dir_all(&app).unwrap();
  fs::write(app.join("version"), version).unwrap();
  app
}

/// The version file of an app folder.
fn version(app: &Path) -> String {
  fs::read_to_string(app.join("version")).unwrap_or_default()
}

/// Prepares the installed app, a staged replacement and a staging folder inside the scratch folder.
fn setup(scratch: &Scratch) -> (PathBuf, PathBuf, PathBuf) {
  let staging = scratch.dir.join("staging");
  fs::create_dir_all(&staging).unwrap();
  let current = app(&scratch.dir, &app_name(), "old");
  let replacement = app(&staging, &app_name(), "new");
  (current, replacement, staging)
}

#[test]
fn a_working_update_replaces_the_app_and_keeps_the_old_one_as_the_previous() {
  let scratch = Scratch::new("swap", Launch::Works);
  let (current, replacement, staging) = setup(&scratch);
  // An older previous app is replaced, so only one is kept.
  app(&scratch.dir, &format!(".{}-previous.app", ws_product::NAME), "older");
  scratch.run(&current, &replacement, &staging, 20);
  assert_eq!(version(&current), "new");
  assert_eq!(version(&scratch.previous()), "old", "the replaced app is kept, in place of the earlier one");
  assert!(!staging.exists(), "the staging folder is removed");
  assert_eq!(scratch.opened(), vec![current.display().to_string()]);
  assert_eq!(ws_updater::failed_version(&scratch.marker()), None);
}

#[test]
fn a_version_that_crashes_while_starting_is_replaced_by_the_previous_app() {
  let scratch = Scratch::new("crash", Launch::Crashes);
  let (current, replacement, staging) = setup(&scratch);
  scratch.run(&current, &replacement, &staging, 20);
  assert_eq!(version(&current), "old", "the previous app is back");
  assert!(!scratch.previous().exists());
  assert_eq!(ws_updater::failed_version(&scratch.marker()).as_deref(), Some("2.0.0"));
  assert!(!scratch.marker().exists(), "the previous app does not start in safe mode");
  assert_eq!(scratch.opened().len(), 2, "the new version was opened, then the previous app");
  assert!(!current.with_file_name(".broken-1.app").exists());
}

#[test]
fn a_version_that_never_starts_is_replaced_by_the_previous_app() {
  let scratch = Scratch::new("silent", Launch::Silent);
  let (current, replacement, staging) = setup(&scratch);
  scratch.run(&current, &replacement, &staging, 4);
  assert_eq!(version(&current), "old");
  assert_eq!(ws_updater::failed_version(&scratch.marker()).as_deref(), Some("2.0.0"));
}

#[test]
fn a_failed_swap_brings_the_old_app_back_reopens_it_and_removes_the_staging_folder() {
  let scratch = Scratch::new("restore", Launch::Works);
  let staging = scratch.dir.join("staging");
  fs::create_dir_all(&staging).unwrap();
  let current = app(&scratch.dir, &app_name(), "old");
  // The replacement is gone, so the second step of the swap fails.
  let missing = staging.join(app_name());
  scratch.run(&current, &missing, &staging, 4);
  assert_eq!(version(&current), "old");
  assert_eq!(scratch.opened(), vec![current.display().to_string()]);
  assert!(!staging.exists(), "the staging folder is not left as a second copy");
  assert!(!scratch.previous().exists());
}

#[test]
fn staging_folders_of_finished_processes_are_removed_and_live_ones_kept() {
  let scratch = Scratch::new("stale", Launch::Works);
  let current = app(&scratch.dir, &app_name(), "old");
  let name = |pid: u32| scratch.dir.join(format!(".{}-update-{pid}", ws_product::NAME));
  // A dead process, this process, a process of the same user that is alive, and an unrelated folder.
  let mut alive = Command::new("/bin/sleep").arg("30").spawn().unwrap();
  for folder in [name(999_999), name(std::process::id()), name(alive.id()), scratch.dir.join("other")] {
    fs::create_dir_all(folder.join("extracted")).unwrap();
  }
  ws_updater::remove_stale_staging(&current, std::time::Duration::ZERO);
  assert!(!name(999_999).exists(), "the folder of a finished process is removed");
  assert!(name(std::process::id()).exists());
  assert!(name(alive.id()).exists());
  assert!(scratch.dir.join("other").exists());
  // A recently changed folder is kept even when its process is gone, in case an installer is still working in it.
  fs::create_dir_all(name(999_998)).unwrap();
  ws_updater::remove_stale_staging(&current, std::time::Duration::from_secs(3600));
  assert!(name(999_998).exists());
  alive.kill().unwrap();
  alive.wait().unwrap();
}
