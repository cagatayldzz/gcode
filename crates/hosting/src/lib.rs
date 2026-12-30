//! Connections to the services that host Git repositories: GitHub, GitLab and Azure DevOps. A connection is an account
//! (where, as whom) and a personal access token kept outside the account file. With it the app lists the repositories to clone,
//! lists and opens pull requests, and gives `git` the credentials for the same host. Never depends on the interface.

mod accounts;
mod actions;
mod api;
mod boards;
mod capabilities;
mod device_flow;
mod reviews;
// Typed failures of hosting requests.
pub mod backup;
pub mod cloudflare;
mod error;
mod issue_work;
mod protection;
pub mod r2;
mod remote;
mod secrets;
pub mod secrets_backup;
pub mod secrets_cli;
pub mod secrets_transfer;
pub mod secrets_vault;
mod traffic;
pub mod transport;

pub use accounts::{copy_token, Account, Accounts, Connection, KeychainStore, MemoryStore, Provider, TokenGuide, TokenStore};
pub use actions::{
  cancel_workflow_run, job_log, job_log_page, rerun_workflow_job, rerun_workflow_run, workflow_jobs, workflow_run, workflow_run_page, JobLog,
  LogPage, WorkflowJob, WorkflowRun, WorkflowStep, LOG_LIMIT,
};
pub use api::{
  check_access, close_pull_request, create_pull_request, current_name, default_branch, merge_pull_request, pull_request_page, pull_requests,
  rename_repository, repositories, repository_api_path, repository_page, repository_request, verify, verify_permissions, write_access, ListingPage,
  NewPullRequest, PageCursor, PermissionReport, PullRequest, Repository, TokenAccess, WriteAccess,
};
pub use boards::{parse_boards, repository_boards, Board, BOARD_PERMISSION};
pub use capabilities::Capability;
pub use device_flow::{poll_device_flow, start_device_flow, DeviceCode, Poll};
pub use error::{ErrorKind, HostingError};
pub use issue_work::{link_issue_branch, pull_request_merged, set_issue_status, IssueStatus};
pub use protection::{branch_protection, BranchProtection};
pub use remote::{issue_page, permalink, remote_host, renamed_url, web_repository, RepoRef, WebRepository};
pub use reviews::{
  failed_checks, pull_request_diff, pull_request_head, review_status, submit_review, Check, FileDiff, LineComment, MergeCheck, Outcome,
  PostedComment, PullRequestDiff, Review, ReviewStatus, Verdict,
};
pub use secrets::{
  environment as secret_environment, files_directory as secret_files_directory, filter_granted as filter_granted_secrets,
  granted_environment as granted_secret_environment, is_valid_name as is_secret_name, warm as warm_secrets, Entry as SecretEntry, Kind as SecretKind,
  Secret, Secrets, ValueCache,
};
