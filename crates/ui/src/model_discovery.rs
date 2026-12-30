//! Asks the installed assistants for their models, off the interface thread, and keeps the answer in the data directory so that the
//! next start shows it at once.

use crate::{
  assistants::{configured, Assistant},
  model_catalog::{self, Catalog},
};
use gpui_kit::{App, Global, Task};
use std::{process::Command, time::Duration};
use ws_conversation::Start;
use ws_process::{run, Invocation};
use ws_storage::AgentPreferences;

/// Prints which of the programs given to it are on the PATH.
const INSTALLED: &str = include_str!("../scripts/installed.sh");

/// The longest a program may take to list its models.
const TIMEOUT: Duration = Duration::from_secs(30);

/// Present when the app asked for discovery. Tests do not, so they never start the programs of whoever runs them.
#[derive(Default)]
struct Discovery {
  /// The reading of this run of the app, started once.
  task: Option<Task<()>>,
}

impl Global for Discovery {}

/// The file the last answer is kept in.
fn cache() -> std::path::PathBuf {
  ws_storage::data_file(&ws_storage::data_dir(), "models.json")
}

/// Turns discovery on and shows what was read the last time.
pub fn enable_model_discovery(cx: &mut App) {
  if let Some(catalog) = std::fs::read_to_string(cache()).ok().and_then(|text| serde_json::from_str::<Catalog>(&text).ok()) {
    model_catalog::publish(catalog);
  }
  cx.set_global(Discovery::default());
}

/// Reads the models again, once in a run of the app, and redraws the windows when they are there.
pub(crate) fn refresh(agents: &AgentPreferences, cx: &mut App) {
  if !cx.has_global::<Discovery>() || cx.global::<Discovery>().task.is_some() {
    return;
  }
  // Each program is asked with the account new conversations use, since the models depend on it.
  let asked: Vec<(Assistant, Vec<(String, String)>)> = configured(agents)
    .into_iter()
    .map(|assistant| {
      let environment = agents
        .selected_account(&assistant.id)
        .zip(assistant.account.as_ref())
        .map(|(account, commands)| (commands.variable.clone(), account.folder().to_string_lossy().into_owned()));
      (assistant, environment.into_iter().collect())
    })
    .collect();
  let work = cx.background_executor().spawn(async move { read(asked) });
  let task = cx.spawn(async move |cx| {
    let catalog = work.await;
    cx.update(|cx| {
      model_catalog::publish(catalog);
      cx.refresh_windows();
    });
  });
  cx.global_mut::<Discovery>().task = Some(task);
}

/// Finds the installed programs and asks each for its models. A program that does not answer keeps what was read before.
fn read(asked: Vec<(Assistant, Vec<(String, String)>)>) -> Catalog {
  let mut catalog = model_catalog::current();
  let mut arguments = vec!["-c".to_string(), INSTALLED.to_string(), "installed".to_string()];
  arguments.extend(asked.iter().map(|(assistant, _)| assistant.program.clone()));
  let (shell, words) = Start::login_shell("sh", &arguments);
  let Ok(output) = Command::new(shell).args(words).output() else { return catalog };
  let found = String::from_utf8_lossy(&output.stdout).into_owned();
  catalog.missing =
    asked.iter().filter(|(assistant, _)| !found.lines().any(|line| line == assistant.program)).map(|(assistant, _)| assistant.id.clone()).collect();
  for (assistant, environment) in asked {
    let Some(source) = assistant.catalog.as_ref().filter(|_| !catalog.missing.contains(&assistant.id)) else { continue };
    let Some(provider) = ws_conversation::provider(&assistant.id) else { continue };
    let (shell, words) = Start::login_shell(&assistant.program, &source.args);
    // Run in the data directory: no project's settings or hooks take part.
    let mut invocation = Invocation::new(shell).args(words).current_dir(ws_storage::data_dir()).timeout(TIMEOUT).label("list models");
    for (name, value) in environment {
      invocation = invocation.env(name, value);
    }
    if let Some(request) = provider.models_request() {
      invocation = invocation.input(request);
    }
    let models = run(&invocation, None).map(|output| provider.models(&output.stdout)).unwrap_or_default();
    if !models.is_empty() {
      catalog.models.insert(assistant.id, models);
    }
  }
  if let Err(error) = serde_json::to_string(&catalog).map_err(std::io::Error::other).and_then(|text| std::fs::write(cache(), text)) {
    ws_activity::record("models", || format!("could not keep the model list: {error}"));
  }
  catalog
}
