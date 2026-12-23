//! A conversation with an assistant that reads and writes one JSON object per line. Nothing here knows about the interface.

mod draft;
mod history;
mod process;
mod protocol;
mod reference;
mod relay;
mod store;
mod transcript;
mod usage;

pub use draft::{load_drafts, save_draft, ThreadDraft};
pub use history::{claude_entries, codex_entries, cost, parse_time, report, scan, Agent, Cache, Cost, Entry, Report, Sum, Tokens};
pub use process::{Handoff, Process, Relayed, Start};
pub use protocol::{
  allow_always_line, allow_line, answers_line, deny_line, initialize_line, interrupt_line, parse, questions_of, user_line, Command, Event, Limit,
  Limits, Question, Request, PLAN_TOOL, QUESTION_TOOL,
};
pub use reference::with_references;
pub use relay::{busy_elsewhere, owned, run_relay, set_busy};
pub use store::{Unreadable, TRANSCRIPT_VERSION};
pub use transcript::{load, load_all, load_reporting, remove, save, written_in, Conversation, Item, Reach, Status, WorkBranch};
pub use usage::{current_limit, parse_claude, parse_codex, read_claude, read_codex, reset_time, LimitAlert, Usage, CLAUDE_ARGUMENTS};
