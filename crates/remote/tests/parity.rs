//! Keeps the mobile parity matrix (`docs/mobile-parity.md`) true to the code: every method the computer lists has a row, the tests a
//! row names exist, and nothing is called supported without a test or a waiver.

use std::path::{Path, PathBuf};
use ws_remote::CAPABILITIES;

/// The matrix as it is committed.
const MATRIX: &str = include_str!("../../../docs/mobile-parity.md");

/// One row of the matrix.
struct Row<'a> {
  workflow: &'a str,
  issues: &'a str,
  methods: &'a str,
  ios: &'a str,
  android: &'a str,
  tests: &'a str,
}

/// The rows of the first table, without its head.
fn rows() -> Vec<Row<'static>> {
  MATRIX
    .lines()
    .skip_while(|line| !line.starts_with("| Workflow |"))
    .skip(2)
    .take_while(|line| line.starts_with('|'))
    .map(|line| {
      let cells: Vec<&str> = line.split('|').map(str::trim).collect();
      assert_eq!(cells.len(), 9, "A row has seven cells: {line}");
      Row { workflow: cells[1], issues: cells[2], methods: cells[3], ios: cells[4], android: cells[5], tests: cells[6] }
    })
    .collect()
}

/// The file a test name of the matrix stands for.
fn test_file(repository: &Path, name: &str) -> PathBuf {
  if name == "simulator" {
    return repository.join("apps/gcode-ios/UITests/WorkflowTests.swift");
  }
  let (kind, test) = name.split_once('/').unwrap_or_else(|| panic!("`{name}` is not a test name"));
  match kind {
    // The app's folder is named for the product, which is not written here.
    "core" => std::fs::read_dir(repository.join("apps"))
      .expect("apps")
      .filter_map(Result::ok)
      .map(|app| app.path().join(format!("Core/Tests/RemoteCoreTests/{test}Tests.swift")))
      .find(|file| file.is_file())
      .unwrap_or_else(|| repository.join(format!("{test}Tests.swift"))),
    "remote" | "ui" | "push" => repository.join(format!("crates/{kind}/tests/{test}.rs")),
    _ => panic!("`{name}` is not a test name"),
  }
}

/// A method the computer lists has a row, and a row names no method it does not have.
#[test]
fn every_method_the_computer_lists_has_a_row() {
  let listed: Vec<&str> = rows().iter().flat_map(|row| row.methods.split_whitespace()).collect();
  for method in CAPABILITIES {
    assert!(listed.contains(&format!("`{method}`").as_str()), "`{method}` is missing in docs/mobile-parity.md");
  }
  for method in listed.iter().filter(|method| method.starts_with('`')) {
    assert!(CAPABILITIES.contains(&method.trim_matches('`')), "{method} is no method of the computer");
  }
}

/// What is called supported names tests, and every named test file is there.
#[test]
fn supported_workflows_name_tests_that_exist() {
  let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
  let rows = rows();
  assert!(!rows.is_empty());
  for row in &rows {
    assert!(matches!(row.ios, "yes" | "part" | "no") && matches!(row.android, "yes" | "part" | "no"), "{}", row.workflow);
    let tests: Vec<&str> = row.tests.split(',').map(str::trim).filter(|test| !test.is_empty()).collect();
    assert!(row.ios == "no" || !tests.is_empty(), "{} is supported and has no test", row.workflow);
    for test in tests {
      assert!(test_file(&repository, test).is_file(), "{}: `{test}` does not exist", row.workflow);
    }
  }
}

/// None of the issues the matrix was made for drops out of it.
#[test]
fn every_issue_of_the_mobile_parity_work_is_mapped() {
  let named: Vec<&str> = rows().iter().flat_map(|row| row.issues.split_whitespace()).collect();
  for issue in (454..=459).chain(465..=479).chain([508, 509, 517]).chain(536..=543) {
    assert!(named.contains(&format!("#{issue}").as_str()), "#{issue} has no row in docs/mobile-parity.md");
  }
}
