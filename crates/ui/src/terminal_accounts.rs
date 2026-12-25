//! Carries the account marked "In use" into the user's terminals, so that an agent typed by hand signs in as that account. A new
//! shell gets the account's folder in its environment. A shell that is already open reads the choice again before every command,
//! through the shell integration, from a file written here.

use std::{ffi::OsString, io, path::Path};
use ws_storage::AgentPreferences;

/// The variable that tells the shell integration where the file with the choice is.
const FILE_VARIABLE: &str = "SHELL_INTEGRATION_ACCOUNTS";

/// The variable that tells the shell integration which folders are the app's, the only values it may take away again.
const ROOT_VARIABLE: &str = "SHELL_INTEGRATION_ACCOUNT_ROOT";

/// The inherited variables that point at an added account's folder. An app started from one of the app's own terminals or agents
/// gets them, and would then take that account for the agent's own sign-in. A folder the user chose elsewhere is not listed.
pub fn inherited(variables: impl IntoIterator<Item = (OsString, OsString)>) -> Vec<OsString> {
  // Told by the folder's place, not by this run's data directory: the app that set it may have used another one.
  let added = |value: &OsString| Path::new(value).parent().and_then(Path::file_name).is_some_and(|parent| parent == "agent-accounts");
  variables.into_iter().filter(|(_, value)| added(value)).map(|(name, _)| name).collect()
}

/// For each agent that can move its sign-in, given as its id and variable: the variable and the folder of the chosen account.
/// No folder stands for the agent's own sign-in.
pub fn chosen<'a>(agents: &AgentPreferences, variables: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<(String, Option<String>)> {
  variables
    .into_iter()
    .map(|(agent, variable)| (variable.to_owned(), agents.selected_account(agent).map(|account| account.folder().to_string_lossy().into_owned())))
    .collect()
}

/// Writes the choice as one `VARIABLE=folder` line per agent, only when it differs from what the file holds.
pub fn write(file: &Path, chosen: &[(String, Option<String>)]) -> io::Result<()> {
  let text: String = chosen.iter().map(|(variable, folder)| format!("{variable}={}\n", folder.as_deref().unwrap_or_default())).collect();
  if std::fs::read_to_string(file).ok().as_deref() == Some(text.as_str()) {
    return Ok(());
  }
  if let Some(folder) = file.parent() {
    std::fs::create_dir_all(folder)?;
  }
  // Renamed into place, so that a shell reading at the same moment never sees half a file.
  let partial = file.with_extension("partial");
  std::fs::write(&partial, text)?;
  std::fs::rename(partial, file)
}

/// The variables a new shell starts with: the chosen folders, and where to read later choices. A variable in `taken`, such as one
/// the project's environment profile sets, is left to its owner.
pub fn environment(file: &Path, root: &Path, chosen: &[(String, Option<String>)], taken: &[String]) -> Vec<(String, String)> {
  let folders =
    chosen.iter().filter(|(variable, _)| !taken.contains(variable)).filter_map(|(variable, folder)| Some((variable.clone(), folder.clone()?)));
  let place = |name: &str, path: &Path| (name.to_owned(), path.to_string_lossy().into_owned());
  folders.chain([place(FILE_VARIABLE, file), place(ROOT_VARIABLE, root)]).collect()
}
