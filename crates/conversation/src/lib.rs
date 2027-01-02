//! A conversation with an assistant that reads and writes one JSON object per line. Nothing here knows about the interface.

mod database;
mod draft;
mod edits;
mod history;
mod issue_check;
// Moving an issue with its work: what was asked for, what was confirmed and when to retry.
mod issue_sync;
// The first message of a conversation about an issue or a pull request.
mod item_task;
mod items;
mod ledger;
mod log_file;
mod observer;
// Everything that is added to a message before it goes to the assistant.
mod outgoing;
mod process;
mod program;
mod protocol;
mod provider;
mod queue;
mod reference;
mod relay;
// The writes of one conversation, in order and away from whoever changes it.
mod save_queue;
mod solved_issues;
mod spend;
mod store;
mod submission;
mod transcript;
mod turn_changes;
mod usage;
mod watch;

// Only the tests of concurrent reads pause one.
#[doc(hidden)]
pub use database::between_reads;
// Figures that only measurements read.
pub use database::rows_read;
pub use draft::{load_drafts, save_draft, TaskContext, ThreadDraft};
pub use edits::{EditLocks, Turn};
pub use history::{
  claude_entries, codex_entries, cost, parse_time, period_report, period_start, report, scan, scan_homes, scan_sessions, Agent, Cache, Calls, Cost,
  Entry, Line, Reading, Report, Sum, Tokens,
};
pub use issue_check::IssueCheck;
pub use issue_sync::{IssueFollowUp, IssueOutcome, IssueRetry, IssueSync, ISSUE_RETRY_DELAYS};
pub use item_task::item_task;
pub use items::Items;
pub use ledger::{add_calls, Call, Helper, Ledger, Observation, Open, Purpose, Reply, Request as HelperRequest, KEPT_CALLS};
pub use observer::{Changes, Observer};
pub use outgoing::{estimated_tokens, Added, LARGE_ADDITION};
pub use process::{Handoff, Process, Relayed, Start};
pub use program::{direct, find_program};
pub use protocol::{
  allow_always_line, allow_line, answers_line, deny_line, initialize_line, interrupt_line, is_heartbeat, limit_reached, parse, proceed_line,
  questions_of, reread_line, user_line, BackgroundTask, Command, Event, Limit, Limits, Question, Request, PLAN_TOOL, QUESTION_TOOL,
};
pub use provider::{provider, AppServerProtocol, Found, Logs, Opening, Protocol, Provider, StreamJsonProtocol, PROVIDERS};
pub use queue::{event_queue, peak_queue_depth, EventSender, Events, COALESCE_LIMIT, QUEUE_LIMIT};
pub use reference::{referenced_ids, Lookup, References};
pub use relay::{background_elsewhere, busy_elsewhere, finished_runs, remove_finished_runs, run_relay, set_background, set_busy};
// Only tests of a slow disk pause a write.
#[doc(hidden)]
pub use save_queue::before_write;
pub use save_queue::SaveQueue;
pub use solved_issues::{solved_issues, IssueReport, SolvedIssues};
pub use spend::{check as check_caps, Caps, Refusal, Scope, TokenUse, TurnUse, Used, AUTOMATION_WINDOW};
pub use store::{saved_text, visit_saved_texts, Unreadable, TRANSCRIPT_VERSION};
pub use submission::{Submission, SubmissionState};
pub use transcript::{
  closing_description, linked_addresses, linked_issue, load, load_all, load_listing, load_reporting, named_issues, remove, save, written_in,
  Conversation, IssueStage, Item, NamedIssue, NoticeEvent, Reach, Status, Unsent, WorkBranch, INTERRUPTED, ISSUE_ASK, PULL_REQUEST_ASK,
};
pub use turn_changes::{TurnChanges, TurnFile};
pub use usage::{parse_claude, parse_codex, read_claude, read_codex, reset_time, LimitAlert, Usage, CLAUDE_ARGUMENTS};
// How often an account is asked for its usage.
mod usage_refresh;
pub use usage_refresh::{UsageRefresh, USAGE_BUSY_AGE, USAGE_IDLE_AGE};
