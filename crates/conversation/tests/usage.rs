//! The usage an agent reports about its account.

use ws_conversation::{current_limit, parse_claude, parse_codex, Limit, LimitAlert};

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

/// The alert starts at half of the window and becomes a warning at three quarters, by the percentage that is shown.
#[test]
fn a_limit_alerts_at_half_and_warns_at_three_quarters() {
  let alert = |used| Limit { used, resets_at: 0 }.alert();
  assert_eq!(alert(0.49), None);
  assert_eq!(alert(0.5), Some(LimitAlert::Notice));
  assert_eq!(alert(0.74), Some(LimitAlert::Notice));
  assert_eq!(alert(0.75), Some(LimitAlert::Warning));
  assert_eq!(alert(1.), Some(LimitAlert::Warning));
}

/// A reading of a window that has started over is dropped, even when it is the highest; of the others the highest holds.
#[test]
fn the_current_limit_ignores_a_window_that_is_over() {
  let limit = |used, resets_at| Limit { used, resets_at };
  assert_eq!(current_limit([limit(0.9, 100), limit(0.2, 300), limit(0.3, 0)], 200), Some(limit(0.3, 0)));
  assert_eq!(current_limit([limit(0.9, 100)], 100), None);
}
