//! What the assistants have used, read from the session logs they keep on this computer: tokens per reply, and what they would cost
//! at list prices. Nothing is sent anywhere, and no message text is kept.

use crate::{log_file::LogFile, provider, Helper, Purpose};
use serde::Deserialize;
use serde_json::Value;
use std::{
  collections::{BTreeMap, HashMap, HashSet},
  path::{Path, PathBuf},
  sync::OnceLock,
  time::{SystemTime, UNIX_EPOCH},
};

/// The list prices, in dollars per million tokens. They change, so they are kept in a file of their own.
const PRICES: &str = include_str!("prices.json");

/// An assistant whose logs can be read, by the id of its adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Agent(pub &'static str);

/// The tokens of one reply or of many. `input` is what was not served from a cache; `thinking` is a part of `output`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tokens {
  pub input: u64,
  pub cache_write: u64,
  /// The part of `cache_write` that is kept for an hour, which costs more.
  pub cache_write_long: u64,
  pub cache_read: u64,
  pub output: u64,
  pub thinking: u64,
}

impl Tokens {
  /// Everything that was processed; the parts of other fields are not counted twice.
  pub fn total(&self) -> u64 {
    self.input + self.cache_write + self.cache_read + self.output
  }

  /// Adds another count to this one.
  fn add(&mut self, other: &Tokens) {
    self.input += other.input;
    self.cache_write += other.cache_write;
    self.cache_write_long += other.cache_write_long;
    self.cache_read += other.cache_read;
    self.output += other.output;
    self.thinking += other.thinking;
  }
}

/// One reply as its log tells it.
#[derive(Clone, Debug)]
pub struct Entry {
  /// Seconds since 1970.
  pub at: u64,
  pub agent: Agent,
  pub model: String,
  pub session: String,
  pub tokens: Tokens,
  /// What names this reply in every log that repeats it, so that a resumed session is not counted twice.
  pub key: Option<String>,
  /// The record left out part of its usage, so `tokens` is only what is known and never a verified total.
  pub incomplete: bool,
  /// Set for a request the app made in the background, which comes from its own ledger rather than a session log.
  pub helper: Option<Helper>,
}

/// One line of the price list. The `long_` prices apply to a prompt over `long_over` tokens.
#[derive(Clone, Debug, Deserialize)]
struct Price {
  model: String,
  input: f64,
  write: f64,
  write_long: f64,
  read: f64,
  output: f64,
  #[serde(default)]
  long_over: u64,
  #[serde(default)]
  long_input: f64,
  #[serde(default)]
  long_write: f64,
  #[serde(default)]
  long_write_long: f64,
  #[serde(default)]
  long_read: f64,
  #[serde(default)]
  long_output: f64,
}

/// What tokens would cost at list prices, in dollars, by kind; `saved` is what reading from the cache did not cost.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cost {
  pub input: f64,
  pub cache_write: f64,
  pub cache_read: f64,
  pub output: f64,
  pub saved: f64,
}

impl Cost {
  /// What would be paid.
  pub fn total(&self) -> f64 {
    self.input + self.cache_write + self.cache_read + self.output
  }

  /// Adds another cost to this one.
  fn add(&mut self, other: &Cost) {
    self.input += other.input;
    self.cache_write += other.cache_write;
    self.cache_read += other.cache_read;
    self.output += other.output;
    self.saved += other.saved;
  }
}

/// The price of a model: its own line, or that of the name before a trailing date. An unknown model has no price, never a guess.
fn price(model: &str) -> Option<&'static Price> {
  static LIST: OnceLock<Vec<Price>> = OnceLock::new();
  let list = LIST.get_or_init(|| serde_json::from_str(PRICES).unwrap_or_default());
  list.iter().find(|price| {
    model.strip_prefix(price.model.as_str()).is_some_and(|rest| {
      rest.is_empty() || rest.strip_prefix('-').is_some_and(|date| date.len() >= 8 && date.bytes().all(|byte| byte.is_ascii_digit()))
    })
  })
}

