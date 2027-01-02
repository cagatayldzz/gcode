//! Checks reading the name behind an agent's sign-in and masking it for the screen.

// The included files ask the interface's language layer for their texts.
#[allow(unused_imports)]
mod strings {
  pub use ws_ui::strings::{tr, trf, trn};
}

// Only the parts that need no window are checked here.
#[allow(dead_code)]
#[path = "../src/account_names.rs"]
mod account_names;

use account_names::{masked, masked_label, read_email_and_plan, read_name, sign_in_file, told_apart};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};

#[test]
fn every_word_of_a_name_keeps_only_its_first_letters() {
  assert_eq!(masked("Ada Lovelace"), "Ad*** Lo***");
  assert_eq!(masked("  Çağla   Şen "), "Ça*** Şe***", "letters are counted, not bytes");
  assert_eq!(masked("Al B"), "A*** B***", "a short word is not shown whole when it can be avoided");
}

#[test]
fn an_email_is_masked_and_a_numbered_label_is_kept() {
  assert_eq!(masked_label("ada@example.com"), "ad***");
  assert_eq!(masked_label("Account 2"), "Account 2");
}

#[test]
fn repeated_labels_are_numbered() {
  let labels = ["Ad***", "Gr***", "Ad***", "Ad***"].map(str::to_owned).to_vec();
  assert_eq!(told_apart(labels), ["Ad***", "Gr***", "Ad*** (2)", "Ad*** (3)"]);
}

#[test]
fn the_name_is_read_from_the_file_of_each_agent() {
  let folder = tempfile::tempdir().unwrap();
  let at = |agent: &str| sign_in_file(agent, Some(folder.path().to_path_buf())).unwrap();

  std::fs::write(at("claude"), r#"{"oauthAccount":{"fullName":"Ada Lovelace","displayName":"Ada"}}"#).unwrap();
  assert_eq!(read_name("claude", &at("claude")).as_deref(), Some("Ada Lovelace"));
  std::fs::write(at("claude"), r#"{"oauthAccount":{"fullName":"","displayName":"Ada"}}"#).unwrap();
  assert_eq!(read_name("claude", &at("claude")).as_deref(), Some("Ada"));

  let claims = URL_SAFE_NO_PAD.encode(r#"{"name":"Grace Hopper"}"#);
  std::fs::write(at("codex"), format!(r#"{{"tokens":{{"id_token":"head.{claims}.signature"}}}}"#)).unwrap();
  assert_eq!(read_name("codex", &at("codex")).as_deref(), Some("Grace Hopper"));
}

#[test]
fn the_email_and_the_plan_are_read_where_the_status_command_does_not_say_them() {
  let folder = tempfile::tempdir().unwrap();
  let file = sign_in_file("codex", Some(folder.path().to_path_buf())).unwrap();
  let claims = URL_SAFE_NO_PAD.encode(r#"{"email":"grace@example.com","https://api.openai.com/auth":{"chatgpt_plan_type":"plus"}}"#);
  std::fs::write(&file, format!(r#"{{"tokens":{{"id_token":"head.{claims}.signature"}}}}"#)).unwrap();
  assert_eq!(read_email_and_plan("codex", &file), (Some("grace@example.com".to_owned()), Some("plus".to_owned())));
  assert_eq!(read_email_and_plan("codex", &folder.path().join("missing.json")), (None, None));
}

#[test]
fn a_missing_or_broken_file_gives_no_name() {
  let folder = tempfile::tempdir().unwrap();
  let file = folder.path().join("auth.json");
  assert_eq!(read_name("codex", &file), None);
  std::fs::write(&file, r#"{"tokens":{"id_token":"not-a-token"}}"#).unwrap();
  assert_eq!(read_name("codex", &file), None);
  assert_eq!(sign_in_file("other", None), None);
}
