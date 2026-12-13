//! Checks which inherited variables count as credentials and how an agent program is started without them.

use ws_terminal::{is_credential_name, without_credentials};

/// A program with arguments, as the app starts an agent.
fn agent() -> (String, Vec<String>) {
  ("/usr/local/bin/agent".into(), vec!["--flag".into(), "value".into()])
}

/// The names of an environment, as the process inherits them.
fn names(list: &[&str]) -> Vec<String> {
  list.iter().map(|name| name.to_string()).collect()
}

/// Tokens, keys, cloud variables and the SSH agent are credentials; ordinary variables and region names are not.
#[test]
fn credentials_are_told_from_ordinary_variables() {
  for name in [
    "GITHUB_TOKEN",
    "npm_config_token",
    "AWS_SECRET_ACCESS_KEY",
    "AWS_PROFILE",
    "SSH_AUTH_SOCK",
    "EXAMPLE_API_KEY",
    "DB_PASSWORD",
    "GOOGLE_APPLICATION_CREDENTIALS",
    "KUBECONFIG",
  ] {
    assert!(is_credential_name(name), "{name} should be a credential");
  }
  for name in ["PATH", "HOME", "SHELL", "LANG", "EDITOR", "AWS_REGION", "AWS_DEFAULT_REGION", "TERM"] {
    assert!(!is_credential_name(name), "{name} should not be a credential");
  }
}

/// The credentials of the environment are removed through `env -u`, in a fixed order, and the program follows with its arguments.
#[test]
fn an_agent_starts_without_the_credentials_it_inherits() {
  let (program, arguments) = without_credentials(agent(), names(&["PATH", "GITHUB_TOKEN", "AWS_SECRET_ACCESS_KEY", "GITHUB_TOKEN"]), &[], &[]);
  assert_eq!(program, "/usr/bin/env");
  assert_eq!(arguments, ["-u", "AWS_SECRET_ACCESS_KEY", "-u", "GITHUB_TOKEN", "/usr/local/bin/agent", "--flag", "value"]);
}

/// A name the user listed, and a secret granted to agents, stay.
#[test]
fn listed_and_granted_variables_stay() {
  let inherited = names(&["EXAMPLE_API_KEY", "GITHUB_TOKEN", "DEPLOY_TOKEN"]);
  let (_, arguments) = without_credentials(agent(), inherited, &names(&["example_api_key"]), &names(&["DEPLOY_TOKEN"]));
  assert_eq!(arguments, ["-u", "GITHUB_TOKEN", "/usr/local/bin/agent", "--flag", "value"]);
}

/// With nothing to remove, or a program name `env` would misread, the program starts unchanged.
#[test]
fn nothing_changes_without_credentials_or_with_an_ambiguous_program() {
  assert_eq!(without_credentials(agent(), names(&["PATH", "HOME"]), &[], &[]), agent());
  let odd = ("A=b".to_string(), Vec::new());
  assert_eq!(without_credentials(odd.clone(), names(&["GITHUB_TOKEN"]), &[], &[]), odd);
}

/// A real process started through the wrapper no longer sees the credential, and still sees the ordinary variables.
#[cfg(unix)]
#[test]
fn a_real_process_does_not_see_the_removed_credential() {
  let script =
    ("/bin/sh".to_string(), vec!["-c".to_string(), "printf '%s|%s' \"${EXAMPLE_ACCESS_TOKEN-unset}\" \"${EXAMPLE_PLAIN-unset}\"".to_string()]);
  let (program, arguments) = without_credentials(script, names(&["EXAMPLE_ACCESS_TOKEN", "EXAMPLE_PLAIN"]), &[], &[]);
  let output =
    std::process::Command::new(program).args(arguments).env("EXAMPLE_ACCESS_TOKEN", "secret").env("EXAMPLE_PLAIN", "visible").output().unwrap();
  assert_eq!(String::from_utf8_lossy(&output.stdout), "unset|visible");
}
