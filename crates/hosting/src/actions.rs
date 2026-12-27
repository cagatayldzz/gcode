//! GitHub Actions: workflow runs and their jobs, job logs, and rerunning or cancelling a run. Other services have no such API here.

use crate::{
  api::{listing_page, ListingPage, PageCursor, PAGE_SIZE},
  traffic, transport, Connection, ErrorKind, HostingError, RepoRef,
};
use serde_json::Value;
use std::{collections::VecDeque, io::Read as _, time::Duration};

/// The most of a job log that is shown at once, in bytes. A log can be hundreds of megabytes; the end is what explains a failure.
pub const LOG_LIMIT: usize = 512 * 1024;

/// The most of a log that is read past to find a page of it, in bytes.
const LOG_SCAN_LIMIT: u64 = 64 * 1024 * 1024;

/// A part of a job log, with credentials hidden.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LogPage {
  pub text: String,
  /// The byte of the log the part starts at; 0 when nothing is before it.
  pub start: u64,
  /// The byte it ends before.
  pub end: u64,
}

/// One workflow run.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkflowRun {
  pub id: u64,
  /// The workflow's name.
  pub name: String,
  /// The commit title, or what started the run.
  pub title: String,
  /// `queued`, `in_progress` or `completed`.
  pub status: String,
  /// How a completed run ended (`success`, `failure`, `cancelled`…).
  pub conclusion: Option<String>,
  pub branch: String,
  pub event: String,
  pub url: String,
  /// Which try of the run this is, counted from 1.
  pub attempt: u64,
}

/// A step of a job.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkflowStep {
  pub name: String,
  pub status: String,
  pub conclusion: Option<String>,
}

/// One job of a run.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkflowJob {
  pub id: u64,
  pub name: String,
  pub status: String,
  pub conclusion: Option<String>,
  pub steps: Vec<WorkflowStep>,
}

/// The end of a job log, with credentials hidden.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct JobLog {
  pub text: String,
  /// The log was longer than [`LOG_LIMIT`]; `text` is its end.
  pub truncated: bool,
}

// Only GitHub has this API here; asking another service says so instead of sending a request that cannot work.
fn require_github(connection: &Connection) -> Result<(), HostingError> {
  connection.account.provider.require(crate::Capability::WorkflowRuns)
}

// The text of an optional JSON string.
fn text(value: &Value) -> String {
  value.as_str().unwrap_or_default().to_owned()
}

// A conclusion is null until the run or job ends.
fn conclusion(value: &Value) -> Option<String> {
  value.as_str().map(str::to_owned)
}

/// Read a page of workflow runs, newest first.
pub fn workflow_run_page(
  connection: &Connection,
  repository: &RepoRef,
  cursor: Option<&PageCursor>,
) -> Result<ListingPage<WorkflowRun>, HostingError> {
  require_github(connection)?;
  let first = format!("{}/repos/{}/{}/actions/runs?per_page={PAGE_SIZE}", connection.api(), repository.namespace, repository.name);
  listing_page(connection, first, cursor, false, Some("workflow_runs"), parse_run)
}

// One run as the service describes it.
fn parse_run(item: &Value) -> Option<WorkflowRun> {
  Some(WorkflowRun {
    id: item["id"].as_u64()?,
    name: text(&item["name"]),
    title: text(&item["display_title"]),
    status: text(&item["status"]),
    conclusion: conclusion(&item["conclusion"]),
    branch: text(&item["head_branch"]),
    event: text(&item["event"]),
    url: text(&item["html_url"]),
    attempt: item["run_attempt"].as_u64().unwrap_or(1),
  })
}

/// One run as it is now.
pub fn workflow_run(connection: &Connection, repository: &RepoRef, run: u64) -> Result<WorkflowRun, HostingError> {
  require_github(connection)?;
  let url = format!("{}/repos/{}/{}/actions/runs/{run}", connection.api(), repository.namespace, repository.name);
  parse_run(&connection.get(&url)?).ok_or_else(|| "The hosting service did not describe the run.".into())
}

/// The jobs of a run, with their steps.
pub fn workflow_jobs(connection: &Connection, repository: &RepoRef, run: u64) -> Result<Vec<WorkflowJob>, HostingError> {
  require_github(connection)?;
  let first = format!("{}/repos/{}/{}/actions/runs/{run}/jobs?per_page={PAGE_SIZE}", connection.api(), repository.namespace, repository.name);
  let mut jobs = Vec::new();
  let mut cursor = None;
  loop {
    let page = listing_page(connection, first.clone(), cursor.as_ref(), false, Some("jobs"), |job| {
      Some(WorkflowJob {
        id: job["id"].as_u64()?,
        name: text(&job["name"]),
        status: text(&job["status"]),
        conclusion: conclusion(&job["conclusion"]),
        steps: job["steps"]
          .as_array()
          .into_iter()
          .flatten()
          .map(|step| WorkflowStep { name: text(&step["name"]), status: text(&step["status"]), conclusion: conclusion(&step["conclusion"]) })
          .collect(),
      })
    })?;
    jobs.extend(page.items);
    let Some(next) = page.next else { return Ok(jobs) };
    cursor = Some(next);
  }
}

