//! Generates commit messages through an OpenAI-compatible service, including rate-limit handling and oversized diffs.

use super::{estimate_tokens, parse_message, shorten_files, split_diff, system_prompt, Config, Message};
use serde_json::{json, Value};
use std::sync::{
  atomic::{AtomicUsize, Ordering},
  Mutex, TryLockError,
};
use std::time::{Duration, Instant};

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

/// Serialize generation across windows so large diffs cannot create a burst of background HTTP calls.
static GENERATION_SLOT: Mutex<()> = Mutex::new(());

/// Cap jobs waiting for the provider as well as the active job.
static PENDING_JOBS: AtomicUsize = AtomicUsize::new(0);

/// Number of generation jobs that can hold a place in the queue.
const JOB_LIMIT: usize = 16;

/// Release a queue reservation when the job completes or fails.
struct QueueReservation;

// Return the reservation on every exit path, including cancellation.
impl Drop for QueueReservation {
  /// Make room for a new job.
  fn drop(&mut self) {
    PENDING_JOBS.fetch_sub(1, Ordering::Relaxed);
  }
}

/// Maximum number of diff summaries before the final merge.
const MAX_PARTS: usize = 4;

/// Maximum number of HTTP requests per job, including retries, redirects and the merge.
const REQUEST_LIMIT: usize = 8;

/// Maximum aggregate prompt bytes, including repeated prompts sent during retries.
const INPUT_LIMIT: usize = 2 * 1024 * 1024;

/// Check cancellation between provider calls and during waits.
fn check_cancelled(cancelled: &impl Fn() -> bool) -> Result<(), String> {
  if cancelled() {
    return Err("Commit message generation was cancelled.".into());
  }
  Ok(())
}

/// Wait in short intervals so cancellation interrupts queueing and retry delays.
fn wait_or_cancel(wait: Duration, cancelled: &impl Fn() -> bool) -> Result<(), String> {
  let until = Instant::now() + wait;
  while let Some(remaining) = until.checked_duration_since(Instant::now()) {
    check_cancelled(cancelled)?;
    std::thread::sleep(remaining.min(Duration::from_millis(50)));
  }
  check_cancelled(cancelled)
}

/// Track the attempts and input remaining for a single job.
struct Budget {
  requests: usize,
  bytes: usize,
}

// Charge each request before sending it, including retries.
impl Budget {
  /// Reserve one attempt and its prompt bytes.
  fn charge(&mut self, bytes: usize) -> Result<(), String> {
    if self.requests == 0 || bytes > self.bytes {
      return Err("Commit message generation reached its request or input limit. Try selecting fewer files.".into());
    }
    self.requests -= 1;
    self.bytes -= bytes;
    Ok(())
  }
}

/// What one request to the chat API used, as its answer says. A count the service leaves out is unknown, not zero.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ApiUsage {
  pub input: Option<u64>,
  /// A part of `input`.
  pub cached: Option<u64>,
  pub output: Option<u64>,
  /// A part of `output`.
  pub reasoning: Option<u64>,
}

/// What a caller is told about each request that goes to the chat API, so that none is missing from its accounting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApiCall {
  /// A prompt is about to be sent. Without an answer later, what it used is unknown.
  Sent,
  Answered {
    /// The service's own name for the response.
    id: Option<String>,
    model: Option<String>,
    usage: ApiUsage,
  },
  /// The service turned the request away before running it, so it used nothing.
  Rejected,
}

/// Why a request failed, and whether the service said when to try again.
struct Failure {
  message: String,
  wait: Option<Duration>,
}

// Provider errors without retry metadata finish the job immediately.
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
fn complete(
  config: &Config,
  system: &str,
  user: &str,
  budget: &mut Budget,
  cancelled: &impl Fn() -> bool,
  meter: &mut dyn FnMut(ApiCall),
) -> Result<String, String> {
  let mut attempt = 0;
  loop {
    // Check cancellation before retrying and give it priority over a late result.
    check_cancelled(cancelled)?;
    attempt += 1;
    match complete_once(config, system, user, budget, cancelled, meter) {
      Ok(text) => {
        check_cancelled(cancelled)?;
        return Ok(text);
      }
      Err(Failure { message, wait: Some(asked) }) if attempt < ATTEMPTS => {
        let wait = asked.max(Duration::from_millis(250 * (1 << attempt)));
        if wait > LONGEST_WAIT {
          return Err(format!("{message} Try again in {} seconds.", wait.as_secs()));
        }
        wait_or_cancel(wait, cancelled)?;
      }
      Err(Failure { message, wait: Some(_) }) => return Err(format!("{message} Retry limit reached.")),
      Err(failure) => return Err(failure.message),
    }
  }
}

