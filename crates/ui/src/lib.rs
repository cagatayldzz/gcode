//! The interface: projects, editor, terminal and Git in one window, built with GPUI Kit.

mod account_names;
mod activity_panel;
mod agent_accounts;
mod agent_settings;
mod all_changes;
mod assets;
mod attachment_marks;
pub mod attachment_tokens;
mod attachment_view;
pub mod automation_claims;
pub mod automation_writer;
mod automations_page;
mod backup_page;
mod backup_r2;
mod backup_service;
// The order of the branches in the pickers.
pub mod branch_groups;
mod browser;
mod browser_tools;
pub use browser::local_address;
#[cfg(target_os = "macos")]
pub use browser::sign_ins::{kept_cookie, KEPT_FOR};
pub use browser_tools::{enable_app_tools, run_browser_tools};
pub mod carried;
mod change_view;
// What the list of messages is made of, public for its tests.
pub mod chat_rows;
mod close_order;
mod debug_marks;
pub mod design_view;
pub use debug_marks::{DebugContinue, DebugPause, DebugStepInto, DebugStepOut, DebugStepOver, DebugStop, DebugTestAtCursor, ToggleBreakpoint};
pub use design_view::{DesignDelete, DesignDuplicate, DesignEscape, DesignRedo, DesignUndo};
mod command_catalog;
mod command_history;
mod command_palette;
mod command_ranking;
mod feedback;
pub use feedback::{feedback_address, feedback_url};

/// The titles of the command palette's commands, in English, so a test can check that every translated title names one.
pub fn palette_command_titles() -> Vec<&'static str> {
  command_palette::command_english_titles()
}
mod activity_state;
mod assistants;
mod background_chats;
pub use background_chats::enable_background_chats;
pub use ws_conversation::run_relay;
mod chat;
/// The commit message settings dialog.
mod commit_settings;
mod commit_view;
mod components;
mod connect_account;
mod connections;
mod device_screen;
mod diff_model;
mod diff_table;
mod diff_view;
pub mod disk_seen;
mod dock_skin;
mod download;
mod editor;
mod explorer;
mod extensions;
mod file_icons;
mod filter_panel;
mod find_bar;
// The native frame-delivery profile, built only on request.
#[cfg(all(feature = "frame-profile", unix))]
pub mod frame_profile;
// What mobile access serves and who owns it.
mod host;
mod hosting_listing;
mod image_menu;
mod job_scope;
mod labels;
// The job that installs a language server, public for its test.
pub mod language_server_install;
mod language_servers;
mod line_comments;
mod line_edits;
mod line_styles;
mod menu;
mod paged_list;
mod project_action_form;
pub mod project_marks;
mod project_modal;
mod touch_setup;
mod trust_gate;
// The limits of the Markdown preview, public for their tests.
pub mod editor_budget;
pub mod history_budget;
pub mod history_rows;
mod inbox;
pub mod inbox_filter;
mod installed_programs;
pub mod job_board;
pub mod job_report;
mod keep_awake;
mod keymap_view;
pub mod large_file;

