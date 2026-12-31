//! The screens of the catalog: the data each starts with and what is done to reach it.

use super::{Start, Step};
use Step::{Act, At, Click, Key, Menu, MenuAt, Type, Wait};

/// One screen: group, title, starting data and steps.
pub type Scenario = (&'static str, &'static str, Start, Vec<Step>);

/// The pages of Settings, by the names its list shows.
const SETTINGS: [&str; 29] = [
  "Activity",
  "Agent accounts",
  "Git accounts",
  "Profiles",
  "General",
  "Appearance",
  "Layout",
  "Conversations",
  "Keyboard shortcuts",
  "Experimental",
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
  "Conversation archive",
  "Backup",
  "Secrets",
  "Trust",
  "Privacy",
];

/// Commands that open something over the Code view.
const OVER_CODE: [(&str, &str, &str); 30] = [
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
  ("Notices", "Notifications", "app::ShowNotifications"),
  ("Terminal", "New SSH session", "app::NewSshTerminal"),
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
    ("Code", "Explorer new entry", full, vec![Click("explorer-new-entry")]),
    ("Code", "Go to line", full, vec![Act("app::GoToFile"), Key("down"), Key("enter"), Act("app::GoToLine")]),
  ];
  for (group, title, action) in OVER_CODE {
    list.push((group, title, full, vec![Act(action)]));
  }
  // The list of Settings is walked with the arrow keys from its search field, which has the keyboard when the view opens.
  // The view opens on General, so the arrow keys count from there and wrap around the list.
  let settings = |position: usize| {
    let mut steps = vec![Act("app::OpenSettings")];
    let downs = (position + SETTINGS.len() - 4) % SETTINGS.len();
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
  let source_file = || vec![Act("app::GoToFile"), Type("Cart"), Key("enter")];
  // The message chooses the state the stand-in assistant puts the conversation in.
  let say = |message: &'static str| vec![Act("app::NewThread"), Type(message), Key("enter"), Wait];
  // A click in the text gives the editor the keyboard.
  let in_editor = |steps: &[Step]| {
    let mut all = vec![Act("app::GoToFile"), Type("Cart"), Key("enter"), At(600., 150.)];
    all.extend_from_slice(steps);
    all
  };
  // The row of the newest commit in History, and the project's row of the project menu.
  let history = || vec![Click("git-view"), Click("2")];
  let commit_menu = || vec![Click("git-view"), Click("2"), MenuAt(140., 270.)];
  let then = |mut steps: Vec<Step>, more: &[Step]| {
    steps.extend_from_slice(more);
    steps
  };
  let extra: Vec<(&'static str, &'static str, Vec<Step>)> = vec![
    ("Conversation", "Conversation", chat()),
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
    ("Git", "Diff", then(git(), &[At(115., 174.)])),
    ("Git", "Branch comparison", then(git(), &[Click("1")])),
    ("Git", "History", then(git(), &[Click("2")])),
    ("Git", "Commit view", then(git(), &[Click("2"), At(150., 150.)])),
    ("Git", "Changed file menu", then(git(), &[MenuAt(115., 174.)])),
    ("Git", "More actions menu", then(git(), &[Click("git-more")])),
    ("Git", "Commit options menu", then(git(), &[Click("commit-split-more")])),
    ("Git", "Branch trigger menu", then(git(), &[Click("branch-trigger")])),
    ("Git dialogs", "Commit message generation", then(git(), &[Click("generate-message")])),
    ("Project", "Project settings", vec![Click("title-projects-filter"), Click("project-menu-settings-*")]),
    ("Code", "Open file", open_file()),
    ("Code", "Editor menu", then(open_file(), &[MenuAt(700., 160.)])),
    ("Code", "Explorer menu", vec![MenuAt(120., 121.)]),
    ("Pickers", "Opened editors", then(open_file(), &[Act("app::ShowOpenedEditors")])),
    ("Terminal", "Terminal menu", vec![Click("terminal-full-toggle"), MenuAt(700., 300.)]),
    ("Terminal", "Split terminals", vec![Act("app::ToggleBottomTerminal"), Click("terminal-split-columns-*")]),
    ("Terminal", "Close terminal", vec![Act("app::ToggleBottomTerminal"), Click("terminal-close-*")]),
    ("Terminal", "Command history", vec![Act("app::ToggleBottomTerminal"), Act("app::ShowCommandHistory")]),
    ("Terminal", "Export output", vec![Act("app::ToggleBottomTerminal"), Act("app::ExportTerminalOutput")]),
    ("Settings dialogs", "Connect an account", then(settings(2), &[Click("connect-account")])),
    ("Settings dialogs", "Add agent account menu", then(settings(1), &[Click("accounts-add")])),
    ("Settings dialogs", "Agent account menu", then(settings(1), &[Click("account-menu-claude-builtin")])),
    ("Settings dialogs", "Add profile", then(settings(3), &[Click("profile-add")])),
    ("Settings dialogs", "Rename profile", then(settings(3), &[Click("profile-rename-default")])),
    ("Settings dialogs", "Cloudflare R2", then(settings(25), &[Click("r2-manual")])),
    ("Settings dialogs", "Add secret", then(settings(26), &[Click("secret-new")])),
    ("Settings dialogs", "Secret actions menu", then(settings(26), &[Click("secret-actions-API_TOKEN")])),
    ("Settings dialogs", "Secrets selected", then(settings(26), &[Click("secret-pick-API_TOKEN")])),
    ("Settings dialogs", "Export secrets", then(settings(26), &[Click("secret-export")])),
    ("Settings dialogs", "Light color scheme", then(settings(5), &[Click("scheme-light")])),
    ("Settings", "Usage cost", then(settings(17), &[Click("1")])),
    ("Settings", "Usage tokens", then(settings(17), &[Click("2")])),
    ("Code", "Source file", source_file()),
    ("Code", "Markdown preview", then(vec![Act("app::GoToFile"), Type("README"), Key("enter")], &[])),
    ("Code", "Tab menu", then(open_file(), &[MenuAt(420., 68.)])),
    ("File dialogs", "Rename file", vec![MenuAt(120., 129.), Click("16")]),
    ("File dialogs", "Delete file", vec![MenuAt(120., 129.), Click("17")]),
    ("File dialogs", "File timeline", vec![MenuAt(120., 129.), Click("6")]),
    ("File dialogs", "Local history", vec![MenuAt(120., 129.), Click("7")]),
    ("Pickers", "Go to symbol in project", vec![Act("app::GoToSymbolInProject")]),
    ("Pickers", "Project tests", vec![Act("app::ShowProjectTests")]),
    ("Project", "Projects overview", vec![Act("app::ShowProjectsDashboard")]),
    ("Git", "All changes", then(git(), &[Act("app::ToggleAllChanges")])),
    ("Git", "Discard changes", then(git(), &[MenuAt(115., 174.), Key("up"), Key("enter")])),
    ("Git", "Discard all changes", then(git(), &[Click("git-more"), Key("up"), Key("enter")])),
    ("Terminal", "Terminal grid", vec![Act("app::ToggleBottomTerminal"), Act("app::TerminalGrid")]),
    ("Terminal", "Mention projects", vec![Act("app::ToggleBottomTerminal"), Act("app::MentionProjects")]),
    ("Issues", "Inbox", vec![Click("inbox-view")]),
    ("Extensions", "Automations", vec![Click("automations-toggle")]),
    ("Extensions", "Notes", vec![Click("extension-notes:notes")]),
    ("Devices", "Device panel", vec![Act("app::ShowSimulatorPane")]),
    ("Right panel", "Diff", then(chat(), &[Click("chat-changes")])),
    ("Code", "Find in file", in_editor(&[Act("app::FindInFile")])),
    ("Code", "Replace in file", in_editor(&[Act("app::ReplaceInFile")])),
    ("Code", "Outline", in_editor(&[Act("app::ShowOutline")])),
    ("Code", "Unsaved changes", in_editor(&[Type("x"), Act("app::CloseTab")])),
    ("Git dialogs", "Create a branch", then(git(), &[Click("branch-trigger"), At(392., 99.)])),
    ("Git", "Commit menu", commit_menu()),
    ("Git", "Compared branch menu", then(git(), &[Click("1"), MenuAt(125., 252.)])),
    ("Git", "Commit refs menu", then(history(), &[At(165., 312.)])),
    ("Conversation", "Discard work", then(vec![Click("activity-toggle"), Menu("nav-session-chat-*")], &[Key("up"), Key("up"), Key("enter")])),
    ("Conversation", "Delete conversation", then(vec![Click("activity-toggle"), Menu("nav-session-chat-*")], &[Key("up"), Key("enter")])),
    ("Project", "Add project clone", vec![Act("app::AddProject"), At(640., 315.)]),
    ("Project", "Add project import", vec![Act("app::AddProject"), At(785., 315.)]),
    ("Git dialogs", "Revert commit", then(commit_menu(), &[At(242., 289.)])),
    ("Git dialogs", "Branch from commit", then(commit_menu(), &[At(258., 317.)])),
    ("Git dialogs", "Reset menu", then(commit_menu(), &[At(234., 402.)])),
    ("Git dialogs", "Create tag", then(commit_menu(), &[At(208., 475.)])),
    ("Extensions", "New note", vec![Click("extension-notes:notes"), At(208., 305.), Wait]),
    ("Extensions", "New automation", vec![Click("automations-toggle"), At(291., 109.)]),
    ("Extensions", "Automation", vec![Click("automations-toggle"), At(150., 170.)]),
    ("Conversation", "Permission request", say("permit")),
    ("Conversation", "Question from the assistant", say("question")),
    ("Conversation", "Plan approval", say("plan")),
    ("Conversation", "Working turn", say("work")),
    ("Conversation", "Queued message", then(say("work"), &[Type("then update the readme"), Key("enter"), Wait])),
    ("Conversation", "Near the account limit", say("limit")),
    ("Conversation", "Failed turn", say("fail")),
    ("Conversation", "Formatted reply", say("explain")),
    ("Conversation", "Attach menu", then(new_thread(), &[Click("composer-attach")])),
    ("Conversation", "Branch menu", then(new_thread(), &[Click("composer-branch")])),
    ("Conversation", "Message menu", then(chat(), &[Click("chat-more-3")])),
    ("Conversation", "Header git menu", then(chat(), &[Click("footer-git")])),
    ("Conversation", "Header action menu", then(chat(), &[Click("footer-action")])),
    ("Conversation", "Usage popover", then(chat(), &[Click("footer-usage")])),
  ];
  for (group, title, steps) in extra {
    list.push((group, title, full, steps));
  }
  list.push(("Start", "Missing project folder", Start::Missing, vec![]));
  list.push(("Git", "Merge conflict", Start::Conflict, git()));
  list.push(("Git dialogs", "Resolve conflicts", Start::Conflict, then(git(), &[At(226., 109.)])));
  list.push(("Git", "Merge conflict file", Start::Conflict, then(git(), &[At(115., 195.)])));
  list.push(("Project", "Trust this project", Start::Untrusted, vec![Act("app::TrustProject")]));
  list.push(("Project", "Untrusted project", Start::Untrusted, vec![]));
  list
}
