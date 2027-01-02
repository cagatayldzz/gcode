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

// The names of every crate a manifest lists under its normal and build dependencies, workspace or not, with the feature-only ones
// kept: a dependency that only turns on a feature of another crate has no `use` in the source.
fn all_dependencies(manifest: &str) -> Vec<String> {
  let mut wanted = false;
  let mut names = Vec::new();
  for line in manifest.lines().map(str::trim) {
    if line.starts_with('[') {
      // `[dependencies]` and the target-specific tables, but not `[dev-dependencies]` (tests may use what the source does not).
      wanted = (line.ends_with("dependencies]") || line.contains("dependencies.")) && !line.contains("dev-dependencies");
      if let Some(name) = line.split("dependencies.").nth(1).map(|name| name.trim_end_matches(']')).filter(|_| wanted) {
        names.push(name.to_owned());
      }
    } else if wanted && !line.starts_with('#') {
      if let Some((name, _)) = line.split_once('=') {
        names.push(name.trim().split('.').next().unwrap_or_default().to_owned());
      }
    }
  }
  names.retain(|name| !name.is_empty() && !name.contains(' '));
  names
}

// All the Rust source of a package, concatenated: its sources and its build script, which is where build dependencies are used.
fn source_of(root: &Path, folder: &str) -> String {
  // A package without a build script adds nothing here.
  let mut text = fs::read_to_string(root.join(folder).join("build.rs")).unwrap_or_default();
  let mut pending = vec![root.join(folder).join("src")];
  while let Some(directory) = pending.pop() {
    for entry in fs::read_dir(&directory).into_iter().flatten().flatten() {
      let path = entry.path();
      if path.is_dir() {
        pending.push(path);
      } else if path.extension().is_some_and(|extension| extension == "rs") {
        text.push_str(&fs::read_to_string(&path).unwrap_or_default());
      }
    }
  }
  text
}

// Dependencies that are meant to have no mention in the source, with why (a feature switch, a platform shim, a version pin).
// The database engine's own crates are listed only so that they stay on the same pre-release as `turso`.
const PINNED_WITH_TURSO: &str = "pins the version of a crate that `turso` depends on";
const SILENT: &[(&str, &str)] = &[
  ("turso_ast", PINNED_WITH_TURSO),
  ("turso_core", PINNED_WITH_TURSO),
  ("turso_ext", PINNED_WITH_TURSO),
  ("turso_macros", PINNED_WITH_TURSO),
  ("turso_parser", PINNED_WITH_TURSO),
  ("turso_sdk_kit", PINNED_WITH_TURSO),
  ("turso_sdk_kit_macros", PINNED_WITH_TURSO),
  ("turso_sqlite", PINNED_WITH_TURSO),
];

#[test]
fn every_dependency_is_used_by_the_package_that_lists_it() {
  let root = root();
  let mut unused = Vec::new();
  for (name, (folder, manifest)) in members(&root) {
    let source = source_of(&root, &folder);
    for dependency in all_dependencies(&manifest) {
      if !SILENT.iter().any(|(silent, _)| *silent == dependency) && !source.contains(&dependency.replace('-', "_")) {
        unused.push(format!("{name} lists {dependency}"));
      }
    }
  }
  assert!(unused.is_empty(), "nothing in the source mentions these. Remove them, or list them in SILENT with the reason:\n{}", unused.join("\n"));
}

#[test]
fn extensions_reach_the_app_only_through_the_extension_contract() {
  // What an extension may build on: the contract, the shared data folder rules, the issue tracker operations, the device operations, the notes model, the process runner and the activity log.
  const ALLOWED: [&str; 8] = ["ws-activity", "ws-extensions", "ws-notebook", "ws-storage", "ws-tracker", "ws-devices", "ws-process", "ws-product"];
  for (name, (folder, manifest)) in members(&root()) {
    if folder.starts_with("extensions/") {
      for dependency in workspace_dependencies(&manifest) {
        assert!(ALLOWED.contains(&dependency.as_str()), "{name} must not depend on {dependency}: extensions use the contract in ws-extensions");
      }
    }
  }
}

#[test]
fn the_foundation_crates_depend_on_nothing_but_each_other() {
  const FOUNDATION: [&str; 4] = ["ws-product", "ws-activity", "ws-process", "ws-version"];
  let members = members(&root());
  for name in FOUNDATION {
    for dependency in workspace_dependencies(&members[name].1) {
      assert!(FOUNDATION.contains(&dependency.as_str()), "{name} is a foundation crate and must not depend on {dependency}");
    }
  }
}

#[test]
fn a_package_is_named_after_its_folder() {
  for (name, (folder, _)) in members(&root()) {
    let leaf = folder.rsplit('/').next().unwrap();
    // The executable's folder carries the product name, which no package may (see the test above), so it is named by its role.
    let expected = if leaf.ends_with("-desktop") { "ws-desktop".to_owned() } else { format!("ws-{leaf}") };
    assert_eq!(name, expected, "{folder} should hold the package {expected}");
  }
}