pub mod limit_quiet;
// How a very long sent message is cut up for drawing; public for its tests.
pub mod long_text;
mod pull_request_review;
mod remote;
mod return_trace;
// What a paired phone only looks at: files, repositories and terminals.
mod remote_automations;
// The browser tabs shared with paired phones.
mod remote_browser;
// A phone's file changes and replacements.
mod remote_extensions;
mod remote_files;
// Staging, committing and publishing from a paired phone.
mod remote_git;
mod remote_language;
mod remote_projects;
// Tells paired phones about waiting requests and finished work through the configured sender.
mod remote_push;
// The history, branches and conflicts of a project that a phone works with.
mod remote_repository;
mod remote_summary;
// Organizing conversations from a paired phone.
mod remote_threads;
// Parallel work, worktrees and merging from a paired phone.
mod remote_tasks;
// Reviewing, approving, restoring and discarding a conversation's work from a paired phone.
mod remote_work;
// Moving a conversation between the chat and a terminal from a paired phone.
mod remote_continuation;
// The tool servers of a project as a paired phone manages them.
mod remote_accounts;
mod remote_admin;
mod remote_debug;
mod remote_tool_servers;
mod remote_tools;
// The terminals a paired phone views, opens and types into.
mod remote_terminals;
mod remote_views;
// Development servers offered to the paired phone and the pictures it sends.
mod remote_previews;
// The files a phone attaches to a message.
mod remote_uploads;
pub use remote::{answer_remote, enable_remote_access};
mod shortcut_editor;
pub mod strings;
// The wording of tool steps in a conversation, public for its tests.
mod structured_view;
// The wording of tool steps in a conversation, public for its tests.
pub mod tool_steps;
pub use command_catalog::{shipped_keys, summaries, Key, ShippedKey, Summary};
pub use keymap_view::{command_label, publish_keymap};
pub mod markdown_safety;
// The copy of a buffer that a preview draws, public for its tests.
pub mod preview_text;
// Failures that were shown, kept for the notification dialog.
mod failures;
mod notification_log;
// The workflow runs dialog.
// The system material that dims bright things behind a see-through window.
#[cfg(target_os = "macos")]
mod window_dimming;
mod workflow_runs;
// Folds bursts of repository reads into one follow-up.
mod mention_picker;
mod mentions;
mod menus;
mod merge_compare;
mod merge_dialog;
mod message_box;
mod model_card;
mod model_catalog;
mod model_discovery;
pub use model_discovery::enable_model_discovery;
mod model_preview;
mod model_viewer;
mod occurrences;
mod panel_view;
mod paste_image;
mod pasted;
mod profiles;
mod project_setup;
mod project_state;
mod rope_search;
// Why a search, a replacement or a file change could not be done, in the user's language.
mod projects_overview;
mod pull_request;
mod quick_open;
mod recent;
pub mod refresh_gate;
// The files a reply hands to the user, public for its test.
pub mod reply_files;
mod repository_picker;
mod running_commands;
mod search_words;
mod secrets_list;
mod selection;
mod session_host;
mod settings;
mod settings_window;
mod side_diff;
// The pace of redraws while an answer streams, public for its tests.
mod spotify_shell;
pub mod startup;
pub mod stream_pace;
// The time headings of the History and compare lists, public for their tests.
mod syntax;
mod task_dialog;
mod terminal;
mod terminal_accounts;
mod terminal_layout;
mod theme;
mod theme_editor;
pub mod time_periods;
pub use theme::{contrast_of, contrast_ratio, palette_contrast};
mod tool_updates;
pub use tool_updates::{enable_tool_updates, update_summary};
mod trust_list;
mod turn_files;
mod updates;
mod usage_window;
/// The player of a video and what serves it.
pub mod video_player;
pub mod warm_sessions;
mod word_select;
mod workspace;
// What a window still owns, read by the retention test.
pub use workspace::{resource_census, ResourceCensus};

use gpui_kit::*;

pub use assets::Assets;
pub use extensions::{is_active as extension_active, use_extensions};
pub use mention_picker::{MentionChoice, MentionPicker, ProjectsChosen};
pub use menus::menus;
pub use profiles::{open_last_window, open_window, quit};
pub use session_host::use_session_host_program;
pub use workspace::{Workspace, TOOLBAR_HEIGHT};

/// Takes out of this process's environment the account folders it was started with, so that the agent's own sign-in is read as
/// its own; see `terminal_accounts::inherited`. Call it at startup, before any thread runs.
pub fn forget_inherited_accounts() {
  for name in terminal_accounts::inherited(std::env::vars_os()) {
    std::env::remove_var(name);
  }
}

