//! Which inherited variables hold credentials, and how to start a program without them. A program started on the user's behalf
//! (an agent session) must not receive the cloud tokens and keys that happen to be in the app's own environment; the user can let
//! chosen variables through by name.

use std::collections::HashSet;

// The rule lives in the activity crate so the backup code shares it without depending on the terminal.
pub use ws_activity::is_credential_name;

/// The names among `inherited` that an agent must not get: those of credentials that are neither `allowed` nor `granted`.
pub fn withheld_variables(inherited: impl IntoIterator<Item = String>, allowed: &[String], granted: &[String]) -> Vec<String> {
  let keep: HashSet<String> = allowed.iter().chain(granted).map(|name| name.to_ascii_uppercase()).collect();
  let mut withheld: Vec<String> =
    inherited.into_iter().filter(|name| is_credential_name(name) && !keep.contains(&name.to_ascii_uppercase())).collect();
  withheld.sort();
  withheld.dedup();
  withheld
}

/// The program and arguments that start `program` without the credential variables of `inherited` (the names of the environment the
/// program would inherit). Names in `allowed` (the user's opt-in) and in `granted` (secrets the user gave this kind of process) stay.
/// `env -u` removes the variables after the process was set up, so nothing in the app's own environment changes. Returns the program
/// unchanged when there is nothing to remove, or when the name of the program cannot be told apart from an `env` assignment.
pub fn without_credentials(
  program: (String, Vec<String>),
  inherited: impl IntoIterator<Item = String>,
  allowed: &[String],
  granted: &[String],
) -> (String, Vec<String>) {
  let removed = withheld_variables(inherited, allowed, granted);
  if removed.is_empty() || program.0.contains('=') || program.0.starts_with('-') {
    return program;
  }
  let mut arguments = Vec::with_capacity(removed.len() * 2 + program.1.len() + 1);
  for name in removed {
    arguments.push("-u".to_owned());
    arguments.push(name);
  }
  arguments.push(program.0);
  arguments.extend(program.1);
  ("/usr/bin/env".to_owned(), arguments)
}
