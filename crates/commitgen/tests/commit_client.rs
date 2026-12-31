//! Uses a local HTTP server to exercise provider authentication, request splitting, and retry behavior.

use std::{
  io::{Read, Write},
  net::TcpListener,
  sync::mpsc,
  thread,
};
use ws_commitgen::{generate, generate_metered, generate_with_agent, ApiCall, ApiUsage, Config, Drafts, Source};

/// Answers each connection with the next `(status, body)` and reports the request text it received.
fn serve(answers: Vec<(u16, String)>) -> (String, mpsc::Receiver<String>) {
  let listener = TcpListener::bind("127.0.0.1:0").unwrap();
  let url = format!("http://{}/v1", listener.local_addr().unwrap());
  let (sender, receiver) = mpsc::channel();
  thread::spawn(move || {
    for (status, body) in answers {
      let (mut stream, _) = listener.accept().unwrap();
      let mut request = Vec::new();
      let mut buffer = [0u8; 4096];
      loop {
        let read = stream.read(&mut buffer).unwrap();
        request.extend_from_slice(&buffer[..read]);
        let text = String::from_utf8_lossy(&request).to_string();
        if let Some((head, rest)) = text.split_once("\r\n\r\n") {
          let length = head
            .lines()
            .find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").map(|value| value.trim().parse::<usize>().unwrap()))
            .unwrap_or(0);
          if rest.len() >= length {
            break;
          }
        }
        if read == 0 {
          break;
        }
      }
      let _ = sender.send(String::from_utf8_lossy(&request).to_string());
      let response =
        format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
      stream.write_all(response.as_bytes()).unwrap();
    }
  });
  (url, receiver)
}

fn answer(content: &str) -> (u16, String) {
  (200, serde_json::json!({"choices": [{"message": {"content": content}}]}).to_string())
}

fn config(url: &str) -> Config {
  Config { api_key: "sk-test".into(), api_url: url.into(), ..Config::default() }
}

const DIFF: &str = "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n+hello\n";

#[test]
fn the_diff_is_sent_with_the_key_and_the_answer_becomes_the_message() {
  let (url, requests) = serve(vec![answer("feat: greet the user")]);
  let message = generate(&config(&url), "Be brief.", DIFF).unwrap();
  assert_eq!(message.summary, "feat: greet the user");
  let request = requests.recv().unwrap();
  assert!(request.starts_with("POST /v1/chat/completions"));
  assert!(request.to_ascii_lowercase().contains("authorization: bearer sk-test"));
  assert!(request.contains("gpt-4o-mini"));
  assert!(request.contains("+hello"));
  assert!(request.contains("Be brief."));
}

