//! A register of background jobs: who owns each one, how far it is, how it ended, and the rules for replacing and stopping them.
//! It holds no tasks itself; the owner keeps the task and the board keeps the facts, so every kind of job is described the same way.

use std::{collections::HashMap, sync::atomic::AtomicBool};
use ws_process::CancelToken;

/// What identifies a job on the board.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct JobId(u64);

/// What a running job checks to find out it should stop. It is the token every process of the app stops on, so a job that runs a
/// program hands it to the program and one request ends both. Cloning gives another handle to the same request.
#[derive(Clone, Debug, Default)]
pub struct StopFlag(CancelToken);

impl StopFlag {
  /// Whether the job was asked to stop.
  pub fn is_stopped(&self) -> bool {
    self.0.is_cancelled()
  }

  /// The request as the plain atomic that older cancellable code (a search) takes.
  pub fn as_atomic(&self) -> &AtomicBool {
    self.0.as_atomic()
  }

  /// The request as the token that running programs stop on.
  pub fn token(&self) -> &CancelToken {
    &self.0
  }

  /// Asks the job to stop.
  fn stop(&self) {
    self.0.cancel();
  }
}

/// Where a job is in its life.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum JobState {
  Running,
  /// Ended with a result worth showing.
  Succeeded,
  /// Ended with this reason.
  Failed(String),
  /// Stopped because the user or the shutdown asked.
  Cancelled,
  /// Stopped because a newer job of the same owner and kind took its place; its result must not be shown.
  Superseded,
}

/// One job as the board knows it.
#[derive(Clone, Debug)]
pub struct Job {
  /// The part of the app that started it (a project path, a panel id…).
  pub owner: String,
  /// What it does (`refresh`, `clone`, `format`…). Two running jobs of one owner and kind cannot exist.
  pub kind: &'static str,
  /// A fraction from 0 to 1 when the job can tell.
  pub progress: Option<f32>,
  pub state: JobState,
  stop: StopFlag,
}

/// The register.
#[derive(Debug, Default)]
pub struct JobBoard {
  next: u64,
  jobs: HashMap<JobId, Job>,
}

impl JobBoard {
  /// Registers a job. A running job with the same owner and kind is superseded first, and its stop flag is raised, so a slow answer
  /// to an old request cannot overwrite the new one.
  pub fn start(&mut self, owner: &str, kind: &'static str) -> (JobId, StopFlag) {
    for old in self.jobs.values_mut().filter(|job| job.owner == owner && job.kind == kind && job.state == JobState::Running) {
      old.stop.stop();
      old.state = JobState::Superseded;
    }
    self.next += 1;
    let id = JobId(self.next);
    let stop = StopFlag::default();
    self.jobs.insert(id, Job { owner: owner.to_owned(), kind, progress: None, state: JobState::Running, stop: stop.clone() });
    (id, stop)
  }

  /// Records how far a running job is. Progress never goes backwards, and a job that already ended is left alone.
  pub fn progress(&mut self, id: JobId, fraction: f32) {
    if let Some(job) = self.jobs.get_mut(&id).filter(|job| job.state == JobState::Running) {
      let fraction = fraction.clamp(0.0, 1.0);
      job.progress = Some(job.progress.map_or(fraction, |before| before.max(fraction)));
    }
  }

  /// Records how a job ended. Returns whether the result should be shown: a job that was superseded or cancelled meanwhile has no say.
  pub fn finish(&mut self, id: JobId, result: Result<(), String>) -> bool {
    let Some(job) = self.jobs.get_mut(&id).filter(|job| job.state == JobState::Running) else { return false };
    job.state = match result {
      Ok(()) => JobState::Succeeded,
      // A program that was stopped by request says so; that is a stop, not a failure.
      Err(reason) if reason.starts_with(ws_process::CANCELLED) => JobState::Cancelled,
      Err(reason) => JobState::Failed(reason),
    };
    job.progress = matches!(job.state, JobState::Succeeded).then_some(1.0);
    true
  }

  /// Stops one running job.
  pub fn cancel(&mut self, id: JobId) {
    if let Some(job) = self.jobs.get_mut(&id).filter(|job| job.state == JobState::Running) {
      job.stop.stop();
      job.state = JobState::Cancelled;
    }
  }

  /// Stops every running job of an owner, such as a project that was closed. Returns how many were running.
  pub fn cancel_owner(&mut self, owner: &str) -> usize {
    let running: Vec<JobId> = self.jobs.iter().filter(|(_, job)| job.owner == owner && job.state == JobState::Running).map(|(id, _)| *id).collect();
    for id in &running {
      self.cancel(*id);
    }
    running.len()
  }

  /// Stops everything, at shutdown. Returns how many jobs were running.
  pub fn shutdown(&mut self) -> usize {
    let running: Vec<JobId> = self.jobs.iter().filter(|(_, job)| job.state == JobState::Running).map(|(id, _)| *id).collect();
    for id in &running {
      self.cancel(*id);
    }
    running.len()
  }

  /// A job's record.
  pub fn get(&self, id: JobId) -> Option<&Job> {
    self.jobs.get(&id)
  }

  /// The jobs still running, in no particular order.
  pub fn running(&self) -> impl Iterator<Item = (&JobId, &Job)> {
    self.jobs.iter().filter(|(_, job)| job.state == JobState::Running)
  }

  /// Forgets the jobs that ended, keeping the board small. Returns how many were dropped.
  pub fn prune(&mut self) -> usize {
    let before = self.jobs.len();
    self.jobs.retain(|_, job| job.state == JobState::Running);
    before - self.jobs.len()
  }
}
