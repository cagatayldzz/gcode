//! How much of its five-hour and weekly limits an account has used, asked from the agent's own command without starting a
//! conversation. Claude Code prints it for `/usage`; Codex answers a request of its app server. Neither spends tokens.

use crate::{Limit, Limits};
use serde_json::Value;
use std::{
  io::{BufRead as _, BufReader, Write as _},
  process::{Command, Stdio},
  sync::mpsc,
  time::{Duration, Instant},
};

/// How long an agent has to answer.
const WAIT: Duration = Duration::from_secs(30);

/// What Codex is told before and with the question, one request per line.
const CODEX_REQUESTS: &str = include_str!("usage_codex.jsonl");

/// The two windows of an account, and for an agent that only says it in words, when each starts again.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
  pub limits: Limits,
  pub five_hours_resets: Option<String>,
  pub week_resets: Option<String>,
}

/// Reads the answer of `claude -p /usage --output-format json`: a line per window, `Current session: 42% used · … · resets …`.
pub fn parse_claude(line: &str) -> Option<Usage> {
  let value: Value = serde_json::from_str(line).ok()?;
  let text = value.get("result")?.as_str()?;
  let window = |title: &str| {
    let rest = text.lines().find_map(|line| line.trim().strip_prefix(title))?;
    let rest = rest.split_once(':')?.1;
    let used: f64 = rest.split_once('%')?.0.trim().parse().ok()?;
    let resets = rest.split('·').find_map(|part| part.trim().strip_prefix("resets ")).map(str::to_owned);
    Some((Limit { used: used / 100., resets_at: 0 }, resets))
  };
  let five = window("Current session");
  let week = window("Current week (all models)");
  (five.is_some() || week.is_some()).then(|| Usage {
    limits: Limits { five_hours: five.as_ref().map(|window| window.0), week: week.as_ref().map(|window| window.0) },
    five_hours_resets: five.and_then(|window| window.1),
    week_resets: week.and_then(|window| window.1),
  })
}

/// Reads the answer of Codex's `account/rateLimits/read`, the request numbered 2; other lines give `None`.
pub fn parse_codex(line: &str) -> Option<Usage> {
  let value: Value = serde_json::from_str(line).ok()?;
  if value.get("id").and_then(Value::as_u64) != Some(2) {
    return None;
  }
  let limits = value.pointer("/result/rateLimits")?;
  let window = |name: &str| {
    let window = limits.get(name)?;
    let used = window.get("usedPercent")?.as_f64()?;
    Some(Limit { used: used / 100., resets_at: window.get("resetsAt").and_then(Value::as_u64).unwrap_or(0) })
  };
  Some(Usage { limits: Limits { five_hours: window("primary"), week: window("secondary") }, ..Usage::default() })
}

/// Asks Claude Code; `command` runs it with the arguments of [`CLAUDE_ARGUMENTS`].
pub fn read_claude(command: Command) -> Option<Usage> {
  ask(command, None, parse_claude)
}

/// The arguments that make Claude Code print its usage and leave no session behind.
pub const CLAUDE_ARGUMENTS: [&str; 5] = ["-p", "/usage", "--output-format", "json", "--no-session-persistence"];

/// Asks Codex; `command` runs it with the argument `app-server`.
pub fn read_codex(command: Command) -> Option<Usage> {
  ask(command, Some(CODEX_REQUESTS), parse_codex)
}

/// Runs `command`, writes `input` to it and gives the first line that `accept` understands. The process is ended afterwards,
/// also when it says nothing in time.
fn ask(mut command: Command, input: Option<&str>, accept: fn(&str) -> Option<Usage>) -> Option<Usage> {
  command.stdout(Stdio::piped()).stderr(Stdio::null()).stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() });
  let mut child = command.spawn().ok()?;
  // The pipe stays open while the answer is awaited: a server ends when it closes.
  let mut pipe = child.stdin.take();
  if let (Some(pipe), Some(input)) = (pipe.as_mut(), input) {
    let _ = pipe.write_all(input.as_bytes());
  }
  let output = child.stdout.take()?;
  let (sender, lines) = mpsc::channel();
  std::thread::spawn(move || {
    for line in BufReader::new(output).lines().map_while(Result::ok) {
      if sender.send(line).is_err() {
        break;
      }
    }
  });
  let deadline = Instant::now() + WAIT;
  let mut found = None;
  while found.is_none() {
    let Ok(line) = lines.recv_timeout(deadline.saturating_duration_since(Instant::now())) else { break };
    found = accept(&line);
  }
  drop(pipe);
  let _ = child.kill();
  let _ = child.wait();
  found
}
