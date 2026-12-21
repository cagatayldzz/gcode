//! The branch name of a conversation.

#[path = "../src/branch_name.rs"]
mod branch_name;

use branch_name::branch_name;

/// Words of the message make the name; signs and accents do not end up in it.
#[test]
fn a_name_is_made_of_the_first_words() {
  assert_eq!(branch_name("Fix the login page, please! And more"), "fix-the-login-page-please");
  assert_eq!(branch_name("Şu görünümü düzelt"), "su-gorunumu-duzelt");
  assert_eq!(branch_name("../.. --force"), "force");
  assert_eq!(branch_name("🙂"), "session");
  assert!(branch_name(&"a".repeat(100)).len() <= 40);
}
