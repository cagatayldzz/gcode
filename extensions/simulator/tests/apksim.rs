//! The APK runner against a stand-in for the Android command-line tool, and the search for what a project built.

#![cfg(unix)]

use std::{
  fs,
  path::Path,
  time::{Duration, SystemTime},
};
use ws_extensions::{Task, TaskIo};
use ws_simulator::apksim::{newest_build, running, stop, Prepare};

/// Records what the job showed and answers its question.
struct Answers {
  agree: bool,
  asked: Vec<String>,
  percents: Vec<f32>,
}

impl TaskIo for Answers {
  fn log(&mut self, _: &str) {}

  fn progress(&mut self, percent: Option<f32>, _: &str) {
    self.percents.extend(percent);
  }

  fn review(&mut self, _: &str, text: &str) -> bool {
    self.asked.push(text.to_owned());
    self.agree
  }

  fn cancelled(&self) -> bool {
    false
  }
}

#[test]
fn the_newest_built_package_is_found() {
  let project = tempfile::tempdir().unwrap();
  let write = |path: &str, age: u64| {
    let path = project.path().join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = fs::File::create(path).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(age)).unwrap();
  };
  write("app/build/outputs/apk/debug/app-debug.apk", 60);
  write("app/build/outputs/apk/release/app-release.apk", 600);
  write("app/build/outputs/apk/androidTest/app-debug-androidTest.apk", 1);
  write("node_modules/thing/build/other.apk", 1);
  write("downloads/not-built.apk", 1);
  assert_eq!(newest_build(project.path()), Some(project.path().join("app/build/outputs/apk/debug/app-debug.apk")));
}

/// One test, since it sets `HOME` and there is one running app for the whole process.
#[test]
fn the_license_is_asked_and_the_started_app_can_be_stopped() {
  let home = tempfile::tempdir().unwrap();
  std::env::set_var("HOME", home.path());
  let tool = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/android");
  let apk = home.path().join("app.apk");
  fs::write(&apk, "").unwrap();
  let job = Prepare { tool, apk: Some(apk.clone()) };

  let mut declined = Answers { agree: false, asked: Vec::new(), percents: Vec::new() };
  assert!(job.run(&mut declined).unwrap_err().contains("not accepted"));
  assert!(declined.asked[0].contains("Terms of the stand-in"), "{:?}", declined.asked);
  assert_eq!(running(), None);

  let mut agreed = Answers { agree: true, asked: Vec::new(), percents: Vec::new() };
  job.run(&mut agreed).unwrap();
  assert_eq!(agreed.asked.len(), 1);
  assert!(agreed.percents.contains(&50.0), "{:?}", agreed.percents);
  assert_eq!(running(), Some(apk));
  stop().unwrap();
  assert_eq!(running(), None);
}
