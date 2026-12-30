//! The commands of the app, described once: the title and search words the palette finds them by, the place each has in the menus and
//! the keys it ships with. The palette, the menus and the keymap are all built from this list, so a command cannot be in one and
//! missing from another. Every command is an `Action`, the same one a button, a menu item or a key runs.

use crate::{
  AddLineComment, AddProfile, AddProject, CheckForUpdates, CloseTab, DebugNodeFile, DeleteLine, DuplicateLineDown, DuplicateLineUp, EditProfiles,
  EnableProjectLanguageServers, FindInFile, FindReferences, GoToFile, GoToLine, MoveLineDown, MoveLineUp, NewTerminal, OpenCommandPalette,
  OpenSettings, Quit, RemoveLineComment, ReplaceInFile, RevokeProjectTrust, SaveFile, SearchProject, SelectNextOccurrence, SendFeedback, ShowOutline,
  ShowShortcuts, SplitDown, SplitRight, ToggleAllChanges, ToggleBlockComment, ToggleLineComment, ToggleTerminal, TrustProject, ViewOnHost,
};
use gpui_kit::*;

/// Where a command sits in the native menus.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Slot {
  /// The menu: `Product` is the one named after the app.
  pub menu: &'static str,
  /// What the item says, which may differ from the palette title ("Save" and "Save File").
  pub label: &'static str,
  /// Items of the same group stay together; a separator is drawn where the group changes.
  pub group: u8,
}

/// A key a command ships with, written with the keys it has on macOS.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Key {
  pub keys: &'static str,
  /// Where the key applies, or everywhere.
  pub context: Option<&'static str>,
}

/// One command: its words, its menu place and its keys.
pub(crate) struct Spec {
  /// The English title. Translations are looked up by it.
  pub title: &'static str,
  pub keywords: &'static [&'static str],
  pub action: Box<dyn Action>,
  pub menu: Option<Slot>,
  pub keys: Vec<Key>,
  /// Whether the palette lists it. A command that only has a menu item or a key is not listed.
  pub palette: bool,
}

// Describing a command.
impl Spec {
  /// Puts the command in a menu.
  pub(crate) fn menu(mut self, menu: &'static str, label: &'static str, group: u8) -> Self {
    self.menu = Some(Slot { menu, label, group });
    self
  }

  /// Gives the command a key. Calling it again adds another.
  pub(crate) fn key(mut self, keys: &'static str, context: Option<&'static str>) -> Self {
    self.keys.push(Key { keys, context });
    self
  }

  /// Leaves the command out of the palette.
  pub(crate) fn hidden(mut self) -> Self {
    self.palette = false;
    self
  }
}

