//! Which addresses are looked at for a listening server before the browser shows them.

use ws_ui::local_address;

/// Addresses of this computer give their host and port, with the scheme's own where none is written.
#[test]
fn local_addresses_give_a_host_and_port() {
  assert_eq!(local_address("http://localhost:3000/path?a=1"), Some("localhost:3000".into()));
  assert_eq!(local_address("https://127.0.0.1"), Some("127.0.0.1:443".into()));
  assert_eq!(local_address("http://[::1]:8080/"), Some("[::1]:8080".into()));
}

/// Addresses elsewhere are left to the view.
#[test]
fn other_addresses_are_not_probed() {
  assert_eq!(local_address("https://example.com/localhost"), None);
  assert_eq!(local_address("about:blank"), None);
}
