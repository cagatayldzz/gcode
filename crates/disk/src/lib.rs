//! Disk usage of project folders and cleaning of the folders a build generates again (`target`, `node_modules`, `dist`…). A
//! folder counts as removable only when its name and a file next to it (`Cargo.toml` for `target`) say what it is, and Git
//! ignores it, so a tracked folder that happens to be called `build` is never offered or deleted. Never depends on the interface.

use std::{
  fs,
  path::{Path, PathBuf},
};
use ws_git::IgnoreRules;

/// A kind of generated folder: its name, what to call it, and the files of which one must sit next to it. A marker written as
/// `*.ext` is any entry with that extension (an Xcode project is a folder named `App.xcodeproj`).
struct Rule {
  name: &'static str,
  kind: &'static str,
  /// Empty when the name alone is enough.
  markers: &'static [&'static str],
}

/// The generated folders that are recognized.
const RULES: &[Rule] = &[
  Rule { name: "target", kind: "Rust build", markers: &["Cargo.toml"] },
  Rule { name: "node_modules", kind: "Node modules", markers: &["package.json"] },
  Rule { name: ".next", kind: "Build cache", markers: &["package.json"] },
  Rule { name: ".nuxt", kind: "Build cache", markers: &["package.json"] },
  Rule { name: ".svelte-kit", kind: "Build cache", markers: &["package.json"] },
  Rule { name: ".turbo", kind: "Build cache", markers: &["package.json"] },
  Rule { name: ".parcel-cache", kind: "Build cache", markers: &["package.json"] },
  Rule { name: ".gradle", kind: "Gradle cache", markers: &["build.gradle", "build.gradle.kts", "settings.gradle", "settings.gradle.kts"] },
  Rule { name: "Pods", kind: "CocoaPods", markers: &["Podfile"] },
  Rule { name: ".dart_tool", kind: "Dart cache", markers: &["pubspec.yaml"] },
  Rule { name: "build", kind: "Build output", markers: &["package.json", "build.gradle", "build.gradle.kts", "pubspec.yaml", "CMakeLists.txt"] },
  // Xcode builds into `build/derived…` (DerivedData); XcodeGen's `project.yml` or an Xcode project marks the iOS and macOS projects.
  Rule { name: "build", kind: "Xcode build", markers: &["project.yml", "*.xcodeproj", "*.xcworkspace", "Package.swift"] },
  Rule { name: "DerivedData", kind: "Xcode build", markers: &[] },
  Rule { name: "dist", kind: "Build output", markers: &["package.json"] },
  Rule { name: "coverage", kind: "Test coverage", markers: &["package.json"] },
  Rule { name: "__pycache__", kind: "Python cache", markers: &[] },
  Rule { name: ".wrangler", kind: "Wrangler cache", markers: &[] },
];

/// A generated folder inside a project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Artifact {
  pub path: PathBuf,
  /// What it is, for example "Rust build".
  pub kind: &'static str,
  /// The space it takes on disk.
  pub bytes: u64,
}

/// The space a project takes and the part of it that can be generated again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Usage {
  pub root: PathBuf,
  /// Everything in the project, generated folders included.
  pub total: u64,
  pub artifacts: Vec<Artifact>,
}

impl Usage {
  /// The space the generated folders take.
  pub fn reclaimable(&self) -> u64 {
    self.artifacts.iter().map(|artifact| artifact.bytes).sum()
  }
}

/// What a cleaning did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CleanReport {
  /// The space of the folders that were removed.
  pub freed: u64,
  /// The folders that were removed.
  pub removed: usize,
  /// The folders that were kept, each with the reason.
  pub failed: Vec<String>,
}

/// The visible folders directly inside `parent`, the projects of a projects folder, sorted by name.
pub fn project_folders(parent: &Path) -> Vec<PathBuf> {
  let mut folders: Vec<PathBuf> = fs::read_dir(parent)
    .into_iter()
    .flatten()
    .flatten()
    .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()) && !entry.file_name().to_string_lossy().starts_with('.'))
    .map(|entry| entry.path())
    .collect();
  folders.sort();
  folders
}

