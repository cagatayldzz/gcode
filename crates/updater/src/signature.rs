//! The publisher's signature over the checksum list. It is what Linux and Windows updates are trusted by, since their archives carry
//! no system code signature.

use crate::UpdateError;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use ring::{
  rand::SystemRandom,
  signature::{Ed25519KeyPair, KeyPair as _, UnparsedPublicKey, ED25519},
};

/// The public half of the release signing key (base64 of the 32 raw bytes), built into release builds from `UPDATE_PUBLIC_KEY`.
/// `None` when the build was given none; such a build does not update itself on Linux and Windows.
pub const RELEASE_KEY: Option<&str> = match option_env!("UPDATE_PUBLIC_KEY") {
  Some(key) if !key.is_empty() => Some(key),
  _ => None,
};

/// Requires `signature` (base64) to be the Ed25519 signature of `message` under `public_key` (base64).
pub fn verify_signature(public_key: &str, message: &[u8], signature: &str) -> Result<(), UpdateError> {
  let refused = || UpdateError::new("The release is not signed with the publisher's key.");
  let key = STANDARD.decode(public_key.trim()).map_err(|_| refused())?;
  let signature = STANDARD.decode(signature.split_whitespace().collect::<String>()).map_err(|_| refused())?;
  UnparsedPublicKey::new(&ED25519, key).verify(message, &signature).map_err(|_| refused())
}

/// A new signing key for releases: the private key (base64 of PKCS#8, kept as a repository secret) and the public key (base64,
/// built into the app).
pub fn generate_key() -> Result<(String, String), UpdateError> {
  let failed = || UpdateError::new("Could not create a signing key.");
  let document = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).map_err(|_| failed())?;
  let pair = Ed25519KeyPair::from_pkcs8(document.as_ref()).map_err(|_| failed())?;
  Ok((STANDARD.encode(document.as_ref()), STANDARD.encode(pair.public_key().as_ref())))
}

/// Signs `message` with the private key of [`generate_key`]; returns the signature and the public key that verifies it, both base64.
pub fn sign(private_key: &str, message: &[u8]) -> Result<(String, String), UpdateError> {
  let refused = || UpdateError::new("The signing key is not valid.");
  let document = STANDARD.decode(private_key.trim()).map_err(|_| refused())?;
  let pair = Ed25519KeyPair::from_pkcs8(&document).map_err(|_| refused())?;
  Ok((STANDARD.encode(pair.sign(message).as_ref()), STANDARD.encode(pair.public_key().as_ref())))
}
