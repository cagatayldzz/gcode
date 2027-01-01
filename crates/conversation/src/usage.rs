//! How much of its five-hour and weekly limits an account has used, asked from the agent's own command without starting a
//! conversation. Claude Code prints it for `/usage`; Codex answers a request of its app server. Neither spends tokens.

use crate::{Limit, Limits};
use serde_json::Value;
use std::{
  io::{BufRead as _, BufReader, Write as _},
  process::{Command, Stdio},
  sync::mpsc,
  time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// How long an agent has to answer.
const WAIT: Duration = Duration::from_secs(30);

/// What Codex is told before and with the question, one request per line.
const CODEX_REQUESTS: &str = include_str!("usage_codex.jsonl");

/// When a window starts again, from the words of Claude Code such as `Dec 26 at 7:59pm (Europe/Istanbul)` or `7pm (UTC)`, in seconds
/// since 1970. A date in another year than the current one names it, as in `Jan 4, 2027 at 3am (UTC)`. A time without a date is
/// the next one after `now`; other words give `None`.
pub fn reset_time(text: &str, now: u64) -> Option<u64> {
  let (when, zone) = text.strip_suffix(')')?.split_once(" (")?;
  let zone = jiff::tz::TimeZone::get(zone).ok()?;
  let today = jiff::Timestamp::from_second(i64::try_from(now).ok()?).ok()?.to_zoned_datetime(zone.clone()).date();
  let (date, time) = match when.split_once(" at ") {
    Some((date, time)) => (Some(date), time),
    None => (None, when),
  };
  let (clock, afternoon) = match time.strip_suffix("pm") {
    Some(clock) => (clock, true),
    None => (time.strip_suffix("am")?, false),
  };
  let (hour, minute) = clock.split_once(':').unwrap_or((clock, "0"));
  let hour: i8 = hour.parse().ok()?;
  if !(1..=12).contains(&hour) {
    return None;
  }
  let hour = hour % 12 + if afternoon { 12 } else { 0 };
  let minute: i8 = minute.parse().ok()?;
  let at = |date: jiff::civil::Date| date.at(hour, minute, 0, 0).to_zoned_datetime(zone.clone()).ok().map(|moment| moment.timestamp().as_second());
  let seconds = match date {
    Some(date) => {
      let (month, day) = date.split_once(' ')?;
      let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"].iter().position(|name| *name == month)?;
      let month = i8::try_from(month + 1).ok()?;
      let date = |year: i16, day: &str| jiff::civil::Date::new(year, month, day.parse().ok()?).ok();
      // A named year is taken as it is; only a date without one has to be placed.
      if let Some((day, year)) = day.split_once(", ") {
        at(date(year.parse().ok()?, day)?)?
      } else {
        let this = at(date(today.year(), day)?)?;
        // A date that is long past is one of next year.
        if this + 86_400 * 30 < i64::try_from(now).ok()? {
          at(date(today.year() + 1, day)?)?
        } else {
          this
        }
      }
    }
    None => {
      let this = at(today)?;
      if this < i64::try_from(now).ok()? {
        at(today.tomorrow().ok()?)?
      } else {
        this
      }
    }
  };
  u64::try_from(seconds).ok()
}

/// How strongly the user is told that a usage window fills up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitAlert {
  /// Half of the window is used: plain information.
  Notice,
  /// Three quarters are used: the user should notice it.
  Warning,
}

// What a reading of a usage window means for the user.
impl Limit {
  /// The share used in whole percent, as it is shown.
  pub fn percent(&self) -> u64 {
    (self.used * 100.).round() as u64
  }

  /// The alert this reading calls for. It follows the shown percentage, so the text and the alert never disagree.
  pub fn alert(&self) -> Option<LimitAlert> {
    match self.percent() {
      75.. => Some(LimitAlert::Warning),
      50.. => Some(LimitAlert::Notice),
      _ => None,
    }
  }
}

/// The two windows of an account, and for an agent that only says it in words, when each starts again.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
  pub limits: Limits,
  pub five_hours_resets: Option<String>,
  pub week_resets: Option<String>,
  /// When the agent answered, in seconds since 1970; 0 when it was never asked.
  pub read_at: u64,
  /// The agent's service refused the sign-in, though the agent may still call itself signed in from what it keeps on disk.
  pub signed_out: bool,
  /// The agent answered the question by calling a model, so its version cannot be asked without spending tokens.
  pub unsupported: bool,
}

impl Usage {
  /// This answer together with what a conversation on the same account `reported` at `reported_at`: for each window the newer
  /// of the two readings that hold at `now`. The higher one is not taken, as a limit the user resets goes down within its
  /// window. An answer may leave the windows out, and then the reports are all there is.
  pub fn with_reported(self, reported: Limits, reported_at: u64, now: u64) -> Self {
    let report_is_newer = reported_at > self.read_at;
    let merge = |answered: Option<Limit>, said: Option<&str>, reported: Option<Limit>| {
      // Claude Code says in words when a window starts over; as a time it can be compared.
      let answered = answered.map(|limit| match limit.resets_at {
        0 => Limit { resets_at: said.and_then(|text| reset_time(text, now)).unwrap_or(0), ..limit },
        _ => limit,
      });
      // A reading of a window that has started over is out of date, however new it is.
      let holds = |limit: &Limit| limit.resets_at == 0 || limit.resets_at > now;
      let (newer, older) = if report_is_newer { (reported, answered) } else { (answered, reported) };
      newer.filter(holds).or_else(|| older.filter(holds))
    };
    let limits = Limits {
      five_hours: merge(self.limits.five_hours, self.five_hours_resets.as_deref(), reported.five_hours),
      week: merge(self.limits.week, self.week_resets.as_deref(), reported.week),
    };
    Self { limits, ..self }
  }
}

/// Reads the answer of `claude -p /usage --output-format json`: a line per window, `Current session: 42% used · … · resets …`.
pub fn parse_claude(line: &str) -> Option<Usage> {
  let value: Value = serde_json::from_str(line).ok()?;
  // `/usage` is answered by the program itself. A version that hands it to the model instead bills the answer, whose words are
  // not figures.
  let spent = |pointer: &str| value.pointer(pointer).and_then(Value::as_f64).is_some_and(|spent| spent > 0.);
  if spent("/total_cost_usd") || spent("/usage/output_tokens") {
    return Some(Usage { unsupported: true, ..Usage::default() });
  }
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
    ..Usage::default()
  })
}

/// Reads the answer of Codex's `account/rateLimits/read`, the request numbered 2; other lines give `None`.
pub fn parse_codex(line: &str) -> Option<Usage> {
  let value: Value = serde_json::from_str(line).ok()?;
  if value.get("id").and_then(Value::as_u64) != Some(2) {
    return None;
  }
  // A revoked or missing sign-in is an answer too: waiting for figures would end in silence.
  if let Some(message) = value.pointer("/error/message").and_then(Value::as_str) {
    let refused = message.contains("401 Unauthorized") || message.contains("authentication required");
    return refused.then(|| Usage { signed_out: true, ..Usage::default() });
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
  // The time of the answer tells it apart from what conversations reported before or after it.
  let read_at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |age| age.as_secs());
  found.map(|usage| Usage { read_at, ..usage })
}
