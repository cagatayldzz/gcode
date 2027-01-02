//! Owns a profile window's project, editor, terminal, Git, and settings state and routes its actions.

use crate::strings::tr;
use crate::{
  all_changes::{AllChanges, OpenChangedFile},
  change_view::ChangeView,
  commit_settings::{CommitSettings, CommitSettingsSaved},
  commit_view::CommitView,
  components::{display_path, strip, strip_tab, tab_close, CenteredModal as _},
  connect_account::{AccountConnected, ConnectAccount},
  connections::{credentials_for_repository, describe, AccountsList},
  editor::{ActiveTab, BreadcrumbClicked, BufferEdited, EditorPanel, FileLocation, FileLocationCommand, LanguageHint, OpenLocation},
  explorer, extensions,
  mention_picker::{MentionChoice, MentionPicker, ProjectsChosen},
  merge_dialog::MergeDialog,
  profiles::ProfileManager,
  project_setup::{CloneRequested, ProjectReady, ProjectSetup},
  settings::SettingsModel,
  settings_window::SettingsWindow,
  terminal::{Terminal, TerminalActivityChanged, TerminalExited, TerminalJobFinished},
  terminal_layout::{Arrangement, Direction, Node},
  theme::{colors, FONT_SIZE, FONT_SIZE_SM, FONT_SIZE_XS},
  updates::{AppUpdate, UpdatePanel},
  AddProfile, AddProject, CheckForUpdates, ClearBuffer, CloseTab, EditProfiles, EnableProjectLanguageServers, LogOutProfile, MentionProjects,
  NewTerminal, OpenSettings, RevokeProjectTrust, SplitDown, SplitRight, ToggleAllChanges, ToggleTerminal, TrustProject, ViewOnHost,
};
use crate::{
  job_scope::{self, Draft},
  project_state::Retained,
};
use crate::{ShowFullTerminal, ToggleBottomTerminal, ToggleSidePanel};
use gpui_kit::{base::Selectable as _, prelude::FluentBuilder as _};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariant, ButtonVariants as _},
    checkbox::Checkbox,
    dock::DockArea,
    h_flex,
    input::{InputEvent, InputState, TextareaState},
    kbd::Kbd,
    label::Label,
    menu::PopupMenuItem,
    notification::Notification,
    resizable::{h_resizable, resizable_panel, v_resizable},
    scroll::{ScrollableElement as _, Scrollbar, ScrollbarAxis, ScrollbarMode},
    spinner::Spinner,
    switch::Switch,
    tab::{Tab, TabBar},
    tooltip::Tooltip,
    v_flex, v_virtual_list, ActiveTheme, Disableable as _, Icon, IconName, Sizable as _, TitleBar, VirtualListScrollHandle, WindowExt as _,
  },
  *,
};
use lifecycle::ProjectView;
use std::{
  cell::{Cell, RefCell},
  collections::{HashMap, HashSet},
  ops::Range,
  path::{Path, PathBuf},
  rc::Rc,
  sync::{
    atomic::{AtomicU32, Ordering},
    Arc, Mutex,
  },
  time::{Duration, Instant},
};
use ws_git::{BranchChoices, BranchRef, CommitInfo, Comparison, Summary};
use ws_hosting::{Connection, RepoRef, TokenStore as _};
use ws_index::search as project_search;
use ws_storage::TerminalDock as TerminalPlace;
use ws_storage::{ProcessKind, Profile, Project, ProjectList, WindowMode, WindowPlacement};