/// What one reply would cost; `None` for a model without a price.
pub fn cost(entry: &Entry) -> Option<Cost> {
  let price = price(&entry.model)?;
  let tokens = entry.tokens;
  let prompt = tokens.input + tokens.cache_write + tokens.cache_read;
  let long = price.long_over > 0 && prompt > price.long_over;
  let pick = |short: f64, long_price: f64| if long { long_price } else { short };
  let part = |count: u64, per_million: f64| count as f64 * per_million / 1_000_000.;
  let input = pick(price.input, price.long_input);
  let read = pick(price.read, price.long_read);
  Some(Cost {
    input: part(tokens.input, input),
    cache_write: part(tokens.cache_write - tokens.cache_write_long.min(tokens.cache_write), pick(price.write, price.long_write))
      + part(tokens.cache_write_long.min(tokens.cache_write), pick(price.write_long, price.long_write_long)),
    cache_read: part(tokens.cache_read, read),
    output: part(tokens.output, pick(price.output, price.long_output)),
    saved: part(tokens.cache_read, input - read),
  })
}

/// Seconds since 1970 of a time such as `2026-12-22T12:33:38.123Z`, which the logs write in UTC.
pub fn parse_time(text: &str) -> Option<u64> {
  let number = |from: usize, to: usize| text.get(from..to)?.parse::<i64>().ok();
  let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
  let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
  // Days since 1970 of a date, counting years from March so that the leap day comes last.
  let year = if month <= 2 { year - 1 } else { year };
  let era = year.div_euclid(400);
  let year_of_era = year.rem_euclid(400);
  let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
  let days = era * 146_097 + year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year - 719_468;
  u64::try_from(days * 86_400 + hour * 3_600 + minute * 60 + second).ok()
}

/// A count of a log, zero when it is not there.
fn count(value: &Value, path: &str) -> u64 {
  value.pointer(path).and_then(Value::as_u64).unwrap_or(0)
}

/// What has been read of one log so far: its replies, and what the next line is read against.
#[derive(Default)]
pub struct Reading {
  /// The replies in the order of the log.
  pub(crate) entries: Vec<Entry>,
  /// Where the reply with a key stands in `entries`, so that a later line of it takes its place.
  pub(crate) places: HashMap<String, usize>,
  /// The model the latest turn named, for a program that does not name it with the count.
  model: String,
  /// The latest running total, for a program that tells totals instead of replies. A count never reported stays unknown.
  total: [Option<u64>; 5],
  /// The session the log names itself, which stays with it when the file is copied or renamed.
  id: Option<String>,
  /// A running total that could not be read in full and that no later one has covered yet.
  pub(crate) pending: Option<Entry>,
}

/// What one line of a log says. It is kept apart from [`Reading`] so that a line still being written can be looked at
/// without being taken in.
#[derive(Default)]
pub struct Line {
  pub(crate) entry: Option<Entry>,
  model: Option<String>,
  pub(crate) total: Option<[Option<u64>; 5]>,
  id: Option<String>,
  pub(crate) pending: Option<Entry>,
}

/// Taking lines in, one at a time, so that a log that grew is gone on with instead of read again.
impl Reading {
  /// Takes one line in. A reply already known by its key is replaced, since its last line has the final count.
  pub(crate) fn apply(&mut self, line: Line) {
    if let Some(model) = line.model {
      self.model = model;
    }
    // The first name is the log's own; a later one is history it took over from another session.
    if self.id.is_none() {
      self.id = line.id;
    }
    // A complete total grew by everything since the last complete one, so it covers any that was only partly written.
    if let Some(total) = line.total {
      self.total = total;
      self.pending = None;
    }
    if line.pending.is_some() {
      self.pending = line.pending;
    }
    let Some(entry) = line.entry else { return };
    match entry.key.as_ref().and_then(|key| self.places.get(key).copied()) {
      // A line that says less than the one already read does not take its place.
      Some(at) if entry.incomplete && !self.entries[at].incomplete => {}
      Some(at) => self.entries[at] = entry,
      None => {
        if let Some(key) = &entry.key {
          self.places.insert(key.clone(), self.entries.len());
        }
        self.entries.push(entry);
      }
    }
  }
}

