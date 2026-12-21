//! Checks preference round trips, missing values, and activity bar layout defaults.

use std::path::PathBuf;
use ws_storage::{ActivityBarLayout, FontChoice, PaletteChoice, Preferences, ThemeChoice};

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
      worktree: false,
      providers: [("codex".to_string(), ws_storage::AgentProvider { disabled: true, label: "Mine".into(), ..Default::default() })].into(),
      accounts: vec![ws_storage::AgentAccount { id: "7".into(), agent: "codex".into(), name: "Account 2".into() }],
      selected: [("codex".to_string(), "7".to_string())].into(),
      automations: vec![ws_storage::Automation { id: "1".into(), every: ws_storage::Every::Week, enabled: true, last_run: 5, ..Default::default() }],
    },
    theme: ThemeChoice::Dark,
    palette: PaletteChoice::Carbon,
    font: FontChoice::Inter,
    code_font: "Menlo".into(),
    window_opacity: 70,
    projects_dir: Some(PathBuf::from("/work")),
    code_font_size: 15,
    explorer_font_size: 18,
    auto_save: true,
    preview_editors: false,
    hide_minimap: true,
    devices_ready: true,
    commit_instructions: Some("Be brief.".into()),
    check_updates: false,
    worktrees: false,
    welcome_shown: true,
    locale: "tr".into(),
    conventional_commits: true,
    terminal_scrollback: 5_000,
    activity_bar: ActivityBarLayout { order: vec!["git".into(), "explorer".into()], hidden: vec!["agents".into()] },
    sidebar_width: Some(412),
    language_projects: vec![PathBuf::from("/work/app")],
    agent_environment: vec!["EXAMPLE_API_KEY".into()],
    enabled_language_servers: vec!["python".into()],
    offered_language_servers: vec!["rust".into(), "go".into()],
    shell_integration: false,
    command_finished_notice: false,
    favorite_commands: vec!["Settings".into()],
    sidebar_hidden: true,
    terminal_dock: ws_storage::TerminalDock::Bottom,
    experiments: [ws_storage::Experiment::TerminalDragDock].into(),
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

const ITEMS: [&str; 4] = ["explorer", "search", "git", "terminal"];

#[test]
fn the_activity_bar_keeps_the_default_order_until_the_user_moves_something() {
  let layout = ActivityBarLayout::default();
  assert_eq!(layout.arranged(&ITEMS), ITEMS);
  assert_eq!(layout.visible(&ITEMS), ITEMS);
}

#[test]
fn moving_and_hiding_activity_buttons_changes_what_the_bar_shows() {
  let mut layout = ActivityBarLayout::default();
  layout.move_by(&ITEMS, "terminal", -3);
  assert_eq!(layout.arranged(&ITEMS), ["terminal", "explorer", "search", "git"]);
  layout.move_by(&ITEMS, "terminal", 1);
  layout.move_by(&ITEMS, "git", 10);
  assert_eq!(layout.arranged(&ITEMS), ["explorer", "terminal", "search", "git"]);
  layout.set_hidden("terminal", true);
  assert_eq!(layout.visible(&ITEMS), ["explorer", "search", "git"]);
  assert_eq!(layout.arranged(&ITEMS).len(), 4);
  layout.set_hidden("terminal", false);
  assert!(!layout.is_hidden("terminal"));
}

#[test]
fn unknown_activity_ids_are_ignored_and_new_buttons_come_last() {
  let layout = ActivityBarLayout { order: vec!["git".into(), "gone".into(), "explorer".into()], hidden: vec!["gone".into()] };
  assert_eq!(layout.arranged(&ITEMS), ["git", "explorer", "search", "terminal"]);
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
fn worktrees_are_on_unless_turned_off() {
  let dir = std::env::temp_dir().join(format!("ws-preferences-worktrees-{}", std::process::id()));
  std::fs::create_dir_all(&dir).unwrap();
  let file = dir.join("preferences.json");
  assert!(Preferences::default().worktrees);
  std::fs::write(&file, r#"{"theme": "dark"}"#).unwrap();
  assert!(Preferences::load(&file).worktrees, "a file from before the setting keeps the feature");
  std::fs::write(&file, r#"{"worktrees": false}"#).unwrap();
  assert!(!Preferences::load(&file).worktrees);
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

// Experiments are off by default, are kept when turned on, and a name that no longer exists is ignored.
#[test]
fn experiments_are_off_until_turned_on_and_unknown_names_are_dropped() {
  use ws_storage::Experiment;

  let dir = std::env::temp_dir().join(format!("ws-preferences-experiments-{}", std::process::id()));
  std::fs::create_dir_all(&dir).unwrap();
  let file = dir.join("preferences.json");
  for experiment in Experiment::ALL {
    assert!(!Preferences::default().experiment_enabled(*experiment));
  }
  std::fs::write(&file, r#"{"experiments": ["terminal_drag_dock", "removed_long_ago"]}"#).unwrap();
  let loaded = Preferences::load(&file);
  assert!(loaded.experiment_enabled(Experiment::TerminalDragDock));
  assert_eq!(loaded.experiments.len(), 1);
  let mut preferences = Preferences::default();
  preferences.set_experiment(Experiment::TerminalDragDock, true);
  preferences.set_experiment(Experiment::TerminalDragDock, false);
  assert!(!preferences.experiment_enabled(Experiment::TerminalDragDock));
  std::fs::remove_dir_all(dir).unwrap();
}

// Language servers and the experiments start off; the offer of a server is remembered per language.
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