mod account_usage;
pub(crate) use account_usage::UsageBoard;
mod accounts;
mod activity;
mod automation_groups;
mod automations;
// Keeps track of bases that fell behind `origin` and of pull requests that conflict.
mod base_state;
mod branches;
// What assistants do with the browser. Only macOS has the web view they drive, so elsewhere nothing would call it.
#[cfg(target_os = "macos")]
mod browser_agent;
#[cfg(target_os = "macos")]
pub(crate) use browser_agent::run_browser_call;
pub(crate) use chat_titles::TitleRequest;
pub(crate) use feed::{ListedItem, ListedRepository};
pub(crate) use system_alert::init as init_system_alerts;
// The calls arrive over a socket that only Unix has, so elsewhere nothing would call into the conversation tools.
#[cfg(unix)]
pub(crate) use thread_tools::run_thread_call;
mod browser_pane;
mod browser_window;
// Counts what a window owns, for the retention and soak tests.
mod census;
mod changes;
mod chat_notices;
mod chat_sync;
mod chat_titles;
mod chats;
mod checkpoints;
mod combine_threads;
mod command_palette;
mod commit;
pub(crate) mod commit_agent;
/// The commit box's AI message generation.
mod commit_box;
mod commit_graph;
mod composer;
mod composer_places;
mod device_pane;
mod discard_work;
mod drafts;
mod drawer;
mod editor_save;
mod editor_split;
mod entries;
mod extension_views;
mod feed;
mod file_actions;
mod folder_claims;
// The folders shown in a window beside the project's own.
mod folders;
// Drives the window of the native frame profile.
#[cfg(all(feature = "frame-profile", unix))]
pub(crate) mod frame_profile;
mod git;
mod git_history;
mod git_maintenance;
mod git_panel;
// How the outcome of a toolbar push is told, and the refresh that may follow it.
mod git_publish;
mod graph_section;
mod image_preview;
mod inbox;
mod issue_stages;
/// The warning that the chosen account is close to its limit.
mod limit_alert;
mod patches;
mod solved_issues;
mod templates;
mod video_preview;
mod work_branches;
// The reflog and the signing dialog.
mod backup_actions;
mod backup_restore;
pub(crate) use backup_restore::run_engine;
mod git_tools;
// Letting go of the history of conversations that are not on screen.
mod helpers;
mod histories;
// Brings back the terminals the session host kept.
mod history_edit;
mod kept_terminals;
mod layout;
mod lifecycle;
mod missing_project;
mod navigation;
mod navigator;
// The trust gate counts the folder of the threads as the app's own.
pub(crate) use navigator::threads_dir;
mod debug_panel;
mod debugging;
mod navigator_sessions;
mod overview;
mod profiles;
mod project_action_list;
mod project_actions;
mod project_card;
mod project_categories;
mod project_config;
mod project_menu;
mod project_refresh;
mod project_scripts;
pub(crate) use project_scripts::{listed_scripts, task_id};
mod project_tests;
mod projects;
mod pull_request_work;
mod push_work;
mod quick_open;
mod remote;
// The browser tabs of the window as a paired phone reaches them.
mod remote_browser;
// The start of a conversation from a paired phone, with what it can be started with.
mod remote_start;
// The words for a refused choice, which a conversation's own choices from the phone share.
pub(crate) use remote_start::refused as remote_start_refused;
mod resume_card;
// The terminal that goes on with a conversation for a paired phone.
mod remote_continuation;
pub(crate) use remote::RemoteUsage;
// The merge a paired phone asks for and what became of work on a branch.
mod remote_tasks;
pub(crate) use remote_tasks::{branch_busy, branch_problem, merge_blocker};
#[cfg(unix)]
pub(crate) use thread_tools::WORKING_LIMIT;
// The terminals a paired phone looks at.
mod remote_terminals;
mod rename;
pub(crate) use remote_terminals::shell_id;
mod beside;
mod design_pane;
mod render_git;
mod render_history;
mod render_menus;
mod render_panels;
mod render_problems;
mod render_projects;
mod safe_start;
mod search;
mod side_panel;
mod side_views;
mod snippets;
mod spotify_button;
mod stall_alert;
mod system_alert;
mod terminals;
mod thread_search;
mod thread_selection;
#[cfg(unix)]
mod thread_tools;
// The headings of the list of sessions, which fold their groups and act on them.
mod thread_groups;
// The card under the list of sessions that offers newer assistant programs.
mod session_filter;
mod settings_actions;
mod status_footer;
mod tool_servers;
mod tool_update_card;
pub(crate) use tool_servers::{ListedServer, INSTRUCTION_FILES};
mod construct;
mod editor_commands;
mod trust;
mod window_parts;
mod window_render;

pub use census::{resource_census, ResourceCensus};
use file_actions::FileActions;
use helpers::*;
pub(crate) use project_actions::{merged, shared_actions_in};
use terminals::Launch;

/// Height of the top band: the traffic lights and the title.
pub const TOOLBAR_HEIGHT: Pixels = px(48.);

/// The space the title band leaves at its left; what is placed in the band starts after it. Only macOS has its window buttons
/// there. Elsewhere they are at the right, so the band starts with the same small margin the project switcher keeps after itself.
const TITLE_BAR_INSET: Pixels = if cfg!(target_os = "macos") { px(96.) } else { px(8.) };

/// The count on the Git button: how small its digits are.
const BADGE_FONT_SIZE: Pixels = px(10.);

/// How wide the panel over the right of the editor (the terminals, the AI view) starts.
const RIGHT_PANEL_WIDTH: Pixels = px(480.);

/// How narrow the panel over the right of the editor can be dragged.
const RIGHT_PANEL_MIN_WIDTH: Pixels = px(280.);

/// The grip at the left edge of the panel over the editor, while it is dragged.
struct DraggedPanelEdge;

/// The width of the branch menu.
const MENU_WIDTH: Pixels = px(380.);

/// How tall the lists of the project menu and of the branch menu get before they scroll.
const MENU_LIST_MAX_HEIGHT: Pixels = px(320.);

/// How tall the branch list gets before it scrolls. It is taller than [`MENU_LIST_MAX_HEIGHT`] because a repository has many
/// branches; a short window still caps it.
const BRANCH_LIST_MAX_HEIGHT: Pixels = px(400.);

/// How tall the project menu's list gets before it scrolls, in a window with room for it.
const PROJECT_LIST_MAX_HEIGHT: Pixels = px(560.);

/// The line under the Git bar: the branch menu starts below it, so that it does not cover it.
const BAR_BORDER: Pixels = px(1.);

/// The space between the Git bar and the branch menu that floats under it.
pub(crate) const MENU_GAP: Pixels = px(4.);

/// How far back the co-author suggestions look, and how many people they name.
pub(crate) const RECENT_COMMITS_FOR_AUTHORS: usize = 500;
pub(crate) const CO_AUTHORS_OFFERED: usize = 12;

/// How many of the most recently changed branches the branch menu lists as recent.
const RECENT_BRANCHES: usize = 5;

/// The branches of the compare list, in its groups.
#[derive(Default)]
pub(crate) struct CompareGroups {
  pub default: Option<BranchRef>,
  pub pinned: Vec<BranchRef>,
  pub favorites: Vec<BranchRef>,
  pub recent: Vec<BranchRef>,
  pub other: Vec<BranchRef>,
}

/// How often the toolbar redraws while git reports its progress.
/// How long the fill of a finished push, pull or fetch takes to reach the right edge.
const REMOTE_FINISH: Duration = Duration::from_millis(300);

/// What the empty commit box says.
const COMMIT_PLACEHOLDER: &str = if cfg!(target_os = "macos") { "Message (⌘↩ to commit)" } else { "Message (Ctrl+Enter to commit)" };

