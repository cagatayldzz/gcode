//! Validates extension manifests, declared files, activity buttons, and version comparisons.

use crate::{index::is_plain_id, ExtensionError};

/// The longest a manifest is read as; the answer of the registry is already limited, this guards the files on disk.
const MAX_FIELD: usize = 400;

/// The most files, permissions and buttons a manifest may list.
const MAX_LISTED: usize = 32;

/// A file of a package, with the SHA-256 it must have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageFile {
  /// A plain relative path inside the extension's folder.
  pub path: String,
  pub sha256: String,
}

/// A button the extension adds to the activity bar. Its view fills the sidebar and its page the main area; both are drawn by the app
/// from what the extension's script returns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityButton {
  /// Unique within the extension.
  pub id: String,
  pub title: String,
  /// An icon the app has (`icons/…`).
  pub icon: String,
}

/// What a package says it is and contributes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
  pub id: String,
  pub name: String,
  pub version: String,
  pub description: String,
  pub publisher: String,
  /// The agents the extension switches on, by id (`codex`, `claude`). Which command each one runs is decided by the app, never by
  /// the manifest: a package published online must not choose what the shell runs.
  pub agents: Vec<String>,
  /// The script that holds the extension's own code (one of `files`); `None` for an extension that only switches on a feature of the app.
  pub main: Option<String>,
  /// Every file of the package besides the manifest, with its checksum.
  pub files: Vec<PackageFile>,
  /// What the script may use (`repository`: the open project's repository and the requests to it). Nothing else is available to it.
  pub permissions: Vec<String>,
  /// The buttons it adds to the activity bar.
  pub activity_bar: Vec<ActivityButton>,
}

impl Manifest {
  /// Whether the script may use `permission`.
  pub fn allows(&self, permission: &str) -> bool {
    self.permissions.iter().any(|allowed| allowed == permission)
  }
}

/// A relative path made of plain parts only: no `..`, no absolute path, no odd characters.
pub(crate) fn is_plain_path(path: &str) -> bool {
  !path.is_empty()
    && path.len() <= 128
    && path
      .split('/')
      .all(|part| !part.is_empty() && part != ".." && part != "." && part.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)))
}

/// Reads a manifest: `{"id", "name", "version", "description", "publisher", "main", "files": [{"path", "sha256"}], "permissions": [],
/// "contributes": {"agents": ["codex", "claude"], "activity_bar": [{"id", "title", "icon"}]}}`.
pub fn parse_manifest(json: &str) -> Result<Manifest, ExtensionError> {
  let invalid = || ExtensionError::new("The extension's manifest is not valid.");
  let value: serde_json::Value = serde_json::from_str(json).map_err(|_| invalid())?;
  let field = |source: &serde_json::Value, key: &str| source[key].as_str().unwrap_or_default().trim().chars().take(MAX_FIELD).collect::<String>();
  let text = |key: &str| field(&value, key);
  let id = text("id");
  if !is_plain_id(&id) {
    return Err(invalid());
  }
  let list = |source: &serde_json::Value| source.as_array().cloned().unwrap_or_default().into_iter().take(MAX_LISTED).collect::<Vec<_>>();
  let agents =
    list(&value["contributes"]["agents"]).iter().filter_map(|agent| agent.as_str()).filter(|agent| is_plain_id(agent)).map(str::to_string).collect();
  let files: Vec<PackageFile> =
    list(&value["files"]).iter().map(|file| PackageFile { path: field(file, "path"), sha256: field(file, "sha256").to_ascii_lowercase() }).collect();
  // A path outside the package's folder or a hash that is none makes the whole manifest unusable, not just that file.
  if files.iter().any(|file| !is_plain_path(&file.path) || file.sha256.len() != 64 || !file.sha256.chars().all(|c| c.is_ascii_hexdigit())) {
    return Err(invalid());
  }
  let main = Some(text("main")).filter(|main| !main.is_empty());
  if main.as_ref().is_some_and(|main| !files.iter().any(|file| &file.path == main)) {
    return Err(invalid());
  }
  let permissions =
    list(&value["permissions"]).iter().filter_map(|permission| permission.as_str()).filter(|name| is_plain_id(name)).map(str::to_string).collect();
  let activity_bar = list(&value["contributes"]["activity_bar"])
    .iter()
    .filter_map(|button| {
      let (id, title, icon) = (field(button, "id"), field(button, "title"), field(button, "icon"));
      let icon = if icon.starts_with("icons/") && !icon.contains("..") { icon } else { "icons/package.svg".into() };
      (is_plain_id(&id) && !title.is_empty()).then_some(ActivityButton { id, title, icon })
    })
    .collect();
  Ok(Manifest {
    name: Some(text("name")).filter(|name| !name.is_empty()).unwrap_or_else(|| id.clone()),
    id,
    version: text("version"),
    description: text("description"),
    publisher: text("publisher"),
    agents,
    main,
    files,
    permissions,
    activity_bar,
  })
}

/// Whether `candidate` is a higher semantic version (`major.minor.patch`) than `current`. A version that is not of that form is never
/// newer, so a malformed index cannot offer an "update".
pub fn is_newer(candidate: &str, current: &str) -> bool {
  fn parts(version: &str) -> Option<[u64; 3]> {
    let mut numbers = version.trim().trim_start_matches('v').split('.').map(|part| part.parse::<u64>().ok());
    let found = [numbers.next()??, numbers.next()??, numbers.next()??];
    numbers.next().is_none().then_some(found)
  }
  match (parts(candidate), parts(current)) {
    (Some(candidate), Some(current)) => candidate > current,
    _ => false,
  }
}
