//! Checks which tests are found in source files and which command runs one.

use std::{fs, path::Path};
use ws_index::test_explorer::{command, discover, find_tests, test_at};

/// The names found in a file.
fn names(file: &str, text: &str) -> Vec<String> {
  find_tests(Path::new(file), text).into_iter().map(|test| test.name).collect()
}

#[test]
fn rust_tests_are_the_marked_functions() {
  let text =
    "#[cfg(test)]\nfn helper() {}\n#[test]\n// why\nfn first() {}\n#[tokio::test]\nasync fn second() {}\n#[test] fn third() {}\nfn other() {}";
  assert_eq!(names("src/lib.rs", text), ["first", "second", "third"]);
}

#[test]
fn script_go_and_python_tests_are_found_in_test_files_only() {
  assert_eq!(names("a.test.ts", "  it('adds', () => {})\ntest.only(\"is (odd)\", f)\nitem('no')\ntest(`n ${i}`)"), ["adds", "is (odd)"]);
  assert!(names("a.ts", "it('adds')").is_empty());
  assert_eq!(names("x_test.go", "func TestMain(m) {}\nfunc TestAdd(t *testing.T) {}\nfunc helper() {}"), ["TestAdd"]);
  assert_eq!(names("test_x.py", "class TestA:\n  def test_in(self): pass\n\ndef test_out(): pass"), ["TestA::test_in", "test_out"]);
}

#[test]
fn the_cursor_chooses_the_test_it_is_in() {
  let tests = find_tests(Path::new("src/lib.rs"), "#[test]\nfn a() {\n}\n\n\n\n#[test]\nfn b() {\n}");
  assert_eq!(test_at(&tests, 0).unwrap().name, "a");
  assert_eq!(test_at(&tests, 2).unwrap().name, "a");
  assert_eq!(test_at(&tests, 8).unwrap().name, "b");
}

#[test]
fn commands_name_the_package_and_quote_names() {
  let directory = tempfile::tempdir().unwrap();
  let root = directory.path();
  fs::create_dir_all(root.join("crates/a/tests")).unwrap();
  fs::create_dir_all(root.join("web")).unwrap();
  fs::write(root.join("crates/a/Cargo.toml"), "").unwrap();
  fs::write(root.join("crates/a/tests/api.rs"), "#[test]\nfn works() {}").unwrap();
  fs::write(root.join("web/package.json"), r#"{"devDependencies": {"vitest": "1"}}"#).unwrap();
  fs::write(root.join("web/a.test.js"), "it('isn\\'t (odd)')\nit(\"a b\")").unwrap();
  let (tests, more) = discover(root, ["crates/a/tests/api.rs".into(), "web/a.test.js".into()], 10);
  assert!(!more);
  assert_eq!(command(root, &tests[0], false).unwrap(), "cargo test --manifest-path crates/a/Cargo.toml --test api -- works");
  assert_eq!(command(root, tests.last().unwrap(), false).unwrap(), "cd web && npx vitest run a.test.js -t 'a b'");
  let (limited, more) = discover(root, ["web/a.test.js".into(), "crates/a/tests/api.rs".into()], 1);
  assert_eq!((limited.len(), more), (1, true));
}
