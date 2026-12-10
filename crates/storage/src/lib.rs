//! Persistent state for the app, stored under `~/Library/Application Support/<name>`.

/// Persistent metadata contributed by the bundled agent extension.
#[path = "../../../extensions/ai-agent/native/worktree_records.rs"]
mod agent_worktrees;
mod crash_log;
mod files;
mod launch_guard;
mod paths;
mod preferences;
mod profiles;
mod project_config;
mod projects;
mod recent;
mod recovery;
mod window;

pub use agent_worktrees::AgentWorktree;
pub use crash_log::{format_report, install_panic_hook, logs_dir, write_report, KEPT_REPORTS};
pub use files::{read_json, write_atomic, write_if_current, write_json, write_new, FileVersion};
pub use launch_guard::{
  begin_launch, begin_launch_in, finish_launch, finish_launch_in, launch_marker, safe_start_pending, take_safe_start, LaunchOutcome,
};
pub use paths::{data_dir, index_dir, migrate_legacy_data_dir};
pub use preferences::{ActivityBarLayout, FontChoice, Preferences, ThemeChoice, DEFAULT_CODE_FONT_SIZE, DEFAULT_EXPLORER_FONT_SIZE, FONT_SIZES};
pub use profiles::{delete_profile_files, Profile, ProfileList, DEFAULT_PROFILE};
pub use project_config::{config_folder, ConfigTask, EditorOverrides, ProjectConfig};
pub use projects::{Category, LineEndings, Project, ProjectEditorSettings, ProjectList};
pub use recent::{RecentEntry, RecentList};
pub use recovery::{Draft, RecoveryJournal};
pub use window::{WindowMode, WindowPlacement};
