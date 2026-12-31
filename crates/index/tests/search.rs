//! Checks project text search and conflict-safe replacements using local files.

use std::{
  fs,
  path::{Path, PathBuf},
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
  project_search::search_each(&fixture.0, &options, project_search::MAX_RESULTS, &cancelled, |_, _| {
    found.fetch_add(1, Ordering::Relaxed);
    cancelled.store(true, Ordering::Relaxed);
  })
  .unwrap();
  // Each worker may have had one file in hand when the flag was set.
  assert!(found.load(Ordering::Relaxed) <= std::thread::available_parallelism().map_or(1, usize::from));
}

/// The number of search workers, each of which may hold one unmerged batch or one file.
fn workers() -> usize {
  std::thread::available_parallelism().map_or(1, usize::from)
}

/// Writes `files` files with the same text, named so that their path order is their number.
fn numbered(root: &Path, files: usize, text: &str) {
  for number in 0..files {
    fs::write(root.join(format!("{number:03}.txt")), text).unwrap();
  }
}

/// Previews held and built stay bounded however many dense files match, while every occurrence is still counted.
#[test]
fn dense_search_keeps_a_bounded_number_of_previews() {
  let fixture = Fixture::new();
  numbered(&fixture.0, 100, &"needle\n".repeat(10_000));
  let options = project_search::Options { query: "needle".into(), ..Default::default() };
  let meter = project_search::Meter::default();
  let found = project_search::search_measured(&fixture.0, &options, &AtomicBool::new(false), None, &meter).unwrap();
  assert_eq!((found.occurrences, found.files), (1_000_000, 100));
  assert_eq!(found.matches.len(), project_search::MAX_RESULTS);
  assert!(found.matches.iter().enumerate().all(|(line, found)| found.line == line && found.path.ends_with("000.txt")));
  assert!(meter.previews_peak.load(Ordering::Relaxed) <= project_search::MAX_RESULTS + project_search::PREVIEW_BATCH);
  // Each worker builds at most one file's worth before it learns that the results are full.
  assert!(meter.previews_built.load(Ordering::Relaxed) <= (workers() + 1) * project_search::MAX_RESULTS);
}

/// Workers finish in any order; the kept matches are still the first ones by path and position.
#[test]
fn capped_results_are_the_first_in_path_order() {
  let fixture = Fixture::new();
  numbered(&fixture.0, 80, &"needle\n".repeat(300));
  let options = project_search::Options { query: "needle".into(), ..Default::default() };
  let found = project_search::search(&fixture.0, &options, &AtomicBool::new(false), None).unwrap();
  assert_eq!((found.occurrences, found.files), (24_000, 80));
  let kept: Vec<_> = found.matches.iter().map(|found| (found.path.clone(), found.line)).collect();
  let expected: Vec<_> = (0..80)
    .flat_map(|file| (0..300).map(move |line| (file, line)))
    .take(project_search::MAX_RESULTS)
    .map(|(file, line)| (fixture.0.join(format!("{file:03}.txt")), line))
    .collect();
  assert_eq!(kept, expected);
}

/// A folder after the results are full adds its counts and no preview.
#[test]
fn later_folders_are_counted_after_the_cap() {
  let (first, second) = (Fixture::new(), Fixture::new());
  numbered(&first.0, 2, &"needle\n".repeat(6_000));
  numbered(&second.0, 2, "needle\n");
  let options = project_search::Options { query: "needle".into(), ..Default::default() };
  let found = project_search::search_roots(&[first.0.clone(), second.0.clone()], &options, &AtomicBool::new(false), None).unwrap();
  assert_eq!((found.occurrences, found.files, found.matches.len()), (12_002, 4, project_search::MAX_RESULTS));
  assert!(found.matches.iter().all(|found| found.path.starts_with(&first.0)));
}

/// The streaming search bounds the previews of each file and still reports all of its matches.
#[test]
fn a_streamed_file_holds_at_most_the_asked_previews() {
  let fixture = Fixture::new();
  numbered(&fixture.0, 3, &"needle\n".repeat(500));
  let options = project_search::Options { query: "needle".into(), ..Default::default() };
  let (held, counted) = (AtomicUsize::new(0), AtomicUsize::new(0));
  project_search::search_each(&fixture.0, &options, 20, &AtomicBool::new(false), |matches, occurrences| {
    held.fetch_add(matches.len(), Ordering::Relaxed);
    counted.fetch_add(occurrences, Ordering::Relaxed);
  })
  .unwrap();
  assert_eq!((held.into_inner(), counted.into_inner()), (60, 1_500));
}