/// How often what each project of the navigator holds is read again.
const PROJECT_STATUS_INTERVAL: Duration = Duration::from_secs(10);

const PROGRESS_INTERVAL: Duration = Duration::from_millis(150);

/// How long the pointer must rest on a file in the Explorer before it is prepared for opening, so that moving past
/// files costs nothing.
const HOVER_PREPARE_DELAY: Duration = Duration::from_millis(120);

/// How often the Git summary and the folder tree are read again while the window is open and nothing reports changes.
const REFRESH_INTERVAL: Duration = Duration::from_secs(2);

/// While the window is not the one in front, only every this many rounds of [`REFRESH_INTERVAL`] read the repository (coming back
/// to the window reads it at once).
const BACKGROUND_REFRESH_EVERY: u32 = 5;

/// While the file system's events report the changes of the project and its repository, the timer is only a slow fallback: every this
/// many rounds (half a minute) it looks at the folder tree and the refs again, and walks the working tree only once the last walk is
/// older than `refresh_gate::FALLBACK_AGE`, for what the events leave out. An idle window on an unchanged project does close to no
/// work in between.
const WATCHED_REFRESH_EVERY: u32 = 15;

/// Every this many rounds of [`REFRESH_INTERVAL`] (a minute) the panels of extensions read their service again.
const PANEL_REFRESH_EVERY: u32 = 30;

/// A routine refresh that takes at least this long (milliseconds) is written to the activity log; faster ones are not.
pub(crate) const REFRESH_NOTABLE_MS: u128 = 150;

/// Width of the sidebar when the window opens.
/// The activity log panel at the bottom: its height when opened and the range the user can drag it through.
const ACTIVITY_LOG_HEIGHT: Pixels = px(280.);
const ACTIVITY_LOG_MIN_HEIGHT: Pixels = px(120.);
const ACTIVITY_LOG_MAX_HEIGHT: Pixels = px(720.);

/// Width of the left rail, including its separator from the workspace content.
const PROJECT_RAIL_WIDTH: Rems = rems(3.5);

/// The grip at the top edge of the activity log panel, while it is dragged.
struct DraggedLogEdge;

/// Indentation of each tree level: a child's arrow sits a little right of its parent's, not a full arrow's width.
const INDENT: Rems = rems(0.75);

/// The views of the sidebar, in activity-bar order.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum SidebarTab {
  #[default]
  Explorer,
  Search,
  Git,
  Extensions,
  /// A view that an extension adds (`Workspace::contributed_tab` says which).
  Contributed,
}

impl SidebarTab {
  /// Choose the default icon for the sidebar tab in the activity rail.
  fn icon(self) -> Icon {
    match self {
      SidebarTab::Explorer => Icon::empty().path("icons/folder-tree.svg"),
      SidebarTab::Search => Icon::new(IconName::Search),
      SidebarTab::Git => Icon::empty().path("icons/git-branch.svg"),
      SidebarTab::Extensions => Icon::empty().path("icons/blocks.svg"),
      SidebarTab::Contributed => Icon::empty().path("icons/package.svg"),
    }
  }

  /// Provide the sidebar tab's name for user-facing controls.
  fn label(self) -> &'static str {
    match self {
      SidebarTab::Explorer => tr("workspaceExplorer"),
      SidebarTab::Search => tr("commonSearch"),
      SidebarTab::Git => "Git",
      SidebarTab::Extensions => tr("commonExtensions"),
      SidebarTab::Contributed => tr("workspaceExtension"),
    }
  }
}

/// What the navigator shows beside a project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ProjectStatus {
  /// Files with uncommitted changes.
  changed: usize,
  /// Commits are waiting to be pushed.
  push: bool,
}

/// A push, pull or fetch that is running: what the toolbar button says, and the last progress line git reported.
struct RemoteWork {
  /// The project the work belongs to: the window may show another one by the time it ends.
  root: PathBuf,
  progress: Arc<Mutex<String>>,
  /// How far the work is, in thousandths, from the percentages git reports; it never goes back.
  fraction: Arc<AtomicU32>,
  started: std::time::Instant,
  /// Stops the `git` program the work is running.
  cancel: ws_git::CancelToken,
  /// The work on the job board, which tracks its progress and how it ended.
  job: crate::job_board::JobId,
}

/// Progress for the clone owned by this window, even when another project is selected.
struct CloneWork {
  root: PathBuf,
  progress: Arc<Mutex<String>>,
  fraction: Arc<AtomicU32>,
}

impl RemoteWork {
  /// How much of the button the fill covers: what git reported, or the slow creep forward while git says nothing (it connects, or
  /// there is nothing to transfer). The creep never passes 90% on its own.
  fn shown(&self) -> f32 {
    let creep = 0.9 * (1. - (-self.started.elapsed().as_secs_f32() / 3.).exp());
    (self.fraction.load(Ordering::Relaxed) as f32 / 1000.).max(creep).clamp(0., 1.)
  }
}

/// What a host refused, for the warning an account shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum IssueKind {
  Push,
  PullRequests,
  Workflows,
}

/// The views of the Git tab: the files to commit, a comparison with another branch, and the graph of commits.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum GitView {
  #[default]
  Changes,
  History,
  Graph,
}

/// Which side of a comparison the History list shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CompareSide {
  /// Commits of the other branch that the current one does not have.
  Behind,
  /// Commits of the current branch that the other one does not have.
  Ahead,
}

/// The History list compared with another branch ("Select Branch to Compare…").
struct CompareView {
  branch: String,
  side: CompareSide,
  /// The commits of both sides; `None` while they are being read.
  found: Option<Comparison>,
  /// How many commits of each side are asked for.
  limit: usize,
  /// A further page is being read; the commits already found stay on screen meanwhile.
  loading_more: bool,
}