#[test]
fn a_rejected_key_says_so() {
  let (url, _) = serve(vec![(401, r#"{"error":{"message":"bad key"}}"#.into())]);
  let error = generate(&config(&url), "", DIFF).unwrap_err();
  assert!(error.contains("API key was rejected"), "{error}");
}

#[test]
fn other_failures_carry_the_service_message() {
  let (url, _) = serve(vec![(500, r#"{"error":{"message":"overloaded"}}"#.into())]);
  let error = generate(&config(&url), "", DIFF).unwrap_err();
  assert!(error.contains("HTTP 500") && error.contains("overloaded"), "{error}");
}

#[test]
fn an_answer_without_text_is_an_error() {
  let (url, _) = serve(vec![answer("   ")]);
  assert!(generate(&config(&url), "", DIFF).is_err());
}

#[test]
fn a_large_diff_is_summarized_in_parts_and_merged() {
  let file = |name: &str| format!("diff --git a/{name} b/{name}\n+{}\n", "x".repeat(4000));
  let diff = format!("{}{}", file("a"), file("b"));
  let (url, requests) = serve(vec![answer("feat: part one"), answer("fix: part two"), answer("feat: both parts")]);
  let config = Config { max_input_tokens: 2_200, deep_analysis: true, ..config(&url) };
  let message = generate(&config, "", &diff).unwrap();
  assert_eq!(message.summary, "feat: both parts");
  // Both summaries are requested before the final merge.
  let parts = [requests.recv().unwrap(), requests.recv().unwrap()];
  let merge = requests.recv().unwrap();
  assert!(parts.iter().any(|part| part.contains("a/a") && !part.contains("a/b")));
  assert!(parts.iter().any(|part| part.contains("a/b") && !part.contains("a/a b/a")));
  assert!(merge.contains("feat: part one") && merge.contains("fix: part two"));
}

#[test]
fn no_changes_and_no_key_fail_before_any_request() {
  assert!(generate(&Config { api_key: "k".into(), ..Config::default() }, "", "  ").unwrap_err().contains("no changes"));
  assert!(generate(&Config::default(), "", DIFF).unwrap_err().contains("API key"));
}

#[test]
fn a_rate_limit_that_lasts_a_moment_is_waited_out_and_the_request_sent_again() {
  let limited = (429, r#"{"error":{"message":"Rate limit reached for gpt-4o-mini on tokens per min (TPM). Please try again in 37ms."}}"#.to_string());
  let (url, requests) = serve(vec![limited.clone(), limited, answer("feat: after the wait")]);
  let message = generate(&config(&url), "Be brief.", DIFF).unwrap();
  assert_eq!(message.summary, "feat: after the wait");
  assert_eq!(requests.iter().take(3).count(), 3, "the request was sent three times");
}

#[test]
fn a_rate_limit_that_asks_for_a_long_wait_is_reported_with_the_time() {
  let (url, requests) = serve(vec![(429, r#"{"error":{"message":"Rate limit reached. Please try again in 90s."}}"#.into())]);
  let error = generate(&config(&url), "Be brief.", DIFF).unwrap_err();
  assert!(error.contains("rate limiting") && error.contains("Try again in 90 seconds"), "{error}");
  assert_eq!(requests.iter().take(1).count(), 1, "it did not wait for a minute and a half");
}

/// A credential in the diff never reaches the service, and neither the log nor the error text keeps it.
#[test]
fn credentials_in_the_diff_are_hidden_before_the_request_is_sent() {
  let token = format!("ghp_{}", "aB3dE6gH9jK2mN5pQ8sT1vW4yZ7cF0hJ3kL6");
  let diff = format!("diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1 +1 @@\n+let token = \"{token}\";\n+let name = 1;\n");
  let (url, requests) = serve(vec![answer("feat: add a token")]);
  generate(&config(&url), "Be brief.", &diff).unwrap();
  let request = requests.recv().unwrap();
  assert!(!request.contains(&token), "the value was sent");
  assert!(request.contains("[REDACTED") && request.contains("let name = 1;"), "the rest of the diff is sent");
  let log: Vec<String> = ws_activity::entries().iter().map(|entry| entry.text()).collect();
  assert!(log.iter().all(|line| !line.contains(&token)), "{log:?}");
}

/// A custom service address that would send the diff or the key in the clear, or that is not a web address, is refused before any request.
#[test]
fn an_insecure_or_invalid_service_address_is_refused() {
  for url in ["http://api.example.com/v1", "ftp://example.com/v1", "javascript:alert(1)", "api.example.com/v1", "https://user:pass@example.com/v1"] {
    let error = generate(&config(url), "", DIFF).unwrap_err();
    assert!(error.contains("not allowed"), "{url}: {error}");
    assert!(!error.contains("pass@"), "{error}");
  }
}

/// A local model on the loopback over plain http keeps working. (Redirect handling is covered by the transport tests in `ws-hosting`.)
#[test]
fn a_loopback_model_over_plain_http_keeps_working() {
  let (url, _) = serve(vec![answer("feat: local model")]);
  assert!(url.starts_with("http://127.0.0.1"));
  assert_eq!(generate(&config(&url), "", DIFF).unwrap().summary, "feat: local model");
}

/// A large collection of files uses at most four summaries and a merge, even after per-file shortening.
#[test]
fn oversized_multi_file_diffs_stay_within_the_generation_budget() {
  let diff: String = (0..100).map(|file| format!("diff --git a/{file} b/{file}\n+{}\n", "x".repeat(2_000))).collect();
  let (url, requests) = serve(vec![answer("feat: summarize changes"); 5]);
  let config = Config { max_input_tokens: 1_800, deep_analysis: true, ..config(&url) };
  let (message, truncated) = ws_commitgen::generate_with_status(&config, "", &diff, || false).unwrap();
  assert_eq!(message.summary, "feat: summarize changes");
  assert!(truncated);
  assert_eq!(requests.try_iter().count(), 5);
}

/// Cancelling a job during rate-limit backoff prevents sending the patch again.
#[test]
fn cancelling_during_backoff_stops_retries() {
  let (url, requests) = serve(vec![(429, r#"{"error":{"message":"Please try again in 5s."}}"#.into())]);
  let error = ws_commitgen::generate_with_status(&config(&url), "", DIFF, || requests.try_recv().is_ok()).unwrap_err();
  assert!(error.contains("cancelled"), "{error}");
}

#[test]
fn an_agent_needs_no_key_and_gets_the_rules_and_the_hidden_diff() {
  let config = Config { source: Source::Agent, ..Config::default() };
  let diff = "diff --git a/a b/a\n--- a/a\n+++ b/a\n@@ -0,0 +1 @@\n+password = \"Zq8vN2xLr5TfW9pK\"\n";
  let mut seen = String::new();
  let (message, truncated) = generate_with_agent(
    &config,
    "",
    diff,
    &Drafts::new(),
    "agent",
    || false,
    |system, request| {
      assert!(system.contains("Conventional Commits"));
      seen = request.to_string();
      Ok("feat: add a setting\n".into())
    },
  )
  .unwrap();
  assert_eq!(message.summary, "feat: add a setting");
  assert!(!truncated);
  assert!(!seen.contains("Zq8vN2xLr5TfW9pK"), "{seen}");
}

#[test]
fn every_request_sent_is_told_with_what_it_used() {
  let used = serde_json::json!({ "id": "resp-1", "model": "served-model", "choices": [{ "message": { "content": "feat: greet" } }],
    "usage": { "prompt_tokens": 100, "completion_tokens": 9, "prompt_tokens_details": { "cached_tokens": 60 } } });
  // A rejected attempt is retried, and each of the two is told apart.
  let (url, _) = serve(vec![(429, r#"{"error":{"message":"try again in 1ms"}}"#.into()), (200, used.to_string())]);
  let mut told = Vec::new();
  generate_metered(&config(&url), "", DIFF, &Drafts::new(), || false, |call| told.push(call)).unwrap();
  let usage = ApiUsage { input: Some(100), cached: Some(60), output: Some(9), reasoning: None };
  let answered = ApiCall::Answered { id: Some("resp-1".into()), model: Some("served-model".into()), usage };
  assert_eq!(told, [ApiCall::Sent, ApiCall::Rejected, ApiCall::Sent, answered]);
}

#[test]
fn a_request_without_reported_usage_is_unknown_not_zero() {
  let (url, _) = serve(vec![answer("feat: greet")]);
  let mut told = Vec::new();
  generate_metered(&config(&url), "", DIFF, &Drafts::new(), || false, |call| told.push(call)).unwrap();
  assert_eq!(told, [ApiCall::Sent, ApiCall::Answered { id: None, model: None, usage: ApiUsage::default() }]);
  // A server error leaves open whether a model ran, so nothing more is told.
  let (url, _) = serve(vec![(500, "{}".into())]);
  let mut told = Vec::new();
  assert!(generate_metered(&config(&url), "", DIFF, &Drafts::new(), || false, |call| told.push(call)).is_err());
  assert_eq!(told, [ApiCall::Sent]);
}

/// A diff over the limit goes out in one request by default, with every file either shown or named as left out.
#[test]
fn a_large_diff_is_compacted_into_one_request_without_consent_to_split() {
  let diff: String = (0..100).map(|file| format!("diff --git a/{file} b/{file}\n+{}\n", "x".repeat(2_000))).collect();
  let (url, requests) = serve(vec![answer("feat: summarize changes"); 5]);
  let config = Config { max_input_tokens: 2_200, ..config(&url) };
  let (_, truncated) = ws_commitgen::generate_with_status(&config, "", &diff, || false).unwrap();
  assert!(truncated);
  let sent: Vec<String> = requests.try_iter().collect();
  assert_eq!(sent.len(), 1);
  assert!(sent[0].contains("files left out:"), "{}", sent[0]);
}

#[test]
fn a_request_limits_what_the_model_may_write() {
  let (url, requests) = serve(vec![answer("feat: greet")]);
  generate(&config(&url), "", DIFF).unwrap();
  assert!(requests.recv().unwrap().replace(' ', "").contains("\"max_tokens\":2048"));
  // A service that only takes the newer name refuses before running anything, and is asked once more with it.
  let refused = (400, r#"{"error":{"message":"Unsupported parameter: use 'max_completion_tokens' instead."}}"#.to_string());
  let (url, requests) = serve(vec![refused, answer("feat: greet")]);
  generate(&config(&url), "", DIFF).unwrap();
  let sent: Vec<String> = requests.try_iter().collect();
  assert_eq!(sent.len(), 2);
  assert!(sent[1].contains("max_completion_tokens"));
}

#[test]
fn a_used_up_quota_is_not_asked_again() {
  let spent = r#"{"error":{"code":"insufficient_quota","message":"You exceeded your current quota."}}"#;
  let (url, requests) = serve(vec![(429, spent.into()), answer("feat: never")]);
  let error = generate(&config(&url), "", DIFF).unwrap_err();
  assert!(error.contains("quota"), "{error}");
  assert_eq!(requests.try_iter().count(), 1);
}

#[test]
fn a_gateway_failure_is_not_repeated_and_is_not_called_free() {
  for status in [502, 503, 504] {
    let (url, requests) = serve(vec![(status, "{}".into()), answer("feat: never")]);
    let error = generate(&config(&url), "", DIFF).unwrap_err();
    assert!(error.contains("may still have run"), "{error}");
    assert_eq!(requests.try_iter().count(), 1);
  }
}

/// Asks through one store of drafts and reports the message.
fn draft(config: &Config, instructions: &str, diff: &str, drafts: &Drafts) -> Result<String, String> {
  generate_metered(config, instructions, diff, drafts, || false, |_| {}).map(|(message, _)| message.summary)
}

#[test]
fn a_repeated_question_is_answered_from_the_draft_until_something_changes() {
  let answers = ["one", "two", "three", "four", "five"].map(|word| answer(&format!("feat: {word}")));
  let (url, requests) = serve(answers.to_vec());
  let (drafts, config) = (Drafts::new(), config(&url));
  assert_eq!(draft(&config, "", DIFF, &drafts).unwrap(), "feat: one");
  assert_eq!(draft(&config, "", DIFF, &drafts).unwrap(), "feat: one");
  assert_eq!(draft(&config, "Be brief.", DIFF, &drafts).unwrap(), "feat: two");
  assert_eq!(draft(&config, "", &format!("{DIFF}+more\n"), &drafts).unwrap(), "feat: three");
  assert_eq!(draft(&Config { model: "other".into(), ..config.clone() }, "", DIFF, &drafts).unwrap(), "feat: four");
  drafts.clear();
  assert_eq!(draft(&config, "", DIFF, &drafts).unwrap(), "feat: five");
  assert_eq!(requests.try_iter().count(), 5);
}

/// The parts of a split diff that were answered are not asked for again when a later one fails.
#[test]
fn a_retry_after_a_failure_asks_only_for_what_is_missing() {
  let file = |name: &str| format!("diff --git a/{name} b/{name}\n+{}\n", "x".repeat(4000));
  let diff = format!("{}{}", file("a"), file("b"));
  let (url, requests) = serve(vec![answer("feat: part one"), (504, "{}".into()), answer("fix: part two"), answer("feat: both parts")]);
  let (drafts, config) = (Drafts::new(), Config { max_input_tokens: 2_200, deep_analysis: true, ..config(&url) });
  assert!(draft(&config, "", &diff, &drafts).is_err());
  assert_eq!(draft(&config, "", &diff, &drafts).unwrap(), "feat: both parts");
  assert_eq!(requests.try_iter().count(), 4);
}

/// An answer that arrives after a cancellation was paid for, so the next try takes it.
#[test]
fn a_late_answer_is_kept_after_a_cancellation() {
  let drafts = Drafts::new();
  let config = Config { source: Source::Agent, ..Config::default() };
  let stopped = std::cell::Cell::new(false);
  let first = generate_with_agent(
    &config,
    "",
    DIFF,
    &drafts,
    "agent",
    || stopped.get(),
    |_, _| {
      stopped.set(true);
      Ok("feat: late".into())
    },
  );
  assert!(first.unwrap_err().contains("cancelled"));
  let (message, _) = generate_with_agent(&config, "", DIFF, &drafts, "agent", || false, |_, _| panic!("asked again")).unwrap();
  assert_eq!(message.summary, "feat: late");
}