/// Time one provider attempt and log its status and text lengths.
fn complete_once(
  config: &Config,
  system: &str,
  user: &str,
  budget: &mut Budget,
  cancelled: &impl Fn() -> bool,
  meter: &mut dyn FnMut(ApiCall),
) -> Result<String, Failure> {
  ws_activity::timed(
    "http",
    || format!("POST {} model={} prompt={} chars", endpoint(config), config.model, system.len() + user.len()),
    || complete_untimed(config, system, user, budget, cancelled, meter),
    |result| match result {
      Ok(text) => format!("ok, answer {} chars", text.len()),
      Err(error) => format!("failed: {}", error.message),
    },
  )
}

/// Send the request, decode the provider's answer, and report retry timing for transient failures.
fn complete_untimed(
  config: &Config,
  system: &str,
  user: &str,
  budget: &mut Budget,
  cancelled: &impl Fn() -> bool,
  meter: &mut dyn FnMut(ApiCall),
) -> Result<String, Failure> {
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
  // A retry or same-origin redirect consumes another request from the same job budget.
  // A redirect repeats the prompt to the same service; it is still one request to the model.
  let mut sent = false;
  let mut response = ws_hosting::transport::send_with_budget(&agent, "POST", &endpoint(config), &headers, Some(&body), |has_prompt| {
    check_cancelled(cancelled)?;
    budget.charge(if has_prompt { system.len() + user.len() } else { 0 })?;
    if has_prompt && !sent {
      sent = true;
      meter(ApiCall::Sent);
    }
    Ok(())
  })
  .map_err(|error| Failure::plain(format!("Could not reach the commit message service: {error}")))?;
  let status = response.status().as_u16();
  let retry_after = response.headers().get("retry-after").and_then(|value| value.to_str().ok()).map(str::to_owned);
  let text = response.body_mut().read_to_string().map_err(|error| Failure::plain(format!("Could not read the answer: {error}")))?;
  let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
  // A client error says that no model ran; a server error leaves that open.
  if (400..500).contains(&status) {
    meter(ApiCall::Rejected);
  }
  if status == 200 {
    let count = |path: &str| value.pointer(path).and_then(Value::as_u64);
    meter(ApiCall::Answered {
      id: value["id"].as_str().map(str::to_owned),
      model: value["model"].as_str().map(str::to_owned),
      usage: ApiUsage {
        input: count("/usage/prompt_tokens"),
        cached: count("/usage/prompt_tokens_details/cached_tokens"),
        output: count("/usage/completion_tokens"),
        reasoning: count("/usage/completion_tokens_details/reasoning_tokens"),
      },
    });
  }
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
  generate_with_status(config, instructions, diff, || false).map(|(message, _)| message)
}

/// Generate a message with cooperative cancellation and report whether any prompt content was omitted.
/// An in-flight blocking HTTP call ends on its response or transport timeout.
pub fn generate_with_status(config: &Config, instructions: &str, diff: &str, cancelled: impl Fn() -> bool) -> Result<(Message, bool), String> {
  generate_metered(config, instructions, diff, cancelled, |_| {})
}

/// Like [`generate_with_status`], and tells `meter` about every request sent, its retries included.
pub fn generate_metered(
  config: &Config,
  instructions: &str,
  diff: &str,
  cancelled: impl Fn() -> bool,
  mut meter: impl FnMut(ApiCall),
) -> Result<(Message, bool), String> {
  check_cancelled(&cancelled)?;
  if config.needs_api_key() && !diff.trim().is_empty() {
    return Err("Add your API key in the commit message settings first.".into());
  }
  // Refuse an address that would send the diff or the key in the clear before any work is done.
  ws_hosting::transport::check_endpoint(&endpoint(config)).map_err(|error| format!("The commit message service address is not allowed. {error}"))?;
  // Every request of one job, retries included, is charged to the same budget.
  let mut budget = Budget { requests: REQUEST_LIMIT, bytes: INPUT_LIMIT };
  write_message(config, instructions, diff, &cancelled, |system, user| complete(config, system, user, &mut budget, &cancelled, &mut meter))
}

