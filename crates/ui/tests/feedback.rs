//! Checks what the app puts into the feedback form it opens.

use ws_ui::{feedback_address, feedback_url};

#[test]
fn the_address_opens_a_new_issue_with_the_version_and_the_system() {
  let address = feedback_address("owner/name", "1.2.3", "linux", "x86_64");
  assert!(address.starts_with("https://github.com/owner/name/issues/new?body="), "{address}");
  assert!(address.contains("Version%201.2.3%20on%20linux%20%28x86_64%29"), "{address}");
  // The warning that the issue is public travels with it.
  assert!(address.contains("This%20issue%20will%20be%20public"), "{address}");
}

#[test]
fn the_text_is_one_encoded_query_value() {
  let address = feedback_address("owner/name", "1.0.0&title=x #", "macos", "aarch64");
  let (_, value) = address.split_once("?body=").unwrap();
  assert!(value.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-._~%".contains(&byte)), "{value}");
}

#[test]
fn this_build_has_an_address() {
  assert!(feedback_url().is_some());
}