/// Reads all the lines of a log from its start.
fn entries(lines: impl Iterator<Item = String>, session: &str, read: fn(&str, &str, &Reading) -> Line) -> Vec<Entry> {
  let mut reading = Reading::default();
  for line in lines {
    let line = read(&line, session, &reading);
    reading.apply(line);
  }
  reading.entries.extend(reading.pending);
  reading.entries
}

/// The replies of one Claude Code session log. A reply is written once per block of its content, all with the same usage.
pub fn claude_entries(lines: impl Iterator<Item = String>) -> Vec<Entry> {
  entries(lines, "", claude_line)
}

/// One line of a Claude Code log. It names its session itself and stands on its own, so nothing read before it is needed.
pub(crate) fn claude_line(line: &str, _session: &str, _before: &Reading) -> Line {
  // Most lines carry no usage; they are not worth parsing.
  if !line.contains("\"usage\"") {
    return Line::default();
  }
  let Ok(row) = serde_json::from_str::<Value>(line) else { return Line::default() };
  let Some(usage) = row.pointer("/message/usage") else { return Line::default() };
  let text = |path: &str| row.pointer(path).and_then(Value::as_str);
  let (Some(model), Some(at)) = (text("/message/model"), text("/timestamp").and_then(parse_time)) else { return Line::default() };
  // Every reply reports both of these; without one of them the rest is not the whole usage.
  let incomplete = ["/input_tokens", "/output_tokens"].iter().any(|path| usage.pointer(path).and_then(Value::as_u64).is_none());
  let tokens = Tokens {
    input: count(usage, "/input_tokens"),
    cache_write: count(usage, "/cache_creation_input_tokens"),
    cache_write_long: count(usage, "/cache_creation/ephemeral_1h_input_tokens"),
    cache_read: count(usage, "/cache_read_input_tokens"),
    output: count(usage, "/output_tokens"),
    thinking: count(usage, "/output_tokens_details/thinking_tokens"),
  };
  // A message the program wrote itself names no model and used nothing.
  if tokens.total() == 0 && !incomplete {
    return Line::default();
  }
  // The message names a reply; a record without it is still known by the request that made it.
  let key = match (text("/message/id"), text("/requestId")) {
    (Some(id), request) => Some(format!("{id}/{}", request.unwrap_or_default())),
    (None, request) => request.map(|request| format!("/{request}")),
  };
  let session = text("/sessionId").unwrap_or_default().into();
  let entry = Entry { at, agent: Agent("claude"), model: model.into(), session, tokens, key, incomplete, helper: None };
  Line { entry: Some(entry), ..Line::default() }
}

/// The replies of one Codex session log. It tells the running total of the session, so each reply is what the total grew by.
pub fn codex_entries(lines: impl Iterator<Item = String>, session: &str) -> Vec<Entry> {
  entries(lines, session, codex_line)
}

