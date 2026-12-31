//! Reading the assistants' session logs: tokens are counted once, priced by model and added up by period.

use ws_conversation::{
  claude_entries, codex_entries, cost, parse_time, period_report, period_start, report, scan, scan_homes, Agent, Cache, Entry, Tokens,
};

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
  assert_eq!(ws_conversation::reset_time("Jan 4, 2027 at 3am (UTC)", now), parse_time("2027-01-04T03:00:00Z"), "a named year");
  assert_eq!(ws_conversation::reset_time("soon", now), None);
}

/// One line of a Codex log with the running total of its session.
fn codex_total(input: u64, output: u64) -> String {
  serde_json::json!({ "type": "event_msg", "timestamp": "2026-12-22T12:00:00.000Z", "payload": { "type": "token_count",
    "info": { "total_token_usage": { "input_tokens": input, "output_tokens": output } } } })
  .to_string()
}

/// The path of a log below a sign-in folder, with the folders around it made.
fn log_path(home: &std::path::Path, folder: &str, name: &str) -> std::path::PathBuf {
  let folder = home.join(folder);
  std::fs::create_dir_all(&folder).expect("the log folder");
  folder.join(name)
}

/// Adds text to the end of a log.
fn append(path: &std::path::Path, text: &str) {
  use std::io::Write as _;

  let mut file = std::fs::OpenOptions::new().append(true).create(true).open(path).expect("a log");
  file.write_all(text.as_bytes()).expect("the log written");
}

/// What a scan says, in a form two scans can be compared by: counts, costs and times.
fn told(entries: &[ws_conversation::Entry]) -> Vec<(u64, String, String, Tokens, Option<String>)> {
  entries.iter().map(|entry| (entry.at, entry.model.clone(), entry.session.clone(), entry.tokens, entry.key.clone())).collect()
}

/// Scans with the cache that has seen the earlier steps and checks it against a scan that has seen nothing.
fn scan_like_a_clean_one(homes: &[(Agent, std::path::PathBuf)], cache: &mut Cache) -> Vec<ws_conversation::Entry> {
  let kept = scan(homes, 0, cache);
  assert_eq!(told(&kept), told(&scan(homes, 0, &mut Cache::default())));
  kept
}

#[test]
fn appended_records_are_read_without_the_ones_before_them() {
  let home = tempfile::tempdir().expect("a temporary folder");
  let path = log_path(home.path(), "projects/demo", "long.jsonl");
  let history: String = (0..2_000).map(|number| claude_line(&format!("m{number}"), "claude-sonnet-5-6", 1) + "\n").collect();
  append(&path, &history);
  let homes = [(Agent("claude"), home.path().to_path_buf())];
  let mut cache = Cache::default();
  assert_eq!(scan(&homes, 0, &mut cache).len(), 2_000);

  // A new reply, a later block of an old one, and a line that arrives in two parts.
  let split = claude_line("m2001", "claude-sonnet-5-6", 3);
  let (first, rest) = split.split_at(split.len() / 2);
  for step in [claude_line("m2000", "claude-sonnet-5-6", 1) + "\n", claude_line("m5", "claude-sonnet-5-6", 9) + "\n", first.into(), rest.into()] {
    let before = cache.bytes_read();
    append(&path, &step);
    scan_like_a_clean_one(&homes, &mut cache);
    let read = cache.bytes_read() - before;
    // The suffix and four windows of four kilobytes to check what was read before.
    assert!(read <= step.len() as u64 + 16_384, "{read} bytes read for {} added", step.len());
  }
  assert_eq!(scan(&homes, 0, &mut cache).len(), 2_002);

  // Ending the line changes nothing that is counted.
  append(&path, "\n");
  assert_eq!(scan_like_a_clean_one(&homes, &mut cache).len(), 2_002);
}

#[test]
fn a_whole_last_line_without_a_break_is_counted_once() {
  let home = tempfile::tempdir().expect("a temporary folder");
  let path = log_path(home.path(), "sessions", "c1.jsonl");
  let homes = [(Agent("codex"), home.path().to_path_buf())];
  let mut cache = Cache::default();
  let context = r#"{"type":"turn_context","payload":{"model":"gpt-6.2-sol"}}"#;
  // The running total and the model carry over from one scan to the next, and a total that went down starts over.
  for step in [format!("{context}\n{}", codex_total(100, 10)), format!("\n{}\n", codex_total(250, 30)), format!("{}\n", codex_total(40, 4))] {
    append(&path, &step);
    scan_like_a_clean_one(&homes, &mut cache);
  }
  let entries = scan(&homes, 0, &mut cache);
  assert_eq!(entries.iter().map(|entry| entry.tokens.total()).collect::<Vec<_>>(), [110, 170, 44]);
}