/// A search asked to stop while it scans dense files does not finish them.
#[test]
fn cancels_inside_a_dense_scan() {
  let fixture = Fixture::new();
  numbered(&fixture.0, 20, &format!("{}\n", "a".repeat(100)).repeat(10_000));
  let options = project_search::Options { query: "a".into(), ..Default::default() };
  let (cancelled, meter) = (AtomicBool::new(false), project_search::Meter::default());
  let found = std::thread::scope(|scope| {
    let search = scope.spawn(|| project_search::search_measured(&fixture.0, &options, &cancelled, None, &meter).unwrap());
    while meter.files_read.load(Ordering::Relaxed) == 0 && !search.is_finished() {
      std::thread::yield_now();
    }
    cancelled.store(true, Ordering::Relaxed);
    search.join().unwrap()
  });
  assert!(found.occurrences < 20 * 1_000_000);
  assert!(meter.files_read.load(Ordering::Relaxed) <= workers());
}

/// Two folders that fit the limit one by one are refused together, before anything is written or a later folder is read.
#[test]
fn folders_share_one_replacement_budget() {
  let fixtures = [Fixture::new(), Fixture::new(), Fixture::new()];
  // Ten files of 2 MiB are 40 MiB of old and new text.
  let text = format!("needle\n{}", "x".repeat(2 * 1024 * 1024 - 8));
  for fixture in &fixtures {
    numbered(&fixture.0, 10, &text);
  }
  let roots: Vec<PathBuf> = fixtures.iter().map(|fixture| fixture.0.clone()).collect();
  let options = project_search::Options { query: "needle".into(), ..Default::default() };
  for root in &roots[..2] {
    assert_eq!(project_search::replacement_plan(root, &options, "thread", false, None).unwrap().len(), 10);
  }
  let meter = project_search::Meter::default();
  let plan = project_search::replacement_plan_measured(&roots, &options, "thread", false, None, &AtomicBool::new(false), &meter);
  assert_eq!(plan.err(), Some(project_search::SearchError::TooLarge));
  assert!(meter.bytes_peak.load(Ordering::Relaxed) <= 64 * 1024 * 1024);
  assert!(meter.files_read.load(Ordering::Relaxed) <= 20);
  assert_eq!(fs::read_to_string(roots[0].join("000.txt")).unwrap(), text);
}

/// Each edit of a plan over several folders names its folder, and every match of a line is replaced.
#[test]
fn a_plan_over_folders_keeps_the_folder_of_each_edit() {
  let (first, second) = (Fixture::new(), Fixture::new());
  fs::write(first.0.join("a.txt"), "needle and needle\r\nkeep\n").unwrap();
  fs::write(second.0.join("b.txt"), "keep\nneedle").unwrap();
  let options = project_search::Options { query: "needle".into(), ..Default::default() };
  let roots = [first.0.clone(), second.0.clone()];
  let plan = project_search::replacement_plan_roots(&roots, &options, "pin", false, None, &AtomicBool::new(false)).unwrap();
  let edits: Vec<_> = plan.iter().map(|(root, edit)| (root, edit.updated.as_str())).collect();
  assert_eq!(edits, [(&first.0, "pin and pin\r\nkeep\n"), (&second.0, "keep\npin")]);
}

/// A cancelled plan is no plan, and reads nothing; matches that would not change take nothing from the budget.
#[test]
fn a_cancelled_or_unchanged_replacement_holds_nothing() {
  let fixture = Fixture::new();
  numbered(&fixture.0, 5, "needle\n");
  let roots = [fixture.0.clone()];
  let options = project_search::Options { query: "needle".into(), ..Default::default() };
  let meter = project_search::Meter::default();
  let plan = project_search::replacement_plan_measured(&roots, &options, "thread", false, None, &AtomicBool::new(true), &meter);
  assert_eq!(plan.err(), Some(project_search::SearchError::Cancelled));
  assert_eq!(meter.files_read.load(Ordering::Relaxed), 0);
  let meter = project_search::Meter::default();
  let plan = project_search::replacement_plan_measured(&roots, &options, "needle", false, None, &AtomicBool::new(false), &meter).unwrap();
  assert!(plan.is_empty());
  assert_eq!(meter.bytes_peak.load(Ordering::Relaxed), 0);
}
