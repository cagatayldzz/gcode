//! Workspace trust and credential grants of a profile (`trust.json`).
//!
//! Everything is denied until the user says otherwise. A project must be **trusted** before it may run its own executable features
//! (project tasks, manifest scripts, instructions handed to agents), and a stored secret reaches a process only through a **grant**:
//! a secret, the project it may go to (`None`: every trusted project of the profile) and the kind of process it may go to (`None`:
//! every kind). A grant never reaches a project that is not trusted, so taking trust back also takes every credential back.

use serde_json::{json, Value};
use std::{
  io,
  path::{Path, PathBuf},
};

/// The kind of process a credential may be handed to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessKind {
  /// An interactive shell the user types into.
  Shell,
  /// A project task, a manifest script or a debugger: a command that comes from, or runs, the project's own code.
  Script,
  /// A coding agent session.
  Agent,
}

impl ProcessKind {
  pub const ALL: [ProcessKind; 3] = [ProcessKind::Shell, ProcessKind::Script, ProcessKind::Agent];

  /// The stable identifier written to `trust.json`.
  pub fn id(self) -> &'static str {
    match self {
      Self::Shell => "shell",
      Self::Script => "script",
      Self::Agent => "agent",
    }
  }

  /// Decode an identifier written by [`ProcessKind::id`]; an unknown one is not a kind.
  pub fn from_id(id: &str) -> Option<Self> {
    Self::ALL.into_iter().find(|kind| kind.id() == id)
  }
}

/// Permission for a secret to reach processes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
  /// The secret's name, which is also its environment variable.
  pub secret: String,
  /// The canonical project folder it may go to; `None` for every trusted project of the profile.
  pub project: Option<PathBuf>,
  /// The kind of process it may go to; `None` for every kind.
  pub process: Option<ProcessKind>,
}

impl Grant {
  /// Whether this grant covers a start of `kind` in the project at `root`.
  fn covers(&self, secret: &str, root: &Path, kind: ProcessKind) -> bool {
    self.secret == secret && self.project.as_deref().is_none_or(|project| project == root) && self.process.is_none_or(|process| process == kind)
  }
}

/// The trusted projects and credential grants of one profile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Trust {
  /// Canonical folders of the projects the user trusts.
  pub projects: Vec<PathBuf>,
  pub grants: Vec<Grant>,
}

impl Trust {
  /// Reads `trust.json`; a missing or damaged file trusts nothing and grants nothing, which is the safe reading.
  pub fn load(path: &Path) -> Self {
    let Some(Value::Object(root)) = crate::read_json(path) else { return Self::default() };
    let projects = root.get("projects").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(PathBuf::from).collect();
    let grants = root
      .get("grants")
      .and_then(Value::as_array)
      .into_iter()
      .flatten()
      .filter_map(|item| {
        let secret = item.get("secret").and_then(Value::as_str)?.to_owned();
        let project = item.get("project").and_then(Value::as_str).map(PathBuf::from);
        // A process kind this version does not know is dropped with its grant: guessing "every kind" would widen the access.
        let process = match item.get("process").and_then(Value::as_str) {
          Some(id) => Some(ProcessKind::from_id(id)?),
          None => None,
        };
        Some(Grant { secret, project, process })
      })
      .collect();
    Self { projects, grants }
  }

  /// Writes `trust.json`, private to the user.
  pub fn save(&self, path: &Path) -> io::Result<()> {
    let value = json!({
      "projects": self.projects.iter().map(|project| project.to_string_lossy()).collect::<Vec<_>>(),
      "grants": self.grants.iter().map(|grant| json!({
        "secret": grant.secret,
        "project": grant.project.as_ref().map(|project| project.to_string_lossy()),
        "process": grant.process.map(ProcessKind::id),
      })).collect::<Vec<_>>(),
    });
    let bytes = serde_json::to_string_pretty(&value).map_err(io::Error::other)? + "\n";
    if let Some(parent) = path.parent() {
      std::fs::create_dir_all(parent)?;
    }
    crate::write_private(path, bytes.as_bytes())
  }

  /// Whether the user trusts the project at `root` (a canonical folder).
  pub fn is_trusted(&self, root: &Path) -> bool {
    self.projects.iter().any(|project| project == root)
  }

  /// Trusts the project at `root`.
  pub fn trust(&mut self, root: &Path) {
    if !self.is_trusted(root) {
      self.projects.push(root.to_owned());
    }
  }

  /// Takes trust back from the project at `root` together with every credential granted to it alone.
  pub fn distrust(&mut self, root: &Path) {
    self.projects.retain(|project| project != root);
    self.grants.retain(|grant| grant.project.as_deref() != Some(root));
  }

  /// Whether the secret `secret` may be handed to a process of `kind` started in the project at `root`: the project is trusted
  /// and a grant covers the start.
  pub fn allows(&self, secret: &str, root: &Path, kind: ProcessKind) -> bool {
    self.is_trusted(root) && self.grants.iter().any(|grant| grant.covers(secret, root, kind))
  }

  /// Whether exactly this grant is recorded, for a toggle in a list.
  pub fn has(&self, grant: &Grant) -> bool {
    self.grants.contains(grant)
  }

  /// Records `grant` once.
  pub fn grant(&mut self, grant: Grant) {
    if !self.has(&grant) {
      self.grants.push(grant);
    }
  }

  /// Removes exactly this grant. Other grants that still cover the same start stay, which the list shows as separate toggles.
  pub fn revoke(&mut self, grant: &Grant) {
    self.grants.retain(|existing| existing != grant);
  }

  /// Drops every grant of a secret that no longer exists, so a new secret with the same name starts without access.
  pub fn forget_secret(&mut self, secret: &str) {
    self.grants.retain(|grant| grant.secret != secret);
  }

  /// Moves the grants of a renamed secret to its new name.
  pub fn rename_secret(&mut self, old: &str, new: &str) {
    for grant in self.grants.iter_mut().filter(|grant| grant.secret == old) {
      grant.secret = new.to_owned();
    }
  }
}
