//! Checks reading `workspace/symbol` answers: both shapes, containers, and entries that are refused.

use serde_json::json;
use std::path::Path;
use ws_language::{file_uri, parse_workspace_symbols, MAX_SYMBOLS};

fn symbol(name: &str, path: &Path, line: u32) -> serde_json::Value {
  json!({ "name": name, "kind": 12, "containerName": "Parser", "location": { "uri": file_uri(path), "range": { "start": { "line": line, "character": 4 }, "end": { "line": line, "character": 9 } } } })
}

#[test]
fn symbols_inside_the_project_are_read_with_their_place_and_container() {
  let root = Path::new("/project");
  let answer = json!([symbol("parse", &root.join("src/a.rs"), 7), symbol("outside", Path::new("/etc/hosts"), 0)]);
  let found = parse_workspace_symbols(&answer, root);
  assert_eq!(found.len(), 1);
  assert_eq!((found[0].name.as_str(), found[0].line, found[0].column), ("parse", 7, 4));
  assert_eq!(found[0].container.as_deref(), Some("Parser"));
  assert_eq!(found[0].path, root.join("src/a.rs"));
}

#[test]
fn malformed_and_unpositioned_entries_are_skipped_and_the_list_is_bounded() {
  let root = Path::new("/project");
  // A WorkspaceSymbol may carry only a uri, to be resolved later; it has no place to open.
  let unresolved = json!({ "name": "late", "kind": 5, "location": { "uri": file_uri(&root.join("b.rs")) } });
  assert!(parse_workspace_symbols(&json!([unresolved, 3, { "name": 4 }]), root).is_empty());
  assert!(parse_workspace_symbols(&json!(null), root).is_empty());
  let many: Vec<_> = (0..MAX_SYMBOLS + 50).map(|line| symbol("x", &root.join("a.rs"), line as u32)).collect();
  assert_eq!(parse_workspace_symbols(&json!(many), root).len(), MAX_SYMBOLS);
}
