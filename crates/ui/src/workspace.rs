//! Owns a profile window's project, editor, terminal, Git, and settings state and routes its actions.

use crate::line_comments::CommentMode;
use crate::line_edits::{Direction as LineDirection, Operation as LineOperation};
use crate::{
  all_changes::{AllChanges, OpenChangedFile},
  change_view::ChangeView,
  commit_settings::{CommitSettings, CommitSettingsSaved},
  commit_view::CommitView,
  components::{avatar_look, display_path, strip, strip_tab, tab_close, CenteredModal as _},
  connect_account::{AccountConnected, ConnectAccount},
  connections::{credentials_for_repository, describe, AccountsList},
  editor::{ActiveTab, BreadcrumbClicked, BufferEdited, EditorPanel, FileLocation, FileLocationCommand, LanguageHint, OpenLocation},
  explorer, extensions,
  mention_picker::{MentionChoice, MentionPicker, ProjectsChosen},
  merge_dialog::{MergeDialog, MergeEvent},
  profiles::ProfileManager,
  project_manager::ProjectManager,
  project_search,
  project_settings::{AppearanceChosen, HostedRepository, ProjectSettings, ProjectSettingsEvent, RenamedRemote},
  project_setup::{CloneRequested, ProjectReady, ProjectSetup},
  pull_request::{PullRequestEvent, PullRequestForm, PullRequestTarget},
  settings::{extension_activity_ids, settings_for, SettingsModel, PRIMARY_ACTIVITY_ITEMS},
  settings_window::SettingsWindow,
  terminal::{Terminal, TerminalActivityChanged, TerminalExited, TerminalJobFinished},
  terminal_layout::{Arrangement, Direction, Node},
  theme::{apply_theme, colors, FONT_SIZE, FONT_SIZE_SM, FONT_SIZE_XS},
  updates::{AppUpdate, UpdatePanel},
  AddLineComment, AddProfile, AddProject, CheckForUpdates, ClearBuffer, ClosePane, CloseTab, CutEditorText, DeleteLine, DuplicateLineDown,
  DuplicateLineUp, EditProfiles, EnableProjectLanguageServers, FindInFile, LogOutProfile, MentionProjects, MoveLineDown, MoveLineUp, NewTerminal,
  OpenSettings, RemoveLineComment, ReplaceInFile, RevokeProjectTrust, SearchProject, SelectNextOccurrence, SplitDown, SplitRight, ToggleAllChanges,
  ToggleBlockComment, ToggleLineComment, ToggleProjectSettings, ToggleTerminal, TrustProject, ViewOnHost,
};
use crate::{
  job_scope::{self, Draft},
  project_state::Retained,
};
use crate::{ToggleBottomTerminal, ToggleFullTerminal, ToggleSidebar};
use gpui_kit::{base::Selectable as _, prelude::FluentBuilder as _};
use gpui_kit::{
  component::{
    button::{Button, ButtonCustomVariant, ButtonVariant, ButtonVariants as _},
    checkbox::Checkbox,
    dock::{panel_handle, DockArea, DockLayout, DockSkin},
    empty::{Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle},
    h_flex,
    input::{Input, InputEvent, InputState, TextareaState},
    kbd::Kbd,
    label::Label,
    menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenuItem},
    notification::Notification,
    popover::Popover,
    resizable::{h_resizable, resizable_panel, v_resizable},
    scroll::{ScrollableElement as _, Scrollbar, ScrollbarAxis, ScrollbarMode},
    spinner::Spinner,
    status_bar::StatusBar,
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
    atomic::{AtomicBool, AtomicU32, Ordering},
    Arc, Mutex,
  },
  time::{Duration, Instant},
};
use ws_git::{BranchChoices, BranchRef, CommitInfo, Comparison, Summary};
use ws_hosting::{Connection, PullRequest, RepoRef, TokenStore as _};
use ws_storage::TerminalDock as TerminalPlace;
use ws_storage::{Category, ProcessKind, Profile, Project, ProjectList, WindowMode, WindowPlacement};

mod accounts;
mod branches;
mod changes;
mod command_palette;
mod commit;
/// The commit box's AI message generation.
mod commit_box;
mod commit_graph;
mod editor_save;
mod editor_split;
mod entries;
mod extension_views;
mod file_actions;
mod git;
mod git_maintenance;
mod patches;
mod templates;
// The reflog and the signing dialog.
mod backup_actions;
mod backup_restore;
mod git_tools;
mod helpers;
mod history_edit;
mod layout;
mod lifecycle;
mod missing_project;
mod navigation;
mod profiles;
mod project_categories;
mod project_config;
mod project_identity;
mod project_refresh;
mod project_scripts;
mod projects;
mod quick_open;
mod render_git;
mod render_history;
mod render_menus;
mod render_panels;
mod render_problems;
mod render_projects;
mod safe_start;
mod search;
mod snippets;
mod terminal_restore;
mod terminals;
mod trust;
mod worktrees;

use file_actions::FileActions;
use helpers::*;
use terminals::Launch;

/// Height of the top band: the traffic lights and the title.
pub const TOOLBAR_HEIGHT: Pixels = px(40.);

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

/// The width of the project menu: wider, as each project also shows what is waiting in it.
const PROJECT_MENU_WIDTH: Pixels = px(380.);

/// How tall the lists of the project menu and of the branch menu get before they scroll.
const MENU_LIST_MAX_HEIGHT: Pixels = px(320.);

/// How tall the branch list gets before it scrolls. It is taller than the project menu's lists because a repository has many
/// branches; a short window still caps it.
const BRANCH_LIST_MAX_HEIGHT: Pixels = px(560.);

/// The line under the Git bar: the branch menu starts below it, so that it does not cover it.
const BAR_BORDER: Pixels = px(1.);

/// The space between the Git bar and the branch menu that floats under it.
const MENU_GAP: Pixels = px(4.);

/// How many of the most recently changed branches the branch menu lists as recent.
const RECENT_BRANCHES: usize = 5;

/// The branches of the compare list, in its groups.
#[derive(Default)]
pub(crate) struct CompareGroups {
  pub default: Option<BranchRef>,
  pub favorites: Vec<BranchRef>,
  pub recent: Vec<BranchRef>,
  pub other: Vec<BranchRef>,
}

/// How often the toolbar redraws while git reports its progress.
/// How long the fill of a finished push, pull or fetch takes to reach the right edge.
const REMOTE_FINISH: Duration = Duration::from_millis(300);

/// How often the terminal's activity dot fades once while a command runs, and how long that fade lasts. Rare on purpose: it only shows that
/// the work goes on, and nothing redraws between the fades.
const TERMINAL_PULSE_INTERVAL: Duration = Duration::from_secs(10);
const TERMINAL_PULSE: Duration = Duration::from_millis(1200);

/// One blink of the terminal icon on a project's tab.
const TERMINAL_BLINK: Duration = Duration::from_millis(1400);
const PROGRESS_INTERVAL: Duration = Duration::from_millis(150);

/// How long the pointer must rest on a file in the Explorer before it is prepared for opening, so that moving past
/// files costs nothing.
const HOVER_PREPARE_DELAY: Duration = Duration::from_millis(120);

/// How often the Git summary and the folder tree are read again while the window is open.
const REFRESH_INTERVAL: Duration = Duration::from_secs(2);

/// While the window is not the one in front, only every this many rounds of [`REFRESH_INTERVAL`] read the repository (coming back
/// to the window reads it at once).
const BACKGROUND_REFRESH_EVERY: u32 = 5;

/// Every this many rounds of [`REFRESH_INTERVAL`] (a minute) the panels of extensions read their service again.
const PANEL_REFRESH_EVERY: u32 = 30;