/// Reads the end of a job's log, up to [`LOG_LIMIT`].
pub fn job_log(connection: &Connection, repository: &RepoRef, job: u64) -> Result<JobLog, HostingError> {
  let page = job_log_page(connection, repository, job, None, LOG_LIMIT)?;
  Ok(JobLog { truncated: page.start > 0, text: page.text })
}

/// Reads the part of a job's log that ends at the byte `before` (the end of the log without one), at most `size` bytes of whole
/// lines. GitHub answers with a redirect to a signed address on another host: that address is followed once and without the token,
/// which it does not need and must not receive.
pub fn job_log_page(connection: &Connection, repository: &RepoRef, job: u64, before: Option<u64>, size: usize) -> Result<LogPage, HostingError> {
  require_github(connection)?;
  let service = connection.account.provider.label();
  let url = format!("{}/repos/{}/{}/actions/jobs/{job}/logs", connection.api(), repository.namespace, repository.name);
  if let Some(wait) = traffic::blocked(traffic::host_of(&url)) {
    return Err(HostingError::new(ErrorKind::RateLimited(wait), traffic::rate_limited(service, wait)));
  }
  let network = |error: String| HostingError::new(ErrorKind::Network, format!("Could not reach {service}: {error}"));
  let agent = transport::agent(Duration::from_secs(30));
  let mut response = transport::send_once(&agent, &url, &connection.headers()).map_err(network)?;
  let mut status = response.status().as_u16();
  // The signed address carries its own authorization, so it is fetched with nothing but a user agent.
  if matches!(status, 301 | 302 | 303 | 307 | 308) {
    let location = response.headers().get("location").and_then(|value| value.to_str().ok()).ok_or("The log address was missing.")?.to_owned();
    transport::check_endpoint(&location)?;
    response = transport::send_once(&agent, &location, &[("User-Agent", ws_product::NAME.to_string())]).map_err(network)?;
    status = response.status().as_u16();
  }
  if !(200..300).contains(&status) {
    let (kind, message) = match status {
      401 => (ErrorKind::Auth, format!("{service} rejected the token.")),
      403 => (ErrorKind::Permission, format!("{service} refused the log: the token needs the Actions permission (read).")),
      404 | 410 => (ErrorKind::NotFound, "The log is not there (it may have expired).".to_owned()),
      _ => (ErrorKind::Other, format!("{service} answered with HTTP {status}.")),
    };
    return Err(HostingError::new(kind, message));
  }
  // The whole log is read past, keeping only the wanted window, since the end is what explains a failure.
  let mut reader = response.body_mut().as_reader().take(LOG_SCAN_LIMIT);
  let end = before.unwrap_or(u64::MAX);
  let (mut kept, mut read, mut buffer) = (VecDeque::<u8>::new(), 0u64, [0u8; 16 * 1024]);
  while read < end {
    let count = reader.read(&mut buffer).map_err(|error| network(error.to_string()))?;
    if count == 0 {
      break;
    }
    let wanted = usize::try_from(end - read).unwrap_or(count).min(count);
    kept.extend(&buffer[..wanted]);
    read += wanted as u64;
    // One byte more than asked for stays, to know whether the window starts on a line.
    let extra = kept.len().saturating_sub(size + 1);
    kept.drain(..extra);
  }
  if before.is_none() && read == LOG_SCAN_LIMIT {
    return Err(HostingError::new(ErrorKind::Other, format!("The log is too long to be read here; open it on {service}.")));
  }
  let mut bytes: Vec<u8> = kept.into();
  if bytes.len() > size {
    // Starts after the first line break, unless one line fills the whole window.
    let cut = bytes.iter().position(|byte| *byte == b'\n').map(|at| at + 1).filter(|at| *at < bytes.len()).unwrap_or(1);
    bytes.drain(..cut);
  }
  let start = read - bytes.len() as u64;
  Ok(LogPage { text: ws_activity::redact_text(&String::from_utf8_lossy(&bytes)), start, end: read })
}

// A change of a run: the answer is empty, only the status says whether it was accepted.
fn change_run(connection: &Connection, repository: &RepoRef, run: u64, action: &str) -> Result<(), HostingError> {
  require_github(connection)?;
  let url = format!("{}/repos/{}/{}/actions/runs/{run}/{action}", connection.api(), repository.namespace, repository.name);
  connection.request("POST", &url, Some(serde_json::json!({}))).map(|_| ())
}

/// Starts a finished run again. The caller confirms with the user first.
pub fn rerun_workflow_run(connection: &Connection, repository: &RepoRef, run: u64) -> Result<(), HostingError> {
  change_run(connection, repository, run, "rerun")
}

/// Starts one finished job again, with the jobs that depend on it. The caller confirms with the user first.
pub fn rerun_workflow_job(connection: &Connection, repository: &RepoRef, job: u64) -> Result<(), HostingError> {
  require_github(connection)?;
  let url = format!("{}/repos/{}/{}/actions/jobs/{job}/rerun", connection.api(), repository.namespace, repository.name);
  connection.request("POST", &url, Some(serde_json::json!({}))).map(|_| ())
}

/// Asks a run that is queued or running to stop. The caller confirms with the user first.
pub fn cancel_workflow_run(connection: &Connection, repository: &RepoRef, run: u64) -> Result<(), HostingError> {
  change_run(connection, repository, run, "cancel")
}
