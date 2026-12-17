//! The secrets inside a backup archive: every secret (short text, long text and files) is read from the credential store, sealed under a
//! password with [`crate::secrets_vault`], and stored as the `secrets` section. Nothing is ever written in plain text: the archive of a
//! backup made without a password has no secrets section and says so. Nothing here logs, prints or stores a value or a name.
//!
//! A backup may also get a **recovery key**: the secrets are sealed once under a random data key, and that key is sealed twice, under the
//! password and under the recovery key, so either one opens the backup. Neither is stored anywhere by the app.
//!
//! Before a restore replaces secrets, the current ones are sealed into the restore point (under a key kept in the credential store, never
//! in the data folder), so the restore can be undone.

use crate::{
  accounts::{KeychainStore, TokenStore},
  secrets::{Secrets, NAMESPACE},
  secrets_transfer::{parse, to_bundle, ImportReport, Portable},
  secrets_vault::{open, seal},
};
use serde_json::{json, Value};
use std::{collections::HashSet, fs, path::Path};
use ws_storage::{Archive, SECRETS_SECTION};

/// How hard a password is to guess.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Strength {
  /// Too easy to guess: a backup is not sealed under it.
  Weak,
  /// Acceptable.
  Fair,
  /// Good.
  Strong,
}

/// A password's strength with the advice to show next to it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Assessment {
  pub strength: Strength,
  pub hint: String,
}

/// Passwords that are refused whatever their length.
const COMMON: [&str; 8] = ["password", "12345678", "qwertyuiop", "letmein", "iloveyou", "administrator", "welcome1", "abcdefgh"];

/// Judges a password for sealing a backup: its length, the kinds of characters and how many different ones there are.
///
/// A backup can be copied and tried against offline, so a password needs more than the minimum of an export that stays on the machine.
pub fn assess_password(password: &str) -> Assessment {
  let length = password.chars().count();
  let distinct = password.chars().collect::<HashSet<_>>().len();
  let classes = [
    password.chars().any(|c| c.is_lowercase()),
    password.chars().any(|c| c.is_uppercase()),
    password.chars().any(|c| c.is_ascii_digit()),
    password.chars().any(|c| !c.is_alphanumeric()),
  ]
  .iter()
  .filter(|present| **present)
  .count();
  let lower = password.to_lowercase();
  let common = COMMON.iter().any(|word| lower.contains(word));
  if length < 10 || distinct < 5 || common || (classes < 2 && length < 14) {
    let hint = if common {
      "This is a well-known password; choose another."
    } else if length < 10 {
      "Use at least 10 characters; a few random words make a good password."
    } else {
      "Mix more kinds of characters or make it longer."
    };
    return Assessment { strength: Strength::Weak, hint: hint.to_owned() };
  }
  if length >= 16 || (length >= 12 && classes >= 3) {
    return Assessment { strength: Strength::Strong, hint: "This password is strong.".to_owned() };
  }
  Assessment { strength: Strength::Fair, hint: "This password is acceptable; 16 characters or more is stronger.".to_owned() }
}

/// What sealing the secrets into an archive did.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Sealed {
  /// How many secrets are in the archive.
  pub included: usize,
  /// Secrets listed in `secrets.json` whose value is missing from the credential store. They are left out and reported, never fatal.
  pub unreadable: Vec<String>,
  /// The recovery key, when one was asked for: shown to the person once and kept nowhere.
  pub recovery_key: Option<String>,
}

/// The characters of a recovery key: no `0`, `O`, `1` or `I`, which are easy to confuse when written down.
const KEY_ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// A new random recovery key, in groups of five characters (100 bits).
fn new_recovery_key() -> Result<String, String> {
  let mut bytes = [0u8; 20];
  getrandom::fill(&mut bytes).map_err(|error| format!("No random data: {error}"))?;
  let characters: Vec<char> = bytes.iter().map(|byte| KEY_ALPHABET[(byte & 31) as usize] as char).collect();
  Ok(characters.chunks(5).map(|group| group.iter().collect::<String>()).collect::<Vec<_>>().join("-"))
}

/// A recovery key as it is compared: no spaces or dashes, in upper case, so it can be typed as it was written down.
fn normalized_key(key: &str) -> String {
  key.chars().filter(|c| !c.is_whitespace() && *c != '-').collect::<String>().to_uppercase()
}

