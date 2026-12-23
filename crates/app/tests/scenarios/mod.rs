//! The screens of the catalog: the data each starts with and what is done to reach it.

use super::{Start, Step};
use Step::{Act, Click, Key, Menu};

/// One screen: group, title, starting data and steps.
pub type Scenario = (&'static str, &'static str, Start, Vec<Step>);

/// The pages of Settings, by the names its list shows.
const SETTINGS: [&str; 16] = [
  "General",
  "Appearance",
  "Editor",
  "Keyboard shortcuts",
  "Language servers",
  "Agents",
  "Accounts",
  "Automations",
  "Projects folder",
  "Profiles",
  "Git accounts",
  "Secrets",
  "Trust",
  "Backup",
  "Experimental",
  "About",
];

/// Commands that open something over the Code view.
const OVER_CODE: [(&str, &str, &str); 34] = [
  ("Pickers", "Command palette", "app::OpenCommandPalette"),
  ("Pickers", "Go to file", "app::GoToFile"),
  ("Pickers", "Go to package", "app::ShowPackages"),
  ("Pickers", "Keyboard shortcuts", "app::ShowShortcuts"),
  ("Project", "Add project", "app::AddProject"),
  ("Project", "Add project action", "app::AddProjectAction"),
  ("Project", "Project scripts", "app::ShowProjectScripts"),
  ("Project", "Set environment variable", "app::SetEnvironmentVariable"),
  ("Project", "Switch environment", "app::SwitchEnvironment"),
  ("Project", "Save as template", "app::SaveProjectTemplate"),
  ("Project", "New project from template", "app::NewProjectFromTemplate"),
  ("Git dialogs", "Reflog", "app::ShowReflog"),
  ("Git dialogs", "Commit graph", "app::ShowCommitGraph"),
  ("Git dialogs", "Stashes", "app::ShowStashes"),
  ("Git dialogs", "Bisect", "app::ShowBisect"),
  ("Git dialogs", "Git LFS", "app::ShowLfs"),
  ("Git dialogs", "Export patch", "app::ExportPatch"),
  ("Git dialogs", "Submodules", "app::ShowSubmodules"),
  ("Git dialogs", "Search commit messages", "app::SearchCommitMessages"),
  ("Git dialogs", "Search commit changes", "app::SearchCommitChanges"),
  ("Git dialogs", "Signing, hooks and health", "app::ShowGitPolicy"),
  ("Git dialogs", "Workflow runs", "app::ShowWorkflowRuns"),
  ("Git dialogs", "Review pull request", "app::ReviewPullRequest"),
  ("Git dialogs", "Branch stashes", "app::ShowBranchStashes"),
  ("Notices", "Notifications", "app::ShowNotifications"),
  ("Terminal", "New SSH session", "app::NewSshTerminal"),
  ("Terminal", "Running commands", "app::ShowRunningCommands"),
  ("Settings dialogs", "Edit keyboard shortcuts", "app::EditShortcuts"),
  ("Settings dialogs", "Custom colors", "app::EditThemeColors"),
  ("Code", "Search in project", "app::SearchProject"),
  ("Code", "Activity log", "app::ToggleActivityLog"),
  ("Code", "Zen mode", "app::ToggleZenMode"),
  ("Code", "Problems", "app::ToggleProblems"),
  ("Code", "Split editor", "app::ToggleEditorSplit"),
];

/// Every screen of the catalog.
pub fn all() -> Vec<Scenario> {
  let full = Start::Full;
  let mut list: Vec<Scenario> = vec![
    ("Start", "Welcome", Start::Welcome, vec![]),
    ("Start", "No project", Start::Empty, vec![]),
    ("Start", "Profile menu", full, vec![Click("rail-profile")]),
    ("Activity", "Activity", full, vec![Click("activity-toggle")]),
    ("Activity", "Activity empty", Start::Empty, vec![Click("activity-toggle")]),
    ("Activity", "New thread", full, vec![Act("app::NewThread")]),
    ("Code", "Explorer", full, vec![]),
    ("Terminal", "Computer terminal", full, vec![Click("terminal-full-toggle")]),
    ("Terminal", "Bottom terminal", full, vec![Act("app::ToggleBottomTerminal")]),
    ("Terminal", "Terminal panel", full, vec![Act("app::ToggleTerminal")]),
    ("Git", "Uncommitted", full, vec![Click("git-view")]),
    ("Extensions", "Extensions", full, vec![Click("extensions-toggle")]),
    ("Project", "Project menu", full, vec![Click("title-projects-filter")]),
    ("Git", "Branch menu", full, vec![Click("title-branch")]),
    ("Code", "Explorer new entry", full, vec![Click("explorer-new-entry")]),
    ("Code", "Go to line", full, vec![Act("app::GoToFile"), Key("down"), Key("enter"), Act("app::GoToLine")]),
  ];
  for (group, title, action) in OVER_CODE {
    list.push((group, title, full, vec![Act(action)]));
  }
  for page in SETTINGS {
    let id: &'static str = Box::leak(format!("settings-page-{page}").into_boxed_str());
    list.push(("Settings", page, full, vec![Act("app::OpenSettings"), Click(id)]));
  }
  let _ = Menu;
  list
}
