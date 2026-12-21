//! The branch name of a conversation.

#[path = "../src/branch_name.rs"]
mod branch_name;

use branch_name::{next_number, project_code};

/// The code is made of the project's name.
#[test]
fn a_project_has_a_short_code() {
  assert_eq!(project_code("gcode"), "gc");
  assert_eq!(project_code("wfhub"), "wfh");
  assert_eq!(project_code("gCode"), "gc");
  assert_eq!(project_code("my-web-app"), "mwa");
  assert_eq!(project_code("notes"), "nts");
  assert_eq!(project_code("../.."), "session");
}

/// Numbers go on after the highest one in use, whatever else is listed.
#[test]
fn a_number_is_not_used_again_while_a_higher_one_exists() {
  assert_eq!(next_number("gc", []), 1);
  assert_eq!(next_number("gc", ["main", "gc-1", "gc-7", "gcx-20", "gc-old"]), 8);
}