/// A random data key for the envelope (64 hexadecimal characters).
fn new_data_key() -> Result<String, String> {
  let mut bytes = [0u8; 32];
  getrandom::fill(&mut bytes).map_err(|error| format!("No random data: {error}"))?;
  Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// What is read from the credential store: the secrets that can be sealed, and the names of those that cannot.
fn readable(secrets: &Secrets, store: &dyn TokenStore) -> (Vec<Portable>, Vec<String>) {
  let names: Vec<String> = secrets.items.iter().map(|item| item.name.clone()).collect();
  let exported = secrets.export_in(store, &names);
  let unreadable = names.iter().filter(|name| !exported.iter().any(|item| &item.name == *name)).cloned().collect();
  (exported, unreadable)
}

/// Seals every secret of `secrets` under `password` into the `secrets` section of `archive`. With `recovery`, a recovery key is made as
/// well and returned in the result.
///
/// A password that is too weak is refused. A secret whose value is not in the credential store is left out and named in the result. With no
/// secrets there is nothing to seal and the archive gets a note instead of a section.
pub fn seal_into(archive: &mut Archive, secrets: &Secrets, store: &dyn TokenStore, password: &str, recovery: bool) -> Result<Sealed, String> {
  let assessment = assess_password(password);
  if assessment.strength == Strength::Weak {
    return Err(format!("The password is too weak. {}", assessment.hint));
  }
  if secrets.items.is_empty() {
    archive.note("There were no secrets to back up.");
    return Ok(Sealed::default());
  }
  let (exported, unreadable) = readable(secrets, store);
  if !unreadable.is_empty() {
    // Only the count goes into the file: the archive of a person's secrets does not list their names in the clear.
    archive.note(format!("{} secret(s) had no value in the credential store and were left out.", unreadable.len()));
  }
  if exported.is_empty() {
    return Ok(Sealed { included: 0, unreadable, recovery_key: None });
  }
  let bundle = to_bundle(&exported);
  let (section, recovery_key) = if recovery {
    // The bundle is sealed under a data key; the key is sealed under the password and under the recovery key.
    let (data_key, key) = (new_data_key()?, new_recovery_key()?);
    let envelope = json!({
      "format": "envelope",
      "sealed": seal(&bundle, &data_key)?,
      "password": seal(&data_key, password)?,
      "recovery": seal(&data_key, &normalized_key(&key))?,
    });
    (envelope.to_string(), Some(key))
  } else {
    (seal(&bundle, password)?, None)
  };
  archive.add_section(SECRETS_SECTION, section);
  Ok(Sealed { included: exported.len(), unreadable, recovery_key })
}

/// Records that the archive was made without secrets, and why.
pub fn note_omitted(archive: &mut Archive) {
  archive.note("Secrets are not included: no password was given. Back up with a password to include them.");
}

/// Opens the secrets section of `archive` with the password, or with the recovery key if the backup has one. A wrong secret and a changed
/// section are refused alike and reveal nothing.
pub fn open_from(archive: &Archive, password: &str) -> Result<Vec<Portable>, String> {
  let text = archive.section(SECRETS_SECTION).ok_or("The backup holds no secrets.")?;
  let bundle = match serde_json::from_str::<Value>(text).ok().filter(|value| value.get("format").and_then(Value::as_str) == Some("envelope")) {
    None => open(text, password)?,
    Some(envelope) => {
      let field = |name: &str| envelope.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
      // Either slot opens the data key; a recovery key is accepted as it was written down.
      let key = open(&field("password"), password).or_else(|_| open(&field("recovery"), &normalized_key(password)))?;
      open(&field("sealed"), &key)?
    }
  };
  parse(&bundle)
}

/// What to do with a secret that exists here and in the backup.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SecretConflict {
  /// Keep the one that is here.
  #[default]
  Keep,
  /// Replace it with the one of the backup.
  Replace,
  /// Keep both: the one of the backup gets a new name.
  Rename,
}

/// What the secrets of a backup would do here.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SecretsPreview {
  /// How many secrets the backup holds.
  pub total: usize,
  /// The names that exist here as well.
  pub conflicts: Vec<String>,
}

/// Opens the secrets of `archive` and lists which of them exist here, without storing anything.
pub fn preview_from(archive: &Archive, secrets: &Secrets, password: &str) -> Result<SecretsPreview, String> {
  let items = open_from(archive, password)?;
  let conflicts = items.iter().filter(|item| secrets.items.iter().any(|stored| stored.name == item.name)).map(|item| item.name.clone()).collect();
  Ok(SecretsPreview { total: items.len(), conflicts })
}

/// What restoring the secrets did.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SecretsRestored {
  pub report: ImportReport,
  /// Secrets that were stored under a new name, as `(name in the backup, name here)`.
  pub renamed: Vec<(String, String)>,
}

/// A name for a secret that keeps a conflicting one: `NAME_RESTORED`, then `NAME_RESTORED_2` and so on.
fn free_name(secrets: &Secrets, taken: &[String], name: &str) -> String {
  let exists = |candidate: &str| secrets.items.iter().any(|item| item.name == candidate) || taken.iter().any(|known| known == candidate);
  let mut candidate = format!("{name}_RESTORED");
  let mut number = 2;
  while exists(&candidate) {
    candidate = format!("{name}_RESTORED_{number}");
    number += 1;
  }
  candidate
}

