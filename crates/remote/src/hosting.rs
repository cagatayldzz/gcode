//! What a phone is shown of the hosting service of a project, and what it may do there: list and open pull requests, review one, and
//! follow and rerun workflow runs. The token stays on the computer. Every read asks the service again, and what a phone changes
//! names what it saw (the pull request's commit, the run's attempt), so that nothing is done to something that moved meanwhile.
//! A merge names the commit too, and the application allows it only when the user switched that on.

use crate::{Method, Verdict};
use serde_json::{json, Value};
use std::path::Path;
use ws_hosting::{
  create_pull_request, default_branch, job_log_page, merge_pull_request, pull_request_diff, pull_request_head, pull_requests, rerun_workflow_job,
  rerun_workflow_run, review_status, submit_review, workflow_jobs, workflow_run, workflow_run_page, Capability, Connection, HostingError,
  LineComment, NewPullRequest, Outcome, RepoRef, WorkflowRun,
};

/// The most pull requests listed.
const PULL_LIMIT: usize = 300;

/// The most patch text of a pull request that is sent, in bytes. Files past it are named without their changes.
const DIFF_LIMIT: usize = 400_000;

/// The most inline comments sent.
const COMMENT_LIMIT: usize = 500;

/// The most pages of workflow runs read for one list.
const RUN_PAGES: u32 = 10;

/// The bytes of a job log sent at once.
const LOG_PAGE: usize = 60_000;

/// The words of a failed request, with what the user can do about it.
fn words(error: HostingError) -> String {
  error.user_message().to_string()
}

/// How a check or job ended, or how far it is, in the service's own word.
fn detail(status: &str, conclusion: Option<&str>) -> String {
  conclusion.unwrap_or(status).replace('_', " ")
}

/// One workflow run as the phone lists it.
fn run_line(run: &WorkflowRun) -> Value {
  json!({
    "id": run.id,
    "name": run.name,
    "title": run.title,
    "branch": run.branch,
    "event": run.event,
    "url": run.url,
    "attempt": run.attempt,
    "state": Outcome::of(&run.status, run.conclusion.as_deref()).name(),
    "detail": detail(&run.status, run.conclusion.as_deref()),
  })
}