#[test]
fn a_log_that_was_cut_rewritten_or_replaced_is_read_from_its_start() {
  let home = tempfile::tempdir().expect("a temporary folder");
  let path = log_path(home.path(), "projects/demo", "one.jsonl");
  let line = |id: &str| claude_line(id, "claude-sonnet-5-6", 1) + "\n";
  let homes = [(Agent("claude"), home.path().to_path_buf())];
  let mut cache = Cache::default();
  std::fs::write(&path, line("m1") + &line("m2")).expect("a log");
  assert_eq!(scan_like_a_clean_one(&homes, &mut cache).len(), 2);

  std::fs::write(&path, line("m3")).expect("a shorter log");
  assert_eq!(scan_like_a_clean_one(&homes, &mut cache).len(), 1);

  // The same file, longer, but not starting with what was read.
  std::fs::write(&path, line("m4") + &line("m5")).expect("a rewritten log");
  assert_eq!(scan_like_a_clean_one(&homes, &mut cache)[0].key.as_deref(), Some("m4/r1"));

  // Another file moved to the path, as a rotation does.
  let next = home.path().join("next");
  std::fs::write(&next, line("m4") + &line("m5") + &line("m6")).expect("the next log");
  std::fs::rename(&next, &path).expect("the log replaced");
  assert_eq!(scan_like_a_clean_one(&homes, &mut cache).len(), 3);

  std::fs::remove_file(&path).expect("the log removed");
  assert!(scan(&homes, 0, &mut cache).is_empty());
}

#[test]
fn a_reply_repeated_in_another_account_stays_counted_once_as_the_logs_grow() {
  let (first, second) = (tempfile::tempdir().expect("a folder"), tempfile::tempdir().expect("a folder"));
  let paths = [log_path(first.path(), "projects/demo", "a.jsonl"), log_path(second.path(), "projects/demo", "b.jsonl")];
  let homes = [(Agent("claude"), first.path().to_path_buf()), (Agent("claude"), second.path().to_path_buf())];
  let mut cache = Cache::default();
  for id in ["m1", "m2"] {
    for path in &paths {
      append(path, &(claude_line(id, "claude-sonnet-5-6", 1) + "\n"));
      scan_like_a_clean_one(&homes, &mut cache);
    }
  }
  assert_eq!(scan(&homes, 0, &mut cache).len(), 2);
}

/// A reply of one token at this time.
fn reply_at(at: u64) -> Entry {
  let tokens = Tokens { input: 1, ..Tokens::default() };
  Entry { at, agent: Agent("claude"), model: "unknown".into(), session: "session".into(), tokens, key: None, incomplete: false, helper: None }
}

/// One day is the last 24 hours; a longer period starts at midnight of its first day, so that it holds whole calendar days.
#[test]
fn a_period_starts_a_day_back_or_at_midnight() {
  let zone = jiff::tz::TimeZone::UTC;
  // 2023-11-14 22:13:20 UTC.
  let now = 1_700_000_000;
  let midnight = 1_699_920_000;
  assert_eq!(period_start(1, now, &zone), now - 86_400);
  assert_eq!(period_start(7, now, &zone), midnight - 6 * 86_400);
  let entries: Vec<Entry> = [now - 60, midnight - 6 * 86_400, midnight - 6 * 86_400 - 1].into_iter().map(reply_at).collect();
  assert_eq!(period_report(&entries, 7, now, &zone).total.tokens.total(), 2);
  assert_eq!(period_report(&entries, 1, now, &zone).total.tokens.total(), 1);
  assert_eq!(period_report(&entries, 30, now, &zone).total.tokens.total(), 3);
}

/// Each home keeps its own replies in the order of the homes, and one that two logs hold counts once, for the first.
#[test]
fn tells_the_replies_of_each_home_apart() {
  let folder = tempfile::tempdir().unwrap();
  let homes: Vec<_> = ["first", "second", "empty"].into_iter().map(|name| (Agent("claude"), folder.path().join(name))).collect();
  for (home, ids) in [(0, vec!["a"]), (1, vec!["a", "b"])] {
    let project = homes[home].1.join("projects/sample");
    std::fs::create_dir_all(&project).unwrap();
    let lines: Vec<String> = ids.into_iter().map(|id| claude_line(id, "claude-test", 1)).collect();
    std::fs::write(project.join("session.jsonl"), lines.join("\n") + "\n").unwrap();
  }
  let scanned = scan_homes(&homes, 0, &mut Cache::default());
  assert_eq!(scanned.iter().map(Vec::len).collect::<Vec<_>>(), [1, 1, 0]);
  assert_eq!(scan(&homes, 0, &mut Cache::default()).len(), 2);
}
