//! The tools a conversation opens others with.

use std::path::{Path, PathBuf};

#[test]
fn every_listed_thread_tool_is_routed_to_the_threads_and_no_browser_tool_is() {
  let names = |tools: Vec<serde_json::Value>| tools.iter().filter_map(|tool| tool["name"].as_str().map(str::to_owned)).collect::<Vec<_>>();
  let threads = names(ws_browser_tools::thread_definitions());
  assert_eq!(threads.len(), 3);
  assert!(threads.iter().all(|name| ws_browser_tools::is_thread_tool(name)));
  // Both sets share one socket, so a name used twice would reach the wrong one.
  assert!(!names(ws_browser_tools::definitions()).iter().any(|name| ws_browser_tools::is_thread_tool(name)));
}

#[test]
fn a_project_is_chosen_by_its_folder_or_its_only_name() {
  let projects =
    [(PathBuf::from("/code/alpha"), "alpha".to_string()), (PathBuf::from("/code/beta"), "beta".into()), (PathBuf::from("/old/beta"), "beta".into())];
  assert_eq!(ws_browser_tools::find_project(&projects, "Alpha"), Ok(Path::new("/code/alpha")));
  assert_eq!(ws_browser_tools::find_project(&projects, "/old/beta/"), Ok(Path::new("/old/beta")));
  assert!(ws_browser_tools::find_project(&projects, "beta").unwrap_err().contains("folder"));
  assert!(ws_browser_tools::find_project(&projects, "/code/gamma").unwrap_err().contains("alpha (/code/alpha)"));
}
