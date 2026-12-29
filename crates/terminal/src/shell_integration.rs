//! Command boundaries and exit status from the shell. A small script, loaded into zsh and bash, sends a mark before a command
//! runs and another when it ends, as title sequences that carry a key only that shell was given. Titles with another key stay
//! ordinary titles, so text that a program or a file prints cannot add commands to the history.

use std::{
  collections::{HashMap, VecDeque},
  hash::{BuildHasher as _, Hasher as _},
  io,
  path::{Path, PathBuf},
  time::{Duration, Instant},
};

/// The most commands a session remembers.
pub const MAX_COMMANDS: usize = 500;

/// The most characters of one command that are kept.
const MAX_COMMAND_CHARS: usize = 4_000;

/// What the scripts send instead of `;`, which would end the sequence early.
const SEMICOLON: char = '\u{f03b}';

/// One command the shell ran.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandRecord {
  /// Counts up through the session, so that a list can name its rows.
  pub number: u64,
  pub command: String,
  /// The exit status; `None` while it runs.
  pub status: Option<i32>,
  pub duration: Option<Duration>,
}

/// The commands of one session and the key its marks have to carry.
#[derive(Debug, Default)]
pub(crate) struct CommandLog {
  nonce: String,
  records: VecDeque<CommandRecord>,
  started: Option<Instant>,
  next: u64,
}

impl CommandLog {
  /// A log that accepts marks with this key.
  pub(crate) fn new(nonce: String) -> Self {
    Self { nonce, ..Self::default() }
  }

  /// Takes a title if it is a mark of this session. `false` leaves it to be shown as a title.
  pub(crate) fn observe(&mut self, title: &str) -> bool {
    let Some(mark) = title.strip_prefix("si:").and_then(|rest| rest.strip_prefix(self.nonce.as_str())).and_then(|rest| rest.strip_prefix(':')) else {
      return false;
    };
    if self.nonce.is_empty() {
      return false;
    }
    match mark.split_once(':') {
      Some(("C", command)) => {
        let command: String =
          command.chars().take(MAX_COMMAND_CHARS).map(|c| if c == SEMICOLON { ';' } else { c }).filter(|c| !c.is_control()).collect();
        if self.records.len() == MAX_COMMANDS {
          self.records.pop_front();
        }
        self.next += 1;
        self.records.push_back(CommandRecord { number: self.next, command, status: None, duration: None });
        self.started = Some(Instant::now());
      }
      Some(("D", status)) => {
        if let (Some(record), Some(started), Ok(status)) = (self.records.back_mut(), self.started.take(), status.trim().parse()) {
          record.status = Some(status);
          record.duration = Some(started.elapsed());
        }
      }
      _ => {}
    }
    true
  }

  /// The key the marks of this session carry; empty without shell integration.
  pub(crate) fn nonce(&self) -> &str {
    &self.nonce
  }

  /// The exit status of the command with this number, `None` inside while it runs; `None` for a command that is not kept. The
  /// numbers only rise, so it is found without copying or walking the log.
  pub(crate) fn status_of(&self, number: u64) -> Option<Option<i32>> {
    let index = self.records.binary_search_by_key(&number, |record| record.number).ok()?;
    Some(self.records[index].status)
  }

  /// The commands, oldest first.
  pub(crate) fn records(&self) -> Vec<CommandRecord> {
    self.records.iter().cloned().collect()
  }
}

/// Writes the integration scripts into `folder`, leaving files that already hold them alone.
pub fn install_shell_integration(folder: &Path) -> io::Result<()> {
  let files = [("zsh/.zshenv", include_str!("../shell/zsh/.zshenv")), ("integration.bash", include_str!("../shell/integration.bash"))];
  std::fs::create_dir_all(folder.join("zsh"))?;
  for (name, text) in files {
    let file = folder.join(name);
    if std::fs::read_to_string(&file).ok().as_deref() != Some(text) {
      std::fs::write(file, text)?;
    }
  }
  Ok(())
}

/// A key that printed output cannot guess.
pub(crate) fn nonce() -> String {
  // Each `RandomState` is seeded from the system's randomness.
  let part = || std::collections::hash_map::RandomState::new().build_hasher().finish();
  format!("{:016x}{:016x}", part(), part())
}

/// The variables that make the shell named `shell` load the integration in `folder`; none for other shells.
pub(crate) fn integration_environment(shell: &str, folder: &Path, nonce: &str, environment: &HashMap<String, String>) -> Vec<(String, String)> {
  let inherited = |name: &str| environment.get(name).cloned().or_else(|| std::env::var(name).ok());
  let text = |path: PathBuf| path.to_string_lossy().into_owned();
  let name = Path::new(shell).file_name().and_then(|name| name.to_str()).unwrap_or_default();
  let mut variables = vec![("SHELL_INTEGRATION_NONCE".to_owned(), nonce.to_owned())];
  match name {
    "zsh" => {
      variables.push(("SHELL_INTEGRATION_ZDOTDIR".to_owned(), inherited("ZDOTDIR").unwrap_or_default()));
      variables.push(("ZDOTDIR".to_owned(), text(folder.join("zsh"))));
    }
    "bash" => {
      variables.push(("SHELL_INTEGRATION_SCRIPT".to_owned(), text(folder.join("integration.bash"))));
      let own = inherited("PROMPT_COMMAND").map(|own| format!(";{own}")).unwrap_or_default();
      variables.push(("PROMPT_COMMAND".to_owned(), format!(". \"$SHELL_INTEGRATION_SCRIPT\"{own}")));
    }
    _ => return Vec::new(),
  }
  variables
}
