//! The screens of the catalog: the data each starts with and what is done to reach it.

use super::{Start, Step};
use Step::{Act, At, Click, Key, Menu, MenuAt};

/// One screen: group, title, starting data and steps.
pub type Scenario = (&'static str, &'static str, Start, Vec<Step>);

/// The pages of Settings, by the names its list shows.
const SETTINGS: [&str; 28] = [
  "Profile",
  "Agent accounts",
  "Git accounts",
  "Profiles",
  "General",
  "Appearance",
  "Layout",
  "Conversations",
  "Keyboard shortcuts",
  "Editor",
  "Terminal",
  "Language servers",
  "Commits",
  "Agents",
  "Models",
  "Skills",
  "Usage",
  "Connectors",
  "Computer use",
  "AppSnap",
  "Mobile",
  "Projects folder",
  "Storage",
  "Archive",
  "Backup",
  "Secrets",
  "Trust",
  "Privacy",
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
    ("Activity", "Rail button", full, vec![Click("activity-toggle")]),
    ("Activity", "Rail button, no projects", Start::Empty, vec![Click("activity-toggle")]),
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
  // The list of Settings is walked with the arrow keys from its search field, which has the keyboard when the view opens.
  let settings = |downs: usize| {
    let mut steps = vec![Act("app::OpenSettings")];
    steps.extend(std::iter::repeat_n(Key("down"), downs));
    steps
  };
  for (position, page) in SETTINGS.into_iter().enumerate() {
    list.push(("Settings", page, full, settings(position)));
  }
  let git = || vec![Click("git-view")];
  let open_file = || vec![Act("app::GoToFile"), Key("down"), Key("enter")];
  let new_thread = || vec![Act("app::NewThread")];
  let chat = || vec![Click("activity-toggle"), Click("nav-session-chat-*")];
  let then = |mut steps: Vec<Step>, more: &[Step]| {
    steps.extend_from_slice(more);
    steps
  };
  let extra: Vec<(&'static str, &'static str, Vec<Step>)> = vec![
    ("Conversation", "Conversation", chat()),
    ("Conversation", "Thread details", then(chat(), &[Click("chat-card-button")])),
    ("Conversation", "Terminal drawer", then(chat(), &[Click("chat-terminal-button")])),
    ("Conversation", "Right panel", then(chat(), &[Click("chat-side-button")])),
    ("Conversation", "Conversation menu", vec![Click("activity-toggle"), Menu("nav-session-chat-*")]),
    ("Conversation", "Model card", then(new_thread(), &[Click("composer-model")])),
    ("Conversation", "Permissions menu", then(new_thread(), &[Click("composer-permissions")])),
    ("Conversation", "New thread project menu", then(new_thread(), &[Click("composer-project")])),
    ("Conversation", "New thread drawer", then(new_thread(), &[Click("composer-terminal-button")])),
    ("Conversation", "New thread right panel", then(new_thread(), &[Click("composer-side-button")])),
    ("Activity", "Project filter", vec![Click("activity-toggle"), Click("navigator-projects-filter")]),
    ("Activity", "Status filter", vec![Click("activity-toggle"), Click("navigator-status-filter")]),
    ("Activity", "Usage", vec![Click("activity-toggle"), Click("usage-open")]),
    ("Git", "Diff", then(git(), &[At(116., 264.)])),
    ("Git", "Branch comparison", then(git(), &[At(212., 108.)])),
    ("Git", "History", then(git(), &[At(280., 108.)])),
    ("Git", "Commit view", then(git(), &[At(280., 108.), At(180., 195.)])),
    ("Git", "Commit menu", then(git(), &[At(280., 108.), MenuAt(180., 195.)])),
    ("Git", "Changed file menu", then(git(), &[MenuAt(116., 264.)])),
    ("Git", "More actions menu", then(git(), &[Click("git-more")])),
    ("Git", "Commit options menu", then(git(), &[Click("commit-split-more")])),
    ("Git", "Branch trigger menu", then(git(), &[Click("branch-trigger")])),
    ("Git dialogs", "Commit message generation", then(git(), &[Click("generate-message")])),
    ("Git dialogs", "Create a branch", vec![Click("title-branch"), Click("branch-create")]),
    ("Project", "Project settings", vec![Click("title-projects-filter"), Click("project-menu-settings-*")]),
    ("Code", "Open file", open_file()),
    ("Code", "Find in file", then(open_file(), &[Act("app::FindInFile")])),
    ("Code", "Replace in file", then(open_file(), &[Act("app::ReplaceInFile")])),
    ("Code", "Outline", then(open_file(), &[Act("app::ShowOutline")])),
    ("Code", "Editor menu", then(open_file(), &[MenuAt(700., 160.)])),
    ("Code", "Explorer menu", vec![MenuAt(120., 121.)]),
    ("Pickers", "Opened editors", then(open_file(), &[Act("app::ShowOpenedEditors")])),
    ("Pickers", "Insert snippet", then(open_file(), &[Act("app::InsertSnippet")])),
    ("Terminal", "Terminal menu", vec![Click("terminal-full-toggle"), MenuAt(700., 300.)]),
    ("Terminal", "Split terminals", vec![Act("app::ToggleBottomTerminal"), Click("terminal-split-columns-*")]),
    ("Terminal", "Close terminal", vec![Act("app::ToggleBottomTerminal"), Click("terminal-close-*")]),
    ("Terminal", "Command history", vec![Act("app::ToggleBottomTerminal"), Act("app::ShowCommandHistory")]),
    ("Terminal", "Export output", vec![Act("app::ToggleBottomTerminal"), Act("app::ExportTerminalOutput")]),
    ("Settings dialogs", "Connect an account", then(settings(10), &[At(537., 176.)])),
    ("Settings dialogs", "Backup restore", then(settings(13), &[At(516., 249.)])),
    ("Settings dialogs", "Backup options", then(settings(13), &[At(515., 466.)])),
    ("Settings dialogs", "Backup contents", then(settings(13), &[At(569., 537.)])),
    ("Settings dialogs", "Cloudflare R2", then(settings(13), &[At(557., 606.)])),
    ("Settings dialogs", "Add profile", then(settings(9), &[At(788., 273.)])),
  ];
  for (group, title, steps) in extra {
    list.push((group, title, full, steps));
  }
  list
}
