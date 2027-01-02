//! Persistent state for the app, stored under `~/Library/Application Support/<name>`.

// The settings are written with one `json!` object, which has more keys than the macro expands at the default depth.
#![recursion_limit = "256"]

mod agents;
mod attachments;
mod backup;
mod backup_data;
mod backup_extras;
mod backup_restore;
mod backup_schedule;
mod backup_settings;
mod backup_state;
mod crash_log;
mod feed;
mod files;
mod launch_guard;
mod leftovers;
// The versions that saving replaced.
mod environments;
mod inbox;
mod keybindings;
mod layout;
mod local_history;
mod notifications;
mod paths;
mod preferences;
mod profiles;
mod project_config;
mod projects;
mod recent;
mod recovery;
mod restore_points;
mod retired_sessions;
mod session_logs;
// The earlier versions of designs.
mod design_history;
mod ssh_profiles;
mod templates;
mod temporary_file;
mod terminal_layouts;
mod theme_colors;
mod workspace_export;
// Versions and migrations of the persisted documents.
mod scheduler_lock;
mod schema;
mod shapes;
mod shared_preferences;
mod tool_servers;
mod trust;
mod window;

pub use agents::{
  AgentAccount, AgentPreferences, AgentProvider, Automation, AutomationRun, DeletedAutomation, Every, MissingAccount, RunOutcome, Schedule,
  ScheduleError, OWN_SIGN_IN,
};
pub use attachments::{attachments_named_in, remove_old_attachments, remove_unreferenced_attachments, unused_attachments, UNUSED_ATTACHMENT_AGE};
pub use backup::{
  is_valid_name as is_backup_section_name, split_name, Archive, Manifest, ProfileEntry, SectionInfo, Verification,
  FORMAT_VERSION as BACKUP_FORMAT_VERSION, KNOWN_KINDS, MAX_ARCHIVE_BYTES, MAX_SECTIONS, SECRETS_SECTION,
};
pub use backup_data::{carried_files as backup_files, create as create_backup, uncovered, Created, EXCLUDED as BACKUP_EXCLUDED};
pub use backup_extras::{add_extras, estimate_extras, Extras};
pub use backup_restore::{
  restore as restore_backup, Conflict as RestoreConflict, Conflicts, MissingProject, RestoreOptions, RestoreReport, SectionPreview, TrustReview,
};
pub use backup_schedule::{
  auto_name, backup_dir, data_changed_since, due, ensure_space, health, list_automatic, parse_auto_name, prepare_backup_dir, prune_automatic,
  prune_plan, reminder_due, write_atomically, Health, Trigger, CHANGE_DEBOUNCE, RETRY_AFTER_FAILURE,
};
pub use backup_settings::{BackupSettings, Interval};
pub use backup_state::BackupState;
pub use crash_log::{file_stamp, format_report, install_panic_hook, logs_dir, write_report, KEPT_REPORTS};
pub use design_history::{old_design_versions, remove_design_versions, DesignChange, DesignHistory, DesignVersion};
pub use environments::{Environments, ProjectEnvironments, DEFAULT_ENVIRONMENT, MAX_VALUE, MAX_VARIABLES};
pub use feed::{Feed, FeedEntry, FeedKind, KEPT_FEED};
pub use files::{read_json, write_atomic, write_if_current, write_json, write_new, write_private, FileVersion};
pub use inbox::InboxRead;
pub use keybindings::{conflicts, normalize_keys, KeyEntry, KeyOverrides, Override};
pub use launch_guard::{
  begin_launch, begin_launch_in, finish_launch, finish_launch_in, launch_marker, safe_start_pending, take_safe_start, LaunchOutcome,
};
pub use layout::{data_file, organize_data_dir};
pub use leftovers::Leftover;
pub use local_history::{LocalHistory, Version, KEPT_VERSIONS, LARGEST_VERSIONED};
pub use notifications::{Notice, NotificationHistory, KEPT_NOTIFICATIONS, LONGEST_MESSAGE};
pub use paths::{data_dir, index_dir, make_private, migrate_legacy_data_dir, portable_data_dir};
pub use preferences::{
  FontChoice, KeepAwake, PaletteChoice, Preferences, TerminalDock, ThemeChoice, DEFAULT_CODE_FONT_SIZE, DEFAULT_EXPLORER_FONT_SIZE,
  DEFAULT_TERMINAL_SCROLLBACK, FONT_SIZES, MAX_WINDOW_OPACITY, MIN_WINDOW_OPACITY, TERMINAL_SCROLLBACK,
};
pub use profiles::{delete_profile_files, Profile, ProfileList, DEFAULT_PROFILE};
pub use project_config::{config_folder, ConfigTask, EditorOverrides, ProjectConfig};
pub use projects::{Category, LineEndings, Project, ProjectAction, ProjectEditorSettings, ProjectList};
pub use recent::{RecentEntry, RecentList};
pub use recovery::{Draft, RecoveryJournal};
pub use restore_points::{
  begin as begin_restore_point, finish as finish_restore_point, list as restore_points, point_dir as restore_point_dir, recover as recover_restores,
  rollback as rollback_restore_point, undo as undo_restore, PointState, RestorePoint, KEPT_RESTORE_POINTS,
};
pub use retired_sessions::{retire_sessions, retired_sessions};
pub use scheduler_lock::SchedulerLock;
pub use schema::{
  document_version, migrate, migrate_document, read_document, stamped, write_document, Migration, Schema, ACCOUNTS, COMMIT, ENVIRONMENTS, EXTENSIONS,
  KEYBINDINGS, NOTIFICATIONS, PREFERENCES, PROFILES, PROJECTS, RECENT, SCHEMAS, SSH_PROFILES, TERMINAL_LAYOUTS, TRUST, VERSION_KEY, WINDOW,
};
pub use session_logs::{old_session_logs, remove_session_logs};
pub use shapes::{carry_unknown, Shape};
pub use shared_preferences::PreferencesFile;
pub use ssh_profiles::{SshProfile, SshProfiles, DEFAULT_PORT};
pub use templates::{create_from_template, Template, Templates, MAX_TEMPLATE_BYTES, MAX_TEMPLATE_FILES};
pub use temporary_file::TemporaryFile;
pub use terminal_layouts::{Cut as LayoutCut, SavedLayout, SavedNode, TerminalLayouts, MAX_DEPTH as MAX_LAYOUT_DEPTH, MAX_PANES, MAX_TABS};
pub use theme_colors::{export_theme, import_theme, is_color, ThemeColors, THEME_TOKENS};
pub use tool_servers::{project_tool_servers, set_tool_server, tool_servers_in, ToolServer, PROJECT_TOOL_FILE};
pub use trust::{migrate_language_approvals, Access, Grant, ProcessKind, Trust};
pub use window::{WindowMode, WindowPlacement};
pub use workspace_export::{export_workspace, import_workspace, Imported};
