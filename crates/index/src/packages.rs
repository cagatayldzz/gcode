//! The packages of a monorepo, found by reading manifest files. Nothing is run: a manifest is only read as text, so opening an
//! untrusted repository cannot start a build script or a package manager.

use ignore::WalkBuilder;
use std::path::{Path, PathBuf};

/// How deep below the root a manifest is looked for; a monorepo keeps its packages near the top.
pub const MAX_DEPTH: usize = 5;

/// The most packages listed, so a repository full of vendored manifests cannot fill the list.
pub const MAX_PACKAGES: usize = 500;

/// The tool a package is built with.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageKind {
  Cargo,
  Node,
  Python,
  Go,
}

/// One package: where it is and what it is called.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Package {
  /// The folder of the manifest, relative to the project root; empty for the root itself.
  pub path: PathBuf,
  pub name: String,
  pub kind: PackageKind,
}

/// The packages under `root`, shallowest first and then by path. Folders the project's Git ignore rules skip (`target`,
/// `node_modules`…) are not entered.
pub fn discover(root: &Path) -> Vec<Package> {
  let mut found = Vec::new();
  for entry in WalkBuilder::new(root).max_depth(Some(MAX_DEPTH + 1)).follow_links(false).build().flatten() {
    let Some(file) = entry.file_name().to_str() else { continue };
    let kind = match file {
      "Cargo.toml" => PackageKind::Cargo,
      "package.json" => PackageKind::Node,
      "pyproject.toml" => PackageKind::Python,
      "go.mod" => PackageKind::Go,
      _ => continue,
    };
    let Some(folder) = entry.path().parent() else { continue };
    // A manifest that is a virtual workspace (no name of its own) is not a package.
    let Some(name) = read_name(entry.path(), kind) else { continue };
    found.push(Package { path: folder.strip_prefix(root).unwrap_or(folder).to_path_buf(), name, kind });
    if found.len() >= MAX_PACKAGES {
      break;
    }
  }
  found.sort_by(|a, b| a.path.components().count().cmp(&b.path.components().count()).then_with(|| a.path.cmp(&b.path)));
  found
}

/// The name a manifest gives its package, read as plain text.
fn read_name(manifest: &Path, kind: PackageKind) -> Option<String> {
  // A manifest of a few kilobytes; a huge one is not a manifest.
  if manifest.metadata().ok()?.len() > 1 << 20 {
    return None;
  }
  let text = std::fs::read_to_string(manifest).ok()?;
  match kind {
    PackageKind::Node => serde_json::from_str::<serde_json::Value>(&text).ok()?.get("name")?.as_str().map(str::to_owned),
    PackageKind::Cargo => table_name(&text, "package"),
    PackageKind::Python => table_name(&text, "project").or_else(|| table_name(&text, "tool.poetry")),
    PackageKind::Go => text.lines().find_map(|line| line.trim().strip_prefix("module ")).map(|module| module.trim().to_owned()),
  }
}

/// The `name = "…"` inside one `[table]` of a TOML file.
fn table_name(text: &str, table: &str) -> Option<String> {
  let mut inside = false;
  for line in text.lines() {
    let line = line.trim();
    if let Some(header) = line.strip_prefix('[') {
      inside = header.trim_end_matches(']').trim() == table;
    } else if inside {
      if let Some(value) = line.strip_prefix("name").map(str::trim_start).and_then(|rest| rest.strip_prefix('=')) {
        return Some(value.trim().trim_matches(|c| c == '"' || c == '\'').to_owned());
      }
    }
  }
  None
}