/// Answers a request about the hosting service of the repository in `root`. It reads the network, so it is not for the interface
/// thread.
pub fn hosted(method: &Method, root: &Path, connection: &Connection, repository: &RepoRef) -> Result<Value, String> {
  // A phone decides on what it sees, so nothing is answered from memory without asking the service whether it still holds.
  connection.expire();
  match method {
    Method::Pulls { .. } => {
      let mut pulls = pull_requests(connection, repository).map_err(words)?;
      let truncated = pulls.len() > PULL_LIMIT;
      pulls.truncate(PULL_LIMIT);
      let pulls: Vec<Value> = pulls
        .iter()
        .map(|pull| {
          json!({
            "number": pull.number,
            "title": pull.title,
            "author": pull.author,
            "url": pull.url,
            "draft": pull.draft,
            "source": pull.source,
            "target": pull.target,
          })
        })
        .collect();
      let provider = connection.account.provider;
      Ok(json!({
        "repository": repository.full_name(),
        "reviews": provider.supports(Capability::Reviews),
        "runs": provider.supports(Capability::WorkflowRuns),
        "pulls": pulls,
        "truncated": truncated,
      }))
    }
    Method::PullDraft { .. } => {
      let branch = ws_git::summary(root).map(|summary| summary.branch).unwrap_or_default();
      let target = default_branch(connection, repository).map_err(words)?;
      Ok(json!({ "source": branch, "target": target }))
    }
    Method::OpenPull { title, body, source, target, draft, .. } => {
      let (title, source, target) = (title.trim(), source.trim(), target.trim());
      if title.is_empty() || source.is_empty() || target.is_empty() {
        return Err("A pull request needs a title, a branch and a target.".into());
      }
      if source == target {
        return Err("The branch and the target are the same.".into());
      }
      let new = NewPullRequest {
        title: title.into(),
        description: body.clone(),
        source: source.into(),
        target: target.into(),
        draft: *draft,
        work_item: None,
      };
      let made = create_pull_request(connection, repository, &new).map_err(words)?;
      Ok(json!({ "number": made.number, "url": made.url }))
    }
    Method::Pull { number, .. } => {
      let status = review_status(connection, repository, *number).map_err(words)?;
      let reviews: Vec<Value> = status.reviews.iter().map(|review| json!({ "author": review.author, "state": review.state })).collect();
      let checks: Vec<Value> = status
        .checks
        .iter()
        .map(|check| {
          json!({
            "name": check.name,
            "state": Outcome::of(&check.status, check.conclusion.as_deref()).name(),
            "detail": detail(&check.status, check.conclusion.as_deref()),
            "url": check.url,
          })
        })
        .collect();
      Ok(json!({
        "head": status.head,
        "merge": status.merge.name(),
        "reviews": reviews,
        "checks": checks,
        "incomplete": status.checks_incomplete,
      }))
    }
    Method::PullDiff { number, .. } => diff(connection, repository, *number),
    Method::PullReview { number, head, verdict, body, comments, .. } => {
      let lines: Vec<LineComment> =
        comments.iter().map(|note| LineComment { path: note.path.clone(), line: note.line, old_side: note.old, body: note.body.clone() }).collect();
      let verdict = match verdict {
        Verdict::Approve => ws_hosting::Verdict::Approve,
        Verdict::Changes => ws_hosting::Verdict::RequestChanges,
        Verdict::Comment => ws_hosting::Verdict::Comment,
      };
      submit_review(connection, repository, *number, head, verdict, body, &lines).map_err(words)?;
      Ok(json!({}))
    }
    Method::MergePull { number, head, .. } => {
      // The service itself refuses when the branch moved past `head` or a rule of the repository is not met.
      merge_pull_request(connection, repository, *number, head).map_err(words)?;
      Ok(json!({}))
    }
    Method::Runs { pages, .. } => {
      let (mut runs, mut cursor) = (Vec::new(), None);
      for _ in 0..(*pages).clamp(1, RUN_PAGES) {
        let page = workflow_run_page(connection, repository, cursor.as_ref()).map_err(words)?;
        runs.extend(page.items.iter().map(run_line));
        cursor = page.next;
        if cursor.is_none() {
          break;
        }
      }
      Ok(json!({ "runs": runs, "more": cursor.is_some() }))
    }
    Method::RunJobs { run, .. } => {
      let run = workflow_run(connection, repository, *run).map_err(words)?;
      let jobs: Vec<Value> = workflow_jobs(connection, repository, run.id)
        .map_err(words)?
        .iter()
        .map(|job| {
          let failed: Vec<&str> = job
            .steps
            .iter()
            .filter(|step| Outcome::of(&step.status, step.conclusion.as_deref()) == Outcome::Failed)
            .map(|step| step.name.as_str())
            .collect();
          json!({
            "id": job.id,
            "name": job.name,
            "state": Outcome::of(&job.status, job.conclusion.as_deref()).name(),
            "detail": detail(&job.status, job.conclusion.as_deref()),
            "failed": failed,
          })
        })
        .collect();
      Ok(json!({ "run": run_line(&run), "jobs": jobs }))
    }
    Method::JobLog { job, before, .. } => {
      let page = job_log_page(connection, repository, *job, *before, LOG_PAGE).map_err(words)?;
      Ok(json!({ "text": page.text, "start": page.start, "end": page.end }))
    }
    Method::RerunRun { run, attempt, job, .. } => {
      let now = workflow_run(connection, repository, *run).map_err(words)?;
      // What was confirmed is one finished attempt; a run that was started again meanwhile is something else.
      if now.status != "completed" || now.attempt != *attempt {
        return Err("The run has changed since it was read, so nothing was started. Look at it again.".into());
      }
      match job {
        Some(job) => {
          if !workflow_jobs(connection, repository, now.id).map_err(words)?.iter().any(|listed| listed.id == *job) {
            return Err("That job is not part of this run.".into());
          }
          rerun_workflow_job(connection, repository, *job).map_err(words)?;
        }
        None => rerun_workflow_run(connection, repository, now.id).map_err(words)?,
      }
      Ok(json!({}))
    }
    // The issues of the repository, which every service has.
    _ => crate::issues::answer(method, connection, repository),
  }
}

/// The changes of a pull request and the comments on its lines, with the commit they belong to.
fn diff(connection: &Connection, repository: &RepoRef, number: u64) -> Result<Value, String> {
  let head = pull_request_head(connection, repository, number).map_err(words)?;
  let diff = pull_request_diff(connection, repository, number).map_err(words)?;
  // Asked again, so that line comments are never written on the changes of another commit.
  if pull_request_head(connection, repository, number).map_err(words)? != head {
    return Err("The pull request changed while it was read. Look at it again.".into());
  }
  let (mut left, mut truncated) = (DIFF_LIMIT, false);
  let files: Vec<Value> = diff
    .files
    .iter()
    .map(|file| {
      let patch = file.patch.as_ref().filter(|patch| patch.len() <= left);
      left -= patch.map_or(0, |patch| patch.len());
      truncated |= patch.is_none() && file.patch.is_some();
      json!({ "path": file.path, "old": file.old_path, "status": file.status, "patch": patch })
    })
    .collect();
  truncated |= diff.comments.len() > COMMENT_LIMIT;
  let comments: Vec<Value> = diff
    .comments
    .iter()
    .take(COMMENT_LIMIT)
    .map(|comment| {
      json!({
        "author": comment.author,
        "path": comment.path,
        "line": comment.line,
        "original_line": comment.original_line,
        "body": comment.body,
      })
    })
    .collect();
  Ok(json!({ "head": head, "files": files, "comments": comments, "truncated": truncated }))
}