/// Like [`generate_with_status`], but every request goes to `ask`, which gets the rules and the request and returns the answer of
/// an AI agent. The diff is hidden, split and merged in the same way; running the agent is the caller's job.
pub fn generate_with_agent(
  config: &Config,
  instructions: &str,
  diff: &str,
  cancelled: impl Fn() -> bool,
  mut ask: impl FnMut(&str, &str) -> Result<String, String>,
) -> Result<(Message, bool), String> {
  write_message(config, instructions, diff, &cancelled, |system, user| {
    check_cancelled(&cancelled)?;
    let answer = ask(system, user);
    // A stop asked for while the agent ran wins over its late answer or its failure.
    check_cancelled(&cancelled)?;
    answer
  })
}

/// The part every source shares: hide credentials, wait for the turn, ask, and read the message from the answer.
fn write_message(
  config: &Config,
  instructions: &str,
  diff: &str,
  cancelled: &impl Fn() -> bool,
  ask: impl FnMut(&str, &str) -> Result<String, String>,
) -> Result<(Message, bool), String> {
  check_cancelled(cancelled)?;
  if diff.trim().is_empty() {
    return Err("There are no changes to describe.".into());
  }
  // Reserve bounded queue space before scanning and retaining large diffs on a background worker.
  let pending = PENDING_JOBS.fetch_add(1, Ordering::Relaxed);
  let _reservation = QueueReservation;
  if pending >= JOB_LIMIT {
    return Err("The commit message generator is busy. Try again in a moment.".into());
  }
  let system = system_prompt(config, instructions);
  // The scan is repeated here, not trusted from the caller: this is the last step before the network.
  let found = ws_activity::scan_diff(diff).len();
  let safe_diff = ws_activity::redact_diff(diff);
  if found > 0 {
    ws_activity::record("http", || format!("hid {found} likely credentials in the diff before sending it"));
  }
  // Keep one job in the provider at a time. Waiting jobs can stop without sending their diff.
  let _slot = loop {
    check_cancelled(cancelled)?;
    match GENERATION_SLOT.try_lock() {
      Ok(slot) => break slot,
      Err(TryLockError::Poisoned(error)) => break error.into_inner(),
      Err(TryLockError::WouldBlock) => wait_or_cancel(Duration::from_millis(50), cancelled)?,
    }
  };
  let (answer, truncated) = summarize(config, &system, &safe_diff, ask)?;
  let message = parse_message(&answer, config.one_line);
  if message.summary.is_empty() {
    return Err("The service sent no commit message.".into());
  }
  Ok((message, truncated))
}

/// Keep at most this many lines per file when the full patch would require too many requests.
const SHORT_FILE_LINES: usize = 40;

/// Summarize a bounded set of patches and merge their summaries in one final request.
fn summarize(config: &Config, system: &str, diff: &str, mut ask: impl FnMut(&str, &str) -> Result<String, String>) -> Result<(String, bool), String> {
  let limit = (config.max_input_tokens as usize).min(128_000);
  let user_tokens = limit.saturating_sub(estimate_tokens(system) + RESERVED_TOKENS);
  if user_tokens < 32 {
    return Err("The instructions leave too little room for the diff. Shorten the instructions or increase the input limit.".into());
  }
  let mut parts = split_diff(diff, user_tokens);
  let mut truncated = parts.iter().map(String::len).sum::<usize>() != diff.len() || parts.iter().any(|part| part.contains("[diff truncated]"));
  if parts.len() > MAX_PARTS {
    truncated = true;
    parts = split_diff(&shorten_files(diff, SHORT_FILE_LINES), user_tokens);
    parts.truncate(MAX_PARTS);
  }
  if let [only] = parts.as_slice() {
    return ask(system, only).map(|answer| (answer, truncated));
  }

  // Summarize sequentially so cancellation stops the remaining requests and only one request uses the provider at a time.
  let summaries = parts.iter().map(|part| ask(system, part)).collect::<Result<Vec<_>, _>>()?;
  let mut merge =
    format!("These commit messages describe parts of one change. Merge them into a single commit message:\n\n{}", summaries.join("\n\n"));
  // Provider replies can be arbitrarily long. Fit them in the same per-request input budget as the diff.
  if let Some((end, _)) = merge.char_indices().nth(user_tokens * 4) {
    merge.truncate(end);
    truncated = true;
  }
  ask(system, &merge).map(|answer| (answer, truncated))
}
