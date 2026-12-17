//! Checks the lifecycle rules of background jobs: superseding, cancelling by owner, shutdown, failure and progress.

use ws_ui::job_board::{JobBoard, JobState};

#[test]
fn a_newer_job_of_the_same_owner_and_kind_supersedes_the_older_one() {
  let mut board = JobBoard::default();
  let (old, old_stop) = board.start("/project", "refresh");
  let (other_kind, _) = board.start("/project", "format");
  let (new, new_stop) = board.start("/project", "refresh");
  assert!(old_stop.is_stopped() && !new_stop.is_stopped());
  assert_eq!(board.get(old).unwrap().state, JobState::Superseded);
  assert_eq!(board.get(other_kind).unwrap().state, JobState::Running);
  // The old job's late answer is not shown; the new one's is.
  assert!(!board.finish(old, Ok(())));
  assert!(board.finish(new, Ok(())));
  assert_eq!(board.get(new).unwrap().state, JobState::Succeeded);
}

#[test]
fn closing_a_project_and_shutting_down_stop_what_is_running() {
  let mut board = JobBoard::default();
  let (a, a_stop) = board.start("/a", "refresh");
  let (b, b_stop) = board.start("/b", "refresh");
  let (c, _) = board.start("/b", "clone");
  assert_eq!(board.cancel_owner("/b"), 2);
  assert!(b_stop.is_stopped() && !a_stop.is_stopped());
  assert_eq!((board.get(b).unwrap().state.clone(), board.get(c).unwrap().state.clone()), (JobState::Cancelled, JobState::Cancelled));
  assert_eq!(board.shutdown(), 1);
  assert!(a_stop.is_stopped());
  assert_eq!(board.get(a).unwrap().state, JobState::Cancelled);
  assert_eq!(board.shutdown(), 0);
  // A cancelled job cannot come back by finishing.
  assert!(!board.finish(a, Ok(())));
}

#[test]
fn a_failed_process_keeps_its_reason_and_progress_only_moves_forward() {
  let mut board = JobBoard::default();
  let (id, _) = board.start("/p", "clone");
  board.progress(id, 0.4);
  board.progress(id, 0.2);
  board.progress(id, 7.0);
  assert_eq!(board.get(id).unwrap().progress, Some(1.0));
  assert!(board.finish(id, Err("git exited with status 128".into())));
  let job = board.get(id).unwrap();
  assert_eq!(job.state, JobState::Failed("git exited with status 128".into()));
  assert_eq!(job.progress, None);
  // Ended jobs ignore later progress and can be pruned; running ones stay.
  board.progress(id, 0.5);
  assert_eq!(board.get(id).unwrap().progress, None);
  board.start("/p", "refresh");
  assert_eq!(board.prune(), 1);
  assert_eq!(board.running().count(), 1);
}

#[test]
fn a_stop_reaches_the_token_that_running_programs_stop_on() {
  let mut board = JobBoard::default();
  let (id, stop) = board.start("/p", "remote-sync");
  // The program and the job share one request: stopping the job stops the program, and the other way round.
  let token = stop.token().clone();
  assert!(!token.is_cancelled());
  board.cancel(id);
  assert!(token.is_cancelled() && stop.is_stopped());
  let (_, superseding) = board.start("/p", "remote-sync");
  assert!(!superseding.token().is_cancelled());
}

#[test]
fn a_program_that_was_stopped_ends_its_job_as_cancelled_not_failed() {
  let mut board = JobBoard::default();
  let (id, _) = board.start("/p", "remote-sync");
  assert!(board.finish(id, Err(ws_process::CANCELLED.into())));
  assert_eq!(board.get(id).unwrap().state, JobState::Cancelled);
  // The same words with a note after them (a pull that left something behind) are a stop too.
  let (other, _) = board.start("/p", "pull");
  assert!(board.finish(other, Err(format!("{} Local changes were kept.", ws_process::CANCELLED))));
  assert_eq!(board.get(other).unwrap().state, JobState::Cancelled);
}

#[test]
fn closing_one_project_leaves_the_jobs_of_the_others_running() {
  let mut board = JobBoard::default();
  let (_, kept) = board.start("/a", "remote-sync");
  let (_, stopped) = board.start("/b", "remote-sync");
  assert_eq!(board.cancel_owner("/b"), 1);
  assert!(stopped.is_stopped() && !kept.is_stopped());
  assert_eq!(board.running().count(), 1);
}
