//! Checks that likely credentials are found and hidden in text, diffs and the activity log, that ordinary code is left alone, and
//! that a finding never carries the value it found.

use ws_activity::{is_sensitive_file, redact_diff, redact_text, scan_diff};

/// A realistic value built at run time, so the source file itself holds no token for secret scanners to flag.
fn github_token() -> String {
  format!("ghp_{}", "aB3dE6gH9jK2mN5pQ8sT1vW4yZ7cF0hJ3kL6".chars().take(36).collect::<String>())
}

/// An access key id of the AWS shape.
fn aws_key() -> String {
  format!("AKIA{}", "ABCDEFGH12345678")
}

#[test]
fn known_token_shapes_are_hidden() {
  let github = github_token();
  let aws = aws_key();
  let openai = format!("sk-{}", "proj-Ab12Cd34Ef56Gh78Ij90Kl");
  let text = format!("push with {github} and {aws} then {openai}");
  let hidden = redact_text(&text);
  for value in [&github, &aws, &openai] {
    assert!(!hidden.contains(value.as_str()), "{hidden}");
  }
  assert!(
    hidden.contains("[REDACTED:GitHub token]") && hidden.contains("[REDACTED:AWS access key]") && hidden.contains("[REDACTED:API key]"),
    "{hidden}"
  );
}

#[test]
fn assignments_hide_the_value_and_keep_the_name() {
  let hidden = redact_text("const config = { apiKey: \"k9Xv2Lq8Zt4Rm7Wd\", password = 'hunter2hunter2' }");
  assert!(hidden.contains("apiKey: \"[REDACTED:secret value]"), "{hidden}");
  assert!(!hidden.contains("k9Xv2Lq8Zt4Rm7Wd") && !hidden.contains("hunter2hunter2"), "{hidden}");
  let url = redact_text("git clone https://deploy:s3cr3tPassw0rd@example.com/repo.git");
  assert!(url.contains("https://deploy:[REDACTED:password in a URL]@example.com"), "{url}");
  let header = redact_text("Authorization: Bearer abcdEFGH1234567890xyz");
  assert!(!header.contains("abcdEFGH1234567890xyz"), "{header}");
}

#[test]
fn ordinary_code_and_placeholders_are_left_alone() {
  for line in [
    "let token = self.next_token();",
    "password: String,",
    "const API_KEY = process.env.API_KEY;",
    "api_key = \"your-api-key-here\"",
    "secret = ${SECRET}",
    "let authToken = getAuthToken;",
    "fn read_secret_file() {}",
    "token = None",
  ] {
    assert_eq!(redact_text(line), line, "{line}");
  }
}

#[test]
fn a_private_key_block_is_hidden_whole() {
  let begin = format!("-----BEGIN {} PRIVATE KEY-----", "RSA");
  let end = format!("-----END {} PRIVATE KEY-----", "RSA");
  let text = format!("before\n{begin}\nMIIEowIBAAKCAQEA1234\nabcdEFGH5678\n{end}\nafter");
  let hidden = redact_text(&text);
  assert!(!hidden.contains("MIIEowIBAAKCAQEA1234") && !hidden.contains("abcdEFGH5678"), "{hidden}");
  assert!(hidden.starts_with("before\n") && hidden.ends_with("\nafter"), "{hidden}");
}

#[test]
fn a_diff_is_scanned_with_the_file_and_the_line_and_never_the_value() {
  let token = github_token();
  let diff = format!(
    "diff --git a/src/app.rs b/src/app.rs\nindex 1..2 100644\n--- a/src/app.rs\n+++ b/src/app.rs\n@@ -10,2 +10,3 @@ fn main\n context\n+let a = 1;\n+let token = \"{token}\";\n"
  );
  let findings = scan_diff(&diff);
  assert_eq!(findings.len(), 1, "{findings:?}");
  assert_eq!((findings[0].kind, findings[0].file.as_deref(), findings[0].line), ("GitHub token", Some("src/app.rs"), 12));
  assert!(!format!("{findings:?}").contains(&token), "a finding must not carry the value");
  let hidden = redact_diff(&diff);
  assert!(!hidden.contains(&token) && hidden.contains("+let a = 1;"), "{hidden}");
}