/// A routine refresh that takes at least this long (milliseconds) is written to the activity log; faster ones are not.
pub(crate) const REFRESH_NOTABLE_MS: u128 = 150;

/// How often the changes of the favorite projects are read for their tabs in the title bar.
const FAVORITE_STATUS_INTERVAL: Duration = Duration::from_secs(10);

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
  /// The id the activity bar layout in the preferences knows the button by.
  fn id(self) -> &'static str {
    match self {
      SidebarTab::Explorer => "explorer",
      SidebarTab::Search => "search",
      SidebarTab::Git => "git",
      SidebarTab::Extensions => "extensions",
      SidebarTab::Contributed => "contributed",
    }
  }

  const ALL: [SidebarTab; 4] = [SidebarTab::Explorer, SidebarTab::Search, SidebarTab::Git, SidebarTab::Extensions];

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
      SidebarTab::Explorer => "Explorer",
      SidebarTab::Search => "Search",
      SidebarTab::Git => "Git",
      SidebarTab::Extensions => "Extensions",
      SidebarTab::Contributed => "Extension",
    }
  }
}

/// What the project menu shows beside a project.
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
  title: SharedString,
  progress: Arc<Mutex<String>>,
  /// How far the work is, in thousandths, from the percentages git reports; it never goes back.
  fraction: Arc<AtomicU32>,
  started: std::time::Instant,
  fetching_after_push: Arc<AtomicBool>,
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

/// The open pull requests of the repository, as the toolbar's menu knows them.
#[derive(Clone)]
enum PullRequests {
  Idle,
  Loading,
  Loaded(crate::hosting_listing::HostingListing<PullRequest>),
  Failed(SharedString),
}

/// What a host refused, for the warning an account shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum IssueKind {
  Push,
  PullRequests,
  Workflows,
}

/// The two views of the Git tab: the files to commit, and the commits already made.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum GitView {
  #[default]
  Changes,
  History,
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
}

/// How many commits the History view loads at first, and loads more of each time the list is scrolled to its end.
const HISTORY_PAGE: usize = 50;

/// How long the window must rest before its place is written.
const WINDOW_SAVE_DELAY: Duration = Duration::from_millis(500);

/// How long after a scroll the History list is checked for its end.
const HISTORY_SCROLL_SETTLE: Duration = Duration::from_millis(80);

/// How close to the end of the History list counts as its end.
const HISTORY_END_MARGIN: Pixels = px(80.);

/// The two tabs of the branch menu.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BranchTab {
  Branches,
  PullRequests,
}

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
  /// The terminal panel is being dragged to another side.
  dragging_terminal: bool,
  sidebar_tab: SidebarTab,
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
  /// The project settings view, which takes the main area like the terminals do while it is open.
  project_settings: Option<Entity<ProjectSettings>>,
  _project_settings_subscription: Option<Subscription>,
  /// Makes the workspace draw again when the open settings view changes: the workspace draws the view's parts itself.
  _settings_view_observer: Option<Subscription>,
  /// The application's Settings, which take the main area the same way while they are open.
  app_settings: Option<Entity<SettingsWindow>>,
  /// Projects whose repository was renamed on its service, found by asking it, with what the remote should say now.
  renamed_remotes: HashMap<PathBuf, RenamedRemote>,
  /// The scroll position of the folder tree.
  explorer_scroll: UniformListScrollHandle,
  search_open: bool,
  search_state: Entity<InputState>,
  search_subscriptions: Vec<Subscription>,
  search_replace: Entity<InputState>,
  search_include: Entity<InputState>,
  search_exclude: Entity<InputState>,
  search_options: project_search::Options,
  search_show_replace: bool,
  search_show_filters: bool,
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
  commit_summary: Entity<InputState>,
  commit_description: Entity<TextareaState>,
  /// A commit is being made.
  committing: bool,
  /// What the config folder of the open project says.
  project_config: ws_storage::ProjectConfig,
  /// The number of the last read of the Git status and folder tree that was started, and of the last one whose result is shown: an older
  /// read that ends after a newer one is dropped, so a stale status never replaces a fresh one.
  refresh_started: u64,
  /// Keeps one repository read in flight; later requests wait as one follow-up.
  refresh_gate: crate::refresh_gate::RefreshGate<(PathBuf, ScrollStrategy)>,
  refresh_shown: u64,
  /// The refresh epoch that ends the changes-list loader after operations such as switching branches.
  settling: Option<u64>,
  discarding: bool,
  /// The open pull requests the branch menu lists.
  /// Which tab of the branch menu is shown.
  branch_tab: BranchTab,
  /// The view of the Git tab, the commits it lists, the one chosen and the view of it in the main area.
  git_view: GitView,
  history: Vec<CommitInfo>,
  /// The branch the History list is compared with, if one was chosen.
  compare: Option<CompareView>,
  /// The branches the field offers while it is open; `None` while they are being read.
  compare_choices: Option<Result<BranchChoices, SharedString>>,
  /// Owns the read for the open branch picker so a newer request can replace it.
  compare_choices_task: Option<Task<()>>,
  compare_open: bool,
  compare_filter: Entity<InputState>,
  compare_epoch: u64,
  /// A branch is being merged into the current one.
  merge_task: Option<Task<()>>,
  worktree_task: Option<Task<()>>,
  worktree_list: Option<worktrees::WorktreeList>,
  stash_task: Option<Task<()>>,
  stage_task: Option<Task<()>>,
  merge_dialog: Option<(PathBuf, Entity<MergeDialog>, Subscription)>,
  selected_commit: Option<String>,
  commit_view: Entity<CommitView>,
  /// The changes of the chosen file of the Changes view, shown in the main area.
  change_view: Entity<ChangeView>,
  all_changes: Entity<AllChanges>,
  all_changes_open: bool,
  pull_requests: PullRequests,
  /// Which load the listed pull requests belong to, so a slow answer for another project is ignored.
  pr_epoch: u64,
  /// Retain the active pull request page while the workspace owns it.
  pr_task: Option<Task<()>>,
  /// Which read of the history the listed commits belong to.
  history_epoch: u64,
  /// What `ws_git::history_stamp` said at the last refresh: the History list is read again when it changes.
  history_stamp: Option<String>,
  /// The project, page size and stamp the commits in `history` were read at: switching to History again reads nothing while they match.
  history_loaded: Option<(PathBuf, usize, String)>,
  /// Whether the commits are being read, so that the History list shows a loader.
  history_loading: bool,
  /// Why the last read of the commits failed; the list shown is the one before it.
  history_error: Option<SharedString>,
  /// The branch being switched to, while the switch runs: the branch button, the changes and the commits show a loader until it is done.
  switching_branch: Option<String>,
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
  /// The activity log panel at the bottom of the window (the debug button), while it is open, with what hears its close button.
  activity_log: Option<(Entity<crate::activity_panel::ActivityLog>, Subscription)>,
  /// How tall the activity log panel is, as the user dragged it.
  activity_log_height: Pixels,
  terminal_open: bool,
  terminal_place: TerminalPlace,
  /// How wide the panel over the right of the editor is, as the user dragged it.
  right_panel_width: Pixels,
  split_open: bool,
  /// The project tab that was last picked up; it counts as held while the pointer still drags something.
  dragged_tab: Option<PathBuf>,
  /// Where each project tab was last drawn, to slide the tabs along the bar when two of them swap.
  tab_bounds: Rc<RefCell<HashMap<PathBuf, Bounds<Pixels>>>>,
  /// How far each tab has to travel back to where it was before a swap (in pixels), and the swap's number, which restarts its animation.
  tab_slides: HashMap<PathBuf, (f32, u64)>,
  tab_swaps: u64,
  /// When the tabs last swapped: they do not swap again while they glide, which would send them back and forth.
  tab_swapped_at: Option<Instant>,
  /// Own the active commit message job so closing the workspace cancels it.
  commit_generation: Option<commit_box::CommitGeneration>,
  /// What each project holds, read when the project menu opens and while it is open.
  project_status: HashMap<PathBuf, ProjectStatus>,
  /// Preview changed files, outgoing commits, and terminal activity on the active simulated project.
  simulation_project_marks: [bool; 3],
  /// Keep the simulator controls open independently of the workspace panels.
  simulation_panel_open: bool,
  /// When the project status was last read in the background.
  project_status_read: Option<Instant>,
  /// The push, pull or fetch that is running.
  remote_work: Option<RemoteWork>,
  /// Owns the active remote operation and its progress ticker.
  remote_task: Option<Task<()>>,
  /// A finished push, pull or fetch whose fill is still running out to the right: where it stood, and which run it was.
  remote_finish: Option<(f32, usize, PathBuf)>,
  remote_runs: usize,
  /// The branch menu is open, with the local branches it lists and the field that filters them.
  branch_menu_open: bool,
  /// Where the branch button is in the window, so that its menu can reach from the button's bottom to the window's.
  branch_trigger_bounds: Rc<Cell<Bounds<Pixels>>>,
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
  /// The repository menu of the title bar is open.
  projects_menu_open: bool,
  project_filter: Entity<InputState>,
  projects_menu_scroll: ScrollHandle,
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
  /// Explains why ⌘-click found nothing when language servers are not approved or not found.
  _language_hint: Subscription,
  _refresh_task: Task<()>,
  /// Counts the fades of the terminal's activity dot; a new count restarts its animation.
  terminal_pulse: usize,
  _terminal_pulse_task: Task<()>,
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
  _terminal_subscriptions: Vec<Subscription>,
  /// The welcome screen is drawn instead of the workspace.
  welcome_open: bool,
}

