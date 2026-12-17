//! Persistent state for the app, stored under `~/Library/Application Support/<name>`.

mod backup;
mod backup_data;
mod crash_log;
mod files;
mod launch_guard;
// The versions that saving replaced.
mod environments;
mod keybindings;
mod local_history;
mod notifications;
mod paths;
mod preferences;
mod profiles;
mod project_config;
mod projects;
mod recent;
mod recovery;
mod ssh_profiles;
mod templates;
mod terminal_layouts;
mod theme_colors;
mod workspace_export;
// Versions and migrations of the persisted documents.
mod schema;
mod trust;
mod window;

pub use backup::{
  split_name, Archive, Manifest, ProfileEntry, SectionInfo, Verification, FORMAT_VERSION as BACKUP_FORMAT_VERSION, KNOWN_KINDS, SECRETS_SECTION,
};
pub use backup_data::{
  create as create_backup, restore as restore_backup, uncovered, Created, RestoreOptions, RestoreReport, TrustReview, EXCLUDED as BACKUP_EXCLUDED,
};
pub use crash_log::{file_stamp, format_report, install_panic_hook, logs_dir, write_report, KEPT_REPORTS};
pub use environments::{Environments, ProjectEnvironments, DEFAULT_ENVIRONMENT, MAX_VALUE, MAX_VARIABLES};
pub use files::{read_json, write_atomic, write_if_current, write_json, write_new, write_private, FileVersion};
pub use keybindings::{conflicts, normalize_keys, KeyEntry, KeyOverrides, Override};
pub use launch_guard::{
  begin_launch, begin_launch_in, finish_launch, finish_launch_in, launch_marker, safe_start_pending, take_safe_start, LaunchOutcome,
};
pub use local_history::{LocalHistory, Version, KEPT_VERSIONS, LARGEST_VERSIONED};
pub use notifications::{Notice, NotificationHistory, KEPT_NOTIFICATIONS, LONGEST_MESSAGE};
pub use paths::{data_dir, index_dir, migrate_legacy_data_dir};
pub use preferences::{
  ActivityBarLayout, Experiment, FontChoice, Preferences, TerminalDock, ThemeChoice, DEFAULT_CODE_FONT_SIZE, DEFAULT_EXPLORER_FONT_SIZE,
  DEFAULT_TERMINAL_SCROLLBACK, FONT_SIZES, TERMINAL_SCROLLBACK,
};
pub use profiles::{delete_profile_files, Profile, ProfileList, DEFAULT_PROFILE};
pub use project_config::{config_folder, ConfigTask, EditorOverrides, ProjectConfig};
pub use projects::{Category, LineEndings, Project, ProjectEditorSettings, ProjectList};
pub use recent::{RecentEntry, RecentList};
pub use recovery::{Draft, RecoveryJournal};
pub use schema::{
  migrate, read_document, stamped, write_document, Migration, Schema, ACCOUNTS, COMMIT, ENVIRONMENTS, EXTENSIONS, KEYBINDINGS, NOTIFICATIONS,
  PREFERENCES, PROFILES, PROJECTS, RECENT, SCHEMAS, SSH_PROFILES, TERMINAL_LAYOUTS, TRUST, VERSION_KEY, WINDOW,
};
pub use ssh_profiles::{SshProfile, SshProfiles, DEFAULT_PORT};
pub use templates::{create_from_template, Template, Templates, MAX_TEMPLATE_BYTES, MAX_TEMPLATE_FILES};
pub use terminal_layouts::{Cut as LayoutCut, SavedLayout, SavedNode, TerminalLayouts, MAX_DEPTH as MAX_LAYOUT_DEPTH, MAX_PANES, MAX_TABS};
pub use theme_colors::{export_theme, import_theme, is_color, ThemeColors, THEME_TOKENS};
pub use trust::{migrate_language_approvals, Access, Grant, ProcessKind, Trust};
pub use window::{WindowMode, WindowPlacement};
pub use workspace_export::{export_workspace, import_workspace, Imported};
