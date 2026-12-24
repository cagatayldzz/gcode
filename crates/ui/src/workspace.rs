//! Owns a profile window's project, editor, terminal, Git, and settings state and routes its actions.

use crate::line_comments::CommentMode;
use crate::line_edits::{Direction as LineDirection, Operation as LineOperation};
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
  merge_dialog::{MergeDialog, MergeEvent},
  profiles::ProfileManager,
  project_search,
  project_setup::{CloneRequested, ProjectReady, ProjectSetup},
  pull_request::{PullRequestEvent, PullRequestForm, PullRequestTarget},
  settings::{settings_for, SettingsModel},
  settings_window::SettingsWindow,
  terminal::{Terminal, TerminalActivityChanged, TerminalExited, TerminalJobFinished},
  terminal_layout::{Arrangement, Direction, Node},
  theme::{apply_theme, colors, FONT_SIZE, FONT_SIZE_SM, FONT_SIZE_XS},
  updates::{AppUpdate, UpdatePanel},
  AddLineComment, AddProfile, AddProject, CheckForUpdates, ClearBuffer, ClosePane, CloseTab, CutEditorText, DeleteLine, DuplicateLineDown,
  DuplicateLineUp, EditProfiles, EnableProjectLanguageServers, FindInFile, LogOutProfile, MentionProjects, MoveLineDown, MoveLineUp, NewTerminal,
  OpenSettings, RemoveLineComment, ReplaceInFile, RestartPane, RevokeProjectTrust, SelectNextOccurrence, SplitDown, SplitRight, ToggleAllChanges,
  ToggleBlockComment, ToggleLineComment, ToggleTerminal, TrustProject, ViewOnHost,
};
use crate::{
  job_scope::{self, Draft},
  project_state::Retained,
};
use crate::{ToggleBottomTerminal, ToggleFullTerminal, ToggleSidePanel};
use gpui_kit::{base::Selectable as _, prelude::FluentBuilder as _};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariant, ButtonVariants as _},
    checkbox::Checkbox,
    dock::{panel_handle, DockArea, DockLayout},
    empty::{Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle},
    h_flex,
    input::{InputEvent, InputState, TextareaState},
    kbd::Kbd,
    label::Label,
    menu::PopupMenuItem,
    notification::Notification,
    progress::ProgressCircle,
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
use ws_hosting::{Connection, PullRequest, RepoRef, TokenStore as _};
use ws_storage::TerminalDock as TerminalPlace;
use ws_storage::{ProcessKind, Profile, Project, ProjectList, WindowMode, WindowPlacement};

mod accounts;
mod activity;
mod approvals;
mod automations;
// Keeps track of bases that fell behind `origin` and of pull requests that conflict.
mod base_state;
mod branches;
mod browser_pane;
mod changes;
mod chat_sync;
mod chat_titles;
mod chats;
mod checkpoints;
mod combine_threads;
mod command_palette;
mod commit;
/// The commit box's AI message generation.
mod commit_box;
mod commit_graph;
mod composer;
mod composer_places;
mod delegation;
mod device_pane;
mod discard_work;
mod drafts;
mod drawer;
mod editor_save;
mod editor_split;
mod entries;
mod extension_views;
mod file_actions;
mod folder_claims;
mod git;
mod git_maintenance;
mod git_panel;
mod graph_section;
mod image_preview;
mod issue_counts;
mod patches;
mod templates;
mod usage_button;
mod work_branches;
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
mod navigator;
// The trust gate counts the folder of the threads as the app's own.
pub(crate) use navigator::threads_dir;
mod navigator_sessions;
mod overview;
mod profiles;
mod project_actions;
mod project_card;
mod project_categories;
mod project_config;
mod project_menu;
mod project_refresh;
mod project_scripts;
mod project_tests;
mod projects;
mod pull_request_work;
mod quick_open;
mod render_git;
mod render_history;
mod render_menus;
mod render_panels;
mod render_problems;
mod render_projects;
mod safe_start;
mod search;
mod side_views;
mod snippets;
mod stall_alert;
mod terminals;
mod thread_selection;
// The card under the list of sessions that offers newer assistant programs.
mod tool_servers;
mod tool_update_card;
pub(crate) use tool_servers::{ListedServer, INSTRUCTION_FILES};
mod trust;

use file_actions::FileActions;
use helpers::*;
use terminals::Launch;

/// Height of the top band: the traffic lights and the title.
pub const TOOLBAR_HEIGHT: Pixels = px(48.);

/// The space the title band leaves at its left for the window buttons; what is placed in the band starts after it.
const TITLE_BAR_INSET: Pixels = px(96.);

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

/// How tall the branch list gets before it scrolls. It is taller than the project menu's lists because a repository has many
/// branches; a short window still caps it.
const BRANCH_LIST_MAX_HEIGHT: Pixels = px(560.);

/// The line under the Git bar: the branch menu starts below it, so that it does not cover it.
const BAR_BORDER: Pixels = px(1.);

/// The space between the Git bar and the branch menu that floats under it.
const MENU_GAP: Pixels = px(4.);

/// How far back the co-author suggestions look, and how many people they name.
pub(crate) const RECENT_COMMITS_FOR_AUTHORS: usize = 500;
pub(crate) const CO_AUTHORS_OFFERED: usize = 12;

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
/// many rounds (half a minute) it reads them again, for what the events leave out (ignored files, a missed event). An idle window on
/// an unchanged project does close to no work in between.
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
      SidebarTab::Explorer => "Explorer",
      SidebarTab::Search => "Search",
      SidebarTab::Git => "Git",
      SidebarTab::Extensions => "Extensions",
      SidebarTab::Contributed => "Extension",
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
  title: SharedString,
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
}

/// How many commits the History view loads at first, and loads more of each time the button at the end of the list is pressed.
const HISTORY_PAGE: usize = 50;

/// How long the window must rest before its place is written.
const WINDOW_SAVE_DELAY: Duration = Duration::from_millis(500);

/// The two tabs of the branch menu.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BranchTab {
  Branches,
  PullRequests,
}