impl Workspace {
  /// Initialize and wire the editor, panels, and persisted state for a profile window.
  pub fn new(profile: Profile, window: &mut Window, cx: &mut Context<Self>) -> Self {
    // The first window of a profile loads its settings; later windows of it share them.
    let settings = settings_for(&profile, cx);
    // Label the simulated workspace in the system window title and the visible title band.
    let title_suffix = if ws_simulations::is_active(cx) { " — Simulation" } else { "" };
    window.set_window_title(&format!("{} — {}{title_suffix}", ws_product::NAME, profile.name));
    {
      let preferences = settings.read(cx).preferences.clone();
      apply_theme(preferences.theme, preferences.font, preferences.code_font_size, &preferences.theme_colors, window, cx);
    }
    let placement = Rc::new(Cell::new(None));
    let (dock, _skin) = DockSkin::dock_area("workspace-dock", Some(1), window, cx);
    let editor_panel = cx.new(|cx| EditorPanel::new(window, cx));
    editor_panel.update(cx, |editor, _| editor.set_tab_preferences(settings.clone()));
    let mut projects = ProjectList::load(&profile.projects_path());
    // After a launch that did not finish, the first window opens without the project that was open: it may be what crashed. The saved
    // list stays as it is, so the project is one pick away.
    let safe_start = ws_storage::take_safe_start();
    if safe_start.is_some() {
      projects.active = None;
    }
    editor_panel.update(cx, |editor, cx| {
      for project in &projects.projects {
        editor.set_editor_preferences(project.path.clone(), project.editor, cx);
      }
      editor.start_recovery(&profile, &projects, window, cx);
    });
    dock.update(cx, |area, cx| {
      area.set_center(DockLayout::h_split().child(DockLayout::tabs().panel_view(panel_handle(editor_panel.clone()), cx), None), window, cx);
    });
    let commit_view = cx.new({
      let settings = settings.clone();
      |_| CommitView::new(settings)
    });
    let change_view = cx.new({
      let settings = settings.clone();
      |_| ChangeView::new(settings)
    });
    let commit_summary = cx.new(|cx| InputState::new(window, cx).placeholder("Summary (required)"));
    let commit_description = cx.new(|cx| TextareaState::new(window, cx).placeholder("Description"));
    let branch_filter = cx.new(|cx| InputState::new(window, cx).placeholder("Find or create a branch"));
    let changes_filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter"));
    let extensions_panel = cx.new(|cx| extensions::ExtensionsPanel::new(window, cx));
    let extension_page = cx.new(|cx| extensions::ExtensionPage::new(extensions_panel.clone(), cx));
    let project_filter = cx.new(|cx| InputState::new(window, cx).placeholder("Find a project"));
    let compare_filter = cx.new(|cx| InputState::new(window, cx).placeholder("Select Branch to Compare…"));
    let mut this = Self {
      projects,
      profile,
      settings: settings.clone(),
      git: None,
      file_status: Rc::default(),
      expanded: HashSet::new(),
      rows: Vec::new(),
      selected_entry: None,
      explorer_selection: HashSet::new(),
      selection_anchor: None,
      selected_change: None,
      sidebar_visible: !settings.read(cx).preferences.sidebar_hidden,
      zen: false,
      dragging_terminal: false,
      sidebar_tab: SidebarTab::default(),
      hovered_file: None,
      hovered_folder: None,
      retained: Retained::default(),
      focus_handle: cx.focus_handle(),
      _setup_subscription: None,
      _clone_subscription: None,
      clone_task: None,
      clone_work: None,
      _dialog_subscription: None,
      _favorite_subscription: None,
      references_task: None,
      project_settings: None,
      _project_settings_subscription: None,
      _settings_view_observer: None,
      app_settings: None,
      renamed_remotes: HashMap::new(),
      explorer_scroll: UniformListScrollHandle::default(),
      search_open: false,
      search_state: cx.new(|cx| InputState::new(window, cx).placeholder("Search project files")),
      search_subscriptions: Vec::new(),
      search_replace: cx.new(|cx| InputState::new(window, cx).placeholder("Replace with")),
      search_include: cx.new(|cx| InputState::new(window, cx).placeholder("e.g. src/**, *.rs")),
      search_exclude: cx.new(|cx| InputState::new(window, cx).placeholder("e.g. tests/**")),
      search_options: Default::default(),
      search_show_replace: false,
      search_show_filters: false,
      search_preserve_case: false,
      search_occurrences: 0,
      search_files: 0,
      search_error: None,
      replacement_task: None,
      search_collapsed: HashSet::new(),
      search_results: Vec::new(),
      search_scroll: UniformListScrollHandle::default(),
      search_task: None,
      search_cancellation: None,
      jobs: Default::default(),
      search_epoch: 0,
      excluded: HashSet::new(),
      chosen_changes: HashSet::new(),
      choice_anchor: None,
      commit_summary: commit_summary.clone(),
      commit_description: commit_description.clone(),
      committing: false,
      project_config: ws_storage::ProjectConfig::default(),
      refresh_started: 0,
      refresh_gate: crate::refresh_gate::RefreshGate::new(),
      refresh_shown: 0,
      settling: None,
      discarding: false,
      branch_tab: BranchTab::Branches,
      git_view: GitView::Changes,
      history: Vec::new(),
      compare: None,
      compare_choices: None,
      compare_choices_task: None,
      compare_open: false,
      compare_filter: compare_filter.clone(),
      compare_epoch: 0,
      merge_task: None,
      worktree_task: None,
      worktree_list: None,
      stash_task: None,
      stage_task: None,
      merge_dialog: None,
      selected_commit: None,
      commit_view: commit_view.clone(),
      change_view: change_view.clone(),
      all_changes: cx.new({
        let settings = settings.clone();
        |_| AllChanges::new(settings)
      }),
      all_changes_open: false,
      pull_requests: PullRequests::Idle,
      pr_epoch: 0,
      pr_task: None,
      history_epoch: 0,
      history_stamp: None,
      history_loaded: None,
      history_loading: false,
      history_error: None,
      switching_branch: None,
      history_limit: HISTORY_PAGE,
      history_scroll: ScrollHandle::new(),
      changes_focus: cx.focus_handle(),
      history_focus: cx.focus_handle(),
      branch_scroll: ScrollHandle::new(),
      compare_scroll: ScrollHandle::new(),
      changes_scroll: VirtualListScrollHandle::new(),
      change_sizes: RefCell::new(Rc::new(Vec::new())),
      index_task: Task::ready(()),
      window_active: true,
      menu_host: None,
      menu_profiles: Vec::new(),
      problems_open: false,
      activity_log: None,
      activity_log_height: ACTIVITY_LOG_HEIGHT,
      terminal_open: false,
      terminal_place: settings.read(cx).preferences.terminal_dock,
      right_panel_width: RIGHT_PANEL_WIDTH,
      split_open: false,
      dragged_tab: None,
      tab_bounds: Rc::default(),
      tab_slides: HashMap::new(),
      tab_swaps: 0,
      tab_swapped_at: None,
      commit_generation: None,
      project_status: HashMap::new(),
      simulation_project_marks: [false; 3],
      simulation_panel_open: false,
      project_status_read: None,
      remote_work: None,
      remote_task: None,
      remote_finish: None,
      remote_runs: 0,
      branch_menu_open: false,
      branch_trigger_bounds: Rc::default(),
      branches: Vec::new(),
      branch_filter: branch_filter.clone(),
      changes_filter: changes_filter.clone(),
      extensions_panel: extensions_panel.clone(),
      extension_page,
      contributed: Vec::new(),
      contributed_tab: None,
      projects_menu_open: false,
      project_filter: project_filter.clone(),
      projects_menu_scroll: ScrollHandle::new(),
      window_save: Task::ready(()),
      placement: placement.clone(),
      _window_bounds: cx.observe_window_bounds(window, |this, window, cx| this.remember_window(window, cx)),
      _backup_events: Self::listen_to_backups(window, cx),
      _placement_on_quit: cx.on_app_quit(|this, cx| {
        this.save_placement_now();
        // Searches and other board jobs stop with the app.
        this.jobs.shutdown();
        // The terminal arrangement is kept so the next launch can restore tabs, splits and folders.
        this.save_terminal_layouts(cx);
        for editor in this.editor_panels() {
          if let Err(error) = editor.update(cx, |editor, cx| editor.flush_recovery(cx)) {
            eprintln!("Could not checkpoint unsaved edits: {error}");
          }
        }
        async {}
      }),
      _placement_on_close: {
        let window_id = window.window_handle().window_id();
        cx.on_window_closed(move |_, closed| {
          if closed == window_id {
            projects::save_placement(&placement);
          }
        })
      },
      _commit_subscriptions: vec![
        // A double click on a file of a commit opens the file in the editor with the Explorer.
        cx.subscribe_in(&commit_view, window, |this, _, event: &crate::commit_view::OpenFileRequested, window, cx| {
          this.open_change_in_editor(&event.0, window, cx);
        }),
        cx.subscribe_in(&change_view, window, |this, _, request: &crate::change_view::StageRequest, window, cx| {
          this.stage_change(request, window, cx);
        }),
        // Refresh commit readiness when the summary changes, including programmatic edits that do not emit InputEvent.
        cx.observe(&commit_summary, |_, _, cx| cx.notify()),
        // The menus list what the filter field matches.
        cx.subscribe(&branch_filter, |_, _, _: &InputEvent, cx| cx.notify()),
        cx.subscribe(&changes_filter, |_, _, _: &InputEvent, cx| cx.notify()),
        // Keep the right panel open and refresh its extension setup prompt when availability changes.
        cx.subscribe(&extensions_panel, |_, _, _: &extensions::ExtensionsChanged, cx| cx.notify()),
        // Installing, removing, switching on or off an extension, in any window, adds or takes away the views it contributes.
        cx.observe_global_in::<extensions::ExtensionState>(window, |this, window, cx| this.reconcile_extension_views(window, cx)),
        // Choosing an extension shows its page in the main area.
        cx.subscribe(&extensions_panel, |_, _, _: &extensions::ExtensionSelected, cx| cx.notify()),
        cx.subscribe(&project_filter, |_, _, _: &InputEvent, cx| cx.notify()),
        // Choosing the field lists the branches; typing narrows them; Enter takes the first one.
        cx.subscribe_in(&compare_filter, window, |this, _, event: &InputEvent, window, cx| match event {
          InputEvent::Focus => this.open_compare_list(window, cx),
          InputEvent::PressEnter { .. } => this.choose_first_compare_branch(window, cx),
          _ => cx.notify(),
        }),
      ],
      _settings_subscriptions: vec![
        // Any change to a setting is saved and applied in every window.
        cx.observe_in(&settings, window, |this, settings, window, cx| {
          this.announce_update(window, cx);
          this.report_rail_update(window, cx);
          let preferences = settings.read(cx).preferences.clone();
          // Turning Auto Save off cancels every write that is still waiting on a timer.
          if !preferences.auto_save {
            this.editor_autosaves.clear();
          }
          // Keep an existing preview open as a normal tab in each group when previews are disabled.
          if !preferences.preview_editors {
            for editor in this.editor_panels() {
              editor.update(cx, |editor, cx| editor.keep_preview_when_disabled(cx));
            }
          }
          if let Err(error) = preferences.save(&settings.read(cx).profile.preferences_path()) {
            eprintln!("Could not save the settings: {error}");
          }
          apply_theme(preferences.theme, preferences.font, preferences.code_font_size, &preferences.theme_colors, window, cx);
          // A changed choice of language servers applies to the open files at once.
          for editor in this.editor_panels() {
            editor.update(cx, |editor, cx| editor.refresh_language_servers(window, cx));
          }
          cx.notify();
        }),
      ],
      dock,
      editor_panel: editor_panel.clone(),
      split_editor: None,
      split_focused: false,
      _primary_editor_focus: cx.on_focus_in(&editor_panel.read(cx).focus_handle(cx), window, |this, _, cx| {
        this.split_focused = false;
        cx.notify();
      }),
      split_subscriptions: Vec::new(),
      editor_saves: HashMap::new(),
      editor_autosaves: HashMap::new(),
      editor_formats: HashMap::new(),
      save_dialog_task: None,
      file_actions: FileActions::default(),
      terminal_tabs: HashMap::new(),
      script_runs: HashMap::new(),
      scripts_discovery: None,
      _terminal_subscriptions: Vec::new(),
      _appearance: cx.observe_window_appearance(window, |this, window, cx| {
        let preferences = this.settings.read(cx).preferences.clone();
        apply_theme(preferences.theme, preferences.font, preferences.code_font_size, &preferences.theme_colors, window, cx)
      }),
      // Changes made in another app (an editor, another Git client, a terminal) show up as soon as the window is back.
      _editor: cx.observe(&editor_panel, |_, _, cx| cx.notify()),
      _active_tab: cx.subscribe_in(&editor_panel, window, |this, editor, shown: &ActiveTab, window, cx| {
        match shown {
          ActiveTab::File(path) => {
            editor.update(cx, |editor, cx| editor.sync_shown_file(path, window, cx));
            this.selected_entry = Some(path.clone());
            this.selected_change = None;
            // The Explorer shows where the file is: its folders open and the tree scrolls to it only if it is out of sight.
            if let Some(root) = this.projects.active.clone() {
              this.show_explorer_entry(&root, path.clone(), ScrollStrategy::Nearest, cx);
            }
          }
          ActiveTab::Nothing => {
            this.selected_entry = None;
            this.selected_change = None;
          }
        }
        // Closing the tab that held the focus leaves nothing focused, and then no shortcut (⌘W, ⌘S) reaches the window.
        if window.focused(cx).is_none() {
          this.focus_handle.focus(window, cx);
        }
        cx.notify();
      }),
      _buffer_edited: cx.subscribe_in(&editor_panel, window, |this, _, edit: &BufferEdited, window, cx| {
        this.schedule_autosave(edit.0.clone(), window, cx);
      }),
      _open_location: cx.subscribe_in(&editor_panel, window, |this, _, target: &OpenLocation, window, cx| {
        this.open_definition(target, window, cx);
      }),
      _breadcrumb: cx.subscribe(&editor_panel, |this, _, step: &BreadcrumbClicked, cx| this.show_breadcrumb_step(step.0.clone(), cx)),
      _language_hint: cx.subscribe_in(&editor_panel, window, |this, _, hint: &LanguageHint, window, cx| {
        this.explain_language_servers(hint, window, cx);
      }),
      _activation: cx.observe_window_activation(window, |this, window, cx| {
        this.window_active = window.is_window_active();
        if window.is_window_active() {
          // Menu items and shortcuts reach the window through what has the keyboard: with nothing focused they would find no handler.
          if window.focused(cx).is_none() {
            this.focus_handle.focus(window, cx);
          }
          let id = this.profile.id.clone();
          crate::profiles::update_profiles(cx, |list| list.set_last(&id));
          this.sync_menus(true, cx);
          this.announce_update(window, cx);
          this.refresh_in_background(cx);
          this.sync_projects(window, cx);
          // What the services say may have changed while another window was in front.
          this.refresh_panels(cx);
        }
      }),
      _refresh_task: cx.spawn_in(window, async move |this, cx| {
        let mut round = 0u32;
        loop {
          cx.background_executor().timer(REFRESH_INTERVAL).await;
          round = round.wrapping_add(1);
          let refreshed = this.update_in(cx, |this, window, cx| {
            if this.window_active || round.is_multiple_of(BACKGROUND_REFRESH_EVERY) {
              this.refresh_in_background(cx);
              this.sync_projects(window, cx);
            }
            // Panels that show a service's data read it more slowly than the repository, and only while the window is in front.
            if this.window_active && round.is_multiple_of(PANEL_REFRESH_EVERY) {
              this.refresh_panels(cx);
            }
          });
          if refreshed.is_err() {
            break;
          }
        }
      }),
      terminal_pulse: 0,
      _terminal_pulse_task: cx.spawn_in(window, async move |this, cx| loop {
        cx.background_executor().timer(TERMINAL_PULSE_INTERVAL).await;
        let pulsed = this.update_in(cx, |this, _, cx| {
          if this.projects.active.as_ref().is_some_and(|root| this.project_has_terminal_activity(root, cx)) {
            this.terminal_pulse += 1;
            cx.notify();
          }
        });
        if pulsed.is_err() {
          break;
        }
      }),
      syncing: false,
      missing_projects: HashSet::new(),
      recovering: false,
      welcome_open: false,
    };
    let safe_start_happened = safe_start.is_some();
    if let Some(outcome) = safe_start {
      this.announce_safe_start(outcome, window, cx);
    }
    this.offer_welcome(safe_start_happened, cx);
    this.reconcile_extension_views(window, cx);
    this.apply_language_approval(window, cx);
    this.reload_project_config(window, cx);
    this.sync_projects(window, cx);
    this.check_remote_rename(cx);
    this.refresh_after_change(cx);
    this.warm_index(cx);
    // A shell launch failure is shown in the notification layer, which the Kit attaches after construction.
    cx.defer_in(window, |this, window, cx| {
      this.ensure_terminal(window, cx);
      cx.notify();
    });
    this
  }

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

