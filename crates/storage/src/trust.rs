//! Workspace trust and credential grants of a profile (`trust.json`).
//!
//! Everything is denied until the user says otherwise. A project must be **trusted** before it may run its own executable features
//! (project tasks, manifest scripts, instructions handed to agents), and a stored secret reaches a process only through a **grant**:
//! a secret, the project it may go to (`None`: every trusted project of the profile) and the kind of process it may go to (`None`:
//! every kind). A grant never reaches a project that is not trusted, so taking trust back also takes every credential back.

use crate::Preferences;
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
  /// Canonical folders of the projects in which the user confirmed that agents may act without asking.
  pub full_access: Vec<PathBuf>,
  /// The tool servers the user allowed, each as project folder, server name and exact definition.
  pub tools: Vec<(PathBuf, String, String)>,
}

/// One secret a trusted project may receive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Access {
  pub secret: String,
  /// The kinds of process that get it, in the order of [`ProcessKind::ALL`].
  pub kinds: Vec<ProcessKind>,
  /// Whether a grant that names this project is among the reasons.
  pub project_grant: bool,
}

impl Trust {
  /// Reads `trust.json`; a missing or damaged file trusts nothing and grants nothing, which is the safe reading.
  pub fn load(path: &Path) -> Self {
    let Some(root) = crate::read_document(path, &crate::TRUST) else { return Self::default() };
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
    let full_access = root.get("full_access").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(PathBuf::from).collect();
    let tools = root
      .get("tools")
      .and_then(Value::as_array)
      .into_iter()
      .flatten()
      .filter_map(|item| {
        let text = |key: &str| item.get(key).and_then(Value::as_str);
        Some((PathBuf::from(text("project")?), text("name")?.to_owned(), text("definition")?.to_owned()))
      })
      .collect();
    Self { projects, grants, full_access, tools }
  }

  /// Writes `trust.json`, private to the user.
  pub fn save(&self, path: &Path) -> io::Result<()> {
    let value = json!({
      "projects": self.projects.iter().map(|project| project.to_string_lossy()).collect::<Vec<_>>(),
      "full_access": self.full_access.iter().map(|project| project.to_string_lossy()).collect::<Vec<_>>(),
      "tools": self.tools.iter().map(|(project, name, definition)| json!({
        "project": project.to_string_lossy(),
        "name": name,
        "definition": definition,
      })).collect::<Vec<_>>(),
      "grants": self.grants.iter().map(|grant| json!({
        "secret": grant.secret,
        "project": grant.project.as_ref().map(|project| project.to_string_lossy()),
        "process": grant.process.map(ProcessKind::id),
      })).collect::<Vec<_>>(),
    });
    let value = crate::stamped(path, &crate::TRUST, value);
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

  /// Whether the user confirmed full access for the project at `root`.
  pub fn full_access_confirmed(&self, root: &Path) -> bool {
    self.full_access.iter().any(|project| project == root)
  }

  /// Remembers that the user confirmed full access for the project at `root`.
  pub fn confirm_full_access(&mut self, root: &Path) {
    if !self.full_access_confirmed(root) {
      self.full_access.push(root.to_owned());
    }
  }

  /// Takes trust back from the project at `root` together with every credential granted to it alone.
  pub fn distrust(&mut self, root: &Path) {
    self.projects.retain(|project| project != root);
    self.grants.retain(|grant| grant.project.as_deref() != Some(root));
    self.full_access.retain(|project| project != root);
    self.tools.retain(|(project, ..)| project != root);
  }

  /// Whether the user allowed this exact definition of the server `name` in the project at `root`.
  pub fn tool_approved(&self, root: &Path, name: &str, definition: &str) -> bool {
    self.tools.iter().any(|(project, known, allowed)| project == root && known == name && allowed == definition)
  }

  /// Allows one definition of a server in a project, or takes that back.
  pub fn set_tool_approved(&mut self, root: &Path, name: &str, definition: &str, approved: bool) {
    self.tools.retain(|(project, known, allowed)| !(project == root && known == name && allowed == definition));
    if approved {
      self.tools.push((root.to_owned(), name.to_owned(), definition.to_owned()));
    }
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

  /// The secrets the project at `root` may receive and which kinds of process get them, for a list that lets the user review access.
  /// Only a trusted project receives anything; for an untrusted one the list is empty. Sorted by the name of the secret.
  pub fn access_for(&self, root: &Path) -> Vec<Access> {
    if !self.is_trusted(root) {
      return Vec::new();
    }
    let mut names: Vec<&str> = self.grants.iter().map(|grant| grant.secret.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    names
      .into_iter()
      .filter_map(|secret| {
        let kinds: Vec<ProcessKind> =
          ProcessKind::ALL.into_iter().filter(|kind| self.grants.iter().any(|grant| grant.covers(secret, root, *kind))).collect();
        (!kinds.is_empty()).then(|| Access {
          secret: secret.to_owned(),
          kinds,
          // A grant made for this project alone can be taken back from the project's own row; the others belong to the secret.
          project_grant: self.grants.iter().any(|grant| grant.secret == secret && grant.project.as_deref() == Some(root)),
        })
      })
      .collect()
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

/// Moves the projects whose language servers were approved before workspace trust existed (`language_projects` of the preferences)
/// into the trusted projects, so that nobody is asked again. A language server runs code from the project, which is what trust
/// means. The trust file is written first: when that fails nothing is removed from the preferences, and the next start tries again.
/// Returns how many approvals were moved.
pub fn migrate_language_approvals(preferences_path: &Path, trust_path: &Path) -> io::Result<usize> {
  let mut preferences = Preferences::load(preferences_path);
  if preferences.language_projects.is_empty() {
    return Ok(0);
  }
  let mut trust = Trust::load(trust_path);
  let moved = preferences.language_projects.len();
  for root in std::mem::take(&mut preferences.language_projects) {
    // Approvals were recorded under canonical roots; a folder that is gone is not trusted by a stale entry.
    if root.exists() {
      trust.trust(&root);
    }
  }
  trust.save(trust_path)?;
  preferences.save(preferences_path)?;
  Ok(moved)
}