/// Which panels stand around the conversation on screen, written or being written.
#[derive(Clone, Copy, Default)]
struct ConversationPanels {
  /// The terminal drawer under the conversation.
  drawer: bool,
  /// The panel at the right.
  side: bool,
  /// The panel at the right takes the whole width of the conversation's place.
  side_maximized: bool,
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
  /// What each account was said to have used of its limits; `None` when its assistant was asked and gave no figures.
  usage: std::collections::HashMap<crate::agent_accounts::Key, Option<ws_conversation::Usage>>,
  /// Asks the assistants again every few minutes.
  _usage: Task<()>,
  /// The questions about every account that the usage window asked for.
  _usage_now: Task<()>,
  /// The full name behind each agent sign-in that says it, by the agent's id and the id of an added account.
  account_names: std::collections::HashMap<crate::agent_accounts::Key, String>,
  /// Reads the names again; a newer reading replaces it.
  _account_names: Task<()>,
  /// The session logs the usage window has read, kept so that it opens at once the next time.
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
  /// Makes the workspace draw again when the open settings view changes: the workspace draws the view's parts itself.
  _settings_view_observer: Option<Subscription>,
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
  /// The picture shown large over the window, wherever it was opened from.
  image_preview: Option<image_preview::ImagePreview>,
  composer_input: Entity<TextareaState>,
  /// The optional name of the branch a new conversation's work goes to.
  composer_branch: Entity<InputState>,
  /// What is attached to the message of a new conversation, in the order of its marks.
  composer_attachments: Vec<PathBuf>,
  /// The mark under the pointer in that box, whose preview shows.
  composer_hovered_mark: crate::attachment_view::HoveredMark,
  /// The long pastes behind the marks in the box of a new conversation (see `pasted.rs`).
  composer_pasted: Vec<String>,
  /// The messages for new conversations that were not sent yet, listed as drafts until they start a conversation.
  thread_drafts: Vec<ws_conversation::ThreadDraft>,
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
  _chat_subscriptions: Vec<Subscription>,
  /// Takes in what other running apps save about conversations.
  _chat_sync: Option<Task<()>>,
  /// Looks at the schedule of the automations once a minute.
  _automations: Option<Task<()>>,
  /// The activity list has the main area, with what it is narrowed to.
  activity_open: bool,
  /// The Automations page takes the main area.
  automations_open: bool,
  /// That page, made when it is first shown: its search field needs a window.
  automations_page: Option<Entity<crate::automations_page::AutomationsPage>>,
  activity_search: Entity<InputState>,
  /// The search field over the column of projects and threads.
  navigator_search: Entity<InputState>,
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
  /// The projects the sessions of that column are narrowed to, in the order they were chosen; empty lists every project.
  navigator_project_filter: Vec<PathBuf>,
  /// The statuses the sessions of that column are narrowed to; empty lists every status.
  navigator_statuses: HashSet<ws_conversation::Status>,
  /// Whether the list of threads shows the archived conversations instead of the active ones.
  navigator_archived: bool,
  /// The last change of a conversation's place, offered in a notification to be taken back for a few seconds.
  navigator_undo: Option<navigator::Undo>,
  _navigator_undo_expiry: Option<Task<()>>,
  activity_projects: HashSet<PathBuf>,
  activity_programs: HashSet<SharedString>,
  activity_folded: HashSet<ws_conversation::Status>,
  /// How many finished conversations the Activity page lists.
  activity_done_shown: usize,
  /// The open issues of each project as the project menu shows them, with when they were last asked.
  issue_counts: std::collections::HashMap<PathBuf, (std::time::Instant, Option<SharedString>)>,
  /// The card of the approval queue the keyboard is on; `None` is the first.
  activity_selected: Option<SharedString>,
  /// The keyboard's place on the Activity page.
  activity_focus: FocusHandle,
  /// The row whose conversation is shown in the drawer of the activity list.
  activity_drawer: Option<SharedString>,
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
  /// What would make the branches readable again, when they could not be read because HEAD names a missing branch.
  head_repair: Option<ws_git::HeadRepair>,
  /// The repair that is running.
  head_repair_task: Option<Task<()>>,
  compare_open: bool,
  compare_filter: Entity<InputState>,
  compare_epoch: u64,
  /// A branch is being merged into the current one.
  merge_task: Option<Task<()>>,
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
  /// The drawer and the right panel of conversations. They belong to the window, so every conversation shows the same ones.
  panels: ConversationPanels,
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
  /// Lets one round of reading the open projects, and one count of changed lines, run at a time.
  project_status_gate: crate::refresh_gate::RefreshGate<()>,
  line_counts_gate: crate::refresh_gate::RefreshGate<()>,
  /// Own the active commit message job so closing the workspace cancels it.
  commit_generation: Option<commit_box::CommitGeneration>,
  /// The conversations whose work is being committed to a branch or pushed, by id, with the job.
  branch_jobs: HashMap<String, Task<()>>,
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
  naming_branches: Option<Task<()>>,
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
  /// The same for the branch button in the title band, which opens the same menu.
  title_branch_bounds: Rc<Cell<Bounds<Pixels>>>,
  /// Whether the open branch menu hangs from the title band's button rather than the Git bar's.
  branch_menu_from_title: bool,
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
  /// The width of a new conversation's page with its card.
  composer_room: crate::components::CardRoom,
  /// The open project's changes, the repository's too, arrive as events.
  watched: bool,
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
  /// The local servers of the project whose card is on screen, and the task that keeps looking for them.
  servers: Vec<ws_process::Server>,
  /// The ports whose servers are being stopped.
  stopping_servers: HashSet<u16>,
  _servers: Task<()>,
  /// The commands of each project's `tasks.json`, as last read for its card.
  shared_actions: HashMap<PathBuf, Vec<ws_storage::ProjectAction>>,
  /// Counts the changed lines for the card on screen; replaced when another card opens.
  card_changes: Option<Task<()>>,
  /// The branch read for the composer's card, with the project it was read in.
  composer_checked_out: Option<(PathBuf, Option<SharedString>)>,
  /// The authors the commit menu offers as co-authors, read when the history moves so that opening the menu reads nothing.
  recent_authors: Vec<(String, String)>,
  /// The browser of the right panel, and whether it is the surface on screen there.
  /// The tabs of the browser beside the conversations, and which of them is shown.
  browsers: Vec<browser_pane::BrowserTab>,
  /// The page on screen in the panel at the right, and the one in the drawer.
  side_browser: Option<EntityId>,
  drawer_browser: Option<EntityId>,
  /// The page chosen in the second editor group; `None` while its terminal or devices are chosen.
  split_browser: Option<EntityId>,
  /// The shells of the panel at the right, each with its project, and the one on screen there.
  side_shells: Vec<(PathBuf, Entity<Terminal>)>,
  side_shell: Option<EntityId>,
  /// The changes and the code shown inside the panel at the right.
  side_views: side_views::SideViews,
  /// The status chosen in the list of the Activity page; `None` shows every one.
  activity_status: Option<ws_conversation::Status>,
  _terminal_subscriptions: Vec<Subscription>,
  /// The welcome screen is drawn instead of the workspace.
  welcome_open: bool,
}

