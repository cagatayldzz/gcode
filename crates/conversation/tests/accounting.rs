//! Every request is accounted for at most once, what a record leaves out stays unknown, and the app's background requests are
//! never missing from the totals.

use std::path::Path;
use ws_conversation::{
  add_calls, claude_entries, codex_entries, provider, report, scan, Agent, Cache, Calls, Entry, HelperRequest, Ledger, Observation, Purpose, Reply,
  Tokens, KEPT_CALLS,
};

/// A Codex record with a running total of these counts, at this second.
fn codex_total(second: u32, total: serde_json::Value) -> String {
  serde_json::json!({ "type": "event_msg", "timestamp": format!("2026-12-22T12:00:{second:02}.000Z"),
    "payload": { "type": "token_count", "info": { "total_token_usage": total } } })
  .to_string()
}

/// The first line of a Codex log, which names its session.
fn codex_meta(id: &str) -> String {
  serde_json::json!({ "type": "session_meta", "payload": { "id": id } }).to_string()
}

/// A full running total.
fn counts(input: u64, cached: u64, output: u64) -> serde_json::Value {
  serde_json::json!({ "input_tokens": input, "cached_input_tokens": cached, "output_tokens": output })
}

/// All tokens of these entries.
fn all(entries: &[Entry]) -> u64 {
  entries.iter().map(|entry| entry.tokens.total()).sum()
}

/// Writes a Codex log below a sign-in folder.
fn codex_log(home: &Path, folder: &str, name: &str, lines: &[String]) {
  let folder = home.join(folder);
  std::fs::create_dir_all(&folder).expect("the log folder");
  std::fs::write(folder.join(name), lines.join("\n") + "\n").expect("a log");
}

#[test]
fn a_codex_log_copied_or_rotated_into_another_home_is_counted_once() {
  let (first, second) = (tempfile::tempdir().expect("a folder"), tempfile::tempdir().expect("a folder"));
  let lines = [codex_meta("thread-1"), codex_total(1, counts(100, 40, 10)), codex_total(2, counts(250, 140, 30))];
  codex_log(first.path(), "sessions", "rollout-thread-1.jsonl", &lines);
  // The same records under another name, and a copy that went on for one more reply.
  codex_log(first.path(), "archived_sessions", "renamed.jsonl", &lines);
  let mut longer = lines.to_vec();
  longer.push(codex_total(3, counts(300, 140, 40)));
  codex_log(second.path(), "sessions", "rollout-thread-1.jsonl", &longer);
  let homes = [(Agent("codex"), first.path().to_path_buf()), (Agent("codex"), second.path().to_path_buf())];
  let mut cache = Cache::default();
  assert_eq!(all(&scan(&homes, 0, &mut cache)), 340);
  assert_eq!(all(&scan(&homes, 0, &mut cache)), 340, "the cached reading says the same");

  // Another session with the same figures at the same time is its own.
  codex_log(second.path(), "sessions", "rollout-thread-2.jsonl", &[codex_meta("thread-2"), codex_total(1, counts(100, 40, 10))]);
  assert_eq!(all(&scan(&homes, 0, &mut cache)), 450);
}

#[test]
fn a_sparse_codex_total_is_unknown_until_a_full_one_covers_it() {
  let full = counts(100, 40, 10);
  let sparse = serde_json::json!({ "output_tokens": 30 });
  let entries = codex_entries([codex_total(1, full.clone()), codex_total(2, sparse.clone())].into_iter(), "c1");
  assert_eq!(all(&entries), 110);
  assert_eq!(entries.iter().filter(|entry| entry.incomplete).count(), 1, "the omitted counts are not zero");

  // The next full total counts exactly what grew since the last full one, with no reset and nothing twice.
  let lines = [codex_total(1, full), codex_total(2, sparse), codex_total(3, counts(250, 140, 30))];
  let entries = codex_entries(lines.into_iter(), "c1");
  assert_eq!(all(&entries), 280);
  assert!(entries.iter().all(|entry| !entry.incomplete));
  assert_eq!(entries[1].tokens, Tokens { input: 50, cache_read: 100, output: 20, ..Tokens::default() });
}

