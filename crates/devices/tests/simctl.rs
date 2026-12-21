//! The simulator controls, against a stand-in for `xcrun simctl` that records what it was asked.

use std::{
  path::{Path, PathBuf},
  sync::Mutex,
};
use ws_devices::{Appearance, Simctl, TextSize};

const ID: &str = "B2251B5D-9F9A-4F8D-B892-BE37AAD9AC2A";

/// Only one test at a time may set the log's variable, since the environment is shared by the whole process.
static ENVIRONMENT: Mutex<()> = Mutex::new(());

/// The stand-in program.
fn fake() -> Simctl {
  Simctl::with_program(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/xcrun"))
}

/// Runs `body` with the stand-in's log in a temporary folder, and returns the lines it logged.
fn logged(body: impl FnOnce(&Path)) -> Vec<String> {
  let _guard = ENVIRONMENT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
  let dir = tempfile::tempdir().unwrap();
  let log: PathBuf = dir.path().join("log");
  std::env::set_var("FAKE_LOG", &log);
  body(dir.path());
  std::fs::read_to_string(&log).unwrap_or_default().lines().map(str::to_owned).collect()
}

/// A picture of the screen is read back, and the file it went through is removed.
#[test]
fn a_frame_is_the_bytes_the_tool_wrote_and_leaves_no_file() {
  let mut bytes = Vec::new();
  let lines = logged(|scratch| {
    bytes = fake().frame(ID, scratch).unwrap();
    assert!(!scratch.join(format!("{ID}.jpg")).exists());
  });
  assert_eq!(bytes, b"picture");
  assert!(lines[0].starts_with(&format!("simctl io {ID} screenshot --type=jpeg ")));
}

/// The look and the text size are read from the tool and set with its words.
#[test]
fn look_and_text_size_are_read_and_set() {
  let lines = logged(|_| {
    assert_eq!(fake().appearance(ID).unwrap(), Appearance::Dark);
    assert_eq!(fake().text_size(ID).unwrap(), TextSize::ExtraLarge);
    fake().set_appearance(ID, Appearance::Dark.other()).unwrap();
    fake().set_text_size(ID, TextSize::Default).unwrap();
    fake().shutdown(ID).unwrap();
  });
  assert_eq!(
    lines,
    vec![
      format!("simctl ui {ID} appearance"),
      format!("simctl ui {ID} content_size"),
      format!("simctl ui {ID} appearance light"),
      format!("simctl ui {ID} content_size medium"),
      format!("simctl shutdown {ID}"),
    ]
  );
}

/// Anything that is not the id of a device never reaches the tool.
#[test]
fn an_id_that_is_not_a_device_is_refused() {
  let lines = logged(|scratch| {
    assert!(fake().frame("../etc", scratch).is_err());
    assert!(fake().shutdown("a; rm").is_err());
  });
  assert!(lines.is_empty());
}
