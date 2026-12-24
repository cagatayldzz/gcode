//! Which adapter and launch request a test gets, and how breakpoints follow edits.

use serde_json::json;
use std::path::Path;
use ws_debugger::{find_program, prepare, python_launch, test_executable, Breakpoints, Language, DEBUGPY_MISSING};
use ws_process::CancelToken;

/// One artifact message as Cargo writes it.
fn artifact(kind: &str, name: &str, source: &str, executable: &str) -> String {
  json!({
    "reason": "compiler-artifact", "profile": { "test": true }, "executable": executable,
    "target": { "kind": [kind], "name": name, "src_path": source },
  })
  .to_string()
}

#[test]
fn the_test_program_of_the_file_is_chosen() {
  let messages = [
    artifact("lib", "tool", "/p/src/lib.rs", "/p/lib-test"),
    artifact("bin", "tool", "/p/src/main.rs", "/p/bin-test"),
    artifact("test", "flow", "/p/tests/flow.rs", "/p/flow-test"),
  ]
  .join("\n");
  let chosen = |source: &str, target| test_executable(&messages, Path::new(source), target);
  assert_eq!(chosen("src/main.rs", None).unwrap(), Path::new("/p/bin-test"));
  assert_eq!(chosen("src/parser/mod.rs", None).unwrap(), Path::new("/p/lib-test"));
  assert_eq!(chosen("tests/flow.rs", Some("flow")).unwrap(), Path::new("/p/flow-test"));
  assert_eq!(chosen("tests/other.rs", Some("other")), None);
}

#[test]
fn a_python_test_runs_under_pytest_through_debugpy() {
  let launch = python_launch("/p/.venv/bin/python".into(), Path::new("/p"), Path::new("tests/test_a.py"), "TestA::test_b");
  assert_eq!(launch.args, ["-m", "debugpy.adapter"]);
  assert_eq!(launch.arguments["module"], "pytest");
  assert_eq!(launch.arguments["args"][0], "tests/test_a.py::TestA::test_b");
}

#[test]
fn a_missing_adapter_is_explained() {
  let folder = tempfile::tempdir().unwrap();
  assert_eq!(find_program("python3", &folder.path().to_string_lossy()), None);
  let error = prepare(folder.path(), Path::new("test_a.py"), "test_a", "", &CancelToken::default()).unwrap_err();
  assert_eq!(error, DEBUGPY_MISSING);
  assert_eq!(Language::of(Path::new("a.go")), None);
}

#[test]
fn breakpoints_toggle_and_follow_inserted_and_removed_lines() {
  let file = Path::new("/p/a.rs");
  let mut breakpoints = Breakpoints::default();
  assert!(breakpoints.toggle(file, 2));
  assert!(breakpoints.toggle(file, 10));
  // Two lines typed below the first breakpoint leave it and move the second.
  breakpoints.follow_edit(file, 6, 20, 22);
  assert_eq!(breakpoints.lines(file).collect::<Vec<_>>(), [2, 12]);
  // Removing lines brings it back up.
  breakpoints.follow_edit(file, 4, 22, 20);
  assert_eq!(breakpoints.lines(file).collect::<Vec<_>>(), [2, 10]);
  assert!(!breakpoints.toggle(file, 2));
  assert!(!breakpoints.toggle(file, 10));
  assert_eq!(breakpoints, Breakpoints::default());
}