#[test]
fn a_sparse_total_is_seen_as_the_log_grows_and_goes_when_covered() {
  let home = tempfile::tempdir().expect("a folder");
  let homes = [(Agent("codex"), home.path().to_path_buf())];
  let mut cache = Cache::default();
  let mut lines = vec![codex_meta("t"), codex_total(1, counts(100, 40, 10))];
  codex_log(home.path(), "sessions", "c.jsonl", &lines);
  assert_eq!(scan(&homes, 0, &mut cache).len(), 1);
  lines.push(codex_total(2, serde_json::json!({ "output_tokens": 30 })));
  codex_log(home.path(), "sessions", "c.jsonl", &lines);
  assert_eq!(scan(&homes, 0, &mut cache).iter().filter(|entry| entry.incomplete).count(), 1);
  lines.push(codex_total(3, counts(250, 140, 30)));
  codex_log(home.path(), "sessions", "c.jsonl", &lines);
  let entries = scan(&homes, 0, &mut cache);
  assert_eq!((entries.len(), all(&entries)), (2, 280));
  assert!(entries.iter().all(|entry| !entry.incomplete));
}

/// A Claude Code record of the reply `id` with this usage.
fn claude_line(id: Option<&str>, usage: serde_json::Value) -> String {
  let mut row = serde_json::json!({ "sessionId": "s1", "requestId": "r1", "timestamp": "2026-12-22T12:00:00.000Z",
    "message": { "model": "claude-sonnet-5-6", "usage": usage } });
  if let Some(id) = id {
    row["message"]["id"] = id.into();
  }
  row.to_string()
}

#[test]
fn a_claude_reply_with_omitted_counts_is_unknown_and_a_full_line_of_it_wins() {
  let partial = serde_json::json!({ "input_tokens": 5 });
  let full = serde_json::json!({ "input_tokens": 5, "output_tokens": 7 });
  let only = claude_entries([claude_line(Some("m1"), partial.clone())].into_iter());
  assert!(only[0].incomplete);
  assert!(claude_entries([claude_line(Some("m1"), serde_json::json!({}))].into_iter())[0].incomplete, "nothing said is not zero");
  assert!(claude_entries([claude_line(Some("m1"), serde_json::json!({ "input_tokens": 0, "output_tokens": 0 }))].into_iter()).is_empty());
  let entries = claude_entries([claude_line(Some("m1"), full), claude_line(Some("m1"), partial.clone())].into_iter());
  assert_eq!((entries.len(), entries[0].incomplete, entries[0].tokens.output), (1, false, 7));
  // A reply without a message id is still known by its request.
  assert_eq!(claude_entries([claude_line(None, partial.clone()), claude_line(None, partial)].into_iter()).len(), 1);
}

/// A request for a title in the conversation `c1`.
fn title_request() -> HelperRequest<'static> {
  HelperRequest { purpose: Purpose::Title, agent: "claude", account: Some("work"), model: "haiku", conversation: Some("c1") }
}

/// What a model used, as a program answers.
fn answered(request: &str, input: u64, output: u64) -> Reply {
  let used = Observation { model: "claude-haiku-5-5".into(), input, output, ..Observation::default() };
  Reply { request: Some(request.into()), used: vec![used], ..Reply::plain("A title") }
}

#[test]
fn every_background_request_is_kept_and_an_unanswered_one_is_unknown() {
  let data = tempfile::tempdir().expect("a folder");
  let ledger = Ledger::in_folder(data.path());
  ledger.start(title_request()).finish(&answered("session-a", 10, 2));
  // One that never answers, as when the app is quit meanwhile, and one whose answer says nothing about usage.
  drop(ledger.start(title_request()));
  ledger.start(HelperRequest { purpose: Purpose::CommitMessage, ..title_request() }).finish(&Reply::plain("words"));

  let calls = ledger.calls();
  assert_eq!(calls.len(), 3);
  assert_eq!((calls[0].account.as_deref(), calls[0].conversation.as_deref()), (Some("work"), Some("c1")));
  let mut entries = Vec::new();
  add_calls(&mut entries, &calls, 0);
  let told = report(&entries, 1, |_| Some(0));
  assert_eq!(told.calls[&Purpose::Title], Calls { made: 2, unknown: 1, tokens: 12 });
  assert_eq!(told.calls[&Purpose::CommitMessage], Calls { made: 1, unknown: 1, tokens: 0 });
  assert_eq!((told.total.tokens.total(), told.total.unknown, told.total.sessions()), (12, 2, 0));
  // No answer's words are kept.
  let kept = std::fs::read_to_string(data.path().join("helper_calls.jsonl")).expect("the record");
  assert!(!kept.contains("A title") && !kept.contains("words"), "{kept}");
}

