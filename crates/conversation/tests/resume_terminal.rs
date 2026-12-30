//! The options that resume a session in a terminal, for each assistant that can.

use std::path::Path;
use ws_conversation::{provider, Opening};

/// Where the conversation of these tests works.
fn opening() -> Opening<'static> {
  Opening { folder: Path::new("/tmp/work"), project: Path::new("/tmp/work"), session: None }
}

/// The options of one assistant.
fn resume(assistant: &str, session: &str, options: &[&str]) -> Option<Vec<String>> {
  let options = options.iter().map(|word| word.to_string()).collect();
  provider(assistant).expect("an adapter").terminal_arguments(session, options, &opening())
}

/// The first program takes its conversation options as they are.
#[test]
fn claude_resumes_with_the_options_of_its_conversation() {
  assert_eq!(resume("claude", "abc-1", &["--model", "opus"]).unwrap(), ["--resume", "abc-1", "--model", "opus"]);
}

/// The second takes instructions and servers as settings, and keeps the project's configuration off.
#[test]
fn codex_resumes_with_its_options_as_settings() {
  let servers = r#"{"docs":{"command":"run","args":["a b"],"env":null}}"#;
  let arguments = resume("codex", "abc-1", &["--developer-instructions", "one\ntwo", "--mcp-servers", servers]).unwrap();
  assert_eq!(arguments[..2], ["resume", "abc-1"]);
  assert_eq!(arguments[3], r#"developer_instructions="one\ntwo""#);
  // The order of the keys follows how the JSON library was built.
  assert!(arguments[5].starts_with(r#"mcp_servers={"docs" = {"#) && !arguments[5].contains("env"), "{arguments:?}");
  assert!(arguments[5].contains(r#""args" = ["a b"]"#) && arguments[5].contains(r#""command" = "run""#), "{arguments:?}");
  assert!(arguments[7].starts_with("projects={") && arguments[7].contains(r#""/tmp/work" = {"trust_level" = "untrusted"}"#), "{arguments:?}");
}

/// A name that would be read as an option resumes nothing.
#[test]
fn a_session_that_looks_like_an_option_is_refused() {
  for assistant in ["claude", "codex"] {
    assert_eq!(resume(assistant, "--last", &[]), None);
    assert_eq!(resume(assistant, "", &[]), None);
  }
}