/// A command for an action that the host or a bundled extension registered.
pub(crate) fn spec(title: &'static str, keywords: &'static [&'static str], action: impl Action) -> Spec {
  Spec { title, keywords, action: Box::new(action), menu: None, keys: Vec::new(), palette: true }
}

/// Every command, in the order the menus and the palette list them. The worktree command is left out while the Worktrees setting is
/// off.
pub(crate) fn catalog() -> Vec<Spec> {
  let mut commands = vec![
    spec("Go to File", &["open", "quick", "find file"], GoToFile).menu("File", "Go to File…", 1).key("cmd-p", None),
    spec("Search in Project", &["find", "grep", "replace"], SearchProject)
      .key("cmd-shift-f", Some("Input && mode == editor"))
      .key("cmd-shift-f", None),
    spec("Add Project", &["open folder", "clone", "new"], AddProject).menu("File", "Add Project…", 0),
    spec("Save File", &["write"], SaveFile).menu("File", "Save", 2).key("cmd-s", None),
    spec("Toggle Split Editor", &["editor", "side"], crate::ToggleEditorSplit).key("cmd-\\", None),
    spec("New Thread", &["conversation", "chat", "session", "assistant"], crate::NewThread).key("cmd-shift-o", None),
    spec("Maximize Panel", &["split", "second", "side", "restore", "full"], crate::ToggleSplitMaximize).key("cmd-alt-e", None),
    spec("Expand Editor Group", &["split", "widen", "maximize", "narrow"], crate::ToggleSplitExpand).key("cmd-alt-enter", None),
    spec("Git: Search Commit Messages", &["log", "history", "find", "grep"], crate::SearchCommitMessages),
    spec("Git: Search Commit Changes", &["pickaxe", "history", "who added", "removed", "grep"], crate::SearchCommitChanges),
    spec("Git: Submodules", &["submodule", "vendor", "update", "init"], crate::ShowSubmodules),
    spec("Git: Show Commit Graph", &["log", "branches", "merge", "bookmark", "history"], crate::ShowCommitGraph),
    spec("Git: Manage Stashes", &["stash", "apply", "drop", "shelve"], crate::ShowStashes),
    spec("Git: Bisect", &["regression", "find", "bad commit"], crate::ShowBisect),
    spec("Git: Large Files (LFS)", &["lfs", "binary", "track"], crate::ShowLfs),
    spec("Git: Export Patch…", &["diff", "save", "share"], crate::ExportPatch),
    spec("Git: Apply Patch…", &["import", "am", "diff"], crate::ApplyPatch),
    spec("Git: Copy Permalink to Selection", &["link", "url", "share", "lines"], crate::CopyPermalink),
    spec("Git: Show Reflog", &["recover", "lost", "reset", "history"], crate::ShowReflog),
    spec("Git: Commit Signing and Hooks", &["gpg", "ssh", "sign", "hook", "policy"], crate::ShowGitPolicy),
    spec("Show Notifications", &["history", "errors", "failures", "dismiss"], crate::ShowNotifications),
    spec("GitHub: Show Workflow Runs", &["actions", "ci", "pipeline", "build", "rerun"], crate::ShowWorkflowRuns),
    spec("Terminal: Show Running Commands", &["process", "kill", "stop", "jobs"], crate::ShowRunningCommands),
    spec("Terminal: Stop Running Command", &["interrupt", "ctrl+c", "kill", "cancel"], crate::StopTerminalCommand),
    spec("Show Project Scripts", &["run", "task", "package.json", "cargo"], crate::ShowProjectScripts),
    spec("Projects: Show Dashboard", &["status", "all projects", "search all", "cross-project", "repositories"], crate::ShowProjectsDashboard),
    spec("Test: Show Project Tests", &["test", "explorer", "run", "cargo", "pytest", "jest"], crate::ShowProjectTests),
    spec("Test: Run Test at Cursor", &["test", "run", "current"], crate::RunTestAtCursor),
    spec("Test: Debug Test at Cursor", &["debugger", "breakpoint", "lldb", "debugpy"], crate::DebugTestAtCursor)
      .key("shift-f9", Some("Input && mode == editor")),
    spec("Debug: Toggle Breakpoint", &["debugger", "stop", "line"], crate::ToggleBreakpoint).key("f9", Some("Input && mode == editor")),
    spec("Debug: Continue", &["debugger", "resume"], crate::DebugContinue).key("f8", Some("Debugging")),
    spec("Debug: Pause", &["debugger", "interrupt"], crate::DebugPause),
    spec("Debug: Step Over", &["debugger", "next line"], crate::DebugStepOver).key("f10", Some("Debugging")),
    spec("Debug: Step Into", &["debugger", "function"], crate::DebugStepInto).key("f11", Some("Debugging")),
    spec("Debug: Step Out", &["debugger", "return"], crate::DebugStepOut).key("shift-f11", Some("Debugging")),
    spec("Debug: Stop", &["debugger", "end", "close"], crate::DebugStop).key("shift-f5", Some("Debugging")),
    spec("Add Folder to Window", &["multi root", "several roots", "workspace", "repository", "explorer"], crate::AddFolderToWindow),
    spec("Add Project Action", &["run", "script", "shortcut", "command"], crate::AddProjectAction),
    spec("Toggle Terminal Dock", &["terminal", "bottom", "maximize"], crate::ToggleTerminalDock).key("cmd-alt-j", None),
    spec("Next Problem", &["diagnostic"], crate::NextProblem).key("alt-f8", Some("Input && mode == editor")),
    spec("Previous Problem", &["diagnostic"], crate::PreviousProblem).key("shift-alt-f8", Some("Input && mode == editor")),
    spec("Format Selection", &["formatter", "range"], crate::FormatSelection).key("cmd-k cmd-f", Some("Input && mode == editor")),
    spec("Format Document", &["formatter", "indent"], crate::FormatDocument).key("shift-alt-f", Some("Input && mode == editor")),
    spec("Quick Fix", &["code actions", "diagnostics"], gpui_kit::base::input::ToggleCodeActions).key("ctrl-.", Some("Input && mode == editor")),
    spec("Add Line Comment", &["comment out", "#", "//"], AddLineComment).key("cmd-k cmd-c", Some("Input && mode == editor")),
    spec("Remove Line Comment", &["uncomment", "comment in"], RemoveLineComment).key("cmd-k cmd-u", Some("Input && mode == editor")),
    spec("Toggle Line Comment", &["comment", "uncomment"], ToggleLineComment).key("cmd-/", Some("Input && mode == editor")),
    spec("Toggle Block Comment", &["comment", "uncomment", "selection"], ToggleBlockComment).key("shift-alt-a", Some("Input && mode == editor")),
    spec("Move Line Up", &["line"], MoveLineUp).key("alt-up", Some("Input && mode == editor")),
    spec("Move Line Down", &["line"], MoveLineDown).key("alt-down", Some("Input && mode == editor")),
    spec("Copy Line Up", &["duplicate"], DuplicateLineUp).key("shift-alt-up", Some("Input && mode == editor")),
    spec("Copy Line Down", &["duplicate"], DuplicateLineDown).key("shift-alt-down", Some("Input && mode == editor")),
    spec("Delete Line", &["line"], DeleteLine).key("cmd-shift-k", Some("Input && mode == editor")),
    spec("Outline", &["symbol", "go to symbol"], ShowOutline).key("cmd-shift-o", Some("Input && mode == editor")),
    spec("Go to Line", &[], GoToLine).key("ctrl-g", Some("Input && mode == editor")),
    spec("Find All References", &[], FindReferences).key("shift-f12", Some("Input && mode == editor")),
    spec("Debug Current File with Node", &[], DebugNodeFile).key("f5", Some("Input && mode == editor")),
    spec("Find in File", &["search", "replace"], FindInFile).key("cmd-f", Some("Input && mode == editor")),
    spec("Replace in File", &["find", "substitute"], ReplaceInFile).key("cmd-alt-f", Some("Input && mode == editor")),
    spec("Add Next Occurrence", &["select", "multi cursor", "same word"], SelectNextOccurrence).key("cmd-d", Some("Input && mode == editor")),
    spec("Close Tab", &["close file"], CloseTab).menu("File", "Close Tab", 2).key("cmd-w", None),
    spec("Terminal Layout: One per Tab", &["preset", "single", "split"], crate::TerminalSinglePane),
    spec("Terminal Layout: Two Columns", &["preset", "split"], crate::TerminalTwoColumns),
    spec("Terminal Layout: Two Rows", &["preset", "split"], crate::TerminalTwoRows),
    spec("Terminal Layout: Grid", &["preset", "split", "four"], crate::TerminalGrid),
    spec("Terminal: Command History…", &["shell", "search", "exit status", "rerun"], crate::ShowCommandHistory),
    spec("Terminal: Export Output…", &["save", "log", "redact"], crate::ExportTerminalOutput),
    spec("New Terminal", &["shell", "console"], NewTerminal).key("cmd-t", None),
    spec("Toggle Activity Log", &["git", "requests", "debug", "commands", "log"], crate::ToggleActivityLog).menu("View", "Toggle Activity Log", 3),
    spec("Toggle Side Panel", &["explorer", "files", "changes", "show", "hide"], crate::ToggleSidePanel)
      .menu("View", "Toggle Side Panel", 1)
      .key("cmd-b", None)
      .key("cmd-alt-b", None),
    spec("Toggle Bottom Terminal", &["panel", "shell", "show", "hide"], crate::ToggleBottomTerminal).menu("View", "Toggle Bottom Terminal", 1),
    spec("Toggle Terminal", &["shell", "console", "show", "hide"], ToggleTerminal)
      .menu("View", "Toggle Terminal", 1)
      .key("cmd-j", None)
      .key("ctrl-`", None),
    spec("GitHub: Review Pull Request", &["approve", "request changes", "checks", "pr"], crate::ReviewPullRequest).key("cmd-alt-4", None),
    spec("View: Files Pane", &["explorer", "tree", "side panel"], crate::ShowFilesPane).key("cmd-shift-e", None).key("cmd-alt-2", None),
    spec("View: Changes Pane", &["git", "diff", "side panel"], crate::ShowChangesPane).key("cmd-alt-3", None),
    spec("View: Issues & PRs", &["inbox", "pull requests", "notifications"], crate::ShowInbox),
    spec("View: Terminal Pane", &["shell", "console"], crate::ShowTerminalPane).key("cmd-alt-5", None),
    spec("View: Browser Pane", &["web", "page", "preview"], crate::ShowBrowserPane),
    spec("View: Simulator Pane", &["ios", "android", "device"], crate::ShowSimulatorPane).key("cmd-alt-6", None),
    spec("Terminal: New SSH Session", &["ssh", "remote", "server", "connect"], crate::NewSshTerminal),
    spec("Workspace: Export Projects", &["snapshot", "backup", "share", "portable"], crate::ExportWorkspace),
    spec("Workspace: Import Projects", &["snapshot", "restore", "load", "portable"], crate::ImportWorkspace),
    spec("Go to Symbol in Project", &["workspace symbol", "find", "declaration", "class", "function"], crate::GoToSymbolInProject),
    spec("Rename Symbol", &["refactor", "rename", "identifier", "variable"], crate::RenameSymbol),
    spec("Backup: Back Up Now", &["backup", "save", "export", "settings", "secrets"], crate::BackUpNow)
      .menu("File", "Back Up Now", 3)
      .key("cmd-shift-alt-b", None),
    spec("Backup: Verify…", &["backup", "check", "hash", "integrity"], crate::VerifyBackup),
    spec("Backup: Settings", &["backup", "schedule", "destination", "retention"], crate::ShowBackupSettings),
    spec("Backup: Restore from R2…", &["restore", "cloudflare", "r2", "download"], crate::RestoreFromR2),
    spec("Backup: Restore…", &["restore", "backup", "import", "settings", "secrets", "new machine"], crate::RestoreFromBackup).menu(
      "File",
      "Restore from a Backup…",
      3,
    ),
    spec("Show Welcome", &["onboarding", "getting started", "first run", "help"], crate::ShowWelcome),
    spec("Environment: Set Variable", &["env", "variable", "profile", "dotenv"], crate::SetEnvironmentVariable),
    spec("Environment: Switch Profile", &["env", "staging", "development", "profile"], crate::SwitchEnvironment),
    spec("Insert Snippet", &["template", "boilerplate"], crate::InsertSnippet),
    spec("Go to Package", &["monorepo", "workspace", "crate", "module", "folder"], crate::ShowPackages),
    spec("Keyboard Shortcuts: Edit", &["keybindings", "rebind", "remap", "customize"], crate::EditShortcuts),
    spec("Keyboard Shortcuts", &["keys", "keymap", "hotkeys", "help"], ShowShortcuts),
    spec("Problems", &["errors", "warnings", "diagnostics"], crate::ToggleProblems),
    spec("Split Terminal Right", &["pane", "side by side"], SplitRight).key("cmd-d", Some("Terminal")),
    spec("Split Terminal Down", &["pane", "below"], SplitDown).key("cmd-shift-d", None),
  ];
  commands.extend([
    spec("Toggle All Changes", &["git", "diff", "review"], ToggleAllChanges),
    spec("Show Branch Stashes", &["git", "restore", "stash"], crate::ShowBranchStashes),
    spec("Enable Language Servers for This Project", &["trust", "lsp", "typescript", "format"], EnableProjectLanguageServers),
    spec("Trust This Project", &["trust", "workspace", "tasks", "scripts", "credentials"], TrustProject),
    spec("Revoke Trust for This Project", &["revoke", "trust", "workspace", "credentials"], RevokeProjectTrust),
    spec("View Repository on Host", &["github", "gitlab", "browser", "remote"], ViewOnHost).key("cmd-shift-g", None),
    spec("Save Project as Template", &["boilerplate", "starter"], crate::SaveProjectTemplate),
    spec("New Project from Template…", &["boilerplate", "starter", "create"], crate::NewProjectFromTemplate),
    spec("Add Profile", &["account", "workspace"], AddProfile),
    spec("Edit Profiles", &["account", "workspace"], EditProfiles),
    spec("View: Toggle Zen Mode", &["focus", "distraction free"], crate::ToggleZenMode).key("cmd-alt-z", None),
    spec("Layout: Editor Only", &["preset", "arrange"], crate::LayoutEditor),
    spec("Layout: Terminal Below", &["preset", "arrange", "bottom"], crate::LayoutTerminalBelow),
    spec("Layout: Terminal Beside", &["preset", "arrange", "right"], crate::LayoutTerminalBeside),
    spec("Theme: Edit Custom Colors…", &["appearance", "import", "export", "contrast"], crate::EditThemeColors),
    spec("Settings", &["preferences", "theme", "font"], OpenSettings).menu("Product", "Settings…", 0).key("cmd-,", None),
    spec("Check for Updates", &["version", "upgrade"], CheckForUpdates).menu("Product", "Check for Updates…", 0),
    spec("Send Feedback", &["report", "bug", "issue", "problem"], SendFeedback).menu("Product", "Send Feedback…", 0),
  ]);
  commands.push(spec("Command Palette", &[], OpenCommandPalette).hidden().menu("View", "Command Palette…", 0).key("cmd-shift-p", None));
  commands.push(spec("Quit", &[], Quit).hidden().key("cmd-q", None));
  commands
}

/// The items of one menu, in order, with a separator between groups.
pub(crate) fn menu_items(menu: &str) -> Vec<MenuItem> {
  let mut slots: Vec<(Slot, Box<dyn Action>)> =
    catalog().into_iter().filter_map(|spec| spec.menu.filter(|slot| slot.menu == menu).map(|slot| (slot, spec.action))).collect();
  // The sort is stable, so items of a group keep the order of the list.
  slots.sort_by_key(|(slot, _)| slot.group);
  let mut items = Vec::new();
  let mut group = None;
  for (slot, action) in slots {
    if group.is_some_and(|before| before != slot.group) {
      items.push(MenuItem::separator());
    }
    group = Some(slot.group);
    // The action is already boxed, which `MenuItem::action` does not take, so the item is built as it is.
    items.push(MenuItem::Action { name: crate::strings::tr(slot.label).into(), action, os_action: None, checked: false, disabled: false });
  }
  items
}

/// A key as the app hands it to the window system: before the platform changes the modifiers.
pub struct ShippedKey {
  pub keys: &'static str,
  pub context: Option<&'static str>,
  pub action: Box<dyn Action>,
}

/// The keys the commands ship with.
pub fn shipped_keys() -> Vec<ShippedKey> {
  catalog()
    .into_iter()
    .flat_map(|spec| spec.keys.into_iter().map(move |key| ShippedKey { keys: key.keys, context: key.context, action: spec.action.boxed_clone() }))
    .collect()
}

/// What a test or a dialog may know about a command without the action itself.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Summary {
  pub title: &'static str,
  /// The name of the action, as the keymap file writes it.
  pub action: String,
  pub in_palette: bool,
  /// The menu, the item's text and its group.
  pub menu: Option<(&'static str, &'static str, u8)>,
  pub keys: Vec<(&'static str, Option<&'static str>)>,
}

/// Every command in short form.
pub fn summaries() -> Vec<Summary> {
  catalog()
    .into_iter()
    .map(|spec| Summary {
      title: spec.title,
      action: spec.action.name().to_owned(),
      in_palette: spec.palette,
      menu: spec.menu.map(|slot| (slot.menu, slot.label, slot.group)),
      keys: spec.keys.iter().map(|key| (key.keys, key.context)).collect(),
    })
    .collect()
}