actions!(
  app,
  [
    // Exits after the profile windows finish writing editor recovery drafts.
    Quit,
    // Opens the project setup flow for adding, creating, or cloning a project.
    AddProject,
    // Shows the current profile's application preferences.
    OpenSettings,
    // Puts the keyboard in the search field of Settings.
    FocusSettingsSearch,
    CloseSettings,
    // Requests a release lookup and shows update status.
    CheckForUpdates,
    // Opens a new issue of the project in the browser, for a problem or a wish.
    SendFeedback,
    // Opens the active project's text search controls.
    SearchProject,
    // Go to file: the dialog that opens a file by a few letters of its path.
    GoToFile,
    // The list of every command and project, searchable.
    OpenCommandPalette,
    // Opens the current project search results as an editor report.
    OpenSearchResults,
    // Adds a shell tab to the active project's terminals.
    NewTerminal,
    // Saves the file owned by the focused editor group.
    SaveFile,
    // Asks the approved language server to format the focused document.
    FormatDocument,
    // Shows or hides the second editable file group.
    ToggleEditorSplit,
    // Widens the first editable group while two are shown, so the second one narrows; the same command brings them back.
    ToggleSplitExpand,
    // Gives the whole area to the second editable group, closing the first one's column; the same command brings it back.
    ToggleSplitMaximize,
    // Gives the whole area to the first editable group, putting the second one away while it lasts; the same command brings it back.
    ToggleFirstMaximize,
    // Shows or hides the log of Git commands and requests.
    ToggleActivityLog,
    // Opens the window of a new conversation that belongs to no project.
    NewThread,
    // Puts away the picture shown large over the window.
    CloseImagePreview,
    ClearThreadSelection,
    // Scrolls the thread list beside the rail back to its first group.
    ScrollThreadsToTop,
    // Moves terminals between the main area and the editor's lower dock.
    ToggleTerminalDock,
    // Shows or hides the left sidebar without changing its selected view.
    // Shows or hides the panel of files and changes at the right of the editor.
    ToggleSidePanel,
    // Shows or hides the terminal specifically in the bottom dock.
    ToggleBottomTerminal,
    // Shows the terminal of the computer across the workspace.
    ShowFullTerminal,
    // Shows the page of the Spotify player.
    ShowSpotify,
    // Opens the active project's runnable task and script picker.
    ShowProjectScripts,
    // Lists the tests declared in the open project, to run one.
    ShowProjectTests,
    // Lists every project's Git status, with a search through all of them.
    ShowProjectsDashboard,
    // Shows another folder in the window, beside the open project's.
    AddFolderToWindow,
    // Runs the test the editor's cursor is in.
    RunTestAtCursor,
    // Opens the dialog that saves a command of the open project as an action.
    AddProjectAction,
    // Lists where HEAD has been, to recover commits.
    ShowReflog,
    // Shows every branch's commits with their lanes.
    ShowCommitGraph,
    // Lists every stash, finds a faulty commit by bisecting, and shows what Git LFS keeps.
    ShowStashes,
    ShowBisect,
    ShowLfs,
    // Writes changes out as a patch, applies a patch file, and copies a link to the selected lines on the hosting service.
    ExportPatch,
    ApplyPatch,
    CopyPermalink,
    // Lists the submodules of the open repository and updates them.
    ShowSubmodules,
    // Searches commit messages for a text.
    SearchCommitMessages,
    // Searches for commits that added or removed a text.
    SearchCommitChanges,
    // Edits commit signing and lists the repository's hooks.
    ShowGitPolicy,
    // Lists the failures that were shown, with dismiss controls.
    ShowNotifications,
    // Lists the repository's GitHub Actions runs.
    ShowWorkflowRuns,
    // Opens the editor of the keyboard shortcuts.
    EditShortcuts,
    // Lists the packages of the open project's monorepo.
    ShowPackages,
    // Inserts a snippet of the file's language at the cursor.
    InsertSnippet,
    // Sets a plain variable in the open project's active environment profile.
    SetEnvironmentVariable,
    // Switches or creates the open project's environment profile.
    SwitchEnvironment,
    // Opens the welcome dialog: add a project, connect an account, see the shortcuts.
    ShowWelcome,
    // Picks a backup file, shows what restoring it would change and restores it after confirmation.
    RestoreFromBackup,
    // Fetches the backup kept in Cloudflare R2 and opens the restore review.
    RestoreFromR2,
    // Makes a backup now, into the destination folder chosen in Settings → Backup.
    BackUpNow,
    // Picks a backup file and checks its manifest and hashes without changing any data.
    VerifyBackup,
    // Opens Settings on the Backup page.
    ShowBackupSettings,
    // Renames the symbol under the cursor through its language server, after a preview.
    RenameSymbol,
    // Finds a declaration by name anywhere in the project through the language server.
    GoToSymbolInProject,
    // Writes the project list to a file that can move to another machine.
    ExportWorkspace,
    // Adds the projects of an exported workspace file.
    ImportWorkspace,
    // Opens a terminal tab connected over SSH.
    NewSshTerminal,
    // Asks for a pull request number and opens its review.
    ReviewPullRequest,
    ShowFilesPane,
    ShowChangesPane,
    // Opens the issues and pull requests of every project.
    ShowInbox,
    ShowTerminalPane,
    // Opens a page in the second editor group, or beside a conversation.
    ShowBrowserPane,
    ShowSimulatorPane,
    // Sends Control+C to the command running in the focused terminal.
    StopTerminalCommand,
    // Lists the terminals that are running a command, in every project, with ways to stop each.
    ShowRunningCommands,
    // In the editor: comment out, comment in, or switch the comments of the selected lines.
    AddLineComment,
    RemoveLineComment,
    ToggleLineComment,
    // Wrap or unwrap the active selection with the language's block comment markers.
    ToggleBlockComment,
    // Navigate to a line in the active editor.
    GoToLine,
    // Open the active document's indexed symbol outline.
    ShowOutline,
    // Format the selected range using the active language server.
    FormatSelection,
    // Jump forward or backward through diagnostics in the current editor.
    NextProblem,
    PreviousProblem,
    // Find references through the current language server.
    FindReferences,
    // Start a Node inspector terminal for the current file.
    DebugNodeFile,
    // Move the selected logical lines toward the top of the buffer.
    MoveLineUp,
    // Move the selected logical lines toward the bottom of the buffer.
    MoveLineDown,
    // Duplicate the selected logical lines above their original position.
    DuplicateLineUp,
    // Duplicate the selected logical lines below their original position.
    DuplicateLineDown,
    // Delete the logical lines touched by the active selection.
    DeleteLine,
    // Cut the selection or the current logical line when the caret is collapsed.
    CutEditorText,
    // In the editor: select the next place the selected text (or the word at the cursor) occurs, keeping the selections so far.
    SelectNextOccurrence,
    // In the editor: the find widget, and the same with the replace row open.
    FindInFile,
    ReplaceInFile,
    // Closes the selected editor tab.
    CloseTab,
    // Close all eligible tabs in the focused editor group.
    CloseAllEditorTabs,
    // Close saved tabs in the focused editor group.
    CloseSavedEditorTabs,
    // Open the focused group's searchable tab picker.
    ShowOpenedEditors,
    // In a terminal: close the pane that has the keyboard. Only from menus: ⌘W never closes a terminal.
    ClosePane,
    // In a terminal: start the shell that has the keyboard again, in the same place.
    RestartPane,
    // Inserts paths selected from the project mention picker into the terminal.
    MentionProjects,
    // In the Changes and History lists and the right panel's files: ↑ and ↓ choose the row above or below the chosen one.
    SelectPreviousRow,
    SelectNextRow,
    // The keyboard shortcuts, in a dialog.
    ShowShortcuts,
    // Shows or hides the Problems panel.
    ToggleProblems,
    // Toggles the terminal area for the active project.
    ToggleTerminal,
    // Opens the saved changes associated with the current branch.
    ShowBranchStashes,
    // Commits what is already staged in Git's index.
    CommitStagedChanges,
    // Resumes the current Git operation after the user reviews the decision.
    ContinueGitOperation,
    // Skips the current step of a Git operation that supports skipping.
    SkipGitOperation,
    // Requests cancellation of the active Git operation.
    AbortGitOperation,
    // Asks the user to approve running the active project's language server.
    EnableProjectLanguageServers,
    // Trusts the active project: its tasks, scripts and agent instructions may run, and granted credentials may reach them.
    TrustProject,
    // Takes trust and every credential grant of the active project back.
    RevokeProjectTrust,
    // Switches between a combined patch and the selected file's patch.
    ToggleAllChanges,
    // Terminal panes: split side by side, split one above the other.
    SplitRight,
    // Ready-made layouts of the shown terminal tab.
    TerminalSinglePane,
    TerminalTwoColumns,
    TerminalTwoRows,
    TerminalGrid,
    // The focused terminal's commands, and its output with secrets removed.
    ShowCommandHistory,
    ExportTerminalOutput,
    // Keeps a project as a template and starts new projects from one.
    SaveProjectTemplate,
    NewProjectFromTemplate,
    // Changes colors of the appearances, and imports or exports them.
    EditThemeColors,
    // Hides everything but the editor and the terminals, or brings it back.
    ToggleZenMode,
    // Arranges the window: editor only, or the terminals below or beside it.
    LayoutEditor,
    LayoutTerminalBelow,
    LayoutTerminalBeside,
    SplitDown,
    // In a terminal: copy the selection, paste, clear the history.
    CopySelection,
    PasteClipboard,
    ClearBuffer,
    // Repository menu: open the repository on the service that hosts it.
    ViewOnHost,
    // Profiles menu: ask for a name and open a window with a new profile; open Settings on the Profiles page.
    AddProfile,
    EditProfiles,
    // Closes the active profile window after saving editor recovery drafts.
    LogOutProfile
  ]
);

