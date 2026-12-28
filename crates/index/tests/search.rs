//! Checks project text search and conflict-safe replacements using local files.

use std::{
  fs,
  path::PathBuf,
  sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};
use ws_index::search as project_search;

struct Fixture(PathBuf);

/// Numbers the fixtures of this process. A clock is not enough: the tests run in parallel, and a coarse clock (macOS) gives two
/// of them the same name, so that one deletes the folder of the other when it ends.
static FIXTURES: AtomicUsize = AtomicUsize::new(0);

impl Fixture {
  fn new() -> Self {
    let path = std::env::temp_dir().join(format!("ws-search-{}-{}", std::process::id(), FIXTURES.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir_all(&path).unwrap();
    Self(path)
  }
}

impl Drop for Fixture {
  fn drop(&mut self) {
    let _ = fs::remove_dir_all(&self.0);
  }
}

#[test]
fn finds_text_with_locations_and_respects_ignore_rules() {
  let fixture = Fixture::new();
  fs::write(fixture.0.join(".gitignore"), "ignored.txt\n").unwrap();
  fs::write(fixture.0.join("source.rs"), "first\n😀 Café NEEDLE here\n").unwrap();
  fs::write(fixture.0.join("ignored.txt"), "needle").unwrap();
  fs::write(fixture.0.join("binary"), b"needle\0binary").unwrap();
  let options = project_search::Options { query: "needle".into(), ..Default::default() };
  let results = project_search::search(&fixture.0, &options, &AtomicBool::new(false), None).unwrap().matches;
  assert_eq!(results.len(), 1);
  assert_eq!(results[0].path.file_name().unwrap(), "source.rs");
  assert_eq!((results[0].line, results[0].column, results[0].end_column), (1, 8, 14));
  assert_eq!(results[0].preview, "😀 Café NEEDLE here");
  assert_eq!(&results[0].preview[results[0].highlight.clone()], "NEEDLE");
}

#[test]
fn search_applies_case_word_and_glob_filters_and_counts_each_match() {
  let fixture = Fixture::new();
  fs::create_dir(fixture.0.join("src")).unwrap();
  fs::write(fixture.0.join("src/main.rs"), "export EXPORT exports export\n").unwrap();
  fs::write(fixture.0.join("src/generated.rs"), "export\n").unwrap();
  fs::write(fixture.0.join("readme.txt"), "export\n").unwrap();
  let options = project_search::Options {
    query: "export".into(),
    case_sensitive: true,
    whole_word: true,
    include: "src/**".into(),
    exclude: "*.generated.rs, generated.rs".into(),
    ..Default::default()
  };
  let result = project_search::search(&fixture.0, &options, &AtomicBool::new(false), None).unwrap();
  assert_eq!((result.occurrences, result.files), (2, 1));
  assert_eq!(result.matches.iter().map(|found| found.column).collect::<Vec<_>>(), [0, 22]);
}

#[test]
fn replacement_expands_regex_captures_preserves_line_endings_and_refuses_stale_edits() {
  let fixture = Fixture::new();
  let file = fixture.0.join("code.txt");
  fs::write(&file, "name: Ada\r\nname: Grace\r\n").unwrap();
  let options = project_search::Options { query: "name: (\\w+)".into(), regex: true, ..Default::default() };
  let plan = project_search::replacement_plan(&fixture.0, &options, "$1", false, None).unwrap();
  assert_eq!(plan.len(), 1);
  assert_eq!(plan[0].path, file);
  assert_eq!(plan[0].updated, "Ada\r\nGrace\r\n");
  project_search::apply_replacement(&fixture.0, &plan[0]).unwrap();
  assert_eq!(fs::read_to_string(&file).unwrap(), "Ada\r\nGrace\r\n");
  fs::write(&file, "External change\n").unwrap();
  assert!(project_search::apply_replacement(&fixture.0, &plan[0]).is_err());
  assert_eq!(fs::read_to_string(&file).unwrap(), "External change\n");
}

#[test]
fn a_search_covers_every_folder_of_a_window_and_leaves_out_a_missing_added_one() {
  let (app, lib) = (Fixture::new(), Fixture::new());
  fs::write(app.0.join("app.rs"), "shared\n").unwrap();
  fs::write(lib.0.join("lib.rs"), "shared shared\n").unwrap();
  let options = project_search::Options { query: "shared".into(), ..Default::default() };
  let roots = [app.0.clone(), lib.0.clone(), lib.0.join("gone")];
  let found = project_search::search_roots(&roots, &options, &AtomicBool::new(false), None).unwrap();
  assert_eq!((found.occurrences, found.files), (3, 2));
  assert!(found.matches[0].path.starts_with(&app.0));
  assert!(project_search::search_roots(&roots[2..], &options, &AtomicBool::new(false), None).is_err());
}

/// A cancelled search reads no further file of a large tree.
#[test]
fn cancels_between_files() {
  let fixture = Fixture::new();
  for number in 0..2_000 {
    fs::write(fixture.0.join(format!("{number}.txt")), "needle").unwrap();
  }
  let options = project_search::Options { query: "needle".into(), ..Default::default() };
  let cancelled = AtomicBool::new(false);
  let found = AtomicUsize::new(0);
  project_search::search_each(&fixture.0, &options, &cancelled, |_, _| {
    found.fetch_add(1, Ordering::Relaxed);
    cancelled.store(true, Ordering::Relaxed);
  })
  .unwrap();
  // Each worker may have had one file in hand when the flag was set.
  assert!(found.load(Ordering::Relaxed) <= std::thread::available_parallelism().map_or(1, usize::from));
}
