//! Exercises language-server startup, requests, timeouts, diagnostics, and recovery with a test server.

use futures::{executor::block_on, StreamExt as _};
use serde_json::json;
use std::{path::Path, time::Instant};
use ws_language::{Server, Session};

fn server(root: &Path, scenario: &str) -> Server {
  Server {
    program: env!("CARGO_BIN_EXE_language-server-fixture").into(),
    args: vec![scenario.into()],
    root: root.to_path_buf(),
    family: "typescript",
  }
}

#[test]
fn initialization_sends_the_latest_open_text_before_changes_and_requests() {
  let root = tempfile::tempdir().unwrap();
  let path = root.path().join("index.ts");
  let (session, mut updates) = Session::start(&server(root.path(), "protocol")).unwrap();
  session.sync(&path, "older text");
  session.sync(&path, "🦀 workspace");
  let update = block_on(updates.next()).unwrap();
  assert_eq!(update.path, path);
  let ws_language::UpdateKind::Problems(problems) = update.kind else { panic!("expected diagnostics") };
  assert_eq!(problems[0].message, "Current diagnostic");
  assert!(session.matches_document(&path, update.version, "🦀 workspace"));
  assert!(!session.matches_document(&path, update.version, "🦀 new text"));

  session.sync(&path, "🦀 new text");
  let answer = block_on(session.request("textDocument/completion", json!({}))).unwrap().unwrap();
  assert_eq!(answer["items"][0]["label"], "workspace");
  let hover = block_on(session.request("textDocument/hover", json!({}))).unwrap().unwrap();
  assert_eq!(hover["contents"]["value"], "**string**");
}

#[test]
fn requests_time_out_without_stopping_a_responsive_server() {
  let root = tempfile::tempdir().unwrap();
  let path = root.path().join("index.ts");
  let (session, mut updates) = Session::start(&server(root.path(), "protocol")).unwrap();
  session.sync(&path, "🦀 workspace");
  assert!(block_on(updates.next()).is_some());
  let started = Instant::now();

  assert!(block_on(session.request("test/noReply", json!({}))).is_err());
  assert!(started.elapsed() < std::time::Duration::from_secs(8));
  assert!(session.is_running());
  assert!(block_on(session.request("textDocument/hover", json!({}))).is_ok());
}

#[test]
fn malformed_oversized_and_truncated_frames_close_the_session() {
  let root = tempfile::tempdir().unwrap();
  for scenario in ["oversized", "malformed", "truncated"] {
    let (session, mut updates) = Session::start(&server(root.path(), scenario)).unwrap();
    assert!(block_on(updates.next()).is_none(), "{scenario}");
    assert!(!session.is_running(), "{scenario}");
    assert!(block_on(session.request("test/noReply", json!({}))).is_err());
  }
}

#[test]
fn a_server_exit_cancels_pending_requests_and_allows_a_new_session() {
  let root = tempfile::tempdir().unwrap();
  let path = root.path().join("index.ts");
  let (session, mut updates) = Session::start(&server(root.path(), "exit")).unwrap();
  session.sync(&path, "🦀 workspace");
  assert!(block_on(updates.next()).is_some());
  assert!(block_on(session.request("test/noReply", json!({}))).is_err());
  assert!(block_on(updates.next()).is_none());
  assert!(!session.is_running());

  let (new_session, mut updates) = Session::start(&server(root.path(), "protocol")).unwrap();
  new_session.sync(&path, "🦀 workspace");
  assert!(block_on(updates.next()).is_some());
  assert!(block_on(new_session.request("textDocument/hover", json!({}))).is_ok());
}

#[test]
fn formatting_capability_and_remote_errors_are_reported() {
  let root = tempfile::tempdir().unwrap();
  let path = root.path().join("index.ts");
  let (session, mut updates) = Session::start(&server(root.path(), "protocol")).unwrap();
  session.sync(&path, "🦀 workspace");
  assert!(block_on(updates.next()).is_some());
  assert!(session.supports_formatting());

  let reply = block_on(session.request("textDocument/formatting", json!({}))).unwrap().unwrap();
  let edits: Vec<lsp_types::TextEdit> = serde_json::from_value(reply).unwrap();
  assert_eq!(ws_language::apply_text_edits("🦀 workspace", &edits).unwrap(), "🦀 workspace formatted");
  assert_eq!(block_on(session.request("test/error", json!({}))).unwrap().unwrap_err(), "Formatter refused");
}