impl Workspace {
  /// Initialize and wire the editor, panels, and persisted state for a profile window.
  pub fn new(profile: Profile, window: &mut Window, cx: &mut Context<Self>) -> Self {
    // The first window of a profile loads its settings; later windows of it share them.
    let history_filter = cx.new(|cx| InputState::new(window, cx).placeholder("Search commits"));
    let settings = settings_for(&profile, cx);
    // Label the simulated workspace in the system window title and the visible title band.
    let title_suffix = if ws_simulations::is_active(cx) { " — Simulation" } else { "" };
    window.set_window_title(&format!("{} — {}{title_suffix}", ws_product::NAME, profile.name));
    {
      let preferences = settings.read(cx).preferences.clone();
      apply_theme(&preferences, window, cx);
    }
    let placement = Rc::new(Cell::new(None));
    let dock = crate::dock_skin::dock_area("workspace-dock", window, cx);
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
    let composer_model_search = cx.new(|cx| InputState::new(window, cx).placeholder("Search models…"));
    let composer_input = cx.new(|cx| {
      let (fewest, most) = crate::message_box::MESSAGE_LINES;
      TextareaState::new(window, cx).auto_grow(fewest, most).placeholder("Ask anything. @ files, $ skills, / commands")
    });
    let composer_branch = cx.new(|cx| InputState::new(window, cx).placeholder("Branch name (optional)"));
    let activity_search = cx.new(|cx| InputState::new(window, cx).placeholder("Search conversations"));
    let navigator_search = cx.new(|cx| InputState::new(window, cx).placeholder("Search sessions"));
    let project_filter = cx.new(|cx| InputState::new(window, cx).placeholder("Find a project"));
    let commit_message = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 8).placeholder(COMMIT_PLACEHOLDER));
    let branch_filter = cx.new(|cx| InputState::new(window, cx).placeholder("Find or create a branch"));
    let changes_filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter"));
    let extensions_panel = cx.new(|cx| extensions::ExtensionsPanel::new(window, cx));
    let extension_page = cx.new(|cx| extensions::ExtensionPage::new(extensions_panel.clone(), cx));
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
      pane_tabs: Vec::new(),
      terminal_pane_tab: false,
      device_pane: false,
      device_before: Default::default(),
      device_screen: None,
      device_second: None,
      device_split: false,
      usage: Default::default(),
      _usage: Self::watch_usage(usage_button::FIRST, cx),
      _usage_now: Task::ready(()),
      account_names: Default::default(),
      _account_names: Task::ready(()),
      usage_logs: Default::default(),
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
      _settings_view_observer: None,
      app_settings: None,
      explorer_scroll: UniformListScrollHandle::default(),
      search_open: false,
      explorer_search: false,
      search_state: cx.new(|cx| InputState::new(window, cx).placeholder("Search")),
      search_subscriptions: Vec::new(),
      search_replace: cx.new(|cx| InputState::new(window, cx).placeholder("Replace")),
      search_include: cx.new(|cx| InputState::new(window, cx).placeholder("e.g. *.rs, src")),
      search_exclude: cx.new(|cx| InputState::new(window, cx).placeholder("e.g. *.lock, vendor")),
      search_options: Default::default(),
      search_show_replace: false,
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
      composer: None,
      composer_input: composer_input.clone(),
      composer_branch: composer_branch.clone(),
      composer_attachments: Vec::new(),
      composer_hovered_mark: None,
      composer_pasted: Vec::new(),
      thread_drafts: Vec::new(),
      unsaved_drafts: HashSet::new(),
      draft_writer: None,
      composer_model_search: composer_model_search.clone(),
      image_preview: None,
      chats: Vec::new(),
      shown_chat: None,
      picked: thread_selection::Picked::new(cx),
      _chat_subscriptions: Vec::new(),
      _chat_sync: None,
      _automations: None,
      history_filter: history_filter.clone(),
      activity_open: false,
      automations_open: false,
      automations_page: None,
      activity_search: activity_search.clone(),
      navigator_search: navigator_search.clone(),
      projects_menu_open: false,
      projects_menu_bounds: Rc::default(),
      projects_menu_column_bounds: Rc::default(),
      projects_menu_from_column: false,
      project_filter: project_filter.clone(),
      navigator_project_filter: Vec::new(),
      navigator_statuses: HashSet::new(),
      navigator_archived: false,
      navigator_undo: None,
      _navigator_undo_expiry: None,
      activity_projects: HashSet::new(),
      activity_programs: HashSet::new(),
      // The approved ones are out of the way until asked for.
      activity_folded: HashSet::new(),
      activity_done_shown: approvals::DONE_PAGE,
      issue_counts: Default::default(),
      activity_selected: None,
      activity_focus: cx.focus_handle(),
      activity_drawer: None,
      project_branches: HashMap::new(),
      commit_message: commit_message.clone(),
      git_tree: false,
      commit_files: HashMap::new(),
      line_counts: HashMap::new(),
      line_counts_read: None,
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
      head_repair: None,
      head_repair_task: None,
      compare_open: false,
      compare_filter: compare_filter.clone(),
      compare_epoch: 0,
      merge_task: None,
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
      history_unpushed_only: false,
      history_list: Default::default(),
      history_error: None,
      switching_branch: None,
      main_branch_task: None,
      history_limit: HISTORY_PAGE,
      history_scroll: ScrollHandle::new(),
      changes_focus: cx.focus_handle(),
      history_focus: cx.focus_handle(),
      branch_scroll: ScrollHandle::new(),
      compare_scroll: ScrollHandle::new(),
      changes_scroll: VirtualListScrollHandle::new(),
      navigator_scroll: ScrollHandle::new(),
      change_sizes: RefCell::new(Rc::new(Vec::new())),
      index_task: Task::ready(()),
      window_active: true,
      menu_host: None,
      menu_profiles: Vec::new(),
      problems_open: false,
      activity_log: None,
      activity_log_height: ACTIVITY_LOG_HEIGHT,
      terminal_open: false,
      panels: ConversationPanels::default(),
      drawer_maximized: false,
      system_terminal: false,
      terminal_place: settings.read(cx).preferences.terminal_dock,
      right_panel_width: RIGHT_PANEL_WIDTH,
      split_open: false,
      split_expanded: false,
      split_maximized: false,
      first_maximized: false,
      second_device_active: false,
      project_status: HashMap::new(),
      project_status_read: None,
      project_status_gate: Default::default(),
      line_counts_gate: Default::default(),
      commit_generation: None,
      branch_jobs: HashMap::new(),
      returning_work: HashSet::new(),
      combining: None,
      folder_claims: HashMap::new(),
      merge_check: None,
      base_checks: Default::default(),
      merge_checked: None,
      naming_branches: None,
      remote_work: None,
      remote_task: None,
      remote_finish: None,
      remote_runs: 0,
      branch_menu_open: false,
      branch_trigger_bounds: Rc::default(),
      title_branch_bounds: Rc::default(),
      branch_menu_from_title: false,
      sidebar_edge: Rc::default(),
      split_edge: Rc::default(),
      branches: Vec::new(),
      branch_filter: branch_filter.clone(),
      changes_filter: changes_filter.clone(),
      extensions_panel: extensions_panel.clone(),
      extension_page,
      contributed: Vec::new(),
      contributed_tab: None,
      window_save: Task::ready(()),
      placement: placement.clone(),
      _window_bounds: cx.observe_window_bounds(window, |this, window, cx| this.remember_window(window, cx)),
      _backup_events: Self::listen_to_backups(window, cx),
      _placement_on_quit: cx.on_app_quit(|this, cx| {
        this.save_placement_now();
        // The last words typed may still wait for the pause that saves them.
        this.flush_drafts(cx);
        // Searches and other board jobs stop with the app.
        this.jobs.shutdown();
        for editor in this.editor_panels() {
          if let Err(error) = editor.update(cx, |editor, cx| editor.flush_recovery(cx)) {
            crate::failures::report(format!("Could not checkpoint unsaved edits: {error}"), cx);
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
        cx.subscribe_in(&change_view, window, |this, _, _: &crate::change_view::CloseChange, _, cx| {
          this.selected_change = None;
          cx.notify();
        }),
        cx.subscribe_in(&change_view, window, |this, _, request: &crate::change_view::StageRequest, window, cx| {
          this.stage_change(request, window, cx);
        }),
        // Refresh commit readiness when the summary changes, including programmatic edits that do not emit InputEvent.
        cx.observe(&history_filter, |this, _, cx| this.rebuild_history(cx)),
        cx.observe(&commit_message, |_, _, cx| cx.notify()),
        cx.observe(&activity_search, |_, _, cx| cx.notify()),
        cx.observe(&navigator_search, |_, _, cx| cx.notify()),
        cx.observe(&project_filter, |_, _, cx| cx.notify()),
        // ⌘↩ in the message of a new conversation sends it.
        // Typing in the branch search filters the list as it is written.
        // Typing in the model search narrows the models of the card.
        cx.subscribe(&composer_model_search, |_, _, event: &InputEvent, cx| {
          if matches!(event, InputEvent::Change) {
            cx.notify();
          }
        }),
        cx.observe(&composer_branch, |this, _, cx| this.keep_draft(cx)),
        // Every change of the message, typed or put in by the app, is kept in its draft. Observing covers both kinds.
        cx.observe(&composer_input, |this, input, cx| {
          crate::attachment_view::sync_tokens(&input, &this.composer_attachments, cx);
          this.keep_draft(cx);
        }),
        cx.subscribe_in(&composer_input, window, |this, _, event: &InputEvent, window, cx| {
          // Enter starts the conversation, as it sends a message in one; Shift+Enter only adds a line break.
          if matches!(event, InputEvent::PressEnter { shift: false, .. }) {
            this.start_conversation(window, cx);
          }
        }),
        // ⌘↩ in the message commits.
        cx.subscribe_in(&commit_message, window, |this, _, event: &InputEvent, window, cx| {
          if matches!(event, InputEvent::PressEnter { secondary: true, .. }) {
            this.commit_changes(window, cx);
          }
        }),
        // The menus list what the filter field matches.
        cx.subscribe(&branch_filter, |_, _, _: &InputEvent, cx| cx.notify()),
        cx.subscribe(&changes_filter, |_, _, _: &InputEvent, cx| cx.notify()),
        // Keep the right panel open and refresh its extension setup prompt when availability changes.
        cx.subscribe(&extensions_panel, |_, _, _: &extensions::ExtensionsChanged, cx| cx.notify()),
        // Installing, removing, switching on or off an extension, in any window, adds or takes away the views it contributes.
        cx.observe_global_in::<extensions::ExtensionState>(window, |this, window, cx| this.reconcile_extension_views(window, cx)),
        // Choosing an extension shows its page in the main area.
        cx.subscribe(&extensions_panel, |_, _, _: &extensions::ExtensionSelected, cx| cx.notify()),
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
          // An account may have been added, removed or signed in while a new conversation is being written.
          if this.composer.is_some() {
            this.read_account_names(cx);
          }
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
            crate::failures::save_failed("the settings", error, cx);
          }
          // The theme, colors, fonts, opacity, agents and their accounts are the same in every profile.
          crate::settings::share_across_profiles(&settings, cx);
          apply_theme(&preferences, window, cx);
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
      servers: Vec::new(),
      stopping_servers: HashSet::new(),
      _servers: Self::watch_servers(cx),
      shared_actions: HashMap::new(),
      card_changes: None,
      composer_checked_out: None,
      recent_authors: Vec::new(),
      browsers: Vec::new(),
      side_browser: None,
      drawer_browser: None,
      split_browser: None,
      side_shells: Vec::new(),
      side_shell: None,
      side_views: Default::default(),
      activity_status: None,
      _terminal_subscriptions: Vec::new(),
      _appearance: cx.observe_window_appearance(window, |this, window, cx| {
        let preferences = this.settings.read(cx).preferences.clone();
        apply_theme(&preferences, window, cx)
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
          // A pushed branch may have been merged in the browser meanwhile.
          this.check_merged(true, cx);
          // What the services say may have changed while another window was in front.
          this.refresh_panels(cx);
        }
      }),
      watched: false,
      composer_room: Default::default(),
      _refresh_task: cx.spawn_in(window, async move |this, cx| {
        let mut round = 0u32;
        loop {
          cx.background_executor().timer(REFRESH_INTERVAL).await;
          round = round.wrapping_add(1);
          let refreshed = this.update_in(cx, |this, window, cx| {
            if this.window_active || round.is_multiple_of(BACKGROUND_REFRESH_EVERY) {
              if !this.watched || round.is_multiple_of(WATCHED_REFRESH_EVERY) {
                this.refresh_in_background(cx);
              }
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
    // Worktrees among the projects are not rows of their own in the navigator.
    this.load_chats(window, cx);
    this.load_thread_drafts(cx);
    this._automations = Some(Self::watch_automations(window, cx));
    this.refresh_after_change(cx);
    this.warm_index(cx);
    // A shell launch failure is shown in the notification layer, which the Kit attaches after construction.
    cx.defer_in(window, |this, window, cx| {
      this.ensure_shown_terminal(window, cx);
      crate::failures::show_waiting(window, cx);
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

  /// Restart Session (terminal menu): starts the shell that has the keyboard again.
  pub fn restart_focused_pane(&mut self, _: &RestartPane, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(terminal) = self.focused_terminal(window, cx) {
      self.restart_pane(terminal, window, cx);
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
    let commit_shown = self.sidebar_tab == SidebarTab::Git && self.selected_commit.is_some() && self.git_view != GitView::Changes;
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
      // The subject is drawn above the details: the title band holds nothing but the window buttons and the project switcher.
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
      // The header stays above the diff: the title band holds nothing but the window buttons and the project switcher.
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
    } else if self.sidebar_tab == SidebarTab::Git && self.sidebar_visible && !self.zen && self.git.is_some() {
      Empty::new()
        .size_full()
        .child(
          EmptyHeader::new()
            .media(EmptyMedia::new().with_variant(EmptyMediaVariant::Icon).child(Icon::empty().path("icons/git-compare.svg")))
            .title(EmptyTitle::new().child("Select a change to see its diff")),
        )
        .into_any_element()
    } else if let Some(side) = self.file_actions.visible_side(cx) {
      h_resizable("editor-side-split").child(resizable_panel().child(self.dock.clone())).child(resizable_panel().child(side)).into_any_element()
    } else {
      self.dock.clone().into_any_element()
    };
    let reviewing = self.sidebar_tab == SidebarTab::Git && self.sidebar_visible && !self.zen && self.git.is_some();
    // One row runs over the side panel and the editor: what the panel shows, then the editor's tabs. With two editors side by side the
    // row is the first one's; the second has a strip of its own.
    let tab_row = !self.zen && !self.full_area_open();
    // The editor draws no strip of its own: the row under the title band carries its tabs.
    let tabs_above = tab_row;
    // The pages of the extensions, of the contributed views and of Git have no editor tabs: no empty row is left over them.
    let pages_with_tabs = !matches!(self.sidebar_tab, SidebarTab::Extensions | SidebarTab::Contributed | SidebarTab::Git);
    self.editor_panel.update(cx, |panel, cx| panel.set_tabs_above(tabs_above, cx));
    // The button of the strip that shows the lower terminal is lit while that terminal is there.
    let bottom_terminal = self.terminal_open && !self.system_terminal && self.terminal_place == TerminalPlace::Bottom;
    self.editor_panel.update(cx, |panel, _| panel.set_bottom_terminal(bottom_terminal));
    // The pages of the extensions have no line under the strip: the side panel and the page beside it are one surface.
    let strip_line = !(self.sidebar_visible && matches!(self.sidebar_tab, SidebarTab::Extensions | SidebarTab::Contributed | SidebarTab::Git));
    self.editor_panel.update(cx, |panel, _| panel.set_strip_line(strip_line));
    // The plus button that opens a view in the pane ends the list of open files, in each group's strip.
    let simulator = self.simulator_view();
    let menu = render_panels::PaneMenu {
      simulating: self.sidebar_tab == SidebarTab::Contributed && simulator.is_some() && self.contributed_tab == simulator,
      has_simulator: simulator.is_some(),
      focus: self.focus_handle.clone(),
    };
    let add = |id: &'static str| {
      let menu = menu.clone();
      Some(std::rc::Rc::new(move || render_panels::pane_add_button(id, menu.clone()).into_any_element()) as std::rc::Rc<dyn Fn() -> AnyElement>)
    };
    // Only the rightmost group of a split has the plus button; the first editor has none.
    self.editor_panel.update(cx, |panel, _| panel.set_group_add(None));
    // Two editors: each group keeps its own tab strip under the title band, which holds nothing of the pages.
    let maximized = self.split_maximized;
    // The first group has its own maximize button while two groups are shown.
    let split_shown = self.split_open && self.split_editor.is_some() && tab_row && !reviewing;
    self.editor_panel.update(cx, |panel, _| {
      panel.set_maximizing(split_shown.then_some(self.first_maximized));
      panel.set_maximizes_first(true);
    });
    if let Some(split) = self.split_editor.clone() {
      split.update(cx, |panel, cx| {
        panel.set_group_add(add("group-pane-open"));
        panel.set_tabs_above(false, cx);
        // Empty, the second group offers the surfaces that can fill it.
        panel.set_surfaces(Some(simulator.is_some()));
        // The second group has the button that gives it the whole area.
        panel.set_maximizing(Some(maximized));
      });
    }
    // Under Changes the dock is not drawn, so tabs that have no row of their own are put over the diff; choosing one goes back to the files.
    let editor_area = match !tabs_above && self.editor_panel.read(cx).has_tabs() && reviewing {
      true => {
        let tabs = self.editor_panel.update(cx, |panel, cx| panel.detached_tabs(cx));
        v_flex()
          .size_full()
          .child(div().id("changes-tabs").flex_none().child(tabs).on_click(cx.listener(|this, _, window, cx| this.show_code(window, cx))))
          .child(div().flex_1().min_h_0().w_full().child(editor_area))
          .into_any_element()
      }
      false => editor_area,
    };
    // Choose the editor surface before attaching the independently visible panels.
    let editor_area = if !cloning && self.active_project_missing() && !self.editor_panels().any(|panel| panel.read(cx).has_unsaved_tabs()) {
      self.render_missing_project(cx)
    } else if self.projects.active.is_none() && !self.editor_panels().any(|panel| panel.read(cx).has_tabs()) {
      // No project is open (every favorite was removed): say so instead of showing an empty editor. Files that are open, such as
      // recovered edits, keep the editor.
      // One button, which opens the same project menu as the folder button of the title band.
      v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .child(
          Button::new("no-project-choose")
            .primary()
            .icon(Icon::empty().path("icons/folder-open.svg"))
            .label("Choose a project")
            .on_click(cx.listener(|this, _, window, cx| this.set_projects_menu(true, window, cx))),
        )
        .into_any_element()
    } else {
      editor_area
    };
    // In the second editor's place the terminals are drawn with that group, below.
    let terminal_shown = self.terminal_visible() && !self.terminal_in_split();
    let main_area = if terminal_shown && self.shown_terminal_place() == TerminalPlace::Bottom {
      v_resizable("bottom-terminal-split")
        .child(resizable_panel().child(editor_area))
        .child(resizable_panel().size(window.rem_size() * 15.).child(self.render_terminal_area(cx)))
        .into_any_element()
    } else if terminal_shown && self.shown_terminal_place() == TerminalPlace::Right {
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
    // The menu and the page of the settings view that is open, taken from its entity; they are drawn in a modal over the window.
    let settings_parts =
      if let Some(settings) = self.app_settings.clone() { Some(settings.update(cx, |settings, cx| settings.parts(window, cx))) } else { None };
    // The browser's view is native and lies over everything drawn here, so each frame says whether it may show.
    self.sync_browser(split_shown && !self.full_area_open() && !self.first_maximized, window, cx);
    let content = h_flex()
      .flex_1()
      .min_h_0()
      // The project rail runs down the left edge, under the title band.
      .when(!self.zen, |row| row.child(self.render_project_rail(cx)))
      .child(
        self.beside_navigator(
          h_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(if self.full_area_open() {
              // The terminals take the whole window under the title band: no sidebar and no status bar, like a terminal window. The activity row
              // stays above them, so every view can still be chosen. The status bar stays under the
              // terminals; the other full-width views have none.
              if let Some(chat) = self.shown_chat.clone() {
                // The terminal drawer is under the conversation, with a line between them.
                let drawer = self.panels.drawer;
                let above = self.render_chat_with_side(chat, window.rem_size(), cx);
                div().flex_1().min_w_0().h_full().child(self.with_terminal_drawer(above, drawer, window.rem_size(), cx)).into_any_element()
              } else if self.composer.is_some() {
                let composer = self.render_composer_with_panels(window, cx);
                div().flex_1().min_w_0().h_full().child(composer).into_any_element()
              } else if let Some(page) = self.automations_page.clone().filter(|_| self.automations_open) {
                div().flex_1().min_w_0().h_full().child(page).into_any_element()
              } else if self.activity_open {
                div().flex_1().min_w_0().h_full().child(self.render_activity(cx)).into_any_element()
              } else {
                // Chosen from the plus button, the terminals sit under the tab row like the other views and the row stays to switch back.
                let tab_row = self.terminal_pane_tab.then(|| self.render_tab_row(false, false, cx));
                v_flex().flex_1().min_w_0().h_full().children(tab_row).child(div().flex_1().min_h_0().w_full().child(main_area)).into_any_element()
              }
            } else {
              // Keep the editor layout identical when the left panel is hidden.
              let main_column = v_flex()
                .size_full()
                .min_w_0()
                .overflow_hidden()
                .child(div().flex_1().min_h_0().min_w_0().w_full().overflow_hidden().child(main_area))
                .when(!self.zen && self.problems_open && self.sidebar_tab != SidebarTab::Git, |column| {
                  column.children(self.render_problems_panel(cx))
                });
              let below = if !self.sidebar_visible || self.zen {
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
                    h_resizable("side-panel-split")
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
                      // `fixed`: the panel keeps the width the user gave it when the window is resized; only the main area changes.
                      .child(
                        resizable_panel()
                          .size(sidebar_width)
                          .size_range(crate::settings::SIDEBAR_MIN_WIDTH..crate::settings::SIDEBAR_MAX_WIDTH)
                          .fixed()
                          .child(if tab_row {
                            // The row is cut at the panel's edge, so the line between the panel and the editor runs up through it.
                            v_flex()
                              .size_full()
                              .child(div().flex_1().min_h_0().w_full().child(self.render_sidebar(window, cx)))
                              .child(self.edge_probe(cx))
                              .into_any_element()
                          } else {
                            self.render_sidebar(window, cx).into_any_element()
                          }),
                      )
                      // The status bar belongs to the editor: the panel runs down to the bottom of the window.
                      .child(resizable_panel().child(if tab_row {
                        v_flex()
                          .size_full()
                          // The editor's tabs are the row over its area, under the title band.
                          .children(pages_with_tabs.then(|| self.render_tab_row(tabs_above, reviewing, cx)))
                          .child(div().flex_1().min_h_0().w_full().child(main_column))
                          .into_any_element()
                      } else {
                        main_column.into_any_element()
                      })),
                  )
                  .into_any_element()
              };
              let column = v_flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_hidden()
                // With the side panel shown the row is cut into its two parts, one over the panel and one over the editor.
                .children((tab_row && !self.sidebar_visible).then(|| self.render_tab_row(tabs_above, reviewing, cx)))
                .child(h_flex().flex_1().min_h_0().w_full().child(below))
                .into_any_element();
              // Two editors split the whole area under the title band, the tab row included: the first with the side panel and its
              // row, the second with a strip of its own from the top edge down.
              match self.split_editor.as_ref().filter(|_| self.split_open && tab_row && !reviewing && !self.first_maximized) {
                Some(side) => {
                  // The terminals chosen from the plus button take this group's place, under a row of their own.
                  let second = if let Some(page) = self.split_page() {
                    self.render_split_browser(page, cx)
                  } else if self.terminal_in_split() && self.terminal_visible() && !(self.device_in_split() && self.second_device_active) {
                    self.render_split_terminal(cx)
                  } else if self.device_in_split() {
                    self.render_split_device(cx)
                  } else {
                    side.clone().into_any_element()
                  };
                  // The left edge of the second group is measured, so its strip in the title band starts there.
                  let second = div().relative().size_full().child(second).child(self.edge_probe_left(&self.split_edge, cx)).into_any_element();
                  // Maximized, the second group takes the editor's whole area: the first group's column is not drawn, but the side panel,
                  // which that column carries, stays at its width and the second group fills the rest.
                  if self.split_maximized {
                    let side_panel = (self.sidebar_visible && !self.zen).then(|| {
                      v_flex()
                        .flex_none()
                        .w(sidebar_width)
                        .h_full()
                        .overflow_hidden()
                        .border_r_1()
                        .border_color(palette.border)
                        .child(div().flex_1().min_h_0().w_full().child(self.render_sidebar(window, cx)))
                        // The panel's edge is measured here, so the title band's parts line up with it as they do with the column.
                        .child(self.edge_probe(cx))
                    });
                    h_flex()
                      .flex_1()
                      .min_w_0()
                      .h_full()
                      .overflow_hidden()
                      .children(side_panel)
                      .child(div().flex_1().min_w_0().h_full().overflow_hidden().child(second))
                      .into_any_element()
                  } else {
                    div()
                      .flex_1()
                      .min_w_0()
                      .h_full()
                      .overflow_hidden()
                      .child(
                        // The group's id changes with the state, so the widths start again from the sizes of that state.
                        h_resizable(if self.split_expanded { "editable-editor-split-expanded" } else { "editable-editor-split" })
                          .child(resizable_panel().child(column))
                          .child(if self.split_expanded {
                            resizable_panel().size(window.rem_size() * 16.).child(second)
                          } else {
                            // The second group takes about a third of the width at first; the handle moves it from there.
                            resizable_panel().size(window.viewport_size().width * 0.3).child(second)
                          }),
                      )
                      .into_any_element()
                  }
                }
                None => column,
              }
            })
            .into_any_element(),
          cx,
        ),
      )
      .into_any_element();
    v_flex()
      .id("workspace")
      .key_context("Workspace")
      .track_focus(&self.focus_handle)
      // A click that reaches the application is outside the browser's page, so the keyboard comes back from it.
      .capture_any_mouse_down(cx.listener(|this, _, _, cx| {
        for tab in &this.browsers {
          tab.view.read(cx).release_keyboard();
        }
      }))
      .when(self.full_area_open() || self.terminal_visible(), |this| {
        let command_held = window.modifiers().secondary(cx);
        this.on_modifiers_changed(move |event, window, cx| {
          if event.modifiers.secondary(cx) != command_held {
            window.refresh();
          }
        })
      })
      .on_action(cx.listener(Self::add_project))
      .on_action(cx.listener(Self::open_settings))
      .on_action(cx.listener(Self::focus_settings_search))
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
      .on_action(cx.listener(Self::toggle_side_panel))
      .on_action(cx.listener(Self::toggle_bottom_terminal))
      .on_action(cx.listener(Self::toggle_full_terminal))
      .on_action(cx.listener(Self::toggle_terminal))
      .on_action(cx.listener(Self::toggle_all_changes))
      .on_action(cx.listener(Self::open_changed_file))
      .on_action(cx.listener(Self::run_file_command))
      .on_action(cx.listener(Self::run_file_location))
      .on_action(cx.listener(Self::split_right))
      .on_action(cx.listener(Self::view_on_host))
      .on_action(cx.listener(Self::split_down))
      .on_action(cx.listener(Self::save_file))
      .on_action(cx.listener(Self::toggle_editor_split))
      .on_action(cx.listener(Self::toggle_split_expand))
      .on_action(cx.listener(Self::toggle_split_maximize))
      .on_action(cx.listener(Self::toggle_first_maximize))
      .on_action(cx.listener(Self::toggle_activity_log_action))
      .on_action(cx.listener(Self::new_thread))
      .on_action(cx.listener(Self::toggle_terminal_dock))
      .on_action(cx.listener(Self::show_project_scripts))
      .on_action(cx.listener(Self::show_project_tests))
      .on_action(cx.listener(Self::show_projects_dashboard))
      .on_action(cx.listener(Self::run_test_at_cursor))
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
      .on_action(cx.listener(Self::restore_from_r2))
      .on_action(cx.listener(Self::back_up_now))
      .on_action(cx.listener(Self::verify_backup))
      .on_action(cx.listener(Self::show_backup_settings))
      .on_action(cx.listener(Self::new_ssh_terminal))
      .on_action(cx.listener(Self::review_pull_request))
      .on_action(cx.listener(Self::show_files_pane))
      .on_action(cx.listener(Self::show_changes_pane))
      .on_action(cx.listener(Self::show_terminal_pane))
      .on_action(cx.listener(Self::show_browser_pane))
      .on_action(cx.listener(Self::show_simulator_pane))
      .on_action(cx.listener(Self::stop_terminal_command))
      .on_action(cx.listener(Self::show_running_commands))
      .on_action(cx.listener(Self::show_git_policy))
      .on_action(cx.listener(Self::control_script))
      .on_action(cx.listener(Self::add_project_action))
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
      .on_action(cx.listener(Self::restart_focused_pane))
      .on_action(cx.listener(Self::mention_projects))
      .on_action(cx.listener(Self::show_shortcuts))
      .on_action(cx.listener(Self::close_image_preview))
      .on_action(cx.listener(Self::clear_thread_selection))
      .on_action(cx.listener(Self::toggle_problems))
      .on_action(cx.listener(Self::select_previous_row))
      .on_action(cx.listener(Self::select_next_row))
      .relative()
      .size_full()
      .bg(crate::theme::surface(theme.background, cx))
      .text_color(theme.foreground)
      .text_size(FONT_SIZE)
      // The welcome screen stands in for everything under the root, which keeps handling the commands.
      .map(|root| {
        if self.welcome_open {
          return root.child(self.render_welcome(cx));
        }
        root
          .children(self.render_branch_menu(window, cx))
          .children(self.render_projects_menu(window, cx))
          .children(self.render_image_preview(cx))
          .child(
            TitleBar::new()
              .h(TOOLBAR_HEIGHT)
              .pl(TITLE_BAR_INSET)
              .bg(crate::theme::surface(palette.rail, cx))
              // The line under the band runs the whole width of the window on every screen, across the sidebar too.
              .border_b_1()
              .border_color(palette.border)
              .child(if self.zen {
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
                // The window buttons and the project switcher on the left; at the right, the editor's layout buttons (bottom terminal and
                // split) while the Code view is chosen. The rest of the band moves the window and stays empty.
                // A conversation on screen brings its own two switches (terminal drawer, right panel) to the same place.
                let layout = match self.shown_chat.clone() {
                  Some(chat) => {
                    let panels = self.panels;
                    Some(chat.update(cx, |chat, cx| chat.layout_buttons(panels.drawer, panels.side, cx).into_any_element()))
                  }
                  None if self.composer.is_some() => self.composer_layout_buttons(cx),
                  None => (!self.full_area_open() && self.sidebar_visible && self.sidebar_tab == SidebarTab::Explorer)
                    .then(|| self.editor_panel.read(cx).layout_buttons().into_any_element()),
                };
                // A press on a control stays with it: two quick clicks there must not zoom the window, as they do on the empty band.
                let keep = |control: Div| control.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
                h_flex()
                  .size_full()
                  .relative()
                  .items_center()
                  .child(keep(div().h_full().flex_none()).child(self.render_project_switcher(cx)))
                  .children(layout.map(|layout| keep(div()).absolute().top_0().bottom_0().right_2().flex().items_center().child(layout)))
              }),
          )
          .child(
            div().relative().flex().flex_col().flex_1().min_h_0().child(match &self.activity_log {
              // Overlay the workspace content; the log button stays in the rail.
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
            }),
          )
          .children(settings_parts.map(|(menu, body)| self.render_settings_modal(menu, body, cx)))
      })
  }
}

impl Workspace {
  /// The terminals in the place of the second editor: a row with their tab and its close button, and the terminals under it.
  fn render_split_terminal(&self, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    // The group has a row of its own for the tabs of its surfaces.
    let tabs = self.second_surface_tabs(cx);
    v_flex()
      .size_full()
      .children(
        (!tabs.is_empty())
          .then(|| h_flex().flex_none().h_10().px_2().gap_1().items_center().border_b_1().border_color(palette.border).children(tabs)),
      )
      .child(div().flex_1().min_h_0().w_full().child(self.render_terminal_area(cx)))
      .into_any_element()
  }

  /// The tab of the terminals chosen into the second group: the mark, the name and a cross that closes them. The chosen tab is filled;
  /// the other is chosen by a click.
  pub(super) fn split_terminal_tab(&self, active: bool, cx: &mut Context<Self>) -> Stateful<Div> {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let close = Button::new("split-terminal-close")
      .ghost()
      .xsmall()
      .icon(Icon::new(IconName::Close).text_color(muted))
      .tooltip("Close the terminal")
      .on_click(cx.listener(|this, _, window, cx| this.hide_terminal(window, cx)));
    h_flex()
      .id("split-terminal-tab")
      .h_7()
      .px_2p5()
      .gap_2()
      .items_center()
      .rounded_md()
      .cursor_pointer()
      .when(active, |tab| tab.bg(crate::theme::raised(palette.surface_alt, cx)))
      .when(!active, |tab| tab.hover(|tab| tab.bg(palette.hover)))
      .on_click(cx.listener(|this, _, _, cx| {
        this.split_browser = None;
        this.second_device_active = false;
        cx.notify();
      }))
      .child(Icon::empty().path("icons/terminal.svg").size_4())
      .child(Label::new("Terminal").font_weight(FontWeight::SEMIBOLD))
      .child(close)
  }

  /// Settings in a window of their own over the dimmed workspace: the menu at the left, the page at the right and a button that closes
  /// them. A click on the dimmed area closes them too. The workspace under it keeps its place.
  fn render_settings_modal(&self, menu: AnyElement, body: AnyElement, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let close = Button::new("settings-close")
      .ghost()
      .small()
      .icon(IconName::Close)
      .tooltip("Close")
      .accessibility_label("Close settings")
      .on_click(cx.listener(|this, _, window, cx| this.close_settings(window, cx)));
    // Drawn after everything else in the window, so that a terminal or a device under it cannot show through or over the window.
    deferred(
      div()
        .id("settings-modal")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        // The shade is a sibling of the window, so that a click in the window does not reach it.
        .child(
          div()
            .id("settings-shade")
            .absolute()
            .inset_0()
            .occlude()
            .bg(gpui_kit::black().opacity(crate::theme::MODAL_SHADE))
            .on_click(cx.listener(|this, _, window, cx| this.close_settings(window, cx))),
        )
        .child(
          div()
            .relative()
            .w(relative(0.82))
            .max_w(rems(72.))
            .h(relative(0.86))
            .rounded_md()
            .border_1()
            .border_color(palette.border)
            // Solid whatever the window's opacity: a window over the window must not show the desktop through it.
            .bg(palette.background)
            .shadow_xl()
            .overflow_hidden()
            .occlude()
            .child(crate::settings::settings_split(menu, body, cx))
            .child(div().absolute().top_2().right_3().child(close)),
        ),
    )
    .with_priority(3)
    .into_any_element()
  }

  /// The row over the editor: its tabs when they are here.
  fn render_tab_row(&self, with_tabs: bool, reviewing: bool, cx: &mut Context<Self>) -> AnyElement {
    h_flex().flex_none().w_full().child(self.render_tab_row_rest(with_tabs, reviewing, cx)).into_any_element()
  }

  /// Measures the left edge of the element it is placed over into `cell`, and draws again when it moves.
  fn edge_probe_left(&self, cell: &Rc<Cell<Pixels>>, cx: &mut Context<Self>) -> impl IntoElement {
    let edge = cell.clone();
    let workspace = cx.entity();
    canvas(
      move |bounds, window, _| {
        if edge.get() != bounds.left() {
          edge.set(bounds.left());
          let workspace = workspace.clone();
          window.on_next_frame(move |_, cx| workspace.update(cx, |_, cx| cx.notify()));
        }
      },
      |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
  }

  /// Measures the right edge of the element it is placed over, so the line in the title band lands on the sidebar's real edge.
  pub(super) fn edge_probe(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let edge = self.sidebar_edge.clone();
    let workspace = cx.entity();
    canvas(
      move |bounds, window, _| {
        if edge.get() != bounds.right() {
          edge.set(bounds.right());
          // The band was already drawn with the old edge: draw once more with the new one.
          let workspace = workspace.clone();
          window.on_next_frame(move |_, cx| workspace.update(cx, |_, cx| cx.notify()));
        }
      },
      |_, _, _, _| {},
    )
    // From the corner of the box, whatever padding the box has: the edge measured is the box's own.
    .absolute()
    .top_0()
    .left_0()
    .size_full()
  }

  /// The rest of the row: the editor's tabs, or a plain stretch with a line under it when they are not here.
  fn render_tab_row_rest(&self, with_tabs: bool, reviewing: bool, cx: &mut Context<Self>) -> AnyElement {
    let tabs = with_tabs.then(|| self.editor_panel.update(cx, |panel, cx| if reviewing { panel.detached_tabs(cx) } else { panel.lifted_tabs(cx) }));
    let border = colors(cx).border;
    match tabs {
      Some(tabs) => div()
        .id("tab-row")
        .flex_1()
        .min_w_0()
        .child(tabs)
        // Under Changes, choosing a tab goes back to the files.
        .when(reviewing, |row| row.on_click(cx.listener(|this, _, window, cx| this.show_code(window, cx))))
        .into_any_element(),
      None => div().flex_1().h(TOOLBAR_HEIGHT).border_b_1().border_color(border).into_any_element(),
    }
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