/// How many commits the History view loads at first, and loads more of each time the button at the end of the list is pressed.
const HISTORY_PAGE: usize = 50;

/// How long the window must rest before its place is written.
const WINDOW_SAVE_DELAY: Duration = Duration::from_millis(500);

/// One window: the title bar, the sidebar on the left and the open project on the right.
pub struct Workspace {
  /// The profile this window shows: its projects, settings and accounts.
  profile: Profile,
  projects: ProjectList,
  /// The settings of the profile, shared by its windows.
  settings: Entity<SettingsModel>,
  git: Option<Summary>,
  /// Git status by absolute path, shared by the Explorer and the editable groups.
  file_status: Rc<HashMap<PathBuf, ws_git::ChangeKind>>,
  expanded: HashSet<PathBuf>,
  rows: Vec<explorer::Row>,
  /// Where the repositories of the folders added to the window stand.
  folder_states: Vec<folders::FolderState>,
  selected_entry: Option<PathBuf>,
  /// Entries picked together with Shift or Command; empty while a single entry is selected.
  explorer_selection: HashSet<PathBuf>,
  /// Where a Shift range starts.
  selection_anchor: Option<PathBuf>,
  /// The changed file whose diff is open, relative to the repository.
  selected_change: Option<PathBuf>,
  /// What the projects that are not on screen showed, and the commit messages typed for them.
  retained: Retained<ProjectView>,
  /// The view the sidebar shows.
  /// Whether the selected view is visible beside the editor in this window.
  sidebar_visible: bool,
  /// Zen Mode: only the editor and the terminals are drawn.
  zen: bool,
  sidebar_tab: SidebarTab,
  /// The views the user added to the tab row of the side panel with the plus button, in the order they were opened.
  pane_tabs: Vec<render_panels::PaneTab>,
  /// The terminals were chosen as a tab of the side panel's row: they fill the area under that row, which stays on screen.
  terminal_pane_tab: bool,
  /// The simulator's device list was chosen from the plus button: with two editors shown it takes the second one's place.
  device_pane: bool,
  /// What had a tab when the devices got theirs.
  device_before: std::collections::HashSet<EntityId>,
  /// The screen of the iOS simulator that was chosen in the device list, while it is shown.
  device_screen: Option<(Entity<crate::device_screen::DeviceScreen>, Subscription)>,
  /// The device beside the first one, while two are shown.
  device_second: Option<(Entity<crate::device_screen::DeviceScreen>, Subscription)>,
  /// Two devices stand side by side; the empty half lists the devices to choose from.
  device_split: bool,
  /// Asks the assistants once, shortly after the window opens.
  _usage: Task<()>,
  /// The last question put about each account.
  _usage_asks: HashMap<crate::agent_accounts::Key, Task<()>>,
  /// The accounts the user was asked about for being close to their 5-hour limit, so that each filling up asks once.
  limit_warned: std::collections::HashSet<crate::agent_accounts::Key>,
  /// The accounts whose used up limit the system was already told about.
  limit_quiet: crate::limit_quiet::LimitQuiet<crate::agent_accounts::Key>,
  /// The window of this workspace, for what a new figure has to show in it.
  window_handle: gpui_kit::AnyWindowHandle,
  /// Reads the names again; a newer reading replaces it.
  _account_names: Task<()>,
  /// The session logs the Usage page has read, kept so that it shows at once the next time.
  usage_logs: std::sync::Arc<std::sync::Mutex<ws_conversation::Cache>>,
  /// The file in the Explorer the pointer is on.
  hovered_file: Option<PathBuf>,
  hovered_folder: Option<(PathBuf, usize)>,
  focus_handle: FocusHandle,
  _setup_subscription: Option<Subscription>,
  /// Keeps clone requests connected while the setup dialog is open.
  _clone_subscription: Option<Subscription>,
  /// Keeps the clone and its redraw ticker alive after the dialog closes.
  clone_task: Option<Task<()>>,
  /// The project and progress of the clone currently owned by this window.
  clone_work: Option<CloneWork>,
  _dialog_subscription: Option<Subscription>,
  /// Keeps the palette's starred commands saved while it is open.
  _favorite_subscription: Option<Subscription>,
  /// Retains the active reference query until it returns or is replaced.
  references_task: Option<Task<()>>,
  /// The application's Settings, which take the main area the same way while they are open.
  app_settings: Option<Entity<SettingsWindow>>,
  /// The scroll position of the folder tree.
  explorer_scroll: UniformListScrollHandle,
  search_open: bool,
  /// The Explorer shows the project search, with its replace and filter fields, in place of the file tree.
  explorer_search: bool,
  search_state: Entity<InputState>,
  search_subscriptions: Vec<Subscription>,
  search_replace: Entity<InputState>,
  search_include: Entity<InputState>,
  search_exclude: Entity<InputState>,
  search_options: project_search::Options,
  search_show_replace: bool,
  search_preserve_case: bool,
  search_occurrences: usize,
  search_files: usize,
  search_error: Option<SharedString>,
  replacement_task: Option<Task<()>>,
  search_collapsed: HashSet<PathBuf>,
  search_results: Vec<project_search::Match>,
  search_scroll: UniformListScrollHandle,
  search_task: Option<Task<()>>,
  /// The running project search on the job board, if any.
  search_cancellation: Option<crate::job_board::JobId>,
  /// Background jobs that can be stopped and must not outlive the window.
  jobs: crate::job_board::JobBoard,
  search_epoch: u64,
  /// The changed files left out of the next commit.
  excluded: HashSet<PathBuf>,
  /// The changed files chosen together in the Changes list (⌘-click, ⇧-click), and where a ⇧-click range starts.
  chosen_changes: HashSet<PathBuf>,
  choice_anchor: Option<PathBuf>,
  /// The window of a new conversation has the main area, with the message typed into it.
  composer: Option<composer::Composer>,
  /// The video played over the window.
  video_preview: Option<video_preview::VideoPreview>,
  composer_input: Entity<TextareaState>,
  /// What is attached to the message of a new conversation, in the order of its marks.
  composer_attachments: Vec<PathBuf>,
  /// Which of them had their mark in the message at its last change; one that loses its mark is taken away.
  composer_marked: Vec<PathBuf>,
  /// The long pastes behind the marks in the box of a new conversation (see `pasted.rs`).
  composer_pasted: Vec<String>,
  /// The issue or pull request added to the message of a new conversation.
  composer_context: Option<ws_conversation::TaskContext>,
  /// The first message the user agreed to send although it brings much along.
  confirmed_large: Option<String>,
  /// Reads how much the message of a new conversation would bring along, before the conversation starts.
  measuring: Option<Task<()>>,
  /// The messages for new conversations that were not sent yet, listed as drafts until they start a conversation.
  thread_drafts: Vec<ws_conversation::ThreadDraft>,
  /// The draft that was in the box when the window of a new conversation gave way to another page; the Activity button goes back to it.
  left_draft: Option<String>,
  /// The drafts whose files are out of date, and the task that writes them once typing pauses.
  unsaved_drafts: HashSet<String>,
  draft_writer: Option<Task<()>>,
  /// The field that filters the models in the card of the model button of the new conversation.
  composer_model_search: Entity<InputState>,
  /// The conversations with assistants, the latest saved first, and the one on screen.
  chats: Vec<Entity<crate::chat::Chat>>,
  shown_chat: Option<Entity<crate::chat::Chat>>,
  /// The threads picked together in the sessions list, and where a range starts.
  picked: thread_selection::Picked,
  /// What lasts as long as the window: following the shown conversation and ending assistants on quit.
  _chat_subscriptions: Vec<Subscription>,
  /// What listens to each listed conversation, dropped with it so that deleted ones leave nothing behind.
  chat_listeners: HashMap<EntityId, [Subscription; 2]>,
  /// Takes in what other running apps save about conversations.
  chat_sync: chat_sync::ChatSync,
  /// Looks at the schedule of the automations once a minute.
  _automations: Option<Task<()>>,
  /// The Automations page takes the main area.
  automations_open: bool,
  /// That page, made when it is first shown: its search field needs a window.
  automations_page: Option<Entity<crate::automations_page::AutomationsPage>>,
  /// The conversation of the run shown in the panel at the right of that page.
  run_panel: Option<Entity<crate::chat::Chat>>,
  /// The Inbox takes the main area.
  inbox_open: bool,
  /// Made at the first look for new items, so that the rail can mark them before the page was opened.
  inbox_page: Option<Entity<crate::inbox::InboxPage>>,
  /// Redraws the rail's mark with the page, and does what the page asks for.
  _inbox: Vec<Subscription>,
  /// Looks for new items now and then.
  _inbox_watch: Option<Task<()>>,
  /// The log of the notification center as it was last read.
  feed: ws_storage::Feed,
  /// Whether that log's list is open under its button.
  feed_open: bool,
  /// How many of the first entries were new when the list was opened.
  feed_fresh: usize,
  /// The search field over the column of projects and threads.
  navigator_search: Entity<InputState>,
  /// The lowercased transcripts that field looks through, kept while it holds a word.
  thread_search: thread_search::ThreadSearch,
  /// The project menu under the folders button of the title band is open.
  projects_menu_open: bool,
  /// Where the button of the project menu was last laid out, which the menu is placed under.
  projects_menu_bounds: Rc<Cell<Bounds<Pixels>>>,
  /// The same for the funnel of the thread column, which opens the same menu under itself.
  projects_menu_column_bounds: Rc<Cell<Bounds<Pixels>>>,
  /// Whether the open menu belongs to the funnel of the thread column rather than the button of the title band.
  projects_menu_from_column: bool,
  /// The search field of the project menu.
  project_filter: Entity<InputState>,
  /// The projects with uncommitted changes, which the menu of the title band marks. It is kept between openings, so the marks
  /// are there at once while they are read again.
  projects_with_changes: HashSet<PathBuf>,
  /// The reads of that state, one per project; opening the menu again replaces them.
  _projects_changes_reads: Vec<Task<()>>,
  /// The projects the sessions of that column are narrowed to, in the order they were chosen; empty lists every project.
  navigator_project_filter: Vec<PathBuf>,
  /// The statuses the sessions of that column are narrowed to; empty lists every status.
  navigator_statuses: HashSet<ws_conversation::Status>,
  /// How long ago a listed thread may have begun.
  navigator_period: session_filter::Period,
  /// The assistants whose threads the user took out of the list.
  navigator_hidden_providers: HashSet<String>,
  /// Whether the list of threads shows the archived conversations instead of the active ones.
  navigator_archived: bool,
  /// How many done threads have a row; *Show more* raises it.
  navigator_done_limit: usize,
  /// The last change of a conversation's place, offered in a notification to be taken back for a few seconds.
  navigator_undo: Option<navigator::Undo>,
  _navigator_undo_expiry: Option<Task<()>>,
  /// The branch of each open project that is not the one shown.
  project_branches: HashMap<PathBuf, String>,
  /// The commit box: the first line is the summary, the rest the description.
  commit_message: Entity<TextareaState>,
  /// The changed files are grouped under their folders.
  git_tree: bool,
  /// The commits whose files were opened in the graph.
  commit_files: HashMap<String, graph_section::CommitFiles>,
  /// Lines added and removed per changed file, and when they were counted.
  line_counts: HashMap<PathBuf, (usize, usize)>,
  line_counts_read: Option<Instant>,
  /// A commit is being made.
  committing: bool,
  /// What the config folder of the open project says.
  project_config: ws_storage::ProjectConfig,
  /// The number of the last read of the Git status and folder tree that was started, and of the last one whose result is shown: an older
  /// read that ends after a newer one is dropped, so a stale status never replaces a fresh one.
  refresh_started: u64,
  /// The project of the last full read that was started, and when: a routine refresh walks the working tree only when this is old.
  full_read: Option<(PathBuf, Instant)>,
  /// Keeps one repository read in flight; later requests wait as one follow-up.
  refresh_gate: crate::refresh_gate::RefreshGate<(PathBuf, ScrollStrategy)>,
  refresh_shown: u64,
  /// A return to this window that is being timed, only during a measurement.
  returned: Option<crate::return_trace::Return>,
  /// The refresh epoch that ends the changes-list loader after operations such as switching branches.
  settling: Option<u64>,
  discarding: bool,
  /// The view of the Git tab, the commits it lists, the one chosen and the view of it in the main area.
  git_view: GitView,
  history: Vec<CommitInfo>,
  /// The branch the History list is compared with, if one was chosen.
  compare: Option<CompareView>,
  /// The branches the field offers while it is open; `None` while they are being read.
  compare_choices: Option<Result<BranchChoices, SharedString>>,
  /// Owns the read for the open branch picker so a newer request can replace it.
  compare_choices_task: Option<Task<()>>,
  /// What would make the branches readable again, when they could not be read because HEAD names a missing branch.
  head_repair: Option<ws_git::HeadRepair>,
  /// The repair that is running.
  head_repair_task: Option<Task<()>>,
  compare_open: bool,
  compare_filter: Entity<InputState>,
  compare_epoch: u64,
  /// Counts the reads of the branch list, so an older one is not shown.
  compare_choices_epoch: u64,
  /// A branch is being merged into the current one.
  merge_task: Option<Task<()>>,
  stash_task: Option<Task<()>>,
  stage_task: Option<Task<()>>,
  merge_dialog: Option<(PathBuf, Entity<MergeDialog>, Subscription)>,
  selected_commit: Option<String>,
  /// A file of the shown commit was clicked last, so its row is highlighted instead of the commit's.
  commit_file_chosen: bool,
  commit_view: Entity<CommitView>,
  /// The changes of the chosen file of the Changes view, shown in the main area.
  change_view: Entity<ChangeView>,
  all_changes: Entity<AllChanges>,
  all_changes_open: bool,
  /// Which read of the history the listed commits belong to.
  history_epoch: u64,
  /// What `ws_git::history_stamp` said at the last refresh: the History list is read again when it changes.
  history_stamp: Option<String>,
  /// The project, page size and stamp the commits in `history` were read at: switching to History again reads nothing while they match.
  history_loaded: Option<(PathBuf, usize, String)>,
  /// Whether the commits are being read, so that the History list shows a loader.
  history_loading: bool,
  /// The History view lists only the commits the remote does not have.
  history_unpushed_only: bool,
  /// The History list as drawn, rebuilt when `history` or the search changes.
  history_list: graph_section::HistoryList,
  /// Why the last read of the commits failed; the list shown is the one before it.
  history_error: Option<SharedString>,
  /// The branch being switched to, while the switch runs: the branch button, the changes and the commits show a loader until it is done.
  switching_branch: Option<String>,
  /// Reads whether the project of a new conversation has to be put on its main branch.
  main_branch_task: Option<Task<()>>,
  /// How many commits the History view asks for now, and its scroll position (to load more near the end).
  history_limit: usize,
  history_scroll: ScrollHandle,
  /// The keyboard goes to the Changes or the History list when it is clicked, so that ↑ and ↓ choose a row.
  changes_focus: FocusHandle,
  history_focus: FocusHandle,
  /// The scroll position of the list in the branch menu, which has a scrollbar strip of its own.
  branch_scroll: ScrollHandle,
  /// The scroll position of the branches under the compare field, which have a scrollbar strip of their own.
  compare_scroll: ScrollHandle,
  changes_scroll: VirtualListScrollHandle,
  /// The scroll position of the thread list beside the rail, shared with its scrollbar.
  navigator_scroll: ScrollHandle,
  /// Keeps the glide to the top alive until it finishes or the user scrolls again.
  navigator_glide: Option<Task<()>>,
  /// Row sizes of the virtualized Changes list.
  change_sizes: RefCell<Rc<Vec<Size<Pixels>>>>,
  /// Makes the open project's index ready in the background; a newer project replaces (cancels) it.
  index_task: Task<()>,
  /// The window is the one in front, and what the Repository menu said last.
  window_active: bool,
  menu_host: Option<String>,
  /// The profiles the Profiles menu lists now.
  menu_profiles: Vec<Profile>,
  /// The terminals fill the main area (the right part of the window) in place of the editor.
  /// The Problems panel is open under the editor.
  problems_open: bool,
  /// The debugging session and its panel, while there is one.
  debugging: Option<debugging::Debugging>,
  /// The activity log panel at the bottom of the window (the debug button), while it is open, with what hears its close button.
  activity_log: Option<(Entity<crate::activity_panel::ActivityLog>, Subscription)>,
  /// How tall the activity log panel is, as the user dragged it.
  activity_log_height: Pixels,
  terminal_open: bool,
  /// The terminal drawer under a conversation is open. It belongs to the window, so every conversation shows it.
  drawer_open: bool,
  /// The panel at the right of each conversation and new message that had one.
  side_panels: HashMap<side_panel::SideOwner, side_panel::SidePanel>,
  /// The terminal drawer under a conversation takes the whole height, until it is restored or hidden.
  drawer_maximized: bool,
  terminal_place: TerminalPlace,
  /// The computer's own terminal (in the home folder, not the project's) is on screen.
  system_terminal: bool,
  /// How wide the panel over the right of the editor is, as the user dragged it.
  right_panel_width: Pixels,
  split_open: bool,
  /// The first group is widened while two are shown, so the second one is narrow.
  split_expanded: bool,
  /// The second group has the whole area and the first one's column is closed.
  split_maximized: bool,
  /// The first editor group has the whole area, and the second one is put away while it lasts.
  first_maximized: bool,
  /// When the terminals and the devices are both in the second group: whether the devices are the one on screen.
  second_device_active: bool,
  /// The search field over the commits of the Graph view.
  history_filter: Entity<InputState>,
  /// What each project holds, read in the background for the navigator.
  project_status: HashMap<PathBuf, ProjectStatus>,
  /// When they were last read.
  project_status_read: Option<Instant>,
  /// Projects whose badge was slow to read, and until when each is left alone.
  badge_holds: HashMap<PathBuf, Instant>,
  /// Lets one round of reading the open projects, and one count of changed lines, run at a time.
  project_status_gate: crate::refresh_gate::RefreshGate<()>,
  line_counts_gate: crate::refresh_gate::RefreshGate<()>,
  /// Own the active commit message job so closing the workspace cancels it.
  commit_generation: Option<commit_box::CommitGeneration>,
  /// The conversations whose work is being committed to a branch or pushed, by id, with the job.
  branch_jobs: HashMap<String, Task<()>>,
  /// What the conversations' work reported and the user has not closed yet.
  chat_notices: chat_notices::ChatNotices,
  /// The move of a conversation's issue that is on its way to the hosting service, by conversation.
  issue_jobs: HashMap<String, Task<()>>,
  /// The moves that did not get through and wait to be tried again, by conversation.
  issue_holds: HashMap<String, issue_stages::IssueHold>,
  /// The retries of closing solved issues, by conversation. Kept apart from the stages, which fail and recover on their own.
  report_holds: HashMap<String, issue_stages::IssueHold>,
  /// The conversations whose work is on its way back into the folder, with a message waiting for it.
  returning_work: HashSet<String>,
  /// The move of work between threads that waits for conflicts to be resolved.
  combining: Option<combine_threads::PendingMove>,
  /// Tells apart what the conversations of each folder change in it.
  folder_claims: HashMap<PathBuf, folder_claims::FolderClaims>,
  /// Looks for pushed branches that were merged on the remote; `None` while nothing is looked for.
  merge_check: Option<Task<()>>,
  /// How the folders and pull requests stand against `origin` (see `base_state.rs`).
  base_checks: base_state::BaseChecks,
  /// When the remote was last asked for that.
  merge_checked: Option<Instant>,
  /// Finds a branch name for each conversation that has none; `None` while all have one.
  /// The push, pull or fetch that is running.
  remote_work: Option<RemoteWork>,
  /// Owns the active remote operation and its progress ticker.
  remote_task: Option<Task<()>>,
  /// The fetches that follow a push whose result is not shown by what is known here yet, one for each project.
  tracking_refreshes: HashMap<PathBuf, (crate::job_board::JobId, Task<()>)>,
  /// Projects whose remote information could not be refreshed, or whose last push has an unknown result.
  stale_remotes: HashSet<PathBuf>,
  /// A finished push, pull or fetch whose fill is still running out to the right: where it stood, and which run it was.
  remote_finish: Option<(f32, usize, PathBuf)>,
  remote_runs: usize,
  /// The branch menu is open, with the local branches it lists and the field that filters them.
  branch_menu_open: bool,
  /// Where the branch button is in the window, so that its menu can reach from the button's bottom to the window's.
  branch_trigger_bounds: Rc<Cell<Bounds<Pixels>>>,
  /// Where the branch button under a new conversation's message box is, and whether the open menu hangs from that one.
  composer_branch_bounds: Rc<Cell<Bounds<Pixels>>>,
  branch_menu_at_composer: bool,
  /// The right edge of the side panel as it was last laid out, which the line in the title band follows.
  sidebar_edge: Rc<Cell<Pixels>>,
  /// The left edge of the second editor group, measured while two are shown, where its strip starts in the title band.
  split_edge: Rc<Cell<Pixels>>,
  branches: Vec<ws_git::BranchEntry>,
  branch_filter: Entity<InputState>,
  /// Narrows the list of changed files by name.
  changes_filter: Entity<InputState>,
  /// The Extensions view of the sidebar.
  extensions_panel: Entity<extensions::ExtensionsPanel>,
  /// The page of the extension chosen in the Extensions view.
  extension_page: Entity<extensions::ExtensionPage>,
  /// The views that switched-on extensions with their own code add, and which one the sidebar shows.
  contributed: Vec<extension_views::ContributedView>,
  contributed_tab: Option<String>,
  /// The page of the Spotify player takes the main area.
  spotify_open: bool,
  /// That page, made when it is first shown.
  spotify_page: Option<Entity<ws_spotify::SpotifyPage>>,
  /// The Spotify player, which keeps playing while its page is not shown.
  spotify: Entity<ws_spotify::Spotify>,
  /// Writes where the window is once it has stopped moving or resizing; a newer change replaces (cancels) the pending write.
  window_save: Task<()>,
  /// The latest placement, written at once when the window closes or the app quits, so that a move right before a restart is not lost.
  placement: Rc<Cell<Option<WindowPlacement>>>,
  _window_bounds: Subscription,
  _placement_on_quit: Subscription,
  /// Shows what the backup service reports in this window.
  _backup_events: Option<Subscription>,
  _placement_on_close: Subscription,
  _commit_subscriptions: Vec<Subscription>,
  _settings_subscriptions: Vec<Subscription>,
  _appearance: Subscription,
  _activation: Subscription,
  /// Repaints the window when the editor changes: the status bar shows the cursor.
  _editor: Subscription,
  /// Selects in the sidebar what the editor area shows.
  _active_tab: Subscription,
  /// Opens the file a ⌘-click on a name led to.
  _open_location: Subscription,
  _buffer_edited: Subscription,
  /// Shows a clicked step of the path above the text in the Explorer.
  _breadcrumb: Subscription,
  /// Opens Settings when a notice of the main editor group asks for the language servers.
  _language_settings: Subscription,
  /// Explains why ⌘-click found nothing when language servers are not approved or not found.
  _language_hint: Subscription,
  _refresh_task: Task<()>,
  /// The open project's changes, the repository's too, arrive as events.
  watched: bool,
  /// A check for projects whose folder was deleted is running.
  syncing: bool,
  /// The listed projects whose folder is gone, found by the last check; they stay listed, and opening one says so.
  missing_projects: HashSet<PathBuf>,
  /// A missing project is being cloned again.
  recovering: bool,
  dock: Entity<DockArea>,
  editor_panel: Entity<EditorPanel>,
  split_editor: Option<Entity<EditorPanel>>,
  split_focused: bool,
  /// Takes the keyboard back when the focused element leaves the screen: without a focused element, commands and shortcuts
  /// start above the window's view and never reach it.
  _focus_lost: Subscription,
  _primary_editor_focus: Subscription,
  split_subscriptions: Vec<Subscription>,
  editor_saves: HashMap<PathBuf, Task<()>>,
  /// Each edited file has at most one pending autosave timer.
  editor_autosaves: HashMap<PathBuf, Task<()>>,
  editor_formats: HashMap<PathBuf, Task<()>>,
  save_dialog_task: Option<Task<()>>,
  file_actions: FileActions,
  /// The shells of every project that has been opened, in tabs and split panes, kept alive while another project is shown.
  terminal_tabs: HashMap<PathBuf, Arrangement<Entity<Terminal>>>,
  script_runs: HashMap<project_scripts::ScriptKey, project_scripts::ScriptRun>,
  scripts_discovery: Option<Task<()>>,
  /// The local servers of the project whose card is on screen, and the task that keeps looking for them.
  servers: Vec<ws_process::Server>,
  /// The ports whose servers are being stopped.
  stopping_servers: HashSet<u16>,
  _servers: Task<()>,
  /// Counts the changed lines shown on the rows of the sessions list.
  _list_changes: Task<()>,
  /// The commands of each project's `tasks.json`, as last read for its card.
  shared_actions: HashMap<PathBuf, Vec<ws_storage::ProjectAction>>,
  /// Counts the changed lines for the card on screen; replaced when another card opens.
  card_changes: Option<Task<()>>,
  /// Whether the footer's usage popover is open.
  footer_usage: bool,
  /// Whether the usage popover of the Automations page is open.
  automation_usage: bool,
  /// The words the accounts in the usage popover are searched by.
  account_filter: Entity<InputState>,
  /// The branch read for the composer's card, with the project it was read in.
  composer_checked_out: Option<(PathBuf, Option<SharedString>)>,
  /// The authors the commit menu offers as co-authors, read when the history moves so that opening the menu reads nothing.
  recent_authors: Vec<(String, String)>,
  /// The pages of the panels, the drawer and the second editor group.
  browsers: Vec<browser_pane::BrowserTab>,
  /// The tab each conversation's assistant used last, by conversation id.
  agent_tabs: std::collections::HashMap<String, EntityId>,
  /// The page on screen in the drawer.
  drawer_browser: Option<EntityId>,
  /// The page chosen in the second editor group; `None` while its terminal or devices are chosen.
  split_browser: Option<EntityId>,
  /// The shells of the panels at the right.
  side_shells: Vec<side_panel::SideShell>,
  /// Folders whose terminals kept by the session host were already brought back. The host exists on Unix only.
  #[cfg(unix)]
  adopted_terminals: std::collections::HashSet<PathBuf>,
  /// The projects whose kept terminals are being looked for.
  kept_discoveries: HashMap<PathBuf, kept_terminals::KeptDiscovery>,
  /// The changes and the code shown inside the panel at the right.
  side_views: side_views::SideViews,
  /// What follows each terminal pane. An entry goes with its pane: a focus listener would otherwise stay with the window for good.
  terminal_subscriptions: HashMap<EntityId, Vec<Subscription>>,
  /// The welcome screen is drawn instead of the workspace.
  welcome_open: bool,
}

impl Workspace {
  /// Where new projects go: the chosen folder, else next to the open project, else home.
  fn new_project_dir(&self, cx: &App) -> PathBuf {
    self
      .settings
      .read(cx)
      .preferences
      .projects_dir
      .clone()
      .or_else(|| self.projects.active.as_ref().and_then(|path| path.parent()).map(PathBuf::from))
      .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
      .unwrap_or_default()
  }
}

/// The drag of a project tab shows nothing of its own.
struct NoDragPreview;

impl Render for NoDragPreview {
  /// Provide an empty drag entity when the project uses its own drag feedback.
  fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
    div()
  }
}
