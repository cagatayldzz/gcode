//! Checks the direction of dependencies between the workspace's crates, and that no crate is named after the product.
//! The rules are read from the manifests, so a new dependency that points the wrong way fails here.

use std::{
  collections::BTreeMap,
  fs,
  path::{Path, PathBuf},
};

// Where a crate sits: it may depend on lower layers, and libraries also on each other.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
enum Layer {
  Library,
  Extension,
  Interface,
  Startup,
  Binary,
}

// The folder of a member decides its layer; only the interface and startup crates are named one by one.
fn layer(folder: &str) -> Layer {
  match folder {
    "crates/ui" => Layer::Interface,
    "crates/app" => Layer::Startup,
    _ if folder.starts_with("apps/") => Layer::Binary,
    _ if folder.starts_with("extensions/") => Layer::Extension,
    _ => Layer::Library,
  }
}

// The names of the workspace crates a manifest depends on outside tests.
fn workspace_dependencies(manifest: &str) -> Vec<String> {
  let mut wanted = false;
  let mut names = Vec::new();
  for line in manifest.lines().map(str::trim) {
    if line.starts_with('[') {
      wanted = line.ends_with("dependencies]") && !line.contains("dev-dependencies");
    } else if let Some(name) = line.split(['.', ' ', '=']).next().filter(|name| wanted && name.starts_with("ws-")) {
      names.push(name.to_owned());
    }
  }
  names
}

// The members of the workspace: the folder of each, by package name.
fn members(root: &Path) -> BTreeMap<String, (String, String)> {
  let mut members = BTreeMap::new();
  for group in ["apps", "crates", "extensions"] {
    for entry in fs::read_dir(root.join(group)).unwrap().flatten() {
      let Ok(manifest) = fs::read_to_string(entry.path().join("Cargo.toml")) else { continue };
      let name = manifest.lines().find_map(|line| line.strip_prefix("name = ")).unwrap().trim_matches('"').to_owned();
      members.insert(name, (format!("{group}/{}", entry.file_name().to_string_lossy()), manifest));
    }
  }
  members
}

// The repository, two folders above this crate.
fn root() -> PathBuf {
  Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap().to_path_buf()
}

#[test]
fn dependencies_point_down() {
  let members = members(&root());
  assert!(members.len() > 20, "the manifests were not found");
  for (name, (folder, manifest)) in &members {
    for dependency in workspace_dependencies(manifest) {
      let (target, _) = &members[&dependency];
      let (from, to) = (layer(folder), layer(target));
      // An executable is a thin entry point; libraries may use each other; everything else looks strictly down.
      let allowed = to < from || (from == Layer::Library && to == Layer::Library);
      assert!(allowed, "{name} ({folder}) must not depend on {dependency} ({target})");
    }
  }
}

#[test]
fn the_desktop_entry_point_only_starts_the_app() {
  let members = members(&root());
  let (_, manifest) = members.values().find(|(folder, _)| folder.ends_with("-desktop")).unwrap();
  assert_eq!(workspace_dependencies(manifest), ["ws-app"]);
}

#[test]
fn no_crate_is_named_after_the_product() {
  let product = ws_product::NAME.to_lowercase();
  for name in members(&root()).keys() {
    assert!(!name.to_lowercase().contains(&product), "{name}");
  }
}
