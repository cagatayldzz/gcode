//! Reading the assistants' session logs: tokens are counted once, priced by model and added up by period.

use ws_conversation::{claude_entries, codex_entries, cost, parse_time, report, scan, Agent, Cache, Tokens};

/// One line of a Claude Code log as a reply's block writes it.
fn claude_line(id: &str, model: &str, output: u64) -> String {
  serde_json::json!({
    "type": "assistant", "sessionId": "s1", "requestId": "r1", "timestamp": "2026-12-22T12:00:00.000Z",
    "message": { "id": id, "model": model, "usage": {
      "input_tokens": 1_000_000, "cache_creation_input_tokens": 1_000_000, "cache_read_input_tokens": 1_000_000, "output_tokens": output,
      "cache_creation": { "ephemeral_1h_input_tokens": 1_000_000 }, "output_tokens_details": { "thinking_tokens": 7 } } }
  })
  .to_string()
}

#[test]
fn a_reply_written_in_several_lines_is_counted_once_with_its_last_count() {
  let lines = [claude_line("m1", "claude-sonnet-5-6", 5), claude_line("m1", "claude-sonnet-5-6", 1_000_000), "not json".into()];
  let entries = claude_entries(lines.into_iter());
  assert_eq!(entries.len(), 1);
  assert_eq!(entries[0].tokens.total(), 4_000_000);
  // $2 input, $4 an hour-long cache write, $0.10 cache read and $10 output per million.
  let priced = cost(&entries[0]).expect("a known model");
  assert!((priced.total() - 16.1).abs() < 1e-9, "{priced:?}");
  assert!((priced.saved - 1.9).abs() < 1e-9);
}

#[test]
fn a_model_without_a_price_is_not_guessed() {
  let dated = claude_entries([claude_line("m1", "claude-haiku-4-5-20251001", 1)].into_iter());
  assert!(cost(&dated[0]).is_some(), "a trailing date is the same model");
  let unknown = claude_entries([claude_line("m2", "claude-sonnet-5-6-preview", 1)].into_iter());
  assert!(cost(&unknown[0]).is_none());
  assert_eq!(report(&unknown, 1, |_| Some(0)).total.unpriced, 3_000_001);
}

#[test]
fn a_codex_log_counts_what_its_running_total_grew_by() {
  let total = |input: u64, cached: u64, output: u64| {
    serde_json::json!({ "type": "event_msg", "timestamp": "2026-12-22T12:00:00.000Z", "payload": { "type": "token_count",
      "info": { "total_token_usage": { "input_tokens": input, "cached_input_tokens": cached, "output_tokens": output } } } })
    .to_string()
  };
  let context = r#"{"type":"turn_context","payload":{"model":"gpt-6.2-sol"}}"#.to_string();
  // The same total is written again when nothing was used.
  let lines = [context, total(100, 40, 10), total(100, 40, 10), total(250, 140, 30)];
  let entries = codex_entries(lines.into_iter(), "c1");
  assert_eq!(entries.len(), 2);
  assert_eq!(entries[0].tokens, Tokens { input: 60, cache_read: 40, output: 10, ..Tokens::default() });
  assert_eq!(entries[1].tokens, Tokens { input: 50, cache_read: 100, output: 20, ..Tokens::default() });
  assert_eq!(entries[1].model, "gpt-6.2-sol");
}

#[test]
fn a_scan_reads_a_reply_repeated_by_a_resumed_session_once() {
  let home = tempfile::tempdir().expect("a temporary folder");
  let project = home.path().join("projects").join("demo");
  std::fs::create_dir_all(&project).expect("the project folder");
  for name in ["first.jsonl", "resumed.jsonl"] {
    std::fs::write(project.join(name), claude_line("m1", "claude-sonnet-5-6", 1)).expect("a log");
  }
  let homes = [(Agent("claude"), home.path().to_path_buf())];
  let mut cache = Cache::default();
  assert_eq!(scan(&homes, 0, &mut cache).len(), 1);
  assert_eq!(scan(&homes, 0, &mut cache).len(), 1, "the cached reading says the same");
  let after = parse_time("2026-12-23T00:00:00Z").expect("a time");
  assert!(scan(&homes, after, &mut cache).is_empty(), "replies before the period are left out");
}

#[test]
fn a_time_of_the_logs_is_read_in_utc() {
  assert_eq!(parse_time("1970-01-01T00:00:00Z"), Some(0));
  assert_eq!(parse_time("2024-03-01T00:00:00.5Z"), Some(1_709_251_200));
  assert_eq!(parse_time("yesterday"), None);
}

#[test]
fn the_time_a_limit_starts_again_is_read_from_claude_codes_words() {
  let now = parse_time("2026-12-22T12:00:00Z").expect("a time");
  assert_eq!(ws_conversation::reset_time("7pm (UTC)", now), parse_time("2026-12-22T19:00:00Z"));
  assert_eq!(ws_conversation::reset_time("11:30am (UTC)", now), parse_time("2026-12-23T11:30:00Z"), "the next one");
  assert_eq!(ws_conversation::reset_time("Dec 26 at 7:59pm (Europe/Istanbul)", now), parse_time("2026-12-26T16:59:00Z"));
  assert_eq!(ws_conversation::reset_time("Jan 2 at 1am (UTC)", now), parse_time("2027-01-02T01:00:00Z"));
  assert_eq!(ws_conversation::reset_time("soon", now), None);
}