#[test]
fn a_request_that_a_session_log_holds_is_not_counted_again() {
  let data = tempfile::tempdir().expect("a folder");
  let ledger = Ledger::in_folder(data.path());
  ledger.start(title_request()).finish(&answered("s1", 10, 2));
  let mut entries = claude_entries([claude_line(Some("m1"), serde_json::json!({ "input_tokens": 10, "output_tokens": 2 }))].into_iter());
  add_calls(&mut entries, &ledger.calls(), 0);
  assert_eq!((entries.len(), all(&entries)), (1, 12));
}

#[test]
fn the_record_of_requests_stays_bounded_and_survives_a_cut_off_line() {
  let data = tempfile::tempdir().expect("a folder");
  let ledger = Ledger::in_folder(data.path());
  let path = data.path().join("helper_calls.jsonl");
  std::fs::write(&path, "{\"state\":\"started\",\"ca").expect("a cut line");
  drop(ledger.start(title_request()));
  assert_eq!(ledger.calls().len(), 1);

  let long = "x".repeat(10_000);
  for _ in 0..KEPT_CALLS + 1_500 {
    ledger.start(HelperRequest { conversation: Some(&long), ..title_request() }).finish(&answered("r", 1, 1));
  }
  assert!(std::fs::metadata(&path).expect("the record").len() < 3 * 1024 * 1024);
  let calls = ledger.calls();
  assert!(!calls.is_empty() && calls.len() < KEPT_CALLS + 1_500);
  assert!(calls.iter().all(|call| call.conversation.as_deref().is_some_and(|id| id.len() <= 200)));
}

#[test]
fn a_one_off_claude_answer_tells_its_words_and_usage() {
  let claude = provider("claude").expect("the adapter");
  let line = r#"{"type":"result","subtype":"success","is_error":false,"result":"A title","session_id":"abc","usage":{"input_tokens":2,"output_tokens":4},"modelUsage":{"claude-haiku-5-5":{"inputTokens":2,"outputTokens":4,"cacheReadInputTokens":0,"cacheCreationInputTokens":721,"cacheCreationEphemeral1hInputTokens":721,"thinkingTokens":1}}}"#;
  let reply = claude.reply(line);
  assert_eq!((reply.text.as_str(), reply.failed, reply.request.as_deref()), ("A title", false, Some("abc")));
  let used = Observation {
    model: "claude-haiku-5-5".into(),
    input: 2,
    output: 4,
    cache_write: 721,
    cache_write_long: 721,
    thinking: 1,
    ..Observation::default()
  };
  assert_eq!(reply.used, [used]);
  // Other output is all words, with unknown usage; a failure that counts nothing stays unknown too.
  assert_eq!(claude.reply("just words"), Reply::plain("just words"));
  let failed = claude.reply(r#"{"type":"result","is_error":true,"result":"Not logged in","usage":{"input_tokens":0,"output_tokens":0}}"#);
  assert!(failed.failed && failed.used.is_empty() && failed.text == "Not logged in");
}

#[test]
fn a_one_off_codex_answer_tells_its_words_and_usage_without_counting_the_cache_twice() {
  let codex = provider("codex").expect("the adapter");
  let output = concat!(
    r#"{"type":"thread.started","thread_id":"t-1"}"#,
    "\n",
    r#"{"type":"item.completed","item":{"type":"agent_message","text":"A message"}}"#,
    "\n",
    r#"{"type":"turn.completed","usage":{"input_tokens":100,"cached_input_tokens":60,"cache_write_input_tokens":0,"output_tokens":9,"reasoning_output_tokens":4}}"#,
  );
  let reply = codex.reply(output);
  assert_eq!((reply.text.as_str(), reply.request.as_deref()), ("A message", Some("t-1")));
  let used = &reply.used[0];
  // Reasoning is a part of the output and cached input a part of the input.
  assert_eq!((used.input, used.cache_read, used.output, used.thinking, used.incomplete), (40, 60, 9, 4, false));
  let failed = codex.reply("{\"type\":\"thread.started\",\"thread_id\":\"t\"}\n{\"type\":\"turn.failed\",\"error\":{\"message\":\"no\"}}");
  assert!(failed.failed && failed.used.is_empty() && failed.text == "no");
}
