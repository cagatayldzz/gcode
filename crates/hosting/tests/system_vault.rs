//! The credential store of Windows and Linux. macOS is left out: its Keychain holds the developer's real items.

#![cfg(not(target_os = "macos"))]

use ws_hosting::{KeychainStore, TokenStore as _};

/// With a working store a token comes back and can be removed; without one, saving says why and nothing is kept anywhere else.
/// `REQUIRE_SYSTEM_VAULT` is set where a store is known to run, so that a broken adapter cannot pass as a missing store.
#[test]
fn a_token_is_kept_by_the_system_or_refused_with_a_reason() {
  let store = KeychainStore::new(Some(format!("test-{}", std::process::id())));
  match store.set("account", "s3cret-token") {
    Ok(()) => {
      assert_eq!(store.get("account").as_deref(), Some("s3cret-token"));
      // The largest piece of a stored file must fit in one entry.
      let piece = "A".repeat(2000);
      store.set("account", &piece).unwrap();
      assert_eq!(store.get("account"), Some(piece));
      store.delete("account");
      assert_eq!(store.get("account"), None);
    }
    Err(reason) => {
      assert!(std::env::var_os("REQUIRE_SYSTEM_VAULT").is_none(), "the system store must work here: {reason}");
      assert!(reason.contains("credential store"));
      assert_eq!(store.get("account"), None);
    }
  }
}