/// Stores the secrets of `archive` in the credential store; a name that exists is handled by `policy`.
pub fn restore_from(
  archive: &Archive,
  secrets: &mut Secrets,
  store: &dyn TokenStore,
  password: &str,
  policy: SecretConflict,
) -> Result<SecretsRestored, String> {
  let mut items = open_from(archive, password)?;
  let mut renamed = Vec::new();
  if policy == SecretConflict::Rename {
    let mut taken: Vec<String> = Vec::new();
    for item in &mut items {
      if secrets.items.iter().any(|stored| stored.name == item.name) {
        let new = free_name(secrets, &taken, &item.name);
        renamed.push((std::mem::replace(&mut item.name, new.clone()), new.clone()));
        taken.push(new);
      }
    }
  }
  let report = secrets.import_in(store, &items, policy == SecretConflict::Replace);
  Ok(SecretsRestored { report, renamed })
}

/// The credential store that holds the values of the shared secrets: what a backup of the app's own secrets reads and a restore fills.
pub fn secrets_store() -> KeychainStore {
  KeychainStore::new(Some(NAMESPACE.into()))
}

/// The credential store that holds the keys of the sealed copies in restore points.
pub fn points_store() -> KeychainStore {
  KeychainStore::new(Some("restore-point".into()))
}

/// The credential store that holds the password of scheduled backups, so a backup that nobody is watching can still seal the secrets.
pub fn schedule_store() -> KeychainStore {
  KeychainStore::new(Some("backup-password".into()))
}

/// The key of the password in [`schedule_store`].
const SCHEDULE_KEY: &str = "password";

/// Keeps the password of scheduled backups in `store` after checking that it is not weak. It is never written to a file.
pub fn remember_schedule_password(store: &dyn TokenStore, password: &str) -> Result<Assessment, String> {
  let assessment = assess_password(password);
  if assessment.strength == Strength::Weak {
    return Err(assessment.hint);
  }
  store.set(SCHEDULE_KEY, password)?;
  Ok(assessment)
}

/// The password kept for scheduled backups, if any.
pub fn schedule_password(store: &dyn TokenStore) -> Option<String> {
  store.get(SCHEDULE_KEY)
}

/// Forgets the password of scheduled backups; later scheduled backups leave the secrets out.
pub fn forget_schedule_password(store: &dyn TokenStore) {
  store.delete(SCHEDULE_KEY);
}

/// The file in a restore point that holds the sealed secrets.
const SNAPSHOT: &str = "secrets.sealed";

/// Seals the current secrets into the restore point folder, under a key that goes to `key_store` and nowhere else. Call it before a restore
/// replaces any secret.
pub fn snapshot_to(point: &Path, id: &str, secrets: &Secrets, store: &dyn TokenStore, key_store: &dyn TokenStore) -> Result<(), String> {
  let (exported, _) = readable(secrets, store);
  let names: Vec<&str> = secrets.items.iter().map(|item| item.name.as_str()).collect();
  let bundle = if exported.is_empty() { String::new() } else { to_bundle(&exported) };
  let key = new_data_key()?;
  let sealed = seal(&json!({ "names": names, "bundle": bundle }).to_string(), &key)?;
  // The key is stored first: a sealed file without its key could never be opened, while a key without a file is only a leftover.
  key_store.set(id, &key)?;
  fs::write(point.join(SNAPSHOT), sealed).map_err(|error| format!("Could not save the secrets of the restore point: {error}"))?;
  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt as _;
    let _ = fs::set_permissions(point.join(SNAPSHOT), fs::Permissions::from_mode(0o600));
  }
  Ok(())
}

/// Puts the secrets of a restore point back: every secret it held is stored again with its value, and the secrets that did not exist
/// before the restore are removed. Returns how many were put back.
pub fn undo_from(point: &Path, id: &str, secrets: &mut Secrets, store: &dyn TokenStore, key_store: &dyn TokenStore) -> Result<usize, String> {
  let sealed = fs::read_to_string(point.join(SNAPSHOT)).map_err(|_| "The restore point holds no secrets.".to_owned())?;
  let key = key_store.get(id).ok_or("The key of this restore point is gone, so its secrets cannot be opened.")?;
  let saved: Value = serde_json::from_str(&open(&sealed, &key)?).map_err(|_| "The secrets of the restore point are damaged.".to_owned())?;
  let before: Vec<String> =
    saved.get("names").and_then(Value::as_array).into_iter().flatten().filter_map(|name| name.as_str().map(str::to_owned)).collect();
  let bundle = saved.get("bundle").and_then(Value::as_str).unwrap_or_default();
  let mut restored = 0;
  if !bundle.is_empty() {
    let report = secrets.import_in(store, &parse(bundle)?, true);
    restored = report.added + report.replaced;
  }
  let added: Vec<String> = secrets.items.iter().map(|item| item.name.clone()).filter(|name| !before.contains(name)).collect();
  for name in added {
    secrets.remove_in(store, &name)?;
  }
  Ok(restored)
}

/// Forgets the key of a restore point's sealed secrets (when the point is removed or undone).
pub fn forget_snapshot_key(id: &str, key_store: &dyn TokenStore) {
  key_store.delete(id);
}
