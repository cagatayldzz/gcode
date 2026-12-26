//! The shell line that starts a conversation.

// The module is shared with the library, which reads fields (the logo) that this test does not.
#[allow(dead_code)]
#[path = "../src/assistants.rs"]
mod assistants;
#[allow(dead_code)]
#[path = "../src/model_catalog.rs"]
mod model_catalog;

use assistants::{assistants, command_line, configured, configured_one, default_mode, enabled, folder_instructions, named, quoted, Choice};
use std::sync::{Mutex, MutexGuard};
use ws_storage::{AgentPreferences, AgentProvider};

/// The model catalog is process-wide and tests run side by side: one that publishes it must not run during one that expects it unchanged.
static CATALOG: Mutex<()> = Mutex::new(());

/// Holds the catalog for one test; a test that failed while holding it must not fail the next one too.
fn hold_catalog() -> MutexGuard<'static, ()> {
  CATALOG.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The message stays one word whatever it holds, and the setup runs first.
#[test]
fn a_conversation_is_started_by_one_shell_line() {
  let all = assistants();
  assert!(!all.is_empty() && all.iter().all(|one| !one.id.is_empty() && !one.name.is_empty() && !one.program.is_empty()));
  // Every model and mode says what it is and what it adds to the line.
  assert!(all.iter().flat_map(|one| one.models.iter().chain(&one.modes)).all(|choice| !choice.name.is_empty() && !choice.args.is_empty()));
  // One that is shown as a conversation also says how to go on with a session: by an option, or its protocol asks for it.
  let resumed_by_protocol =
    |id: &str| ws_conversation::provider(id).and_then(|provider| provider.protocol()).is_some_and(|protocol| protocol.waits_for_session());
  assert!(all.iter().all(|one| one.chat.is_empty() == (one.resume_flag.is_none() && !resumed_by_protocol(&one.id))));
  // A logo is named by an asset path.
  assert!(all
    .iter()
    .filter_map(|one| one.icon.as_ref())
    .all(|icon| (icon.starts_with("assistants/") || icon.starts_with("icons/")) && icon.ends_with(".svg")));
  assert_eq!(quoted("it's $HOME"), "'it'\\''s $HOME'");
  let mut assistant = all[0].clone();
  assistant.program = "helper".into();
  assistant.prompt_flag = None;
  assert_eq!(command_line(&assistant, &[], "  ", ""), "helper");
  assert_eq!(command_line(&assistant, &[], "fix it", "make deps"), "make deps && helper 'fix it'");
  let mode = Choice { name: "Plan".into(), args: vec!["--mode".into(), "plan".into()], ..Default::default() };
  assert_eq!(command_line(&assistant, &[&mode], "fix it", ""), "helper --mode plan 'fix it'");
  assistant.prompt_flag = Some("--prompt".into());
  assert_eq!(command_line(&assistant, &[], "fix it", ""), "helper --prompt 'fix it'");
}

/// An assistant shown as a conversation is told to leave the checked-out branch alone; one without the option gets nothing.
#[test]
fn a_conversation_is_told_to_keep_the_checked_out_branch() {
  let all = assistants();
  for assistant in all.iter().filter(|one| !one.chat.is_empty()) {
    let told = folder_instructions(assistant);
    assert_eq!(told.len(), 2, "{} is not told", assistant.name);
    assert!(told[1].contains("keep the branch that is checked out"));
  }
  let mut silent = all[0].clone();
  silent.instructions_flag = None;
  assert!(folder_instructions(&silent).is_empty());
}

/// What the user changed on an assistant replaces the built-in value, and a switched off one is left out.
#[test]
fn the_users_changes_are_applied() {
  let mut preferences = AgentPreferences { mode: "Auto".into(), ..Default::default() };
  let changed = AgentProvider { label: "Mine".into(), command: "/opt/mine".into(), ..Default::default() };
  preferences.providers.insert("claude".into(), changed);
  preferences.providers.insert("codex".into(), AgentProvider { disabled: true, ..Default::default() });
  let claude = configured(&preferences).remove(0);
  assert_eq!((claude.name.as_str(), claude.program.as_str()), ("Mine", "/opt/mine"));
  assert_eq!(claude.resume_flag.as_deref(), Some("--resume"));
  assert!(enabled(&preferences).iter().all(|assistant| assistant.id != "codex"));
  // Plan mode wins over the chosen mode; a mode the assistant has not leaves it to its own settings.
  assert_eq!(default_mode(&claude, &preferences), named(&claude.modes, "Auto"));
  preferences.plan = true;
  assert_eq!(default_mode(&claude, &preferences), named(&claude.modes, "Plan"));
  assert!(!claude.efforts.is_empty());
  for assistant in assistants() {
    if let Some(account) = assistant.account {
      assert!(!account.variable.is_empty() && !account.login.is_empty() && !account.logout.is_empty() && !account.status.is_empty());
    }
  }
}

/// The list is kept between calls, so a change of the preferences or of the catalog has to show on the next one.
#[test]
fn a_change_of_the_preferences_or_the_catalog_shows_at_once() {
  // Publishing below changes the catalog for every test.
  let _catalog = hold_catalog();
  let mut preferences = AgentPreferences::default();
  let before = configured_one(&preferences, "codex").expect("codex is built in");
  preferences.providers.insert("codex".into(), AgentProvider { label: "Renamed".into(), ..Default::default() });
  assert_eq!(configured_one(&preferences, "codex").map(|one| one.name.clone()), Some("Renamed".into()));
  let found = model_catalog::Found { name: "fresh-model".into(), title: "Fresh".into(), ..Default::default() };
  let mut catalog = model_catalog::Catalog::default();
  catalog.models.insert(before.id.clone(), vec![found]);
  model_catalog::publish(catalog);
  let after = configured_one(&preferences, "codex").expect("codex is built in");
  assert_eq!(after.models.iter().map(|model| model.name.as_str()).collect::<Vec<_>>(), ["fresh-model"]);
  assert!(configured_one(&preferences, "nobody").is_none());
}

/// Asking for one assistant again hands out the same one: the sidebars ask for every conversation in every frame.
#[test]
fn asking_for_an_assistant_does_not_copy_it() {
  // A publish between the two calls would rightly build a new list.
  let _catalog = hold_catalog();
  let preferences = Default::default();
  let id = &assistants()[0].id;
  let first = configured_one(&preferences, id).unwrap();
  let again = configured_one(&preferences, id).unwrap();
  assert!(std::rc::Rc::ptr_eq(&first, &again));
}
