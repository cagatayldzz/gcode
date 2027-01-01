//! What turns used is read from both programs, kept by turn and held against the user's limits.

use ws_conversation::{check_caps, provider, Caps, Conversation, Event, Refusal, Scope, TokenUse, Used};

/// A report of `input` and `output` tokens with the running total `mark`.
fn spent(input: u64, output: u64, mark: Option<u64>) -> Event {
  Event::Spent { used: TokenUse { input, output, ..TokenUse::default() }, mark }
}

/// The end of a turn that went well.
fn finished() -> Event {
  Event::Finished { milliseconds: 1, window: None, error: None, cost: None }
}

/// A conversation with a message under way.
fn asked() -> Conversation {
  let mut conversation = Conversation::new("/p".into(), "/p".into(), "claude");
  conversation.said("hello");
  conversation
}

#[test]
fn claude_reports_the_use_of_each_turn_with_its_result() {
  let line =
    r#"{"type":"result","is_error":false,"usage":{"input_tokens":3,"cache_creation_input_tokens":5,"cache_read_input_tokens":7,"output_tokens":11}}"#;
  let events = provider("claude").unwrap().protocol().unwrap().parse(line);
  let used = TokenUse { input: 3, cache_write: 5, cache_read: 7, output: 11, reasoning: 0 };
  assert_eq!(events.first(), Some(&Event::Spent { used, mark: None }));
  assert_eq!(used.total(), 26);
}

#[test]
fn codex_counts_the_cache_and_the_reasoning_once() {
  let line = r#"{"method":"thread/tokenUsage/updated","params":{"tokenUsage":{"last":{"inputTokens":100,"cachedInputTokens":60,"outputTokens":9,"reasoningOutputTokens":4,"totalTokens":109},"total":{"totalTokens":500}}}}"#;
  let events = provider("codex").unwrap().protocol().unwrap().parse(line);
  let used = TokenUse { input: 40, cache_write: 0, cache_read: 60, output: 9, reasoning: 4 };
  assert!(events.contains(&Event::Spent { used, mark: Some(500) }), "{events:?}");
  assert_eq!(used.total(), 109);
}

#[test]
fn a_turn_adds_up_its_reports_and_a_repeated_one_counts_once() {
  let mut conversation = asked();
  conversation.apply(spent(10, 1, Some(11)));
  conversation.apply(spent(10, 1, Some(11)));
  conversation.apply(spent(20, 2, Some(33)));
  conversation.apply(finished());
  assert_eq!(conversation.used(0, 0), Used { tokens: 33, unknown: false });
  assert_eq!(conversation.spent.len(), 1);
}

#[test]
fn a_turn_that_reported_nothing_is_unknown_until_the_user_goes_on() {
  let mut conversation = asked();
  conversation.apply(finished());
  assert_eq!(conversation.used(0, 0), Used { tokens: 0, unknown: true });
  conversation.accept_unknown();
  assert!(!conversation.used(0, 0).unknown);
}

#[test]
fn a_running_turn_holds_what_was_reserved_for_it() {
  let mut conversation = asked();
  assert_eq!(conversation.used(0, 50).tokens, 50);
  conversation.apply(spent(80, 0, None));
  assert_eq!(conversation.used(0, 50).tokens, 80);
}

#[test]
fn the_narrowest_limit_in_the_way_is_named() {
  let caps = Caps { turn: 100, thread: 1_000, workflow: 5_000 };
  let used = |tokens| Used { tokens, unknown: false };
  assert_eq!(check_caps(caps, 100, 100, used(900), used(4_900)), None);
  assert_eq!(check_caps(caps, 101, 101, used(0), used(0)), Some(Refusal::Over { scope: Scope::Turn, tokens: 101, cap: 100 }));
  assert_eq!(check_caps(caps, 1, 200, used(900), used(0)), Some(Refusal::Over { scope: Scope::Thread, tokens: 1_100, cap: 1_000 }));
  assert_eq!(check_caps(caps, 1, 200, used(0), used(4_900)), Some(Refusal::Over { scope: Scope::Workflow, tokens: 5_100, cap: 5_000 }));
  let unknown = Used { tokens: 0, unknown: true };
  assert_eq!(check_caps(caps, 1, 1, unknown, used(0)), Some(Refusal::Unknown { scope: Scope::Thread }));
  assert_eq!(check_caps(Caps::default(), u64::MAX, u64::MAX, unknown, unknown), None);
}

#[test]
fn what_waits_for_the_next_message_is_measured_without_being_used_up() {
  let mut conversation = asked();
  conversation.apply(finished());
  assert_eq!(conversation.pending_additions().characters(), 0);
  conversation.discard("Discarded.".into(), false);
  let waiting = conversation.pending_additions();
  assert!(waiting.notes > 0, "{waiting:?}");
  assert_eq!(conversation.pending_additions(), waiting);
}
