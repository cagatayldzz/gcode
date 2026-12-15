//! Answers to `workspace/symbol`: the declarations a server finds by name anywhere in the project.

use crate::file_path;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The most symbols kept from one answer, so a one-letter query cannot build a huge list.
pub const MAX_SYMBOLS: usize = 200;

/// One declaration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkspaceSymbol {
  pub name: String,
  /// What encloses it (a type, a module), when the server says.
  pub container: Option<String>,
  pub path: PathBuf,
  /// Zero-based line and UTF-16 column of its start.
  pub line: u32,
  pub column: u32,
}

/// Reads a `workspace/symbol` answer (`SymbolInformation[]` or `WorkspaceSymbol[]`). Entries that are not files inside `root`, or that
/// have no position (a server may leave it for a later resolve), are skipped; the rest is cut to [`MAX_SYMBOLS`].
pub fn parse_workspace_symbols(value: &Value, root: &Path) -> Vec<WorkspaceSymbol> {
  value
    .as_array()
    .into_iter()
    .flatten()
    .filter_map(|item| {
      let name = item.get("name")?.as_str()?.to_owned();
      let location = item.get("location")?;
      let path = file_path(location.get("uri")?.as_str()?).filter(|path| path.starts_with(root))?;
      let start = location.get("range")?.get("start")?;
      Some(WorkspaceSymbol {
        name,
        container: item.get("containerName").and_then(Value::as_str).filter(|name| !name.is_empty()).map(str::to_owned),
        path,
        line: start.get("line")?.as_u64()? as u32,
        column: start.get("character")?.as_u64()? as u32,
      })
    })
    .take(MAX_SYMBOLS)
    .collect()
}
