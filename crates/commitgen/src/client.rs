//! Generates commit messages through an OpenAI-compatible service, including rate-limit handling and oversized diffs.

use super::{estimate_tokens, parse_message, shorten_files, split_diff, system_prompt, Config, Message};
use serde_json::{json, Value};
use std::time::Duration;

/// The tokens kept free for the instructions and the answer in each request.
const RESERVED_TOKENS: usize = 1_000;

/// Build the chat completions URL from the configured service address.
fn endpoint(config: &Config) -> String {
  let base = config.api_url.trim().trim_end_matches('/');
  match base {
    "" => "https://api.openai.com/v1/chat/completions".into(),
    base if base.ends_with("/chat/completions") => base.into(),
    base => format!("{base}/chat/completions"),
  }
}

/// How often a request that the service turned away for a moment (a rate limit, an overloaded server) is sent again.
const ATTEMPTS: usize = 5;

/// The longest the service may ask to be left alone before the request is sent again; asking for more is reported instead.
const LONGEST_WAIT: Duration = Duration::from_secs(20);

/// Why a request failed, and whether the service said when to try again.
struct Failure {
  message: String,
  wait: Option<Duration>,
}

impl Failure {
  /// Represent a provider failure that carries no retry delay.
  fn plain(message: impl Into<String>) -> Self {
    Self { message: message.into(), wait: None }
  }
}

/// How long the service asks to wait: the `Retry-After` header (seconds), else the "try again in 37ms" / "in 1.5s" its message carries.
pub(crate) fn asked_wait(header: Option<&str>, detail: &str) -> Option<Duration> {
  if let Some(seconds) = header.and_then(|value| value.trim().parse::<f64>().ok()).filter(|seconds| seconds.is_finite() && *seconds >= 0.) {
    return Some(Duration::from_secs_f64(seconds.min(3600.)));
  }
  let rest = detail.split("try again in ").nth(1)?;
  let number: String = rest.chars().take_while(|character| character.is_ascii_digit() || *character == '.').collect();
  let value: f64 = number.parse().ok()?;
  let unit = rest[number.len()..].trim_start();
  let seconds = if unit.starts_with("ms") {
    value / 1000.
  } else if unit.starts_with('s') {
    value
  } else if unit.starts_with('m') {
    value * 60.
  } else {
    return None;
  };
  Some(Duration::from_secs_f64(seconds.clamp(0., 3600.)))
}

/// One request to the chat API; the answer's text. A request the service turns away for a moment is sent again after the time it asks
/// for (a little longer each time when it names none), so a busy minute does not end in an error.
fn complete(config: &Config, system: &str, user: &str) -> Result<String, String> {
  let mut attempt = 0;
  loop {
    attempt += 1;
    match complete_once(config, system, user) {
      Ok(text) => return Ok(text),
      Err(Failure { message, wait: Some(asked) }) if attempt < ATTEMPTS => {
        let wait = asked.max(Duration::from_millis(250 * (1 << attempt)));
        if wait > LONGEST_WAIT {
          return Err(format!("{message} Try again in {} seconds.", wait.as_secs()));
        }
        std::thread::sleep(wait);
      }
      Err(failure) => return Err(failure.message),
    }
  }
}

/// Time one provider attempt and log its status and text lengths.
fn complete_once(config: &Config, system: &str, user: &str) -> Result<String, Failure> {
  ws_activity::timed(
    "http",
    || format!("POST {} model={} prompt={} chars", endpoint(config), config.model, system.len() + user.len()),
    || complete_untimed(config, system, user),
    |result| match result {
      Ok(text) => format!("ok, answer {} chars", text.len()),
      Err(error) => format!("failed: {}", error.message),
    },
  )
}

