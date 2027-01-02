//! Finding and starting a program without a shell, as on Windows.

use ws_conversation::{direct, find_program};

#[test]
fn a_program_is_found_by_the_extensions_windows_can_start() {
  let folder = tempfile::tempdir().unwrap();
  // The script without an extension is what a package manager puts beside the file Windows starts.
  for name in ["tool", "tool.cmd", "other.exe", "other.cmd"] {
    std::fs::write(folder.path().join(name), "").unwrap();
  }
  let path = std::env::join_paths([folder.path()]).unwrap();
  assert_eq!(find_program("tool", &path), Some(folder.path().join("tool.cmd")));
  assert_eq!(find_program("other", &path), Some(folder.path().join("other.exe")));
  assert_eq!(find_program("other.cmd", &path), Some(folder.path().join("other.cmd")));
  assert_eq!(find_program("absent", &path), None);
}

#[test]
fn only_a_batch_file_gets_its_arguments_on_one_line() {
  let folder = tempfile::tempdir().unwrap();
  for name in ["shim.cmd", "native.exe"] {
    std::fs::write(folder.path().join(name), "").unwrap();
  }
  let path = std::env::join_paths([folder.path()]).unwrap();
  let arguments = ["first\r\nsecond\nthird".to_string()];
  assert_eq!(direct("shim", &path, &arguments).1, ["first second third"]);
  assert_eq!(direct("native", &path, &arguments).1, arguments);
  assert_eq!(direct("absent", &path, &arguments), ("absent".to_string(), arguments.to_vec()));
}