  /// Close Pane (menus only): closes the terminal pane that has the keyboard.
  pub fn close_focused_pane(&mut self, _: &ClosePane, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(terminal) = self.focused_terminal(window, cx) {
      self.close_pane(terminal, window, cx);
    }
  }

  /// ⌘W: minimizes the window in the Git view, or closes editor tabs from the active tab to the remaining tabs.
  /// A focused terminal is closed only on purpose, from its menu or its close button.
  pub fn close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
    // Git replaces the editor area, so use the window close button's behavior and keep the session alive.
    if self.sidebar_tab == SidebarTab::Git {
      window.minimize_window();
      return;
    }
    if self.terminal_focused(window, cx) {
      return;
    }
    if let Some(side) = self.file_actions.focused_side(window, cx) {
      side.update(cx, |editor, cx| editor.close_by_shortcut(window, cx));
      self.focus_handle.focus(window, cx);
      return;
    }
    let editor = self.focused_editor(window, cx);
    if editor.update(cx, |editor, cx| editor.close_by_shortcut(window, cx)) {
      // The closed tab held the focus; without a focused element in the window the next ⌘W would reach nothing.
      editor.update(cx, |editor, cx| editor.focus_document(window, cx));
    }
  }

  /// Add Line Comment (⌘K ⌘C): comments out the selected lines of the file in the editor.
  pub fn add_line_comment(&mut self, _: &AddLineComment, window: &mut Window, cx: &mut Context<Self>) {
    self.comment_lines(CommentMode::Add, window, cx);
  }

  /// Remove Line Comment (⌘K ⌘U): comments in the selected lines.
  pub fn remove_line_comment(&mut self, _: &RemoveLineComment, window: &mut Window, cx: &mut Context<Self>) {
    self.comment_lines(CommentMode::Remove, window, cx);
  }

  /// Toggle Line Comment (⌘/): comments the selected lines out, or in when they all are comments already.
  pub fn toggle_line_comment(&mut self, _: &ToggleLineComment, window: &mut Window, cx: &mut Context<Self>) {
    self.comment_lines(CommentMode::Toggle, window, cx);
  }

  /// Toggle the selected block in the focused editor and surface unsupported language modes.
  pub fn toggle_block_comment(&mut self, _: &ToggleBlockComment, window: &mut Window, cx: &mut Context<Self>) {
    if let Err(message) = self.focused_editor(window, cx).update(cx, |editor, cx| editor.toggle_block_comment(window, cx)) {
      window.push_notification(Notification::info(message), cx);
    }
  }

  /// Move the selected lines up by one logical line.
  pub fn move_line_up(&mut self, _: &MoveLineUp, window: &mut Window, cx: &mut Context<Self>) {
    self.focused_editor(window, cx).update(cx, |editor, cx| editor.edit_lines(LineOperation::Move(LineDirection::Up), window, cx));
  }

  /// Move the selected lines down by one logical line.
  pub fn move_line_down(&mut self, _: &MoveLineDown, window: &mut Window, cx: &mut Context<Self>) {
    self.focused_editor(window, cx).update(cx, |editor, cx| editor.edit_lines(LineOperation::Move(LineDirection::Down), window, cx));
  }

  /// Duplicate the selected lines above their original position.
  pub fn duplicate_line_up(&mut self, _: &DuplicateLineUp, window: &mut Window, cx: &mut Context<Self>) {
    self.focused_editor(window, cx).update(cx, |editor, cx| editor.edit_lines(LineOperation::Duplicate(LineDirection::Up), window, cx));
  }

  /// Duplicate the selected lines below their original position.
  pub fn duplicate_line_down(&mut self, _: &DuplicateLineDown, window: &mut Window, cx: &mut Context<Self>) {
    self.focused_editor(window, cx).update(cx, |editor, cx| editor.edit_lines(LineOperation::Duplicate(LineDirection::Down), window, cx));
  }

  /// Delete the selected logical lines.
  pub fn delete_line(&mut self, _: &DeleteLine, window: &mut Window, cx: &mut Context<Self>) {
    self.focused_editor(window, cx).update(cx, |editor, cx| editor.edit_lines(LineOperation::Delete, window, cx));
  }

  /// Cut text from the focused source editor.
  pub fn cut_editor_text(&mut self, _: &CutEditorText, window: &mut Window, cx: &mut Context<Self>) {
    if !self.focused_editor(window, cx).update(cx, |editor, cx| editor.cut_text(window, cx)) {
      window.dispatch_action(Box::new(gpui_kit::base::input::Cut), cx);
    }
  }

  /// Add Next Occurrence (⌘D in the editor): see `EditorPanel::select_next_occurrence`.
  pub fn select_next_occurrence(&mut self, _: &SelectNextOccurrence, window: &mut Window, cx: &mut Context<Self>) {
    self.focused_editor(window, cx).update(cx, |editor, cx| editor.select_next_occurrence(window, cx));
  }

  /// Find (⌘F in the editor): see `EditorPanel::open_find`.
  pub fn find_in_file(&mut self, _: &FindInFile, window: &mut Window, cx: &mut Context<Self>) {
    self.focused_editor(window, cx).update(cx, |editor, cx| editor.open_find(false, window, cx));
  }

  /// Replace (⌥⌘F in the editor): the find widget with the replace row open.
  pub fn replace_in_file(&mut self, _: &ReplaceInFile, window: &mut Window, cx: &mut Context<Self>) {
    self.focused_editor(window, cx).update(cx, |editor, cx| editor.open_find(true, window, cx));
  }

  /// Apply the requested comment operation to the currently focused editor group.
  fn comment_lines(&mut self, mode: CommentMode, window: &mut Window, cx: &mut Context<Self>) {
    if let Err(message) = self.focused_editor(window, cx).update(cx, |editor, cx| editor.comment_lines(mode, window, cx)) {
      window.push_notification(Notification::info(message), cx);
    }
  }

  /// Wait for recovery writes before allowing the application or a profile window to close.
  pub(crate) fn flush_editor_recovery(&self, cx: &mut Context<Self>) -> std::io::Result<()> {
    if !self.editor_saves.is_empty() || !self.editor_formats.is_empty() {
      return Err(std::io::Error::other("Wait for the current save to finish"));
    }
    for editor in self.editor_panels() {
      editor.update(cx, |editor, cx| editor.flush_recovery(cx))?;
    }
    Ok(())
  }
}