/// Send the request, decode the provider's answer, and report retry timing for transient failures.
fn complete_untimed(config: &Config, system: &str, user: &str) -> Result<String, Failure> {
  let agent = ws_hosting::transport::agent(Duration::from_secs(90));
  let body = json!({
    "model": config.model,
    "messages": [{"role": "system", "content": system}, {"role": "user", "content": user}],
  });
  let mut headers: Vec<(&str, String)> = Vec::new();
  if !config.api_key.is_empty() {
    headers.push(("Authorization", format!("Bearer {}", config.api_key)));
  }
  // The diff and the key go only over https (or to this computer), and a redirect never carries them to another host.
  let mut response = ws_hosting::transport::send(&agent, "POST", &endpoint(config), &headers, Some(&body))
    .map_err(|error| Failure::plain(format!("Could not reach the commit message service: {error}")))?;
  let status = response.status().as_u16();
  let retry_after = response.headers().get("retry-after").and_then(|value| value.to_str().ok()).map(str::to_owned);
  let text = response.body_mut().read_to_string().map_err(|error| Failure::plain(format!("Could not read the answer: {error}")))?;
  let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
  if status != 200 {
    let detail = value["error"]["message"].as_str().unwrap_or("");
    let wait = matches!(status, 429 | 502 | 503 | 504).then(|| asked_wait(retry_after.as_deref(), detail).unwrap_or_default());
    let message = match status {
      401 => "The API key was rejected. Check it in the commit message settings.".to_string(),
      429 => format!("The service is rate limiting requests or the quota is used up. {detail}").trim().into(),
      _ => format!("The service answered with HTTP {status}. {detail}").trim().into(),
    };
    return Err(Failure { message, wait });
  }
  value["choices"][0]["message"]["content"]
    .as_str()
    .map(str::to_owned)
    .filter(|content| !content.trim().is_empty())
    .ok_or_else(|| Failure::plain("The service sent no commit message."))
}

/// Writes a commit message for `diff` (a unified diff). A diff larger than the configured limit is split per file, each part
/// is summarized, and the summaries are merged into one message in a last request. Blocking: call it off the interface thread.
///
/// Likely credentials in the diff (keys, tokens, private keys, the content of `.env` files) are hidden before anything is sent: the
/// service never needs their values. The interface shows [`scan_diff`] to the user first so they can review or exclude files.
pub fn generate(config: &Config, instructions: &str, diff: &str) -> Result<Message, String> {
  if diff.trim().is_empty() {
    return Err("There are no changes to describe.".into());
  }
  if config.needs_api_key() {
    return Err("Add your API key in the commit message settings first.".into());
  }
  // Refuse an address that would send the diff or the key in the clear before any work is done.
  ws_hosting::transport::check_endpoint(&endpoint(config)).map_err(|error| format!("The commit message service address is not allowed. {error}"))?;
  let system = system_prompt(config, instructions);
  // The scan is repeated here, not trusted from the caller: this is the last step before the network.
  let found = ws_activity::scan_diff(diff).len();
  let safe_diff = ws_activity::redact_diff(diff);
  if found > 0 {
    ws_activity::record("http", || format!("hid {found} likely credentials in the diff before sending it"));
  }
  let answer = generate_openai(config, &system, &safe_diff)?;
  let message = parse_message(&answer, config.one_line);
  if message.summary.is_empty() {
    return Err("The service sent no commit message.".into());
  }
  Ok(message)
}

/// More requests than this and the diff is shortened per file first: a message for a thousand files does not need every line.
const MAX_PARTS: usize = 4;
const SHORT_FILE_LINES: usize = 40;

/// Summarize oversized patches in parts before asking for the final commit message.
fn generate_openai(config: &Config, system: &str, diff: &str) -> Result<String, String> {
  let budget = (config.max_input_tokens as usize).saturating_sub(estimate_tokens(system) + RESERVED_TOKENS).max(RESERVED_TOKENS);
  let mut parts = split_diff(diff, budget);
  if parts.len() > MAX_PARTS {
    parts = split_diff(&shorten_files(diff, SHORT_FILE_LINES), budget);
  }
  if let [only] = parts.as_slice() {
    return complete(config, system, only);
  }
  // The parts do not depend on each other, so they are summarized at the same time.
  let summaries = std::thread::scope(|scope| {
    let handles: Vec<_> = parts.iter().map(|part| scope.spawn(|| complete(config, system, part))).collect();
    handles.into_iter().map(|handle| handle.join().unwrap_or_else(|_| Err("The request stopped unexpectedly.".into()))).collect::<Result<Vec<_>, _>>()
  })?;
  let merge = format!("These commit messages describe parts of one change. Merge them into a single commit message:\n\n{}", summaries.join("\n\n"));
  complete(config, system, &merge)
}