/// One line of a Codex log, read against the model and the total before it.
pub(crate) fn codex_line(line: &str, session: &str, before: &Reading) -> Line {
  if !line.contains("token_count") && !line.contains("turn_context") && !line.contains("session_meta") {
    return Line::default();
  }
  let Ok(row) = serde_json::from_str::<Value>(line) else { return Line::default() };
  let text = |path: &str| row.pointer(path).and_then(Value::as_str);
  match text("/type") {
    Some("turn_context") => return Line { model: text("/payload/model").map(str::to_owned), ..Line::default() },
    Some("session_meta") => return Line { id: text("/payload/id").or_else(|| text("/payload/session_id")).map(str::to_owned), ..Line::default() },
    _ => {}
  }
  let Some(total) = row.pointer("/payload/info/total_token_usage") else { return Line::default() };
  let Some((stamp, at)) = text("/timestamp").and_then(|stamp| Some((stamp, parse_time(stamp)?))) else { return Line::default() };
  let now = ["/input_tokens", "/cached_input_tokens", "/cache_write_input_tokens", "/output_tokens", "/reasoning_output_tokens"]
    .map(|path| total.pointer(path).and_then(Value::as_u64));
  // A copied or rotated log repeats its records word for word, so the session, time and totals name one in any home.
  let id = before.id.as_deref().unwrap_or(session);
  let entry = |tokens: Tokens, key: String, incomplete: bool| Entry {
    at,
    agent: Agent("codex"),
    model: before.model.clone(),
    session: session.into(),
    tokens,
    key: Some(key),
    incomplete,
    helper: None,
  };
  // An omitted count is unknown, not zero: taking it for zero would look like a reset and count the session again. The last
  // complete total stays the one to measure from, so the next complete record counts exactly what this one left out.
  let required = |index: usize| index == 0 || index == 3 || before.total[index].is_some();
  if (0..now.len()).any(|index| required(index) && now[index].is_none()) {
    let pending = entry(Tokens::default(), format!("codex/{id}/{stamp}/partial"), true);
    return Line { pending: Some(pending), ..Line::default() };
  }
  // A total that went down starts over.
  let reset = now.iter().zip(before.total).any(|(now, before)| now.zip(before).is_some_and(|(now, before)| now < before));
  let [input, cached, written, output, thinking] = std::array::from_fn(|index| {
    let from = if reset { 0 } else { before.total[index].unwrap_or(0) };
    now[index].unwrap_or(0).saturating_sub(from)
  });
  // Codex counts what was cached inside the input.
  let tokens =
    Tokens { input: input.saturating_sub(cached + written), cache_write: written, cache_write_long: 0, cache_read: cached, output, thinking };
  let entry = (tokens.total() > 0).then(|| entry(tokens, format!("codex/{id}/{stamp}/{now:?}"), false));
  Line { entry, total: Some(now), ..Line::default() }
}

/// The logs already read, so that reading again only reads what was added to them.
#[derive(Default)]
pub struct Cache {
  files: HashMap<PathBuf, LogFile>,
  bytes_read: u64,
}

impl Cache {
  /// How many bytes of logs were read through this cache, the ones read to check an earlier reading included.
  pub fn bytes_read(&self) -> u64 {
    self.bytes_read
  }
}

/// Every `.jsonl` file under `folder` that changed at or after `since`, with when it changed and how long it is.
fn logs(folder: &Path, since: u64, found: &mut Vec<(PathBuf, SystemTime, u64)>) {
  let Ok(entries) = std::fs::read_dir(folder) else { return };
  for entry in entries.flatten() {
    // A link is not followed, so a folder is never walked twice.
    let Ok(kind) = entry.file_type() else { continue };
    let path = entry.path();
    if kind.is_dir() {
      logs(&path, since, found);
    } else if kind.is_file() && path.extension().is_some_and(|extension| extension == "jsonl") {
      let Ok(metadata) = entry.metadata() else { continue };
      let Ok(modified) = metadata.modified() else { continue };
      if modified.duration_since(UNIX_EPOCH).is_ok_and(|age| age.as_secs() >= since) {
        found.push((path, modified, metadata.len()));
      }
    }
  }
}

/// The replies since `since` in the logs of these sign-in folders (`~/.claude`, `~/.codex` and those of added accounts).
pub fn scan(homes: &[(Agent, PathBuf)], since: u64, cache: &mut Cache) -> Vec<Entry> {
  scan_homes(homes, since, cache).concat()
}

/// Like [`scan`], with the replies of each home apart and in the order of `homes`, so that they can be told by account. A reply
/// that several logs hold counts for the first of them only, as it does in the whole.
pub fn scan_homes(homes: &[(Agent, PathBuf)], since: u64, cache: &mut Cache) -> Vec<Vec<Entry>> {
  scan_logs(homes, since, cache, |_| true)
}

