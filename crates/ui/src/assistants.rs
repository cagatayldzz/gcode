//! The command line assistants a conversation can be started with, and the shell line that starts one. The list is data
//! (`assets/assistants.json`), so it changes without code.

use serde::Deserialize;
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
  /// The models that can be asked for; without a choice the assistant uses its own default.
  #[serde(default)]
  pub models: Vec<Choice>,
  /// How much it may do without asking; without a choice it behaves as the user set it up.
  #[serde(default)]
  pub modes: Vec<Choice>,
  /// How hard the model may think; without a choice it uses its own default.
  #[serde(default)]
  pub efforts: Vec<Choice>,
  /// How a second sign-in is made; without it the assistant has only its own.
  #[serde(default)]
  pub account: Option<AccountCommands>,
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
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Choice {
  pub name: String,
  pub args: Vec<String>,
}

/// Every known assistant.
pub(crate) fn assistants() -> Vec<Assistant> {
  serde_json::from_str(include_str!("../assets/assistants.json")).unwrap_or_default()
}

/// Every known assistant with what the user changed on it applied.
pub(crate) fn configured(preferences: &AgentPreferences) -> Vec<Assistant> {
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
      assistant
    })
    .collect()
}

/// The configured assistants the user has not switched off.
pub(crate) fn enabled(preferences: &AgentPreferences) -> Vec<Assistant> {
  configured(preferences).into_iter().filter(|assistant| !preferences.provider(&assistant.id).disabled).collect()
}

/// The choice with this name.
pub(crate) fn named(choices: &[Choice], name: &str) -> Option<usize> {
  choices.iter().position(|choice| choice.name == name)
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
    line.push_str(word);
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
