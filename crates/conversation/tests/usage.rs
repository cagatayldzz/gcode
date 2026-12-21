//! The usage an agent reports about its account.

use ws_conversation::{parse_claude, parse_codex};

/// The words of `/usage` give both windows, as fractions, with when they start again.
#[test]
fn claude_usage_is_read_from_its_text() {
  let line = r#"{"result":"Current session: 42% used · 3h 57m of 5h · resets Dec 22 at 1:50am\nCurrent week (all models): 34% used · day 3 of 7 · resets Dec 26 at 7pm"}"#;
  let usage = parse_claude(line).unwrap();
  assert_eq!(usage.limits.five_hours.unwrap().used, 0.42);
  assert_eq!(usage.limits.week.unwrap().used, 0.34);
  assert_eq!(usage.five_hours_resets.as_deref(), Some("Dec 22 at 1:50am"));
  assert_eq!(usage.week_resets.as_deref(), Some("Dec 26 at 7pm"));
  assert!(parse_claude(r#"{"result":"Not logged in"}"#).is_none());
}

/// Only the answer to the question is read, and its percentages become fractions.
#[test]
fn codex_usage_is_read_from_its_answer() {
  assert!(parse_codex(r#"{"id":1,"result":{}}"#).is_none());
  let line = r#"{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":25,"resetsAt":100},"secondary":{"usedPercent":7,"resetsAt":200}}}}"#;
  let usage = parse_codex(line).unwrap();
  assert_eq!(usage.limits.five_hours.unwrap().used, 0.25);
  assert_eq!(usage.limits.week.unwrap().resets_at, 200);
}
