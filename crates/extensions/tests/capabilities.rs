//! Checks which capabilities of an extension need the user's trust in the project.

use ws_extensions::Capability;

/// Everything that reaches outside the extension's own data needs trust; the extension's own data does not.
#[test]
fn only_an_extensions_own_data_is_allowed_without_trust() {
  assert!(Capability::Network.needs_trust());
  assert!(Capability::Process.needs_trust());
  assert!(Capability::ProjectFiles.needs_trust());
  assert!(!Capability::OwnData.needs_trust());
}
