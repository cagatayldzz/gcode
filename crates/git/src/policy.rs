//! How a repository signs commits, and which hooks it runs.

use git2::{Config, Repository};
use std::path::Path;

/// The kind of key Git signs with (`gpg.format`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SigningFormat {
  /// An OpenPGP key, through `gpg`. Git's default.
  #[default]
  Gpg,
  /// An SSH key, through `ssh-keygen`.
  Ssh,
  /// An X.509 certificate, through `gpgsm`.
  X509,
}

// Git's names for the kinds of key.
impl SigningFormat {
  /// The value of `gpg.format`.
  fn name(self) -> &'static str {
    match self {
      Self::Gpg => "openpgp",
      Self::Ssh => "ssh",
      Self::X509 => "x509",
    }
  }
}

/// The signing setup in effect for a repository, from its own configuration and the user's.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Signing {
  /// Whether `git commit` signs without being asked (`commit.gpgsign`).
  pub enabled: bool,
  pub format: SigningFormat,
  /// `user.signingkey`: a key id, or for SSH the path of a public key.
  pub key: Option<String>,
}

/// A hook the repository would run.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Hook {
  /// The event, such as `pre-commit`.
  pub name: String,
  /// Git skips a hook that is not executable, without saying much.
  pub executable: bool,
}

// Git's messages are already sentences.
fn message(error: git2::Error) -> String {
  error.message().to_owned()
}

/// Reads the signing setup.
pub fn signing(path: &Path) -> Result<Signing, String> {
  let config = Repository::discover(path).map_err(message)?.config().map_err(message)?.snapshot().map_err(message)?;
  let format = match config.get_str("gpg.format") {
    Ok("ssh") => SigningFormat::Ssh,
    Ok("x509") => SigningFormat::X509,
    _ => SigningFormat::Gpg,
  };
  let key = config.get_string("user.signingkey").ok().filter(|key| !key.is_empty());
  Ok(Signing { enabled: config.get_bool("commit.gpgsign").unwrap_or(false), format, key })
}

/// Writes the signing setup into the repository's own configuration; the user's global one is not touched. Without a key the
/// repository's key is removed, so the global one applies again.
pub fn set_signing(path: &Path, signing: &Signing) -> Result<(), String> {
  let repository = Repository::discover(path).map_err(message)?;
  let mut config = Config::open(&repository.commondir().join("config")).map_err(message)?;
  config.set_bool("commit.gpgsign", signing.enabled).map_err(message)?;
  config.set_str("gpg.format", signing.format.name()).map_err(message)?;
  match signing.key.as_deref().map(str::trim).filter(|key| !key.is_empty()) {
    Some(key) => config.set_str("user.signingkey", key).map_err(message),
    None => match config.remove("user.signingkey") {
      Err(error) if error.code() != git2::ErrorCode::NotFound => Err(message(error)),
      _ => Ok(()),
    },
  }
}

/// The hooks of the repository, from `core.hooksPath` when it is set. Nothing is run.
pub fn hooks(path: &Path) -> Result<Vec<Hook>, String> {
  let repository = Repository::discover(path).map_err(message)?;
  let configured = repository.config().map_err(message)?.get_path("core.hooksPath").ok();
  let folder = match configured {
    Some(folder) => repository.workdir().unwrap_or_else(|| repository.path()).join(folder),
    None => repository.commondir().join("hooks"),
  };
  let Ok(entries) = std::fs::read_dir(folder) else { return Ok(Vec::new()) };
  let mut found: Vec<Hook> = entries
    .flatten()
    .filter(|entry| entry.path().is_file())
    .filter_map(|entry| {
      let name = entry.file_name().into_string().ok()?;
      // The samples Git writes into every new repository are not hooks.
      (!name.ends_with(".sample") && !name.starts_with('.')).then(|| Hook { executable: is_executable(&entry.path()), name })
    })
    .collect();
  found.sort_by(|a, b| a.name.cmp(&b.name));
  Ok(found)
}

// Unix decides by the mode; Windows runs hooks through Git's shell whatever their mode.
fn is_executable(path: &Path) -> bool {
  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::metadata(path).is_ok_and(|metadata| metadata.permissions().mode() & 0o111 != 0)
  }
  #[cfg(not(unix))]
  {
    let _ = path;
    true
  }
}
