//! The arithmetic and the scratch profiles of the startup benchmark; launching the app is not tested here.

use ws_app::startup_bench::{measures, median_and_p95, regressions, report, rows, Scenario, HISTORY_CONVERSATIONS};
use ws_ui::startup::{Trace, BACKGROUND, INPUT_ACCEPTED};

/// The marks of a whole launch, one millisecond apart, starting one millisecond after the process was asked for.
fn whole_launch() -> String {
  let marks =
    ["main", "app_run", "app_ready", "workspace_begin", "workspace_end", "window_open", "first_frame", "input_accepted", "background_ready"];
  marks.iter().enumerate().map(|(at, name)| format!("{name},{}\n", 1_000 + (at + 1) * 1_000)).collect()
}

#[test]
fn a_trace_becomes_times_since_the_start_and_phase_lengths() {
  let measured = measures(&whole_launch(), 1_000).unwrap();
  assert_eq!(measured["at/first_frame"], 7.);
  assert_eq!(measured["phase/launch"], 1.);
  assert_eq!(measured["phase/construct"], 1.);
}

#[test]
fn a_launch_that_stopped_early_is_an_error_not_a_fast_sample() {
  let cut = whole_launch().replace("background_ready", "other");
  assert!(measures(&cut, 1_000).unwrap_err().contains("background"));
  assert!(measures("main,2000\n", 1_000).unwrap_err().contains("prepare"));
}

#[test]
fn the_median_and_the_95th_percentile_are_those_of_the_benchmark_suite() {
  let samples: Vec<f64> = (1..=20).rev().map(f64::from).collect();
  assert_eq!(median_and_p95(&samples), (10.5, 19.));
  assert_eq!(median_and_p95(&[3.]), (3., 3.));
}

#[test]
fn a_later_report_is_compared_by_p95_beyond_the_noise() {
  let sample = |frame: f64, input: f64| [("at/first_frame".to_string(), frame), ("phase/input".to_string(), input)].into();
  let baseline = report(&["file cache: warm".to_string()], &rows("empty", "warm", &[sample(400., 2.)]));
  // A short phase that doubled stays within the noise; a long one beyond the tolerance does not.
  assert!(regressions(&baseline, &rows("empty", "warm", &[sample(450., 4.)]), 25.).is_empty());
  let found = regressions(&baseline, &rows("empty", "warm", &[sample(600., 2.)]), 25.);
  assert_eq!(found, ["empty,warm,at/first_frame: p95 600.0, was 400.0"]);
  // A scenario that was not run is left out; a metric that vanished from one that was run is reported.
  assert!(regressions(&baseline, &rows("project", "warm", &[sample(900., 900.)]), 25.).is_empty());
  let missing = [("at/first_frame".to_string(), 400.)].into();
  assert_eq!(regressions(&baseline, &rows("empty", "warm", &[missing]), 25.), ["empty,warm,phase/input was not measured"]);
}

#[test]
fn a_trace_keeps_the_first_mark_and_is_complete_once_everything_was_reached() {
  let folder = tempfile::tempdir().unwrap();
  let path = folder.path().join("trace.csv");
  let mut trace = Trace::open(&path).unwrap();
  trace.mark(INPUT_ACCEPTED, 1);
  for part in BACKGROUND {
    assert!(!trace.complete());
    trace.mark(part, 2);
    trace.mark(part, 3);
  }
  assert!(trace.complete());
  let written = std::fs::read_to_string(path).unwrap();
  assert_eq!(written.lines().count(), BACKGROUND.len() + 2);
  assert!(written.ends_with("background_ready,2\n"));
}

#[test]
fn the_history_profile_restores_its_project_draft_and_conversations() {
  let root = tempfile::tempdir().unwrap();
  let data = Scenario::History.seed(root.path()).unwrap();
  let projects = ws_storage::ProjectList::load(&data.join("projects.json"));
  assert_eq!(projects.active, Some(root.path().join("project")));
  assert_eq!(ws_conversation::load_drafts(&data.join("drafts")).len(), 1);
  let (saved, unreadable) = ws_conversation::load_reporting(&data.join("conversations"));
  assert_eq!((saved.len(), unreadable.len()), (HISTORY_CONVERSATIONS, 0));
}
