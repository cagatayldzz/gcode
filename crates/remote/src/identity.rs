//! What this computer is to the paired phones: its certificate, the pairing secret and the port, kept in one private file.

use ring::{
  digest,
  rand::{SecureRandom as _, SystemRandom},
};
use serde::{Deserialize, Serialize};
use std::{io, path::Path};

/// The port listened on unless the file names another.
pub const DEFAULT_PORT: u16 = 47821;

/// The bytes of the pairing secret.
const TOKEN_LENGTH: usize = 32;

/// The saved identity. The certificate and key are DER, written as hex.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Identity {
  /// Whether the user switched mobile access on.
  pub enabled: bool,
  /// Whether paired phones may type into terminals and open them. Off until the user says so.
  #[serde(default)]
  pub terminals: bool,
  /// Whether paired phones may have reviewed work merged. Off until the user says so.
  #[serde(default)]
  pub merge: bool,
  /// Whether paired phones may add, change and switch on tool servers. Off until the user says so.
  #[serde(default)]
  pub tool_servers: bool,
  /// Whether paired phones may change the computer's settings. Off until the user says so.
  #[serde(default)]
  pub settings: bool,
  /// Whether paired phones are trusted with everything: it stands for every switch above and also lets them trust projects,
  /// allow full access and reset a branch. Off until the user says so.
  #[serde(default)]
  pub trusted: bool,
  pub port: u16,
  /// The pairing secret, as hex.
  pub token: String,
  certificate: String,
  key: String,
}

// Making, keeping and reading the identity.
impl Identity {
  /// A new identity, switched off.
  pub fn generate(port: u16) -> io::Result<Self> {
    let made = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).map_err(io::Error::other)?;
    Ok(Self {
      enabled: false,
      terminals: false,
      merge: false,
      tool_servers: false,
      settings: false,
      trusted: false,
      port,
      token: new_token()?,
      certificate: hex(made.cert.der()),
      key: hex(&made.signing_key.serialize_der()),
    })
  }

  /// Reads the identity, making and saving one when there is none. A damaged file is replaced, which only means pairing again.
  pub fn load_or_create(path: &Path, port: u16) -> io::Result<Self> {
    let saved = std::fs::read(path).ok().and_then(|bytes| serde_json::from_slice::<Self>(&bytes).ok());
    if let Some(identity) = saved.filter(|identity| unhex(&identity.certificate).is_some() && unhex(&identity.key).is_some()) {
      return Ok(identity);
    }
    let identity = Self::generate(port)?;
    identity.save(path)?;
    Ok(identity)
  }

  /// Writes the file, readable by the user alone since it holds the secret and the key.
  pub fn save(&self, path: &Path) -> io::Result<()> {
    let value = serde_json::to_value(self).map_err(io::Error::other)?;
    ws_storage::write_json(path, &value)?;
    #[cfg(unix)]
    {
      use std::os::unix::fs::PermissionsExt as _;
      std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
  }

  /// Replaces the secret, so that every paired phone has to pair again.
  pub fn renew_token(&mut self) -> io::Result<()> {
    self.token = new_token()?;
    Ok(())
  }

  /// The SHA-256 of the certificate as hex, which the phone pins.
  pub fn fingerprint(&self) -> String {
    hex(digest::digest(&digest::SHA256, &self.certificate_der()).as_ref())
  }

  /// The certificate in DER.
  pub(crate) fn certificate_der(&self) -> Vec<u8> {
    unhex(&self.certificate).unwrap_or_default()
  }

  /// The private key in DER (PKCS#8).
  pub(crate) fn key_der(&self) -> Vec<u8> {
    unhex(&self.key).unwrap_or_default()
  }
}

/// A fresh random secret.
fn new_token() -> io::Result<String> {
  let mut bytes = [0; TOKEN_LENGTH];
  SystemRandom::new().fill(&mut bytes).map_err(|_| io::Error::other("no random numbers"))?;
  Ok(hex(&bytes))
}

/// The bytes as lower-case hex.
pub(crate) fn hex(bytes: &[u8]) -> String {
  bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The bytes of a hex text; `None` when it is not one.
fn unhex(text: &str) -> Option<Vec<u8>> {
  if !text.len().is_multiple_of(2) || !text.is_ascii() {
    return None;
  }
  (0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).ok()).collect()
}
