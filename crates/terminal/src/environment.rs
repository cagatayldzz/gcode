//! Which inherited variables hold credentials, and how to start a program without them. A program started on the user's behalf
//! (an agent session) must not receive the cloud tokens and keys that happen to be in the app's own environment; the user can let
//! chosen variables through by name.

use std::collections::HashSet;

/// Parts of a variable name that mark a credential, compared in upper case.
const CREDENTIAL_PARTS: [&str; 9] = ["TOKEN", "SECRET", "PASSWORD", "PASSWD", "CREDENTIAL", "API_KEY", "APIKEY", "PRIVATE_KEY", "ACCESS_KEY"];

/// Variables that give access to credentials without carrying one themselves: sockets of agents that hold keys, and cluster configuration.
const CREDENTIAL_NAMES: [&str; 5] = ["SSH_AUTH_SOCK", "SSH_AGENT_PID", "GPG_AGENT_INFO", "KUBECONFIG", "DOCKER_AUTH_CONFIG"];

/// Prefixes of the variables of cloud providers, which are credentials or choose which ones are used.
const CREDENTIAL_PREFIXES: [&str; 3] = ["AWS_", "AZURE_", "GCP_"];

/// Cloud variables that only name a region and give no access.
const HARMLESS: [&str; 3] = ["AWS_REGION", "AWS_DEFAULT_REGION", "AWS_PAGER"];

/// Whether the variable `name` holds, or gives access to, a credential.
pub fn is_credential_name(name: &str) -> bool {
  let upper = name.to_ascii_uppercase();
  if HARMLESS.contains(&upper.as_str()) {
    return false;
  }
  CREDENTIAL_NAMES.contains(&upper.as_str())
    || CREDENTIAL_PREFIXES.iter().any(|prefix| upper.starts_with(prefix))
    || CREDENTIAL_PARTS.iter().any(|part| upper.contains(part))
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
  let keep: HashSet<String> = allowed.iter().chain(granted).map(|name| name.to_ascii_uppercase()).collect();
  let mut removed: Vec<String> =
    inherited.into_iter().filter(|name| is_credential_name(name) && !keep.contains(&name.to_ascii_uppercase())).collect();
  removed.sort();
  removed.dedup();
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
