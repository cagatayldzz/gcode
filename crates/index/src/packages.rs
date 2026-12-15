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
  /// The names of other packages of this repository it depends on, sorted: the edges of the dependency graph.
  pub dependencies: Vec<String>,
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
    found.push(Package { path: folder.strip_prefix(root).unwrap_or(folder).to_path_buf(), name, kind, dependencies: Vec::new() });
    if found.len() >= MAX_PACKAGES {
      break;
    }
  }
  found.sort_by(|a, b| a.path.components().count().cmp(&b.path.components().count()).then_with(|| a.path.cmp(&b.path)));
  // The edges are known once every package name is: a dependency counts only when it names another package of this repository.
  // A package depends only on packages of its own kind: a Cargo crate and an npm package that share a name are different things.
  let names: Vec<(String, PackageKind)> = found.iter().map(|package| (package.name.clone(), package.kind)).collect();
  for package in &mut found {
    let manifest = root.join(&package.path).join(match package.kind {
      PackageKind::Cargo => "Cargo.toml",
      PackageKind::Node => "package.json",
      PackageKind::Python => "pyproject.toml",
      PackageKind::Go => "go.mod",
    });
    let Some(text) = read_manifest(&manifest) else { continue };
    let mut used: Vec<String> = names
      .iter()
      .filter(|(name, kind)| *kind == package.kind && *name != package.name && depends_on(&text, package.kind, name))
      .map(|(name, _)| name.clone())
      .collect();
    used.sort();
    used.dedup();
    package.dependencies = used;
  }
  found
}

/// The text of a manifest, unless it is too large to be one.
fn read_manifest(manifest: &Path) -> Option<String> {
  if manifest.metadata().ok()?.len() > 1 << 20 {
    return None;
  }
  std::fs::read_to_string(manifest).ok()
}

/// Whether the manifest text lists `name` as a dependency. Read as text, so a malformed manifest only loses its edges.
fn depends_on(text: &str, kind: PackageKind, name: &str) -> bool {
  match kind {
    PackageKind::Node => serde_json::from_str::<serde_json::Value>(text).ok().is_some_and(|manifest| {
      ["dependencies", "devDependencies", "peerDependencies", "optionalDependencies"]
        .iter()
        .any(|section| manifest.get(section).and_then(|value| value.as_object()).is_some_and(|map| map.contains_key(name)))
    }),
    PackageKind::Cargo => {
      let mut inside = false;
      text.lines().any(|line| {
        let line = line.trim();
        if let Some(header) = line.strip_prefix('[') {
          let header = header.trim_end_matches(']').trim();
          // `[dependencies]`, `[dev-dependencies]`, `[workspace.dependencies]`, `[target.x.dependencies]`, or one table per dependency.
          inside = header.ends_with("dependencies");
          return header.rsplit('.').next() == Some(name) && header.contains("dependencies.");
        }
        inside && line.split(['=', '.', ' ']).next() == Some(name)
      })
    }
    PackageKind::Python => text.lines().any(|line| {
      let line = line.trim().trim_matches(|c| c == '"' || c == '\'' || c == ',');
      line.strip_prefix(name).is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '=', '<', '>', '~', '!', '[', ';', '^']))
    }),
    PackageKind::Go => text.lines().any(|line| {
      line.split_whitespace().next() == Some(name)
        || line.trim().strip_prefix("require ").is_some_and(|rest| rest.split_whitespace().next() == Some(name))
    }),
  }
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