/// Profiles menu: show the window of the profile with this id, or open one.
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = app, no_json)]
pub struct SwitchProfile {
  /// Stable profile ID used to find or open its window.
  pub id: String,
}

/// Dock menu: open this file of a profile (the window of the profile comes forward, with the project that holds the file open).
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = app, no_json)]
pub struct OpenRecentFile {
  /// Profile that owns the recent entry.
  pub profile: String,
  /// Absolute path of the file to reveal.
  pub path: String,
}

/// Dock menu: open this project of a profile.
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = app, no_json)]
pub struct OpenRecentProject {
  /// Profile that contains the project in its list.
  pub profile: String,
  /// Root path recorded in the recent-project list.
  pub path: String,
}

/// Shows menus and drop-downs as the system's own menus. The application turns it on; tests keep the drawn ones.
pub fn enable_native_menus(cx: &mut App) {
  menu::use_system_menus(cx);
}

/// Initializes the desktop interface and shows any storage layout conflict in its first window.
pub fn init_desktop(cx: &mut App, layout_error: Option<&std::io::Error>) {
  init(cx);
  if let Some(error) = layout_error {
    failures::report(format!("Could not organize the data folder: {error}"), cx);
  }
}

/// Moves data saved under the previous name, loads the bundled fonts and registers editor highlighting.
pub fn init(cx: &mut App) {
  // The Spotify extension draws with the app's texts and theme, which it cannot reach by itself.
  spotify_shell::install();
  // Enable fixtures only for debug launches with a separate data directory.
  if cfg!(debug_assertions) && ws_product::env_var("SIMULATOR").is_some() && ws_product::env_var("DATA_DIR").is_some() {
    cx.set_global(ws_simulations::Simulation);
  }
  notification_log::start();
  // Data saved under the product's previous name moves to the current folder before anything reads it.
  if let Err(error) = ws_storage::migrate_legacy_data_dir() {
    failures::report(format!("Could not move the data folder of the previous name: {error}"), cx);
  }
  // A restore that was interrupted (the app or the machine stopped halfway) is rolled back before anything reads the data folder.
  match ws_storage::recover_restores(&ws_storage::data_dir()) {
    Ok(points) if !points.is_empty() => {
      ws_activity::record("backup", || format!("An interrupted restore was rolled back ({} restore point(s)).", points.len()));
    }
    Ok(_) => {}
    Err(error) => failures::report(format!("Could not roll back an interrupted restore: {error}"), cx),
  }
  // Automatic backups run from one owner for the whole app.
  backup_service::BackupService::start(cx);
  syntax::register_highlights();
  // Enter confirms a dialog. Since 1.1 the Kit focuses a dialog's first control, which in a question is *Cancel*, and leaves
  // Enter to it, so Enter after "Delete?" or "Trust this project?" cancelled. This is bound here and not with the app's
  // shortcuts because it corrects how the Kit's dialogs behave, which the interface and its tests rely on. A text box keeps
  // its Enter: its own binding is deeper than this one. It must be bound after the Kit's own keys, as the later one wins.
  cx.bind_keys([KeyBinding::new("enter", gpui_kit::base::actions::Confirm { secondary: false }, Some("DialogContent"))]);
  profiles::init(cx);
  // Activating a notification of the system comes back to what it was about.
  workspace::init_system_alerts(cx);
  recent::init(cx);
  extensions::init(cx);
  if let Err(error) = cx.text_system().add_fonts(vec![
    // Static weights: the text system picks a weight by font file, so a variable font would draw every weight as regular.
    std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/Geist-Regular.ttf")),
    std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/Geist-Italic.ttf")),
    std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/Geist-Medium.ttf")),
    std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/Geist-SemiBold.ttf")),
    std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/Geist-Bold.ttf")),
    std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/GeistMono-Regular.ttf")),
    std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/GeistMono-Medium.ttf")),
    std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/GeistMono-SemiBold.ttf")),
    std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/GeistMono-Bold.ttf")),
    std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/Inter-Regular.ttf")),
    std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/Inter-SemiBold.ttf")),
  ]) {
    ws_activity::error("ui", || format!("Could not load fonts: {error}"));
  }
}

/// An error notification, which the activity log records too: every failure the user sees is in the log with the time it happened.
pub(crate) fn failure(message: impl Into<gpui::SharedString>) -> gpui_kit::component::notification::Notification {
  let message = message.into();
  ws_activity::error("ui", || message.to_string());
  notification_log::record(&message);
  gpui_kit::component::notification::Notification::error(message)
}

/// A warning notification, for something the user can set right (a missing program) rather than something that broke. It is
/// recorded like a failure, so it can still be found after it is closed.
pub(crate) fn warning(message: impl Into<gpui::SharedString>) -> gpui_kit::component::notification::Notification {
  let message = message.into();
  ws_activity::error("ui", || message.to_string());
  notification_log::record(&message);
  gpui_kit::component::notification::Notification::warning(message)
}
