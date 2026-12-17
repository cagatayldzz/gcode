//! The secrets inside a backup archive: every secret (short text, long text and files) is read from the credential store, sealed under a
//! password with [`crate::secrets_vault`], and stored as the `secrets` section. Nothing is ever written in plain text: the archive of a
//! backup made without a password has no secrets section and says so. Nothing here logs, prints or stores a value or a name.

use crate::{
  accounts::{KeychainStore, TokenStore},
  secrets::{Secrets, NAMESPACE},
  secrets_transfer::{parse, to_bundle, ImportReport, Portable},
  secrets_vault::{open, seal},
};
use ws_storage::{Archive, SECRETS_SECTION};

/// What sealing the secrets into an archive did.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Sealed {
  /// How many secrets are in the archive.
  pub included: usize,
  /// Secrets listed in `secrets.json` whose value is missing from the credential store. They are left out and reported, never fatal.
  pub unreadable: Vec<String>,
}

/// Seals every secret of `secrets` under `password` into the `secrets` section of `archive`.
///
/// A secret whose value is not in the credential store is left out and named in the result. With no secrets there is nothing to seal and
/// the archive gets a note instead of a section.
pub fn seal_into(archive: &mut Archive, secrets: &Secrets, store: &dyn TokenStore, password: &str) -> Result<Sealed, String> {
  let names: Vec<String> = secrets.items.iter().map(|item| item.name.clone()).collect();
  if names.is_empty() {
    archive.note("There were no secrets to back up.");
    return Ok(Sealed::default());
  }
  let exported = secrets.export_in(store, &names);
  let unreadable: Vec<String> = names.iter().filter(|name| !exported.iter().any(|item| &item.name == *name)).cloned().collect();
  if !unreadable.is_empty() {
    // Only the count goes into the file: the archive of a person's secrets does not list their names in the clear.
    archive.note(format!("{} secret(s) had no value in the credential store and were left out.", unreadable.len()));
  }
  if exported.is_empty() {
    return Ok(Sealed { included: 0, unreadable });
  }
  // The password is checked before anything is read from the credential store's bundle into the section.
  let sealed = seal(&to_bundle(&exported), password)?;
  archive.add_section(SECRETS_SECTION, sealed);
  Ok(Sealed { included: exported.len(), unreadable })
}

/// Records that the archive was made without secrets, and why.
pub fn note_omitted(archive: &mut Archive) {
  archive.note("Secrets are not included: no password was given. Back up with a password to include them.");
}

/// Opens the secrets section of `archive` with `password`. A wrong password and a changed section are refused alike and reveal nothing.
pub fn open_from(archive: &Archive, password: &str) -> Result<Vec<Portable>, String> {
  let sealed = archive.section(SECRETS_SECTION).ok_or("The backup holds no secrets.")?;
  parse(&open(sealed, password)?)
}

/// Stores the secrets of `archive` in the credential store. A name that exists is kept unless `replace` is set.
pub fn restore_from(archive: &Archive, secrets: &mut Secrets, store: &dyn TokenStore, password: &str, replace: bool) -> Result<ImportReport, String> {
  let items = open_from(archive, password)?;
  Ok(secrets.import_in(store, &items, replace))
}

/// The credential store that holds the values of the shared secrets: what a backup of the app's own secrets reads and a restore fills.
pub fn secrets_store() -> KeychainStore {
  KeychainStore::new(Some(NAMESPACE.into()))
}