/// The space a file takes on disk; the blocks it occupies where the system tells, otherwise its length.
fn disk_bytes(metadata: &fs::Metadata) -> u64 {
  #[cfg(unix)]
  {
    std::os::unix::fs::MetadataExt::blocks(metadata) * 512
  }
  #[cfg(not(unix))]
  {
    metadata.len()
  }
}

/// The space of everything below `directory`. Links are counted as links, never followed.
fn folder_bytes(directory: &Path) -> u64 {
  let mut total = 0;
  for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
    let Ok(kind) = entry.file_type() else { continue };
    if kind.is_dir() {
      total += folder_bytes(&entry.path());
    } else if let Ok(metadata) = entry.metadata() {
      total += disk_bytes(&metadata);
    }
  }
  total
}

/// Whether `parent` holds the marker: a file of that name, or for `*.ext` any entry with that extension.
fn has_marker(parent: &Path, marker: &str) -> bool {
  match marker.strip_prefix("*.") {
    Some(extension) => fs::read_dir(parent)
      .into_iter()
      .flatten()
      .flatten()
      .any(|entry| Path::new(&entry.file_name()).extension().is_some_and(|found| found == extension)),
    None => parent.join(marker).is_file(),
  }
}

/// The rule a folder follows: its name is known and a marker file sits next to it.
fn rule_for(path: &Path) -> Option<&'static Rule> {
  let name = path.file_name()?.to_str()?;
  let parent = path.parent()?;
  RULES.iter().find(|rule| rule.name == name && (rule.markers.is_empty() || rule.markers.iter().any(|marker| has_marker(parent, marker))))
}

/// Walks `directory`, adding what it holds to the total and collecting the generated folders on the way.
fn walk(directory: &Path, rules: Option<&IgnoreRules>, usage: &mut Usage) {
  for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
    let Ok(kind) = entry.file_type() else { continue };
    let path = entry.path();
    if !kind.is_dir() {
      if let Ok(metadata) = entry.metadata() {
        usage.total += disk_bytes(&metadata);
      }
      continue;
    }
    // A generated folder is measured as a whole and not searched; the Git folder is only counted.
    let artifact = rule_for(&path).filter(|_| rules.is_some_and(|rules| rules.is_ignored(&path)));
    if let Some(rule) = artifact {
      let bytes = folder_bytes(&path);
      usage.total += bytes;
      usage.artifacts.push(Artifact { path, kind: rule.kind, bytes });
    } else if entry.file_name() == ".git" {
      usage.total += folder_bytes(&path);
    } else {
      walk(&path, rules, usage);
    }
  }
}

/// Measures a project. Outside a Git repository nothing is offered for cleaning, because nothing can say it is generated.
pub fn scan(root: &Path) -> Usage {
  let rules = IgnoreRules::open(root);
  let mut usage = Usage { root: root.to_owned(), ..Usage::default() };
  walk(root, rules.as_ref(), &mut usage);
  usage.artifacts.sort_by_key(|artifact| std::cmp::Reverse(artifact.bytes));
  usage
}

/// Removes the generated folders `paths` of the project `root`. Each one is checked again, so a path that is outside the project,
/// is a link, is not a known generated folder or is not ignored by Git stays where it is.
pub fn clean(root: &Path, paths: &[PathBuf]) -> CleanReport {
  let mut report = CleanReport::default();
  let rules = IgnoreRules::open(root);
  let Ok(canonical_root) = root.canonicalize() else {
    report.failed.push(format!("{}: the project folder is missing", root.display()));
    return report;
  };
  for path in paths {
    let label = path.strip_prefix(root).unwrap_or(path).display().to_string();
    let is_link = fs::symlink_metadata(path).map(|metadata| metadata.file_type().is_symlink()).unwrap_or(true);
    let inside = path.canonicalize().is_ok_and(|canonical| canonical.starts_with(&canonical_root) && canonical != canonical_root);
    if is_link || !inside || rule_for(path).is_none() || !rules.as_ref().is_some_and(|rules| rules.is_ignored(path)) {
      report.failed.push(format!("{label}: not a generated folder"));
      continue;
    }
    let bytes = folder_bytes(path);
    match fs::remove_dir_all(path) {
      Ok(()) => {
        report.freed += bytes;
        report.removed += 1;
      }
      Err(error) => report.failed.push(format!("{label}: {error}")),
    }
  }
  report
}
