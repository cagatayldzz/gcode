//! The command line assistants a conversation can be started with, and the shell line that starts one. The list is data
//! (`assets/assistants.json`), so it changes without code.

use crate::model_catalog::{self, Catalog, Found};
use serde::Deserialize;
use std::{cell::RefCell, rc::Rc};
use ws_storage::AgentPreferences;

/// One assistant.
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Assistant {
  pub id: String,
  pub name: String,
  /// The program on the user's path.
  pub program: String,
  /// The logo shown beside its model, as an asset path; without one a generic mark stands in.
  #[serde(default)]
  pub icon: Option<String>,
  /// The option the first message is given with; without one it is the program's argument.
  #[serde(default)]
  pub prompt_flag: Option<String>,
  /// The options that make it talk in JSON lines; an assistant with them is shown as a conversation, not in a terminal.
  #[serde(default)]
  pub chat: Vec<String>,
  /// The option that goes on with an earlier session.
  #[serde(default)]
  pub resume_flag: Option<String>,
  /// The option that adds to what the assistant is told before the first message.
  #[serde(default)]
  pub instructions_flag: Option<String>,
  /// How the program is asked for its models; without it the list below is all there is.
  #[serde(default)]
  pub catalog: Option<CatalogSource>,
  /// The models that can be asked for; without a choice the assistant uses its own default.
  #[serde(default)]
  pub models: Vec<Choice>,
  /// How much it may do without asking; without a choice it behaves as the user set it up.
  #[serde(default)]
  pub modes: Vec<Choice>,
  /// How hard the model may think; without a choice it uses its own default.
  #[serde(default)]
  pub efforts: Vec<Choice>,
  /// Where its newest version is published and how it updates itself.
  #[serde(default)]
  pub update: Option<UpdateSource>,
  /// How a second sign-in is made; without it the assistant has only its own.
  #[serde(default)]
  pub account: Option<AccountCommands>,
}

/// Where a program's newest version is named, and the arguments that install it.
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct UpdateSource {
  pub latest: String,
  pub args: Vec<String>,
}

/// The arguments that make a program list its models; its adapter reads the answer.
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct CatalogSource {
  pub args: Vec<String>,
}

/// The variable that moves an assistant's sign-in to another folder, and the arguments that sign in, out and report it.
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct AccountCommands {
  pub variable: String,
  pub login: Vec<String>,
  pub logout: Vec<String>,
  pub status: Vec<String>,
}

/// One model or mode: its name and the fixed options that ask for it.
#[derive(Clone, Debug, Default, Deserialize)]
pub(crate) struct Choice {
  pub name: String,
  pub args: Vec<String>,
  /// What the choice is called on screen, when `name` (the value kept in the preferences) does not say enough.
  #[serde(default)]
  pub title: Option<String>,
  /// What a mode lets the assistant do.
  #[serde(default)]
  pub description: Option<String>,
  /// The names of the reasoning levels a model takes; empty takes them all.
  #[serde(default)]
  pub levels: Vec<String>,
  /// A mode in which the assistant acts without asking.
  #[serde(default)]
  pub unrestricted: bool,
  /// A further model, shown when more are asked for.
  #[serde(default)]
  pub more: bool,
}

/// What a conversation is told about the folder it shares: the checked-out branch stays, and the app puts the work on a branch.
const SHARED_FOLDER: &str = include_str!("../assets/shared_folder.md");

/// The options that tell an assistant how to work in the shared folder; none for a program that takes no instructions.
pub(crate) fn folder_instructions(assistant: &Assistant) -> Vec<String> {
  assistant.instructions_flag.iter().flat_map(|flag| [flag.clone(), SHARED_FOLDER.trim().to_string()]).collect()
}

/// Every known assistant.
pub(crate) fn assistants() -> Vec<Assistant> {
  serde_json::from_str(include_str!("../assets/assistants.json")).unwrap_or_default()
}

/// The reasoning levels from the lightest to the heaviest, as programs name them and as they are shown.
const LEVELS: [(&str, &str); 7] =
  [("low", "Low"), ("medium", "Medium"), ("high", "High"), ("xhigh", "Extra high"), ("max", "Max"), ("ultra", "Ultra"), ("persistent", "Persistent")];

/// How a reasoning level is shown; a new one keeps the program's name.
fn level_name(level: &str) -> String {
  LEVELS.iter().find(|(id, _)| *id == level).map_or_else(|| level.to_string(), |(_, name)| name.to_string())
}

/// Replaces the built-in models and reasoning levels with the ones the installed program reports.
pub(crate) fn apply_found(assistant: &mut Assistant, found: &[Found]) {
  let Some(provider) = ws_conversation::provider(&assistant.id).filter(|_| assistant.catalog.is_some()) else { return };
  assistant.models = found
    .iter()
    .map(|model| Choice {
      name: model.name.clone(),
      args: vec!["--model".into(), model.name.clone()],
      title: Some(model.title.clone()),
      levels: model.efforts.iter().map(|level| level_name(level)).collect(),
      more: model.more,
      ..Default::default()
    })
    .collect();
  // Every level some model takes, in order of weight.
  let mut levels: Vec<&str> = Vec::new();
  for level in found.iter().flat_map(|model| &model.efforts) {
    if !levels.contains(&level.as_str()) {
      levels.push(level);
    }
  }
  levels.sort_by_key(|level| LEVELS.iter().position(|(id, _)| id == level).unwrap_or(LEVELS.len()));
  if !levels.is_empty() {
    assistant.efforts =
      levels.into_iter().map(|level| Choice { name: level_name(level), args: provider.effort_arguments(level), ..Default::default() }).collect();
  }
}

