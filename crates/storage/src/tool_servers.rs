//! External tool servers an assistant may start, as a project (`.mcp.json`) or the profile (`tool_servers.json`) defines them.
//! Both files use the `mcpServers` object. Nothing here is allowed by being listed: the approvals are kept in [`crate::Trust`].

use serde_json::{Map, Value};
use std::{io, path::Path};

/// The file a project names its servers in, also in the folders above the one an assistant works in.
pub const PROJECT_TOOL_FILE: &str = ".mcp.json";

/// One server as a file defines it.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolServer {
  pub name: String,
  /// The command or address and whatever goes with it, as written.
  pub definition: Value,
}

impl ToolServer {
  /// The definition as one text. An approval covers exactly this, so a changed command has to be allowed again.
  pub fn signature(&self) -> String {
    self.definition.to_string()
  }

  /// What it runs or contacts, for the list the user approves it in.
  pub fn runs(&self) -> String {
    let text = |key: &str| self.definition.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let arguments = self.definition.get("args").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
    let words: Vec<String> = std::iter::once(text("command")).chain(arguments.map(str::to_owned)).filter(|word| !word.is_empty()).collect();
    match words.is_empty() {
      true => text("url"),
      false => words.join(" "),
    }
  }
}

/// Adds or replaces one server of `file`, or removes it when `definition` is `None`. Everything else in the file is kept, and a
/// file that is not a JSON object is left alone instead of being overwritten.
pub fn set_tool_server(file: &Path, name: &str, definition: Option<Value>) -> io::Result<()> {
  let damaged = || io::Error::new(io::ErrorKind::InvalidData, "the file is not a JSON object with an mcpServers object");
  let mut document = match std::fs::read(file) {
    Ok(bytes) => serde_json::from_slice::<Value>(&bytes).map_err(io::Error::from)?,
    Err(error) if error.kind() == io::ErrorKind::NotFound => Value::Object(Map::new()),
    Err(error) => return Err(error),
  };
  let root = document.as_object_mut().ok_or_else(damaged)?;
  let servers = root.entry("mcpServers").or_insert_with(|| Value::Object(Map::new())).as_object_mut().ok_or_else(damaged)?;
  match definition {
    Some(definition) => servers.insert(name.to_string(), definition),
    None => servers.remove(name),
  };
  let text = serde_json::to_string_pretty(&document)?;
  crate::write_atomic(file, text.as_bytes())
}

/// The servers of one file; a missing or damaged one defines none.
pub fn tool_servers_in(file: &Path) -> Vec<ToolServer> {
  let Ok(bytes) = std::fs::read(file) else { return Vec::new() };
  let Ok(document) = serde_json::from_slice::<Value>(&bytes) else { return Vec::new() };
  let servers = document.get("mcpServers").and_then(Value::as_object).cloned().unwrap_or_else(Map::new);
  servers.into_iter().map(|(name, definition)| ToolServer { name, definition }).collect()
}

/// The servers an assistant working in `folder` would find: those of its project file and of the ones above it, the nearest
/// definition of a name first.
pub fn project_tool_servers(folder: &Path) -> Vec<ToolServer> {
  let mut found: Vec<ToolServer> = Vec::new();
  for directory in folder.ancestors() {
    for server in tool_servers_in(&directory.join(PROJECT_TOOL_FILE)) {
      // A name defined twice with different commands is listed twice, so that each is judged on its own.
      if !found.contains(&server) {
        found.push(server);
      }
    }
  }
  found
}
