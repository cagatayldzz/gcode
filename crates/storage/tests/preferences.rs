//! Checks preference round trips, missing values, and activity bar layout defaults.

use std::path::PathBuf;
use ws_storage::{FontChoice, PaletteChoice, Preferences, ThemeChoice};

#[test]
fn preferences_survive_a_save_and_load() {
  let dir = std::env::temp_dir().join(format!("ws-preferences-{}", std::process::id()));
  let file = dir.join("preferences.json");
  let saved = Preferences {
    agents: ws_storage::AgentPreferences {
      favorites: vec!["claude/Opus".into()],
      default_agent: "codex".into(),
      mode: "Auto".into(),
      plan: true,
      chat: false,
      providers: [("codex".to_string(), ws_storage::AgentProvider { disabled: true, label: "Mine".into(), ..Default::default() })].into(),
      accounts: vec![ws_storage::AgentAccount { id: "7".into(), agent: "codex".into(), name: "Account 2".into() }],
      selected: [("codex".to_string(), "7".to_string())].into(),
      automations: vec![ws_storage::Automation { id: "1".into(), every: ws_storage::Every::Week, enabled: true, last_run: 5, ..Default::default() }],
      deleted_automations: vec![ws_storage::DeletedAutomation { id: "2".into(), name: "Old".into(), deleted: 9 }],
      skipped_updates: [("codex".to_string(), "1.2.3".to_string())].into(),
    },
    theme: ThemeChoice::Dark,
    palette: PaletteChoice::Carbon,
    font: FontChoice::Inter,
    code_font: "Menlo".into(),
    window_opacity: 70,
    window_auto_dim: false,
    projects_dir: Some(PathBuf::from("/work")),
    code_font_size: 15,
    explorer_font_size: 18,
    auto_save: true,
    preview_editors: false,
    devices_ready: true,
    commit_instructions: Some("Be brief.".into()),
    branch_after_turn: true,
    merge_after_turn: true,
    comment_on_issues: false,
    verify_issues: false,
    check_updates: false,
    check_usage: false,
    welcome_shown: true,
    locale: "tr".into(),
    conventional_commits: true,
    terminal_scrollback: 5_000,
    sidebar_width: Some(412),
    language_projects: vec![PathBuf::from("/work/app")],
    agent_environment: vec!["EXAMPLE_API_KEY".into()],
    enabled_language_servers: vec!["python".into()],
    offered_language_servers: vec!["rust".into(), "go".into()],
    shell_integration: false,
    command_finished_notice: false,
    notification_center: true,
    expand_tool_steps: true,
    assistant_titles: true,
    app_tools: true,
    cap_turn: 1_000,
    cap_thread: 2_000,
    cap_workflow: 3_000,
    confirm_quit: false,
    keep_awake: ws_storage::KeepAwake::Agent,
    persistent_terminals: false,
    favorite_commands: vec!["Settings".into()],
    sidebar_hidden: true,
    terminal_dock: ws_storage::TerminalDock::Bottom,
    theme_colors: [("dark.text".to_string(), "#abcdef".to_string())].into(),
    language_server_programs: [("rust".to_owned(), PathBuf::from("/opt/tools/rust-analyzer"))].into(),
  };
  saved.save(&file).unwrap();
  assert_eq!(Preferences::load(&file), saved);
  std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn missing_or_damaged_preferences_give_the_defaults() {
  let dir = std::env::temp_dir().join(format!("ws-preferences-bad-{}", std::process::id()));
  std::fs::create_dir_all(&dir).unwrap();
  std::fs::write(dir.join("preferences.json"), "{ not json").unwrap();
  assert_eq!(Preferences::load(&dir.join("preferences.json")), Preferences::default());
  assert_eq!(Preferences::load(&dir.join("missing.json")), Preferences::default());
  std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn font_sizes_default_and_stay_within_their_range() {
  let dir = std::env::temp_dir().join(format!("ws-preferences-size-{}", std::process::id()));
  std::fs::create_dir_all(&dir).unwrap();
  let file = dir.join("preferences.json");
  assert_eq!(Preferences::default().code_font_size, 13);
  assert_eq!(Preferences::default().explorer_font_size, 14);

  std::fs::write(&file, r#"{"theme": "dark"}"#).unwrap();
  assert!(!Preferences::load(&file).auto_save, "existing profiles opt in to Auto Save");
  assert!(!Preferences::load(&file).branch_after_turn, "nothing is committed for the user unless they turn that on");
  assert_eq!(Preferences::load(&file).code_font_size, 13);
  std::fs::write(&file, r#"{"code_font_size": 400}"#).unwrap();
  assert_eq!(Preferences::load(&file).code_font_size, 24);
  assert_eq!(Preferences::load(&file).explorer_font_size, 14);
  std::fs::write(&file, r#"{"code_font_size": 2, "explorer_font_size": 400}"#).unwrap();
  assert_eq!(Preferences::load(&file).code_font_size, 9);
  assert_eq!(Preferences::load(&file).explorer_font_size, 24);
  std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn commit_instructions_distinguish_the_built_in_text_from_none_at_all() {
  let dir = std::env::temp_dir().join(format!("ws-preferences-instructions-{}", std::process::id()));
  std::fs::create_dir_all(&dir).unwrap();
  let file = dir.join("preferences.json");
  assert_eq!(Preferences::default().commit_instructions, None);

  for instructions in [None, Some(String::new()), Some("Short subjects.".to_string())] {
    let saved = Preferences { commit_instructions: instructions, ..Preferences::default() };
    saved.save(&file).unwrap();
    assert_eq!(Preferences::load(&file), saved);
  }
  std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn update_checks_are_on_unless_turned_off() {
  let dir = std::env::temp_dir().join(format!("ws-preferences-updates-{}", std::process::id()));
  std::fs::create_dir_all(&dir).unwrap();
  let file = dir.join("preferences.json");
  assert!(Preferences::default().check_updates);
  std::fs::write(&file, r#"{"theme": "dark"}"#).unwrap();
  assert!(Preferences::load(&file).check_updates, "a file from before the setting keeps checking");
  std::fs::write(&file, r#"{"check_updates": false}"#).unwrap();
  assert!(!Preferences::load(&file).check_updates);
  std::fs::remove_dir_all(dir).unwrap();
}

/// The app's tools cost input tokens with every request, so no profile has them until it asks.
#[test]
fn the_apps_tools_are_off_until_turned_on() {
  let dir = tempfile::tempdir().unwrap();
  let file = dir.path().join("preferences.json");
  assert!(!Preferences::default().app_tools);
  std::fs::write(&file, r#"{"theme": "dark"}"#).unwrap();
  assert!(!Preferences::load(&file).app_tools, "a file from before the setting gets the economical default");
}

/// Reading limits has a switch of its own, which starts where the one it was part of stood.
#[test]
fn reading_account_limits_is_its_own_choice() {
  let dir = tempfile::tempdir().unwrap();
  let file = dir.path().join("preferences.json");
  assert!(Preferences::default().check_usage);
  std::fs::write(&file, r#"{"check_updates": false}"#).unwrap();
  assert!(!Preferences::load(&file).check_usage, "who turned the checks off before keeps both off");
  std::fs::write(&file, r#"{"check_updates": false, "check_usage": true}"#).unwrap();
  assert!(Preferences::load(&file).check_usage);
  std::fs::write(&file, r#"{"check_usage": false}"#).unwrap();
  assert!(Preferences::load(&file).check_updates);
  assert!(!Preferences::load(&file).check_usage);
}

#[test]
fn the_font_defaults_to_geist_and_an_unknown_name_gives_it() {
  let dir = std::env::temp_dir().join(format!("ws-preferences-font-{}", std::process::id()));
  std::fs::create_dir_all(&dir).unwrap();
  let file = dir.join("preferences.json");
  assert_eq!(Preferences::default().font, FontChoice::Geist);
  std::fs::write(&file, r#"{"font": "github"}"#).unwrap();
  assert_eq!(Preferences::load(&file).font, FontChoice::GitHub);
  std::fs::write(&file, r#"{"font": "comic"}"#).unwrap();
  assert_eq!(Preferences::load(&file).font, FontChoice::Geist);
  std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn no_project_has_approved_language_servers_until_the_user_does() {
  assert!(Preferences::default().language_projects.is_empty());
  let dir = std::env::temp_dir().join(format!("ws-language-approval-{}", std::process::id()));
  let file = dir.join("preferences.json");
  std::fs::create_dir_all(&dir).unwrap();
  std::fs::write(&file, "{}").unwrap();
  assert!(Preferences::load(&file).language_projects.is_empty());
  std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn malformed_appearance_settings_fall_back_to_defaults_instead_of_failing() {
  let dir = tempfile::tempdir().unwrap();
  let file = dir.path().join("preferences.json");
  // Wrong types, unknown names and out-of-range sizes, as a hand-edited file could have them.
  std::fs::write(
    &file,
    r#"{"schema_version":1,"theme":42,"font":"comic","code_font_size":9999,"explorer_font_size":-3,"terminal_scrollback":"many","locale":7}"#,
  )
  .unwrap();
  let loaded = Preferences::load(&file);
  let defaults = Preferences::default();
  assert_eq!((loaded.theme, loaded.font), (defaults.theme, defaults.font));
  assert!(ws_storage::FONT_SIZES.contains(&loaded.code_font_size));
  assert_eq!(loaded.explorer_font_size, defaults.explorer_font_size);
  assert_eq!(loaded.terminal_scrollback, defaults.terminal_scrollback);
  assert_eq!(loaded.locale, "");
}

// Language servers start off; the offer of a server is remembered per language.
#[test]
fn language_servers_are_off_by_default_and_the_offer_is_remembered() {
  let preferences = Preferences::default();
  assert!(preferences.enabled_language_servers.is_empty());
  assert!(preferences.offered_language_servers.is_empty());
  let dir = std::env::temp_dir().join(format!("ws-preferences-servers-{}", std::process::id()));
  std::fs::create_dir_all(&dir).unwrap();
  let file = dir.join("preferences.json");
  std::fs::write(&file, r#"{"disabled_language_servers": ["go"]}"#).unwrap();
  assert!(Preferences::load(&file).enabled_language_servers.is_empty(), "the old list of turned off servers changes nothing");
  std::fs::write(&file, r#"{"enabled_language_servers": ["rust"], "offered_language_servers": ["rust", "go"]}"#).unwrap();
  let loaded = Preferences::load(&file);
  assert_eq!(
    (loaded.enabled_language_servers, loaded.offered_language_servers),
    (vec!["rust".to_string()], vec!["rust".to_string(), "go".to_string()])
  );
  std::fs::remove_dir_all(dir).unwrap();
}

/// Adopting the appearance of other settings copies the theme, fonts and opacity and nothing else.
#[test]
fn adopting_an_appearance_leaves_the_other_settings_alone() {
  let mut mine = Preferences { auto_save: true, ..Preferences::default() };
  let theirs = Preferences { window_opacity: 80, code_font: "Menlo".into(), code_font_size: 15, ..Preferences::default() };
  assert!(!mine.same_appearance(&theirs));
  mine.adopt_appearance(&theirs);
  assert!(mine.same_appearance(&theirs));
  assert_eq!((mine.window_opacity, mine.code_font.as_str(), mine.code_font_size), (80, "Menlo", 15));
  assert!(mine.auto_save, "settings outside Appearance are kept");
}

/// The product's own palette is saved and read back, and an unknown palette name still gives the default.
#[test]
fn the_own_palette_round_trips_and_unknown_names_use_the_default() {
  let dir = tempfile::tempdir().unwrap();
  let file = dir.path().join("preferences.json");
  let own = Preferences { palette: PaletteChoice::Own, ..Preferences::default() };
  own.save(&file).unwrap();
  assert_eq!(Preferences::load(&file).palette, PaletteChoice::Own);
  std::fs::write(&file, r#"{"palette":"nothing-like-it"}"#).unwrap();
  assert_eq!(Preferences::load(&file).palette, PaletteChoice::default());
}

/// A project's actions are kept with it.
#[test]
fn project_actions_are_saved_with_the_project() {
  let folder = tempfile::tempdir().expect("folder");
  let path = folder.path().join("projects.json");
  let mut list = ws_storage::ProjectList::default();
  list.add("/project".into());
  list.projects[0].actions.push(ws_storage::ProjectAction {
    name: "Test".into(),
    icon: "flask-conical".into(),
    command: "bun test".into(),
    right: true,
  });
  list.save(&path).expect("save");
  assert_eq!(ws_storage::ProjectList::load(&path).projects, list.projects);
}

#[test]
fn the_computer_is_kept_awake_only_when_the_choice_says_so() {
  use ws_storage::KeepAwake;
  assert!(!KeepAwake::Off.holds(true, true));
  assert!(!KeepAwake::Agent.holds(false, false) && KeepAwake::Agent.holds(true, false));
  assert!(KeepAwake::Agent.holds(false, true));
  assert!(KeepAwake::On.holds(false, false));
}