/// The assistants last built, with the catalog number and the preferences they were built from.
type Built = (u64, AgentPreferences, Rc<[Rc<Assistant>]>);

thread_local! {
  /// Reading the built-in list takes long enough to stall frames, and the sidebars ask for every conversation they draw.
  static BUILT: RefCell<Option<Built>> = const { RefCell::new(None) };
}

/// Every known assistant with what the user changed on it applied, built again only when the preferences or the catalog changed.
fn built(preferences: &AgentPreferences) -> Rc<[Rc<Assistant>]> {
  let revision = model_catalog::revision();
  BUILT.with_borrow_mut(|cache| match cache {
    Some((at, from, assistants)) if *at == revision && from == preferences => assistants.clone(),
    _ => {
      let assistants: Rc<[Rc<Assistant>]> = build(preferences).into_iter().map(Rc::new).collect();
      *cache = Some((revision, preferences.clone(), assistants.clone()));
      assistants
    }
  })
}

/// Every known assistant with what the user changed on it applied.
pub(crate) fn configured(preferences: &AgentPreferences) -> Vec<Assistant> {
  built(preferences).iter().map(|assistant| Assistant::clone(assistant)).collect()
}

/// The configured assistant with this id, shared rather than copied: the sidebars ask for one per conversation in every frame,
/// and an assistant carries its whole lists of models, modes and efforts.
pub(crate) fn configured_one(preferences: &AgentPreferences, id: &str) -> Option<Rc<Assistant>> {
  built(preferences).iter().find(|assistant| assistant.id == id).cloned()
}

/// Reads the built-in list and applies the catalog and the preferences to it.
fn build(preferences: &AgentPreferences) -> Vec<Assistant> {
  let Catalog { models, .. } = model_catalog::current();
  assistants()
    .into_iter()
    .map(|mut assistant| {
      let changed = preferences.provider(&assistant.id);
      let text = |value: &str| (!value.trim().is_empty()).then(|| value.trim().to_string());
      if let Some(label) = text(&changed.label) {
        assistant.name = label;
      }
      if let Some(command) = text(&changed.command) {
        assistant.program = command;
      }
      assistant.prompt_flag = text(&changed.prompt_flag).or(assistant.prompt_flag);
      assistant.resume_flag = text(&changed.resume_flag).or(assistant.resume_flag);
      if let Some(found) = models.get(&assistant.id) {
        apply_found(&mut assistant, found);
      }
      assistant
    })
    .collect()
}

/// The configured assistants the user has not switched off.
pub(crate) fn enabled(preferences: &AgentPreferences) -> Vec<Assistant> {
  configured(preferences).into_iter().filter(|assistant| !preferences.provider(&assistant.id).disabled).collect()
}

/// The assistant and the added account chosen for the app: the default assistant, else the first enabled one, and the account
/// selected for it; `None` as the account is the assistant's own sign-in.
pub(crate) fn chosen(preferences: &AgentPreferences) -> Option<(Assistant, Option<String>)> {
  let mut offered = enabled(preferences);
  let at = offered.iter().position(|assistant| assistant.id == preferences.default_agent).unwrap_or(0);
  let assistant = (at < offered.len()).then(|| offered.swap_remove(at))?;
  let account = preferences.selected_account(&assistant.id).map(|account| account.id.clone());
  Some((assistant, account))
}

/// The choice with this name. Case does not matter: a preference saved from the built-in list says "Opus" where the program says
/// "opus".
pub(crate) fn named(choices: &[Choice], name: &str) -> Option<usize> {
  choices.iter().position(|choice| choice.name.eq_ignore_ascii_case(name))
}

/// Whether the mode with this name lets the assistant act without asking.
pub(crate) fn unrestricted(modes: &[Choice], name: Option<&str>) -> bool {
  name.and_then(|name| named(modes, name)).is_some_and(|at| modes[at].unrestricted)
}

/// The mode a new conversation starts in: plan mode when asked for and offered, else the chosen one.
pub(crate) fn default_mode(assistant: &Assistant, preferences: &AgentPreferences) -> Option<usize> {
  preferences.plan.then(|| named(&assistant.modes, "Plan")).flatten().or_else(|| named(&assistant.modes, &preferences.mode))
}

/// A word the shell reads back exactly as given.
pub(crate) fn quoted(text: &str) -> String {
  format!("'{}'", text.replace('\'', "'\\''"))
}

/// The line typed into a shell: the worktree's setup first when there is one, then the assistant with the chosen options and the
/// first message.
pub(crate) fn command_line(assistant: &Assistant, options: &[&Choice], message: &str, setup: &str) -> String {
  let mut line = assistant.program.clone();
  for word in options.iter().flat_map(|choice| &choice.args) {
    line.push(' ');
    // A word the shell would read as something else, such as brackets, is quoted.
    let plain = word.chars().all(|one| one.is_ascii_alphanumeric() || "._:/=-".contains(one));
    match plain {
      true => line.push_str(word),
      false => line.push_str(&quoted(word)),
    }
  }
  if !message.trim().is_empty() {
    if let Some(flag) = &assistant.prompt_flag {
      line.push(' ');
      line.push_str(flag);
    }
    line.push(' ');
    line.push_str(&quoted(message.trim()));
  }
  match setup.trim() {
    "" => line,
    setup => format!("{setup} && {line}"),
  }
}
