//! Which of the assistants' programs can be started on this computer.

use std::process::Command;
use ws_conversation::Start;

/// The script that asks a shell which programs it finds.
const INSTALLED: &str = include_str!("../scripts/installed.sh");

/// The ones among `programs` that are found, or `None` when they could not be looked up. It may start a shell, so it is not run
/// on the interface thread.
pub(crate) fn installed(programs: &[String]) -> Option<Vec<String>> {
  // Windows has no shell to ask, so the PATH is searched here.
  if cfg!(windows) {
    let path = std::env::var_os("PATH")?;
    return Some(programs.iter().filter(|program| ws_conversation::find_program(program, &path).is_some()).cloned().collect());
  }
  let mut arguments = vec!["-c".to_string(), INSTALLED.to_string(), "installed".to_string()];
  arguments.extend_from_slice(programs);
  let (shell, words) = Start::login_shell("sh", &arguments);
  let output = Command::new(shell).args(words).output().ok()?;
  Some(String::from_utf8_lossy(&output.stdout).lines().map(str::to_owned).collect())
}
