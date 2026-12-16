//! Checks monorepo package discovery: names, kinds, ignored folders, nesting and duplicates.

use std::{fs, path::PathBuf};
use ws_index::packages::{discover, PackageKind};

fn write(root: &std::path::Path, path: &str, text: &str) {
  let file = root.join(path);
  fs::create_dir_all(file.parent().unwrap()).unwrap();
  fs::write(file, text).unwrap();
}

#[test]
fn packages_of_every_kind_are_found_by_reading_manifests() {
  let directory = tempfile::tempdir().unwrap();
  let root = directory.path();
  fs::create_dir(root.join(".git")).unwrap();
  write(root, "Cargo.toml", "[workspace]\nmembers = [\"crates/core\"]\n");
  write(root, "crates/core/Cargo.toml", "[package]\nname = \"core\"\nversion = \"0.1.0\"\n");
  write(root, "web/package.json", r#"{"name":"@acme/web","scripts":{"postinstall":"echo should never run"}}"#);
  write(root, "tools/pyproject.toml", "[project]\nname = \"tools\"\n");
  write(root, "svc/go.mod", "module example.com/svc\n\ngo 1.22\n");
  let packages = discover(root);
  let summary: Vec<_> = packages.iter().map(|package| (package.path.to_str().unwrap(), package.name.as_str(), package.kind)).collect();
  assert_eq!(summary.len(), 4, "{summary:?}");
  assert!(summary.contains(&("crates/core", "core", PackageKind::Cargo)));
  assert!(summary.contains(&("web", "@acme/web", PackageKind::Node)));
  assert!(summary.contains(&("tools", "tools", PackageKind::Python)));
  assert!(summary.contains(&("svc", "example.com/svc", PackageKind::Go)));
}

#[test]
fn ignored_folders_and_broken_manifests_are_skipped_and_same_names_stay_apart() {
  let directory = tempfile::tempdir().unwrap();
  let root = directory.path();
  fs::create_dir(root.join(".git")).unwrap();
  write(root, ".gitignore", "node_modules/\n");
  write(root, "node_modules/left-pad/package.json", r#"{"name":"left-pad"}"#);
  write(root, "a/package.json", r#"{"name":"utils"}"#);
  write(root, "b/package.json", r#"{"name":"utils"}"#);
  write(root, "broken/package.json", "{ not json");
  let packages = discover(root);
  let paths: Vec<PathBuf> = packages.iter().map(|package| package.path.clone()).collect();
  assert_eq!(paths, vec![PathBuf::from("a"), PathBuf::from("b")]);
  assert!(packages.iter().all(|package| package.name == "utils"));
}

#[test]
fn dependencies_between_packages_of_the_repository_are_the_edges() {
  let directory = tempfile::tempdir().unwrap();
  let root = directory.path();
  write(root, "crates/core/Cargo.toml", "[package]\nname = \"core\"\n\n[dependencies]\nserde = \"1\"\n");
  write(
    root,
    "crates/app/Cargo.toml",
    "[package]\nname = \"app\"\n\n[dependencies]\ncore = { path = \"../core\" }\nserde = \"1\"\n\n[dev-dependencies.util]\npath = \"../util\"\n",
  );
  write(root, "crates/util/Cargo.toml", "[package]\nname = \"util\"\n\n[dependencies]\ncore.workspace = true\n");
  write(root, "web/package.json", r#"{"name":"web","dependencies":{"@acme/ui":"1","react":"18"},"devDependencies":{"core":"1"}}"#);
  write(root, "ui/package.json", r#"{"name":"@acme/ui","dependencies":{"react":"18"}}"#);
  let packages = discover(root);
  let edges = |name: &str| packages.iter().find(|package| package.name == name).unwrap().dependencies.clone();
  assert_eq!(edges("app"), ["core", "util"]);
  assert_eq!(edges("util"), ["core"]);
  assert!(edges("core").is_empty());
  // An external package, or one of another kind that shares a name, is not an edge.
  assert_eq!(edges("web"), ["@acme/ui"]);
  assert!(edges("@acme/ui").is_empty());
}

#[test]
fn packages_with_the_same_name_in_nested_folders_are_listed_apart() {
  let directory = tempfile::tempdir().unwrap();
  let root = directory.path();
  write(root, "a/package.json", r#"{"name":"tool"}"#);
  write(root, "a/nested/package.json", r#"{"name":"tool"}"#);
  let packages = discover(root);
  let paths: Vec<_> = packages.iter().map(|package| package.path.to_str().unwrap()).collect();
  assert_eq!(paths, ["a", "a/nested"]);
  assert!(packages.iter().all(|package| package.name == "tool" && package.dependencies.is_empty()));
}