/// Like [`scan`] for the logs of these sessions only. A log names its session in its path, so the others are never opened.
pub fn scan_sessions(homes: &[(Agent, PathBuf)], since: u64, cache: &mut Cache, sessions: &HashSet<String>) -> Vec<Entry> {
  let wanted = |path: &Path| {
    let path = path.to_string_lossy();
    sessions.iter().any(|session| !session.is_empty() && path.contains(session.as_str()))
  };
  scan_logs(homes, since, cache, wanted).concat()
}

/// The replies of the logs that `wanted` picks by their path.
fn scan_logs(homes: &[(Agent, PathBuf)], since: u64, cache: &mut Cache, wanted: impl Fn(&Path) -> bool) -> Vec<Vec<Entry>> {
  let mut scanned: Vec<Vec<Entry>> = Vec::new();
  // Where the reply with a key was put: the home and the place in its list.
  let mut counted: HashMap<String, (usize, usize)> = HashMap::new();
  let mut present = HashSet::new();
  for (agent, home) in homes {
    // Each home has its own list, also an empty one, so that the lists stay in step with the homes.
    scanned.push(Vec::new());
    let at_home = scanned.len() - 1;
    let Some(source) = provider(agent.0).and_then(|provider| provider.logs()) else { continue };
    let mut files = Vec::new();
    for folder in source.folders {
      logs(&home.join(folder), since, &mut files);
    }
    files.retain(|(path, ..)| wanted(path));
    for (path, modified, length) in files {
      present.insert(path.clone());
      let log = cache.files.entry(path.clone()).or_default();
      if !log.is_fresh(modified, length) {
        let session = path.file_stem().unwrap_or_default().to_string_lossy();
        match log.update(&path, &session, source.read) {
          Ok(bytes) => cache.bytes_read += bytes,
          // A reading that stopped half way is not gone on with; the next scan starts over.
          Err(_) => {
            cache.files.remove(&path);
            continue;
          }
        }
      }
      for entry in log.entries().filter(|entry| entry.at >= since) {
        if let Some(key) = &entry.key {
          if let Some((home, place)) = counted.get(key).copied() {
            // A copy that says all of a reply stands in for one that only said part of it.
            if scanned[home][place].incomplete && !entry.incomplete {
              scanned[home][place] = entry.clone();
            }
            continue;
          }
          counted.insert(key.clone(), (at_home, scanned[at_home].len()));
        }
        scanned[at_home].push(entry.clone());
      }
    }
  }
  // A log that was deleted or moved away is forgotten. One this scan only left out, by its age or session, is kept.
  cache.files.retain(|path, _| present.contains(path) || path.exists());
  scanned
}

/// The sum of many replies.
#[derive(Clone, Debug, Default)]
pub struct Sum {
  pub tokens: Tokens,
  pub cost: Cost,
  /// The tokens of models without a price, which `cost` leaves out.
  pub unpriced: u64,
  /// The replies and calls whose usage is not fully known, which makes the figures a lower bound.
  pub unknown: u64,
  sessions: HashSet<String>,
}

impl Sum {
  /// Takes one reply in.
  fn add(&mut self, entry: &Entry) {
    self.tokens.add(&entry.tokens);
    match cost(entry) {
      Some(cost) => self.cost.add(&cost),
      None => self.unpriced += entry.tokens.total(),
    }
    self.unknown += u64::from(entry.incomplete);
    // A background request keeps no session, so it is not counted as one.
    if entry.helper.is_none() {
      self.sessions.insert(entry.session.clone());
    }
  }

  /// Takes another sum in.
  pub fn merge(&mut self, other: &Sum) {
    self.tokens.add(&other.tokens);
    self.cost.add(&other.cost);
    self.unpriced += other.unpriced;
    self.unknown += other.unknown;
    self.sessions.extend(other.sessions.iter().cloned());
  }

