//! The encrypted form of an export: a bundle sealed under a password, with Argon2id to stretch the password and XChaCha20-Poly1305
//! to encrypt and authenticate. A wrong password and a changed file are both refused, and neither can be told from the other.

use argon2::{Algorithm, Argon2, Params, Version};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use chacha20poly1305::{
  aead::{Aead as _, KeyInit as _, Payload},
  XChaCha20Poly1305, XNonce,
};
use serde_json::{json, Value};

/// The shortest password an export accepts.
pub const MIN_PASSWORD_CHARS: usize = 8;

/// The memory the key derivation of a new export takes, in KiB.
const MEMORY_KIB: u32 = 64 * 1024;

/// The passes of the key derivation of a new export.
const PASSES: u32 = 3;

/// The lanes of the key derivation of a new export.
const LANES: u32 = 1;

/// The most memory a file may ask for when it is read, so a crafted file cannot exhaust the machine.
const MAX_MEMORY_KIB: u32 = 256 * 1024;

/// The most passes a file may ask for.
const MAX_PASSES: u32 = 10;

/// The most lanes a file may ask for.
const MAX_LANES: u32 = 4;

/// The one message for a wrong password and a damaged file.
const REFUSED: &str = "The password is wrong, or the file was changed or damaged.";

/// What is authenticated besides the content: the parameters, so that they cannot be edited unnoticed.
fn header(memory: u32, passes: u32, lanes: u32, salt: &str, nonce: &str) -> Vec<u8> {
  format!("secrets-v2:argon2id:{memory}:{passes}:{lanes}:{salt}:{nonce}").into_bytes()
}

/// Stretches `password` into the encryption key.
fn key(password: &str, salt: &[u8], memory: u32, passes: u32, lanes: u32) -> Result<[u8; 32], String> {
  let params = Params::new(memory, passes, lanes, Some(32)).map_err(|_| REFUSED)?;
  let mut key = [0; 32];
  Argon2::new(Algorithm::Argon2id, Version::V0x13, params).hash_password_into(password.as_bytes(), salt, &mut key).map_err(|_| REFUSED)?;
  Ok(key)
}

/// Whether `text` is an export made by [`seal`].
pub fn is_sealed(text: &str) -> bool {
  serde_json::from_str::<Value>(text).is_ok_and(|value| value.get("encrypted").is_some())
}

/// Encrypts `plain` under `password`; every call uses a new salt and nonce.
pub fn seal(plain: &str, password: &str) -> Result<String, String> {
  if password.chars().count() < MIN_PASSWORD_CHARS {
    return Err(format!("Use a password of at least {MIN_PASSWORD_CHARS} characters."));
  }
  let (mut salt, mut nonce) = ([0; 16], [0; 24]);
  getrandom::fill(&mut salt).and_then(|()| getrandom::fill(&mut nonce)).map_err(|error| format!("No random data: {error}"))?;
  let (salt_text, nonce_text) = (STANDARD.encode(salt), STANDARD.encode(nonce));
  let aad = header(MEMORY_KIB, PASSES, LANES, &salt_text, &nonce_text);
  let cipher = XChaCha20Poly1305::new(&key(password, &salt, MEMORY_KIB, PASSES, LANES)?.into());
  let sealed =
    cipher.encrypt(&XNonce::from(nonce), Payload { msg: plain.as_bytes(), aad: &aad }).map_err(|_| "Could not encrypt the export.".to_owned())?;
  let file = json!({
    "version": 2,
    "encrypted": { "kdf": "argon2id", "memory": MEMORY_KIB, "passes": PASSES, "lanes": LANES, "salt": salt_text, "nonce": nonce_text },
    "data": STANDARD.encode(sealed),
  });
  serde_json::to_string_pretty(&file).map_err(|error| error.to_string())
}

/// Decrypts an export made by [`seal`].
pub fn open(text: &str, password: &str) -> Result<String, String> {
  let value: Value = serde_json::from_str(text).map_err(|_| REFUSED)?;
  let settings = value.get("encrypted").ok_or("The file is not an encrypted export.")?;
  if settings.get("kdf").and_then(Value::as_str) != Some("argon2id") {
    return Err("The file uses an encryption this version does not know.".into());
  }
  let number = |name: &str, max: u32| {
    settings.get(name).and_then(Value::as_u64).and_then(|number| u32::try_from(number).ok()).filter(|number| *number <= max).ok_or(REFUSED)
  };
  let (memory, passes, lanes) = (number("memory", MAX_MEMORY_KIB)?, number("passes", MAX_PASSES)?, number("lanes", MAX_LANES)?);
  let word = |object: &Value, name: &str| object.get(name).and_then(Value::as_str).map(str::to_owned).ok_or(REFUSED);
  let (salt_text, nonce_text) = (word(settings, "salt")?, word(settings, "nonce")?);
  let salt = STANDARD.decode(&salt_text).map_err(|_| REFUSED)?;
  // The nonce comes from the file: converting it to the cipher's type refuses any other length.
  let nonce = STANDARD.decode(&nonce_text).ok().and_then(|bytes| XNonce::try_from(bytes.as_slice()).ok()).ok_or(REFUSED)?;
  let sealed = STANDARD.decode(word(&value, "data")?).map_err(|_| REFUSED)?;
  let aad = header(memory, passes, lanes, &salt_text, &nonce_text);
  let cipher = XChaCha20Poly1305::new(&key(password, &salt, memory, passes, lanes)?.into());
  let plain = cipher.decrypt(&nonce, Payload { msg: &sealed, aad: &aad }).map_err(|_| REFUSED)?;
  String::from_utf8(plain).map_err(|_| REFUSED.into())
}