#[test]
fn removed_lines_are_scanned_too() {
  let token = github_token();
  let diff = format!("diff --git a/x.rs b/x.rs\n--- a/x.rs\n+++ b/x.rs\n@@ -1,1 +1,1 @@\n-let t = \"{token}\";\n+let t = load();\n");
  assert_eq!(scan_diff(&diff).len(), 1);
  assert!(!redact_diff(&diff).contains(&token));
}

#[test]
fn a_sensitive_file_is_hidden_whole() {
  assert!(is_sensitive_file(".env") && is_sensitive_file("app/.env.production") && is_sensitive_file("keys/server.pem"));
  assert!(!is_sensitive_file(".env.example") && !is_sensitive_file("src/main.rs"));
  let diff = "diff --git a/.env b/.env\nnew file mode 100644\n--- /dev/null\n+++ b/.env\n@@ -0,0 +1,2 @@\n+MODE=development\n+NOTE=plain words\n";
  let findings = scan_diff(diff);
  assert_eq!((findings.len(), findings[0].kind, findings[0].file.as_deref()), (1, "sensitive file", Some(".env")));
  let hidden = redact_diff(diff);
  assert!(!hidden.contains("MODE=development") && !hidden.contains("plain words"), "{hidden}");
  assert!(hidden.contains("+++ b/.env"), "headers stay so the message can name the file");
}

#[test]
fn a_clean_diff_has_no_findings_and_is_unchanged() {
  let diff = "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-old\n+new line of text\n";
  assert!(scan_diff(diff).is_empty());
  assert_eq!(redact_diff(diff), diff);
}

#[test]
fn the_activity_log_never_keeps_a_credential() {
  let token = github_token();
  ws_activity::record("http", || format!("GET https://api.example.com/?access_token={token}"));
  ws_activity::error("git", || format!("push failed for https://me:{token}@example.com/r.git"));
  let lines: Vec<String> = ws_activity::entries().iter().map(|entry| entry.text()).collect();
  assert!(lines.iter().any(|line| line.contains("[REDACTED")), "{lines:?}");
  assert!(lines.iter().all(|line| !line.contains(&token)), "{lines:?}");
}

/// A private key header written inside quotes is text about a key (a scanner's own patterns and self-tests), not a key.
#[test]
fn a_quoted_key_header_is_a_mention_and_a_real_block_is_not() {
  let header = format!("-----BEGIN {} PRIVATE KEY-----", "RSA");
  let mention = format!("diff --git a/a.sh b/a.sh\n--- a/a.sh\n+++ b/a.sh\n@@ -0,0 +1,2 @@\n+  '{header}' \\\n+  next line\n");
  assert!(scan_diff(&mention).is_empty(), "a header inside quotes is not a key");
  assert_eq!(redact_text(&format!("grep \"{header}\"\nplain")), format!("grep \"{header}\"\nplain"));
  let block = format!(
    "diff --git a/k.txt b/k.txt\n--- a/k.txt\n+++ b/k.txt\n@@ -0,0 +1,3 @@\n+{header}\n+MIIEowIBAAKCAQEA1234\n+-----END {} PRIVATE KEY-----\n",
    "RSA"
  );
  assert_eq!(scan_diff(&block).len(), 1, "a header alone on its line still starts a key");
}

/// The marker silences the question for a known stand-in, but what is sent is still redacted.
#[test]
fn a_marked_line_is_not_asked_about_but_is_still_hidden() {
  let token = github_token();
  let diff =
    format!("diff --git a/t.rs b/t.rs\n--- a/t.rs\n+++ b/t.rs\n@@ -0,0 +1,2 @@\n+let a = \"{token}\"; // credential:allow\n+let b = \"{token}\";\n");
  let findings = scan_diff(&diff);
  assert_eq!(findings.len(), 1, "{findings:?}");
  assert_eq!(findings[0].line, 2, "only the unmarked line is reported");
  assert!(!redact_diff(&diff).contains(&token));
}
