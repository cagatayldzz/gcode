//! Questions about an account's usage are shared, spaced out after failures and stopped when they would cost tokens.

use std::time::{Duration, Instant};
use ws_conversation::{parse_claude, report, Agent, Entry, Tokens, Usage, UsageRefresh, USAGE_BUSY_AGE, USAGE_IDLE_AGE};

/// Several windows that want the figures at once start one program, and read its answer until it is old.
#[test]
fn several_windows_ask_once() {
  let (mut refresh, start) = (UsageRefresh::default(), Instant::now());
  let asked = (0..3).filter(|_| refresh.claim(start, USAGE_IDLE_AGE, false)).count();
  assert_eq!(asked, 1);
  assert!(!refresh.claim(start, USAGE_IDLE_AGE, true), "a question under way is not doubled, even on request");
  refresh.answered(Some(&Usage::default()));
  assert!(!refresh.claim(start + Duration::from_secs(59), USAGE_BUSY_AGE, false));
  assert!(refresh.claim(start + USAGE_BUSY_AGE, USAGE_BUSY_AGE, false));
}

/// A request of the user does not wait for the last answer to age.
#[test]
fn the_user_can_ask_at_once() {
  let (mut refresh, start) = (UsageRefresh::default(), Instant::now());
  assert!(refresh.claim(start, USAGE_IDLE_AGE, false));
  refresh.answered(Some(&Usage::default()));
  assert!(refresh.claim(start + Duration::from_secs(1), USAGE_IDLE_AGE, true));
}

/// Each unanswered question doubles the wait, up to an hour, and one answer ends that.
#[test]
fn failures_are_repeated_ever_more_rarely() {
  let (mut refresh, mut now) = (UsageRefresh::default(), Instant::now());
  assert!(refresh.claim(now, USAGE_BUSY_AGE, false));
  for wait in [120, 240, 480, 960, 1920, 3600, 3600] {
    refresh.answered(None);
    assert!(!refresh.claim(now + Duration::from_secs(wait - 1), USAGE_BUSY_AGE, false), "{wait}");
    now += Duration::from_secs(wait);
    assert!(refresh.claim(now, USAGE_BUSY_AGE, false), "{wait}");
  }
  refresh.answered(Some(&Usage::default()));
  assert!(refresh.claim(now + USAGE_BUSY_AGE, USAGE_BUSY_AGE, false));
}

/// A window that went away with its question does not keep the account from being asked.
#[test]
fn an_abandoned_question_is_given_up() {
  let (mut refresh, start) = (UsageRefresh::default(), Instant::now());
  assert!(refresh.claim(start, USAGE_BUSY_AGE, false));
  assert!(refresh.claim(start + Duration::from_secs(61), USAGE_BUSY_AGE, true));
}

/// A program that took `/usage` for a prompt is never asked again, also not on request.
#[test]
fn a_question_that_called_a_model_is_not_repeated() {
  let prompted = parse_claude(r#"{"result":"I cannot see your usage.","total_cost_usd":0.01,"usage":{"output_tokens":12}}"#).unwrap();
  assert!(prompted.unsupported);
  assert_eq!(prompted.limits, Default::default(), "what the model wrote is not read as figures");
  let local = parse_claude(r#"{"result":"Current session: 4% used","total_cost_usd":0,"usage":{"output_tokens":0}}"#).unwrap();
  assert!(!local.unsupported);
  let (mut refresh, start) = (UsageRefresh::default(), Instant::now());
  assert!(refresh.claim(start, USAGE_IDLE_AGE, false));
  refresh.answered(Some(&prompted));
  assert!(!refresh.claim(start + Duration::from_secs(86_400), USAGE_IDLE_AGE, true));
}

/// Replies are added up by session, whatever model or period they fall in.
#[test]
fn a_report_adds_up_each_session() {
  let reply = |session: &str, output| Entry {
    at: 0,
    agent: Agent("claude"),
    model: "model".into(),
    session: session.into(),
    tokens: Tokens { output, ..Tokens::default() },
    key: None,
    incomplete: false,
    helper: None,
  };
  let report = report(&[reply("one", 2), reply("one", 3), reply("two", 7)], 1, |_| Some(0));
  let of = |session: &str| report.by_session[&(Agent("claude"), session.to_string())].tokens.total();
  assert_eq!((of("one"), of("two")), (5, 7));
}