/// Verify callback and constant roles, UTF-16 offsets, and rejection of superseded results.
#[test]
fn semantic_colors_follow_server_roles_and_the_latest_document_version() {
  use ws_language::{SemanticToken, SymbolRole, UpdateKind};

  let root = tempfile::tempdir().unwrap();
  let path = root.path().join("index.tsx");
  let (session, mut updates) = Session::start(&server(root.path(), "semantic")).unwrap();
  let initial = "🦀 handleClick\r\ntotalPages";
  session.sync(&path, initial);
  let update = block_on(updates.next()).unwrap();
  assert_eq!(update.path, path);
  assert!(session.matches_document(&path, update.version, initial));
  assert_eq!(
    update.kind,
    UpdateKind::Semantic(vec![
      SemanticToken { range: 5..16, role: SymbolRole::Function },
      SemanticToken { range: 18..28, role: SymbolRole::Constant },
    ])
  );
  assert_eq!(block_on(updates.next()).unwrap().kind, UpdateKind::Problems(Vec::new()));

  session.sync(&path, "older");
  session.sync(&path, "new handleClick");
  let update = block_on(updates.next()).unwrap();
  assert!(session.matches_document(&path, update.version, "new handleClick"));
  assert_eq!(update.kind, UpdateKind::Semantic(vec![SemanticToken { range: 4..15, role: SymbolRole::Function }]));
}

#[test]
fn shutdown_ends_the_server_and_refuses_later_requests() {
  let root = tempfile::tempdir().unwrap();
  let path = root.path().join("index.ts");
  let (session, mut updates) = Session::start(&server(root.path(), "protocol")).unwrap();
  session.sync(&path, "🦀 workspace");
  assert!(block_on(updates.next()).is_some());

  session.shutdown();

  assert!(!session.is_running());
  assert!(block_on(session.request("textDocument/hover", json!({}))).is_err());
  // The update channel closes once the process is reaped.
  while block_on(updates.next()).is_some() {}
}

#[test]
fn repeated_restarts_stay_quick_and_stop_each_server() {
  const ROUNDS: u32 = 20;
  let root = tempfile::tempdir().unwrap();
  let path = root.path().join("index.ts");
  let started = Instant::now();
  for _ in 0..ROUNDS {
    let (session, mut updates) = Session::start(&server(root.path(), "protocol")).unwrap();
    session.sync(&path, "🦀 workspace");
    assert!(block_on(updates.next()).is_some(), "the server answered");
    session.shutdown();
    // The update channel closes once the watchdog has stopped the session.
    block_on(async { while updates.next().await.is_some() {} });
    assert!(!session.is_running());
  }
  let average = started.elapsed() / ROUNDS;
  println!("language server restart: {average:?} on average over {ROUNDS} rounds");
  assert!(average < std::time::Duration::from_secs(2), "a restart took {average:?}");
}

/// A server that exits before it answers the initialization is reported as never started, with the line it wrote as the reason.
#[test]
fn a_server_that_exits_at_once_is_reported_as_never_started_with_its_reason() {
  let root = tempfile::tempdir().unwrap();
  let program = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/exit_at_once.sh");
  let server = Server { program, args: Vec::new(), root: root.path().to_path_buf(), family: "rust" };
  let (session, mut updates) = Session::start(&server).unwrap();
  // The updates end when the connection does.
  assert!(block_on(updates.next()).is_none());
  assert!(!session.started());
  assert!(session.exit_detail().contains("Unknown binary 'rust-analyzer'"), "{}", session.exit_detail());
}

/// A server that answered the initialization counts as started, so a later crash is restarted with a backoff.
#[test]
fn a_server_that_answered_the_initialization_counts_as_started() {
  let root = tempfile::tempdir().unwrap();
  let path = root.path().join("index.ts");
  let (session, mut updates) = Session::start(&server(root.path(), "protocol")).unwrap();
  session.sync(&path, "🦀 workspace");
  assert!(block_on(updates.next()).is_some());
  assert!(session.started());
}
