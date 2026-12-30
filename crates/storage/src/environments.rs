//! Named sets of plain environment variables per project (`environments.json`): `development`, `staging`… One set is active, and
//! its variables are added to the processes started in the project. They are not secrets: a secret belongs in the Keychain and is
//! granted to a project and a kind of process, which is the only way a credential reaches a program.

use serde_json::{json, Map, Value};
use std::{
  collections::BTreeMap,
  io,
  path::{Path, PathBuf},
};

/// The most variables one profile holds, so a damaged or hostile file cannot grow the environment of every process.
pub const MAX_VARIABLES: usize = 100;

/// The longest value kept, in bytes.
pub const MAX_VALUE: usize = 4096;

/// The name of the profile a project starts with.
pub const DEFAULT_ENVIRONMENT: &str = "default";

/// The profiles of one project.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectEnvironments {
  /// The profile whose variables processes receive.
  pub active: String,
  pub profiles: BTreeMap<String, BTreeMap<String, String>>,
}

impl Default for ProjectEnvironments {
  fn default() -> Self {
    Self { active: DEFAULT_ENVIRONMENT.to_owned(), profiles: BTreeMap::new() }
  }
}

/// The environments of every project.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Environments {
  pub projects: BTreeMap<PathBuf, ProjectEnvironments>,
}

/// Whether `name` can name a variable: letters, digits and `_`, not starting with a digit.
fn valid_name(name: &str) -> bool {
  let mut chars = name.chars();
  chars.next().is_some_and(|first| first.is_ascii_alphabetic() || first == '_') && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Whether `name` can name a profile: short, printable, without path characters.
fn valid_profile(name: &str) -> bool {
  !name.is_empty() && name.len() <= 40 && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

impl Environments {
  /// Locate the file shared by every profile of the app.
  pub fn default_path() -> PathBuf {
    crate::data_file(&crate::data_dir(), "environments.json")
  }

  /// Reads the environments; a missing or damaged file gives none, and a variable or profile that is not valid is skipped.
  pub fn load(path: &Path) -> Self {
    let Some(root) = crate::read_document(path, &crate::ENVIRONMENTS) else { return Self::default() };
    let mut projects = BTreeMap::new();
    for (project, item) in root.get("projects").and_then(Value::as_object).into_iter().flatten() {
      let mut environments = ProjectEnvironments::default();
      for (profile, variables) in item.get("profiles").and_then(Value::as_object).into_iter().flatten() {
        if !valid_profile(profile) {
          continue;
        }
        let variables: BTreeMap<String, String> = variables
          .as_object()
          .into_iter()
          .flatten()
          .filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_owned())))
          .filter(|(name, value)| valid_name(name) && value.len() <= MAX_VALUE && !value.contains(['\0', '\n']))
          .take(MAX_VARIABLES)
          .collect();
        environments.profiles.insert(profile.clone(), variables);
      }
      if let Some(active) = item.get("active").and_then(Value::as_str).filter(|active| valid_profile(active)) {
        environments.active = active.to_owned();
      }
      projects.insert(PathBuf::from(project), environments);
    }
    Self { projects }
  }

  /// Persist the environments.
  pub fn save(&self, path: &Path) -> io::Result<()> {
    let mut projects = Map::new();
    for (project, environments) in &self.projects {
      projects.insert(project.to_string_lossy().into_owned(), json!({ "active": environments.active, "profiles": environments.profiles }));
    }
    crate::write_document(path, &crate::ENVIRONMENTS, json!({ "projects": projects }))
  }

  /// Sets a variable in a profile of a project, creating the profile. A name or value that could not be passed to a program, or a
  /// profile that is full, is refused with the reason.
  pub fn set(&mut self, project: &Path, profile: &str, name: &str, value: &str) -> Result<(), String> {
    if !valid_profile(profile) {
      return Err("A profile name has letters, digits, - _ and . only (at most 40).".into());
    }
    if !valid_name(name) {
      return Err(format!("\"{name}\" is not a variable name: letters, digits and _, not starting with a digit."));
    }
    if value.len() > MAX_VALUE || value.contains(['\0', '\n']) {
      return Err("The value is too long or has a line break.".into());
    }
    let variables = self.projects.entry(project.to_path_buf()).or_default().profiles.entry(profile.to_owned()).or_default();
    if variables.len() >= MAX_VARIABLES && !variables.contains_key(name) {
      return Err(format!("A profile holds at most {MAX_VARIABLES} variables."));
    }
    variables.insert(name.to_owned(), value.to_owned());
    Ok(())
  }

  /// Removes a variable; returns whether it was there.
  pub fn remove(&mut self, project: &Path, profile: &str, name: &str) -> bool {
    self
      .projects
      .get_mut(project)
      .and_then(|environments| environments.profiles.get_mut(profile))
      .is_some_and(|variables| variables.remove(name).is_some())
  }

  /// Makes a profile the active one of a project, creating it empty if it is new.
  pub fn activate(&mut self, project: &Path, profile: &str) -> Result<(), String> {
    if !valid_profile(profile) {
      return Err("A profile name has letters, digits, - _ and . only (at most 40).".into());
    }
    let environments = self.projects.entry(project.to_path_buf()).or_default();
    environments.profiles.entry(profile.to_owned()).or_default();
    environments.active = profile.to_owned();
    Ok(())
  }

  /// The variables a process started in the project receives: those of its active profile.
  pub fn active_variables(&self, project: &Path) -> Vec<(String, String)> {
    self
      .projects
      .get(project)
      .and_then(|environments| environments.profiles.get(&environments.active))
      .map(|variables| variables.iter().map(|(name, value)| (name.clone(), value.clone())).collect())
      .unwrap_or_default()
  }

  /// The profiles of a project and which is active.
  pub fn profile_names(&self, project: &Path) -> (Vec<String>, String) {
    match self.projects.get(project) {
      Some(environments) => (environments.profiles.keys().cloned().collect(), environments.active.clone()),
      None => (Vec::new(), DEFAULT_ENVIRONMENT.to_owned()),
    }
  }

  /// Forgets a project's environments, as when it is removed from the list.
  pub fn forget(&mut self, project: &Path) {
    self.projects.remove(project);
  }
}
