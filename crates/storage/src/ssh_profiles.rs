//! Named SSH connections (`ssh_profiles.json`). A profile holds where to connect, never a secret: authentication is the user's own
//! `ssh` (agent, keys, `~/.ssh/config`) and the host key is checked against their `known_hosts` by that program.

use serde_json::{json, Value};
use std::{
  io,
  path::{Path, PathBuf},
};

/// The default port of SSH.
pub const DEFAULT_PORT: u16 = 22;

/// One saved connection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SshProfile {
  /// What the user calls it; unique within the file.
  pub name: String,
  pub host: String,
  pub user: Option<String>,
  pub port: u16,
  /// A private key file to offer first; the key itself stays where it is.
  pub identity_file: Option<String>,
}

/// The saved connections.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SshProfiles {
  pub profiles: Vec<SshProfile>,
}

// A host or user name: letters, digits and `. - _`, and never starting with "-" (it would be read as an option by `ssh`).
fn plain_name(text: &str, allow_at: bool) -> bool {
  !text.is_empty()
    && !text.starts_with('-')
    && text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':') || (allow_at && c == '@'))
}

impl SshProfile {
  /// Reads `user@host` or `user@host:port` (or just `host`) into a profile named after the host.
  pub fn parse(text: &str) -> Result<Self, String> {
    let text = text.trim();
    let (user, rest) = match text.split_once('@') {
      Some((user, rest)) => (Some(user.to_owned()), rest),
      None => (None, text),
    };
    let (host, port) = match rest.rsplit_once(':') {
      Some((host, port)) if !host.contains(':') => {
        (host, port.parse::<u16>().ok().filter(|port| *port > 0).ok_or("The port must be a number from 1 to 65535.")?)
      }
      _ => (rest, DEFAULT_PORT),
    };
    let profile = Self { name: host.to_owned(), host: host.to_owned(), user, port, identity_file: None };
    profile.check()?;
    Ok(profile)
  }

  /// Refuses what could not be a connection, or would be read by `ssh` as something else.
  pub fn check(&self) -> Result<(), String> {
    if self.name.trim().is_empty() {
      return Err("A connection needs a name.".into());
    }
    if !plain_name(&self.host, false) {
      return Err(format!("\"{}\" is not a host name or address.", self.host));
    }
    if self.user.as_deref().is_some_and(|user| !plain_name(user, false)) {
      return Err("The user name may only have letters, digits and . - _".into());
    }
    if self.identity_file.as_deref().is_some_and(|file| file.starts_with('-') || file.contains('\n')) {
      return Err("The key file is not a path.".into());
    }
    Ok(())
  }

  /// The program and arguments that open this connection. `--` ends the options, so nothing after it can be one.
  pub fn command(&self) -> Result<(String, Vec<String>), String> {
    self.check()?;
    let mut args = Vec::new();
    if self.port != DEFAULT_PORT {
      args.extend(["-p".to_owned(), self.port.to_string()]);
    }
    if let Some(file) = &self.identity_file {
      args.extend(["-i".to_owned(), file.clone()]);
    }
    args.push("--".to_owned());
    args.push(match &self.user {
      Some(user) => format!("{user}@{}", self.host),
      None => self.host.clone(),
    });
    Ok(("ssh".to_owned(), args))
  }
}

impl SshProfiles {
  /// Locate the file shared by every profile of the app.
  pub fn default_path() -> PathBuf {
    crate::data_file(&crate::data_dir(), "ssh_profiles.json")
  }

  /// Reads the connections; a missing or damaged file gives none, and one that does not pass [`SshProfile::check`] is skipped.
  pub fn load(path: &Path) -> Self {
    let Some(root) = crate::read_document(path, &crate::SSH_PROFILES) else { return Self::default() };
    let profiles = root
      .get("profiles")
      .and_then(Value::as_array)
      .into_iter()
      .flatten()
      .filter_map(|item| {
        let profile = SshProfile {
          name: item.get("name")?.as_str()?.to_owned(),
          host: item.get("host")?.as_str()?.to_owned(),
          user: item.get("user").and_then(Value::as_str).map(str::to_owned),
          port: item.get("port").and_then(Value::as_u64).and_then(|port| u16::try_from(port).ok()).filter(|port| *port > 0).unwrap_or(DEFAULT_PORT),
          identity_file: item.get("identity_file").and_then(Value::as_str).map(str::to_owned),
        };
        profile.check().ok().map(|_| profile)
      })
      .collect();
    Self { profiles }
  }

  /// Persist the connections.
  pub fn save(&self, path: &Path) -> io::Result<()> {
    let profiles: Vec<Value> = self
      .profiles
      .iter()
      .map(|profile| json!({ "name": profile.name, "host": profile.host, "user": profile.user, "port": profile.port, "identity_file": profile.identity_file }))
      .collect();
    crate::write_document(path, &crate::SSH_PROFILES, json!({ "profiles": profiles }))
  }

  /// Adds a connection, replacing the one with the same name.
  pub fn upsert(&mut self, profile: SshProfile) {
    self.profiles.retain(|saved| saved.name != profile.name);
    self.profiles.push(profile);
  }

  /// Forgets a connection; returns whether there was one.
  pub fn remove(&mut self, name: &str) -> bool {
    let before = self.profiles.len();
    self.profiles.retain(|profile| profile.name != name);
    self.profiles.len() != before
  }
}