  /// How many sessions the replies came from.
  pub fn sessions(&self) -> usize {
    self.sessions.len()
  }
}

/// The replies added up in the ways the usage window shows them.
#[derive(Clone, Debug, Default)]
pub struct Report {
  pub total: Sum,
  pub agents: BTreeMap<Agent, Sum>,
  pub models: BTreeMap<(Agent, String), Sum>,
  /// The replies of each session, so that a costly conversation can be told from the rest. Background requests keep no session
  /// and are counted in `calls`.
  pub by_session: BTreeMap<(Agent, String), Sum>,
  /// One per hour or day of the period, oldest first.
  pub buckets: Vec<BTreeMap<Agent, Sum>>,
  /// The app's background requests by what they were for.
  pub calls: BTreeMap<Purpose, Calls>,
}

/// How many background requests of one purpose were made, and what they used.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Calls {
  pub made: u64,
  /// Those that did not report their usage in full.
  pub unknown: u64,
  pub tokens: u64,
}

/// Adds up the replies that fall in one of `count` buckets; `bucket` says which, and leaves out those outside the period.
pub fn report(entries: &[Entry], count: usize, bucket: impl Fn(u64) -> Option<usize>) -> Report {
  let mut report = Report { buckets: vec![BTreeMap::new(); count], ..Report::default() };
  for entry in entries {
    let Some(at) = bucket(entry.at).filter(|at| *at < count) else { continue };
    report.total.add(entry);
    if let Some(helper) = entry.helper {
      let calls = report.calls.entry(helper.purpose).or_default();
      // A request answered by several models has an entry for each and is still one request.
      calls.made += u64::from(helper.first);
      calls.unknown += u64::from(entry.incomplete);
      calls.tokens += entry.tokens.total();
    }
    // What used nothing that is known has no share to show.
    if entry.tokens.total() == 0 {
      continue;
    }
    report.agents.entry(entry.agent).or_default().add(entry);
    report.models.entry((entry.agent, entry.model.clone())).or_default().add(entry);
    report.buckets[at].entry(entry.agent).or_default().add(entry);
    if entry.helper.is_none() {
      report.by_session.entry((entry.agent, entry.session.clone())).or_default().add(entry);
    }
  }
  report
}

/// When the period of the last `days` days that ends at `now` begins: a day back for one day, else midnight in `zone` of its
/// first calendar day.
pub fn period_start(days: usize, now: u64, zone: &jiff::tz::TimeZone) -> u64 {
  if days <= 1 {
    return now.saturating_sub(86_400);
  }
  let first = || {
    let today = jiff::Timestamp::from_second(i64::try_from(now).ok()?).ok()?.to_zoned_datetime(zone.clone()).date();
    let back = jiff::Span::new().try_days(i64::try_from(days - 1).ok()?).ok()?;
    let midnight = today.checked_sub(back).ok()?.to_zoned_datetime(zone.clone()).ok()?;
    u64::try_from(midnight.timestamp().as_second()).ok()
  };
  first().unwrap_or_else(|| now.saturating_sub(days as u64 * 86_400))
}

/// The replies of the last `days` days: by the hour for one day, else by the calendar day in `zone`. The desktop's page and the
/// phone both add up with this, so that the same period shows the same totals on both.
pub fn period_report(entries: &[Entry], days: usize, now: u64, zone: &jiff::tz::TimeZone) -> Report {
  if days == 1 {
    let since = now.saturating_sub(86_400);
    return report(entries, 24, |at| at.checked_sub(since).map(|age| (age / 3_600) as usize));
  }
  let day = |at: u64| jiff::Timestamp::from_second(i64::try_from(at).ok()?).ok().map(|moment| moment.to_zoned_datetime(zone.clone()).date());
  let today = day(now);
  report(entries, days, |at| {
    let ago = today?.since(day(at)?).ok()?.get_days();
    usize::try_from(ago).ok().and_then(|ago| (days - 1).checked_sub(ago))
  })
}
