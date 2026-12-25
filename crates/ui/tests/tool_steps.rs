//! How the transcript names and sums up the assistant's tool calls.

use std::path::Path;
use ws_ui::tool_steps::{chips, group, target, verb, ToolKind};

/// Calls of several kinds are counted per kind, in the order the kinds first appeared.
#[test]
fn mixed_calls_are_summed_up_by_kind() {
  let calls = [("Read", "/p/a.rs"), ("Bash", "ls"), ("Read", "/p/a.rs"), ("Read", "/p/b.rs"), ("Bash", "ls")];
  assert_eq!(group(&calls), ("icons/layers.svg", "Read 2 files, ran 2 commands".to_string()));
}

/// Calls of one kind share that kind's icon.
#[test]
fn calls_of_one_kind_keep_its_icon() {
  assert_eq!(group(&[("Grep", "a"), ("Glob", "b")]), (ToolKind::Search.icon(), "Ran 2 searches".to_string()));
}

/// A single call says what was done to what, with files named from the conversation's folder.
#[test]
fn one_call_names_its_target() {
  assert_eq!(verb("Edit", false), "Edited");
  assert_eq!(verb("Bash", true), "Running");
  assert_eq!(verb("mcp__docs__read", false), "Used docs: read");
  assert_eq!(target("Edit", "/p/src/a.rs", Path::new("/p")), "src/a.rs");
  assert_eq!(target("Bash", "git   status", Path::new("/p")), "git status");
  assert_eq!(target("Custom", "{\"a\":1}", Path::new("/p")), "");
}

#[test]
fn a_command_is_marked_with_the_files_it_names_and_its_program() {
  assert_eq!(chips("Bash", "cat docs/index.md src/lib.rs *.rs"), ["index.md", "lib.rs", "cat"]);
  assert_eq!(chips("Bash", "RUST_LOG=info cargo test"), ["cargo"]);
  assert_eq!(chips("Read", "/project/src/lib.rs"), ["lib.rs"]);
}
