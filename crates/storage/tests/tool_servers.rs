//! Tool servers of a project and their approvals.

use std::{fs, path::Path};
use ws_storage::{project_tool_servers, set_tool_server, tool_servers_in, Trust};

/// Servers are read from the folder and above it, and an approval covers one definition in one project until trust is taken back.
#[test]
fn a_server_is_off_until_its_definition_is_approved() {
  let folder = tempfile::tempdir().unwrap();
  let inner = folder.path().join("inner");
  fs::create_dir(&inner).unwrap();
  fs::write(folder.path().join(".mcp.json"), r#"{"mcpServers":{"docs":{"command":"docs-server","args":["--stdio"]}}}"#).unwrap();
  fs::write(inner.join(".mcp.json"), "not json").unwrap();
  let servers = project_tool_servers(&inner);
  assert_eq!(servers.len(), 1);
  assert_eq!((servers[0].name.as_str(), servers[0].runs().as_str()), ("docs", "docs-server --stdio"));

  let (project, path) = (Path::new("/work/app"), folder.path().join("trust.json"));
  let mut trust = Trust::default();
  trust.trust(project);
  assert!(!trust.tool_approved(project, "docs", &servers[0].signature()));
  trust.set_tool_approved(project, "docs", &servers[0].signature(), true);
  trust.save(&path).unwrap();
  let mut trust = Trust::load(&path);
  assert!(trust.tool_approved(project, "docs", &servers[0].signature()));
  assert!(!trust.tool_approved(project, "docs", r#"{"command":"other"}"#));
  assert!(!trust.tool_approved(Path::new("/work/else"), "docs", &servers[0].signature()));
  trust.distrust(project);
  assert!(!trust.tool_approved(project, "docs", &servers[0].signature()));
}

/// Writing a server keeps the rest of the file, and a file that cannot be understood is left as it is.
#[test]
fn a_server_is_added_and_removed_without_losing_the_rest_of_the_file() {
  let folder = tempfile::tempdir().unwrap();
  let file = folder.path().join("tool_servers.json");
  std::fs::write(&file, r#"{ "note": "mine", "mcpServers": { "kept": { "command": "kept" } } }"#).unwrap();

  set_tool_server(&file, "added", Some(serde_json::json!({ "type": "http", "url": "https://example.com/mcp" }))).unwrap();
  assert_eq!(tool_servers_in(&file).len(), 2);
  set_tool_server(&file, "added", None).unwrap();
  let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
  assert_eq!(saved, serde_json::json!({ "note": "mine", "mcpServers": { "kept": { "command": "kept" } } }));

  std::fs::write(&file, "not json").unwrap();
  assert!(set_tool_server(&file, "added", None).is_err());
  assert_eq!(std::fs::read_to_string(&file).unwrap(), "not json");
}
