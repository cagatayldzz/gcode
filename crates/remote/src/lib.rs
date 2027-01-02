//! Lets the paired mobile app follow and continue conversations. The application listens on the local network over TLS with a
//! certificate of its own; the phone learns the certificate's fingerprint and a secret from the pairing link, so that it talks to
//! this computer only and only a paired phone is answered. Every message is one JSON object on a line. A phone that watches a
//! conversation is sent what changes in it instead of asking again. It can also look at files, the repository, terminals, the
//! usage of the accounts and the settings. Typing into and opening terminals needs a switch of its own.
//! It can edit a file it was shown, and a save never replaces what it has not seen.

// Reading folders, files and repository state for a phone.
mod browse;
mod design;
// The rules under which a phone sees and drives a shared browser tab.
mod browser;
mod change;
// The rows of a terminal as a phone is sent them.
mod console;
// Handing a conversation between the chat and a terminal.
mod continuation;
// The simulators and emulators a phone views and controls.
mod devices;
// Opening and saving a file a phone edits.
mod edit;
// Searching and replacing across a folder.
mod find;
// What a phone is told about the computer: usage and settings.
mod host_summary;
// Pull requests and workflow runs of a project.
mod hosting;
mod identity;
// Repositories and issues of the listed projects.
mod issues;
// What a phone asks a language server, and the edits it previews and applies.
mod language;
// Stashes, tags, patches, recovery, bisect and the status of a repository.
mod maintenance;
// Making, moving and deleting the entries of a folder.
mod manage;
// What phones asked to be changed, so that nothing is done twice.
mod operations;
// Older lines of the list, older entries of a transcript and whole tool output.
mod pages;
mod pairing;
// The pictures of messages: those a phone sends and those it shows.
mod picture;
// Development servers the user shared, and the pipes to them.
mod preview;
// What a phone may do to the list of projects.
mod projects;
mod protocol;
// The history and branches of a project's repository, and finishing what stopped on conflicts.
mod repository;
mod review;
mod server;
mod signal;
// Staging, committing and publishing from a phone.
mod staging;
// What a new conversation can be started with, and the check of what was picked.
mod start;
// Parallel conversations, worktrees and the review of a branch.
mod tasks;
// The tool servers of a project as a phone manages them.
mod tool_servers;
// Files a phone attaches to a message, sent in pieces.
mod upload;
mod wire;
// The approval, restoring and discarding of a conversation's work.
mod work;

pub use browse::{file, find_files, folder, git_state, project_packages, project_tests, snippets, test_run, BrowseError, FILE_LIMIT, FOLDER_LIMIT};
pub use browser::{
  browser_address, browser_picture, browser_shown_address, BrowserArea, BrowserCapture, BrowserPageState, BrowserPicture, BrowserShares,
  BROWSER_FRAME_LIFE, BROWSER_FRAME_LIMIT, BROWSER_TEXT_LIMIT,
};
pub use console::{console_rows, HISTORY_LIMIT};
pub use continuation::{
  continuation_answer, continuation_revision, session_in_use, terminal_blocked, Blocked, ChatFacts, ContinuationAction, Holder,
};
pub use design::design;
pub use devices::{Hub, Limits, VIDEO_LIMIT};
pub use edit::{buffer, save, version, versions, Desktop, Edit, Encoding, Eol, SaveError, BINARY_PAGE, EDIT_LIMIT, IMAGE_LIMIT, PAGE};
pub use find::{replace, replace_preview, search_words, Reviewed, SearchQuery, MATCH_LIMIT, REPLACE_FILES};
pub use host_summary::{
  encoded, limit_windows, AccountUsage, AssistantSettings, AssistantTotals, GeneralSettings, LanguageStatus, LimitState, LimitWindow, ProfileEntry,
  SettingsSummary, Totals, UsageSummary,
};
pub use hosting::hosted;
pub use identity::{Identity, DEFAULT_PORT};
pub use issues::repositories;
pub use language::{LanguageContext, LanguageError, Languages, PlanInfo};
pub use maintenance::{maintenance, maintenance_task, Maintenance, EXPORT_LIMIT};
pub use manage::{apply_change, plan_change, slot, ChangeError, FileChange};
pub use pages::{entries, first_page, mark, older_threads, tool_output, ENTRY_PAGE, OUTPUT_PIECE, OVERVIEW_THREADS, THREAD_PAGE};
pub use pairing::{local_hosts, pairing_link};
pub use picture::{read_picture, save_picture, PICTURE_LIMIT};
pub use preview::{Previews, TUNNELS};
pub use projects::{approved_folders, clone_source, destination, importable, save_approved_folders, ProjectRefusal};
pub use protocol::{
  AgentAccountAction, AutomationDraft, BackupAction, BrowserAction, BrowserInput, Call, ComputerTerminalAction, DebugAction, Decision, DesignAction,
  DeviceAction, DeviceSetupAction, EnvironmentAction, HostingAccountAction, LanguageAction, LineNote, Method, Place, ProfileAction, SecretAction,
  ShellKind, SpotifyAction, TouchStroke, Typed, Verdict, CAPABILITIES, FEATURES, OLDEST_PHONE_VERSION, PROTOCOL_VERSION,
};
pub use repository::{repository, Carry, RepositoryAction, Reset, Resolve, Step, CONFLICT_LIMIT};
pub use review::{Refusal, Review, PREVIEW_LIMIT, REVIEW_LIMIT};
pub use server::Server;
pub use signal::{Cancel, Signal};
pub use staging::{git_action, git_diff, git_message, git_stage, git_status, GitAction, GitSide, GitTasks, DIFF_LIMIT, STAGE_LIST};
pub use start::{StartAccount, StartAssistant, StartChoice, StartMode, StartModel, StartOptions, StartPart, StartRefusal};
pub use tasks::{branch_review, task_line, workspace, worktrees, PATCH_LIMIT, REVIEW_FILES, WORKTREES};
pub use tool_servers::{list_tool_servers, plan_tool_change, ToolChange, ToolDraft, ToolPlace, ToolPlan, ToolRefusal, ToolSource};
pub use upload::{
  append_upload, begin_upload, cancel_upload, claim_uploads, clear_uploads, referenced_files, Claimed, ATTACHMENT_LIMIT, UPLOAD_CHUNK, UPLOAD_LIMIT,
};
pub use wire::{automation, automations, detail, overview, review_of, status_name, summary};
pub use work::{work_counts, work_file_patch, work_patch, WorkAction, WORK_PATCH_LIMIT};