impl Render for Workspace {
  /// Compose the window layout using the visible sidebar, project view, and active overlays.
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let theme = cx.theme().clone();
    let palette = colors(cx);
    let commit_shown = self.sidebar_tab == SidebarTab::Git && self.git_view == GitView::History && self.selected_commit.is_some();
    let change_shown = self.sidebar_tab == SidebarTab::Git && self.git_view == GitView::Changes && self.selected_change.is_some();
    let switching = self.switching_branch.is_some()
      && self.sidebar_tab == SidebarTab::Git
      && (commit_shown || change_shown || (self.git_view == GitView::Changes && self.all_changes_open));
    let cloning = self.clone_work.as_ref().is_some_and(|work| self.projects.active.as_ref() == Some(&work.root));
    let editor_area: AnyElement = if cloning {
      // Until checkout finishes, show progress instead of reporting an empty or missing repository.
      Empty::new()
        .size_full()
        .child(
          EmptyHeader::new()
            .media(EmptyMedia::new().with_variant(EmptyMediaVariant::Icon).child(Spinner::new()))
            .title(EmptyTitle::new().child("Cloning repository"))
            .description(EmptyDescription::new().child("The project will open when the clone is complete.")),
        )
        .into_any_element()
    } else if switching {
      // The commit or change on screen belongs to the branch being left.
      crate::components::skeleton_page()
    } else if commit_shown {
      self.commit_view.clone().into_any_element()
    } else if self.sidebar_tab == SidebarTab::Extensions && self.extensions_panel.read(cx).has_selection() {
      self.extension_page.clone().into_any_element()
    } else if let Some(page) =
      self.active_contributed().filter(|view| self.sidebar_tab == SidebarTab::Contributed && view.view.read(cx).page().is_some())
    {
      page.page.clone().into_any_element()
    } else if self.sidebar_tab == SidebarTab::Git && self.git_view == GitView::Changes && self.all_changes_open {
      self.all_changes.clone().into_any_element()
    } else if change_shown {
      self.change_view.clone().into_any_element()
    } else if self.sidebar_tab == SidebarTab::Git && self.git_view == GitView::Changes {
      let changed = self.git.as_ref().map_or(0, Summary::changed);
      let (title, description): (_, SharedString) = if let Some(error) = self.git.as_ref().and_then(|git| git.status_error.clone()) {
        // The read failed: an empty list is not a clean tree.
        ("Git status unavailable", error.into())
      } else if changed == 0 {
        let description = match self.git.as_ref().and_then(|git| git.sync.as_ref()).filter(|sync| sync.ahead > 0) {
          Some(sync) => {
            format!("{} local commit{} ready to push to {}.", sync.ahead, if sync.ahead == 1 { " is" } else { "s are" }, sync.remote).into()
          }
          None => "The working tree has no uncommitted changes.".into(),
        };
        ("No local changes", description)
      } else {
        ("Select a changed file", "Choose a file in Changes to preview its diff.".into())
      };
      Empty::new()
        .size_full()
        .child(
          EmptyHeader::new()
            .media(EmptyMedia::new().with_variant(EmptyMediaVariant::Icon).child(Icon::empty().path("icons/file-diff.svg")))
            .title(EmptyTitle::new().child(title))
            .description(EmptyDescription::new().child(description)),
        )
        .into_any_element()
    } else if let Some(side) = self.split_editor.as_ref().filter(|_| self.split_open) {
      h_resizable("editable-editor-split")
        .child(resizable_panel().child(self.dock.clone()))
        .child(resizable_panel().child(side.clone()))
        .into_any_element()
    } else if let Some(side) = self.file_actions.visible_side(cx) {
      h_resizable("editor-side-split").child(resizable_panel().child(self.dock.clone())).child(resizable_panel().child(side)).into_any_element()
    } else {
      self.dock.clone().into_any_element()
    };
    // Choose the editor surface before attaching the independently visible panels.
    let editor_area = if !cloning && self.active_project_missing() && !self.editor_panels().any(|panel| panel.read(cx).has_unsaved_tabs()) {
      self.render_missing_project(cx)
    } else if self.project_settings.is_some() || self.app_settings.is_some() {
      // The settings views are drawn in their own group below (`settings_parts`), not here.
      div().into_any_element()
    } else if self.projects.active.is_none() && !self.editor_panels().any(|panel| panel.read(cx).has_tabs()) {
      // No project is open (every favorite was removed): say so instead of showing an empty editor. Files that are open, such as
      // recovered edits, keep the editor.
      Empty::new()
        .size_full()
        .child(
          EmptyHeader::new()
            .media(EmptyMedia::new().with_variant(EmptyMediaVariant::Icon).child(Icon::new(IconName::FolderClosed)))
            .title(EmptyTitle::new().child("No project selected"))
            .description(EmptyDescription::new().child("Choose a project from the project menu in the title bar.")),
        )
        .into_any_element()
    } else {
      editor_area
    };
    let terminal_shown = self.project_settings.is_none() && self.app_settings.is_none() && self.terminal_open;
    let main_area = if terminal_shown && self.terminal_place == TerminalPlace::Bottom {
      v_resizable("bottom-terminal-split")
        .child(resizable_panel().child(editor_area))
        .child(resizable_panel().size(window.rem_size() * 15.).child(self.render_terminal_area(cx)))
        .into_any_element()
    } else if terminal_shown && self.terminal_place == TerminalPlace::Right {
      // The terminals open over the right of the editor instead of squeezing it; the sidebar and the status bar stay.
      self.over_editor(editor_area, self.render_terminal_area(cx).into_any_element(), &palette, cx)
    } else if terminal_shown {
      self.render_terminal_area(cx).into_any_element()
    } else {
      editor_area
    };
    // While the terminal panel is dragged, the places it can go are drawn over the main area.
    let main_area = match self.terminal_drop_zones(cx) {
      Some(zones) => div().relative().size_full().child(main_area).child(zones).into_any_element(),
      None => main_area,
    };
    // The saved sidebar width, kept inside the range the panel allows. The settings views' menus have it too.
    let sidebar_width = crate::settings::sidebar_width(&self.settings, cx);
    // The menu and the page of the settings view that is open, taken from its entity.
    let settings_parts = if let Some(settings) = self.project_settings.clone() {
      Some(settings.update(cx, |settings, cx| settings.parts(cx)))
    } else if let Some(settings) = self.app_settings.clone() {
      Some(settings.update(cx, |settings, cx| settings.parts(cx)))
    } else {
      None
    };
    let content = h_flex()
      .flex_1()
      .min_h_0()
      // The project rail runs down the left edge, under the title band.
      .when(!self.zen, |row| row.child(self.render_project_rail(cx)))
      .child(if self.full_area_open() {
        // The terminals take the whole window under the title band: no sidebar and no status bar, like a terminal window. The activity row
        // stays above them, so every view can still be chosen. The status bar stays under the
        // terminals; the other full-width views have none.
        if let Some((menu, body)) = settings_parts {
          // The settings views sit in the same resizable group as the sidebar, with the activity row over the menu, so the row and the
          // menu always have the width of the panel while it is dragged.
          let menu = v_flex().size_full().child(div().flex_1().min_h_0().w_full().child(menu));
          div().flex_1().min_w_0().h_full().child(crate::settings::settings_split(&self.settings, menu, body, cx)).into_any_element()
        } else {
          v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(div().flex_1().min_h_0().w_full().child(main_area))
            .when(!self.zen && terminal_shown, |column| column.child(self.render_status_bar(window, cx)))
            .into_any_element()
        }
      } else {
        // Keep the editor and status layout identical when the left panel is hidden.
        let main_column = v_flex()
          .size_full()
          .min_w_0()
          .overflow_hidden()
          .when(self.sidebar_tab == SidebarTab::Git, |column| column.children(self.render_git_toolbar(cx)))
          .child(div().flex_1().min_h_0().min_w_0().w_full().overflow_hidden().child(main_area))
          .when(!self.zen && self.problems_open && self.sidebar_tab != SidebarTab::Git, |column| column.children(self.render_problems_panel(cx)))
          // The Git view has the branch in its own bar: no status bar there.
          .when(!self.zen && self.sidebar_tab != SidebarTab::Git, |column| column.child(self.render_status_bar(window, cx)));
        if !self.sidebar_visible || self.zen {
          div().flex_1().min_w_0().h_full().child(main_column).into_any_element()
        } else {
          // The group's content (the all-changes toolbar, for one) has a minimum width; `min_w_0` keeps it from pushing the group past
          // the window edge when the window is made narrow.
          div()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .child(
              h_resizable("sidebar-split")
                // The width the user dragged the sidebar to is saved when the drag ends, so that it comes back at the next start.
                .on_resize({
                  let settings = self.settings.clone();
                  move |state, _, cx| {
                    let Some(width) = state.read(cx).sizes().first().map(|width| f32::from(*width).round() as u32) else { return };
                    if settings.read(cx).preferences.sidebar_width != Some(width) {
                      settings.update(cx, |model, cx| {
                        model.preferences.sidebar_width = Some(width);
                        cx.notify();
                      });
                    }
                  }
                })
                // `fixed`: the sidebar keeps the width the user gave it when the window is resized; only the main area changes.
                .child(
                  resizable_panel()
                    .size(sidebar_width)
                    .size_range(crate::settings::SIDEBAR_MIN_WIDTH..crate::settings::SIDEBAR_MAX_WIDTH)
                    .fixed()
                    .child(self.render_sidebar(window, cx)),
                )
                // The status bar belongs to the editor: the sidebar runs down to the bottom of the window.
                .child(resizable_panel().child(main_column)),
            )
            .into_any_element()
        }
      })
      .into_any_element();
    v_flex()
      .id("workspace")
      .key_context("Workspace")
      .track_focus(&self.focus_handle)
      .when(self.full_area_open() || self.terminal_open, |this| {
        let command_held = window.modifiers().secondary(cx);
        this.on_modifiers_changed(move |event, window, cx| {
          if event.modifiers.secondary(cx) != command_held {
            window.refresh();
          }
        })
      })
      .on_action(cx.listener(Self::add_project))
      .on_action(cx.listener(Self::open_settings))
      .on_action(cx.listener(Self::add_profile))
      .on_action(cx.listener(Self::edit_profiles))
      .on_action(cx.listener(Self::log_out_profile))
      .on_action(cx.listener(Self::check_for_updates))
      .on_action(cx.listener(Self::search_project))
      .on_action(cx.listener(Self::go_to_file))
      .on_action(cx.listener(Self::open_command_palette))
      .on_action(cx.listener(Self::show_branch_stashes))
      .on_action(cx.listener(Self::commit_staged_changes))
      .on_action(cx.listener(Self::continue_git_operation))
      .on_action(cx.listener(Self::confirm_history_rewrite))
      .on_action(cx.listener(Self::open_commit_sequence))
      .on_action(cx.listener(Self::skip_git_operation))
      .on_action(cx.listener(Self::abort_git_operation))
      .on_action(cx.listener(Self::confirm_enable_language_servers))
      .on_action(cx.listener(Self::trust_project))
      .on_action(cx.listener(Self::revoke_project_trust))
      .on_action(cx.listener(Self::open_search_results))
      .on_action(cx.listener(Self::new_terminal))
      .on_action(cx.listener(Self::toggle_sidebar))
      .on_action(cx.listener(Self::toggle_bottom_terminal))
      .on_action(cx.listener(Self::toggle_full_terminal))
      .on_action(cx.listener(Self::toggle_terminal))
      .on_action(cx.listener(Self::toggle_project_settings))
      .on_action(cx.listener(Self::toggle_all_changes))
      .on_action(cx.listener(Self::open_changed_file))
      .on_action(cx.listener(Self::run_file_command))
      .on_action(cx.listener(Self::run_file_location))
      .on_action(cx.listener(Self::split_right))
      .on_action(cx.listener(Self::view_on_host))
      .on_action(cx.listener(Self::split_down))
      .on_action(cx.listener(Self::save_file))
      .on_action(cx.listener(Self::toggle_editor_split))
      .on_action(cx.listener(Self::toggle_terminal_dock))
      .on_action(cx.listener(Self::show_project_scripts))
      .on_action(cx.listener(Self::show_worktrees))
      .on_action(cx.listener(Self::show_reflog))
      .on_action(cx.listener(Self::show_commit_graph))
      .on_action(cx.listener(Self::show_stashes))
      .on_action(cx.listener(Self::show_bisect))
      .on_action(cx.listener(Self::show_lfs))
      .on_action(cx.listener(Self::terminal_single_pane))
      .on_action(cx.listener(Self::terminal_two_columns))
      .on_action(cx.listener(Self::terminal_two_rows))
      .on_action(cx.listener(Self::terminal_grid))
      .on_action(cx.listener(Self::show_command_history))
      .on_action(cx.listener(Self::export_terminal_output))
      .on_action(cx.listener(Self::save_template))
      .on_action(cx.listener(Self::new_from_template))
      .on_action(cx.listener(Self::edit_theme_colors))
      .on_action(cx.listener(Self::toggle_zen_mode))
      .on_action(cx.listener(Self::layout_editor))
      .on_action(cx.listener(Self::layout_terminal_below))
      .on_action(cx.listener(Self::layout_terminal_beside))
      .on_action(cx.listener(Self::export_changes_patch))
      .on_action(cx.listener(Self::import_patch))
      .on_action(cx.listener(Self::copy_permalink))
      .on_action(cx.listener(Self::show_submodules))
      .on_action(cx.listener(Self::search_commit_messages))
      .on_action(cx.listener(Self::search_commit_changes))
      .on_action(cx.listener(Self::show_notifications))
      .on_action(cx.listener(Self::show_workflow_runs))
      .on_action(cx.listener(Self::edit_shortcuts))
      .on_action(cx.listener(Self::show_packages))
      .on_action(cx.listener(Self::set_environment_variable))
      .on_action(cx.listener(Self::switch_environment))
      .on_action(cx.listener(Self::show_welcome))
      .on_action(cx.listener(Self::rename_symbol))
      .on_action(cx.listener(Self::go_to_symbol_in_project))
      .on_action(cx.listener(Self::export_workspace))
      .on_action(cx.listener(Self::import_workspace))
      .on_action(cx.listener(Self::restore_from_backup))
      .on_action(cx.listener(Self::back_up_now))
      .on_action(cx.listener(Self::verify_backup))
      .on_action(cx.listener(Self::show_backup_settings))
      .on_action(cx.listener(Self::new_ssh_terminal))
      .on_action(cx.listener(Self::review_pull_request))
      .on_action(cx.listener(Self::stop_terminal_command))
      .on_action(cx.listener(Self::show_running_commands))
      .on_action(cx.listener(Self::show_git_policy))
      .on_action(cx.listener(Self::manage_worktree))
      .on_action(cx.listener(Self::control_script))
      .on_action(cx.listener(Self::format_document))
      .on_action(cx.listener(Self::find_in_file))
      .on_action(cx.listener(Self::replace_in_file))
      .on_action(cx.listener(Self::select_next_occurrence))
      .on_action(cx.listener(Self::add_line_comment))
      .on_action(cx.listener(Self::remove_line_comment))
      .on_action(cx.listener(Self::toggle_line_comment))
      .on_action(cx.listener(Self::toggle_block_comment))
      .on_action(cx.listener(Self::go_to_line))
      .on_action(cx.listener(Self::insert_snippet))
      .on_action(cx.listener(Self::show_outline))
      .on_action(cx.listener(Self::format_selection))
      .on_action(cx.listener(Self::next_problem))
      .on_action(cx.listener(Self::previous_problem))
      .on_action(cx.listener(Self::find_references))
      .on_action(cx.listener(Self::debug_node_file))
      .on_action(cx.listener(Self::move_line_up))
      .on_action(cx.listener(Self::move_line_down))
      .on_action(cx.listener(Self::duplicate_line_up))
      .on_action(cx.listener(Self::duplicate_line_down))
      .on_action(cx.listener(Self::delete_line))
      .on_action(cx.listener(Self::cut_editor_text))
      .on_action(cx.listener(Self::close_tab))
      .on_action(cx.listener(Self::close_focused_pane))
      .on_action(cx.listener(Self::mention_projects))
      .on_action(cx.listener(Self::show_shortcuts))
      .on_action(cx.listener(Self::select_previous_row))
      .on_action(cx.listener(Self::select_next_row))
      .size_full()
      .bg(theme.background)
      .text_color(theme.foreground)
      .text_size(FONT_SIZE)
      // The welcome screen stands in for everything under the root, which keeps handling the commands.
      .map(|root| {
        if self.welcome_open {
          return root.child(self.render_welcome(cx));
        }
        root
          .children(self.render_branch_menu(window, cx))
          .child(TitleBar::new().h(TOOLBAR_HEIGHT).pl(px(96.)).bg(palette.rail).border_b_1().border_color(palette.border).child(if self.zen {
            // Nothing but the way out: the band stays for the window buttons and to move the window.
            let focus = self.focus_handle.clone();
            h_flex().size_full().items_center().justify_end().pr_3().child(
              Button::new("leave-zen")
                .ghost()
                .xsmall()
                .label("Leave Zen Mode")
                .on_click(move |_, window, cx| focus.dispatch_action(&crate::ToggleZenMode, window, cx)),
            )
          } else {
            h_flex()
              .size_full()
              .items_center()
              .gap_2()
              .pr_3()
              // The project menu, the favorite projects and the Add button sit right of the window buttons.
              .child(self.render_repository_switcher(cx))
              .child(gpui_kit::component::separator::Separator::vertical().w_px().h_5().flex_none().color(palette.border))
              // The project tabs touch each other: no gap between them.
              .child(h_flex().h_full().items_center().children(self.render_favorite_projects(cx)))
              .child(rail_button("title-add", Icon::new(IconName::Plus), "Add project", false, &palette, |_, window, cx| {
                window.dispatch_action(Box::new(AddProject), cx)
              }))
              .child(div().flex_1())
              .when(ws_simulations::is_active(cx), |row| {
                row.child(Button::new("simulation-panel-toggle").ghost().xsmall().label("Simulation").selected(self.simulation_panel_open).on_click(
                  cx.listener(|this, _, _, cx| {
                    this.simulation_panel_open = !this.simulation_panel_open;
                    cx.notify();
                  }),
                ))
              })
              .child(self.render_panel_controls(cx))
          }))
          .child(
            div()
              .relative()
              .flex()
              .flex_col()
              .flex_1()
              .min_h_0()
              .child(match &self.activity_log {
                // Overlay the workspace content while keeping the left rail and its log toggle accessible.
                // The content keeps its size, and the grip on the top edge resizes the panel.
                Some((log, _)) => div()
                  .relative()
                  .flex_1()
                  .min_h_0()
                  .on_drag_move::<DraggedLogEdge>(cx.listener(|this, event: &DragMoveEvent<DraggedLogEdge>, _, cx| {
                    let height = (event.bounds.bottom() - event.event.position.y).clamp(ACTIVITY_LOG_MIN_HEIGHT, ACTIVITY_LOG_MAX_HEIGHT);
                    if this.activity_log_height != height {
                      this.activity_log_height = height;
                      cx.notify();
                    }
                  }))
                  .child(v_flex().size_full().child(content))
                  .child(
                    div()
                      .absolute()
                      .left(PROJECT_RAIL_WIDTH)
                      .right_0()
                      .bottom_0()
                      .h(self.activity_log_height)
                      .bg(palette.background)
                      .border_t_1()
                      .border_color(palette.border)
                      .occlude()
                      .child(log.clone())
                      .child(
                        div()
                          .id("activity-log-grip")
                          .absolute()
                          .top_0()
                          .left_0()
                          .right_0()
                          .h_1()
                          .cursor_row_resize()
                          .hover(|grip| grip.bg(palette.accent))
                          .on_drag(DraggedLogEdge, |_, _, _, cx| cx.new(|_| NoDragPreview)),
                      ),
                  )
                  .into_any_element(),
                None => content,
              })
              .when(ws_simulations::is_active(cx) && self.simulation_panel_open, |content| content.child(self.render_simulation_panel(cx))),
          )
      })
  }
}

/// A tab of the project bar being dragged.
#[derive(Clone)]
struct DraggedProjectTab(PathBuf);

/// The drag of a project tab shows nothing of its own.
struct NoDragPreview;

impl Render for NoDragPreview {
  /// Provide an empty drag entity when the project uses its own drag feedback.
  fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
    div()
  }
}
