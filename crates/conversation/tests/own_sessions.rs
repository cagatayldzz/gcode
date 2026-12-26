//! What is counted as used through the app: only the logs of its own sessions.

use std::{collections::HashSet, fs};
use ws_conversation::{scan_sessions, Agent, Conversation};

#[test]
fn only_the_logs_of_the_named_sessions_are_counted() {
  let home = tempfile::tempdir().unwrap();
  let project = home.path().join("projects/p");
  fs::create_dir_all(project.join("mine/subagents")).unwrap();
  let line = |session: &str, id: &str| {
    format!(
      r#"{{"sessionId":"{session}","requestId":"r","timestamp":"2026-12-22T12:00:00.000Z","message":{{"id":"{id}","model":"m","usage":{{"input_tokens":1,"output_tokens":1}}}}}}"#
    )
  };
  fs::write(project.join("mine.jsonl"), line("mine", "a")).unwrap();
  fs::write(project.join("mine/subagents/agent.jsonl"), line("mine", "b")).unwrap();
  fs::write(project.join("terminal.jsonl"), line("terminal", "c")).unwrap();
  let homes = [(Agent("claude"), home.path().to_path_buf())];
  let found = scan_sessions(&homes, 0, &mut Default::default(), &HashSet::from(["mine".to_string()]));
  assert_eq!(found.len(), 2);
  assert!(found.iter().all(|entry| entry.session == "mine"));
}

#[test]
fn a_dropped_session_stays_one_of_the_conversation() {
  let mut conversation = Conversation { session: Some("first".into()), ..Conversation::default() };
  conversation.forget_session();
  assert_eq!(conversation.session, None);
  assert_eq!(conversation.sessions().collect::<Vec<_>>(), ["first"]);
}
