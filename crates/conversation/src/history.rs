//! What the assistants have used, read from the session logs they keep on this computer: tokens per reply, and what they would cost
//! at list prices. Nothing is sent anywhere, and no message text is kept.

use crate::provider;
use serde::Deserialize;
use serde_json::Value;
use std::{
  collections::{BTreeMap, HashMap, HashSet},
  io::{BufRead as _, BufReader},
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

/// The replies of one Claude Code session log. A reply is written once per block of its content, all with the same usage.
pub fn claude_entries(lines: impl Iterator<Item = String>) -> Vec<Entry> {
  let mut entries: Vec<Entry> = Vec::new();
  let mut seen: HashMap<String, usize> = HashMap::new();
  for line in lines {
    // Most lines carry no usage; they are not worth parsing.
    if !line.contains("\"usage\"") {
      continue;
    }
    let Ok(row) = serde_json::from_str::<Value>(&line) else { continue };
    let Some(usage) = row.pointer("/message/usage") else { continue };
    let text = |path: &str| row.pointer(path).and_then(Value::as_str);
    let (Some(model), Some(at)) = (text("/message/model"), text("/timestamp").and_then(parse_time)) else { continue };
    let tokens = Tokens {
      input: count(usage, "/input_tokens"),
      cache_write: count(usage, "/cache_creation_input_tokens"),
      cache_write_long: count(usage, "/cache_creation/ephemeral_1h_input_tokens"),
      cache_read: count(usage, "/cache_read_input_tokens"),
      output: count(usage, "/output_tokens"),
      thinking: count(usage, "/output_tokens_details/thinking_tokens"),
    };
    // A message the program wrote itself names no model and used nothing.
    if tokens.total() == 0 {
      continue;
    }
    let key = text("/message/id").map(|id| format!("{id}/{}", text("/requestId").unwrap_or_default()));
    let entry = Entry { at, agent: Agent("claude"), model: model.into(), session: text("/sessionId").unwrap_or_default().into(), tokens, key };
    // The last block of a reply has its final count.
    match entry.key.as_ref().and_then(|key| seen.get(key).copied()) {
      Some(at) => entries[at] = entry,
      None => {
        if let Some(key) = &entry.key {
          seen.insert(key.clone(), entries.len());
        }
        entries.push(entry);
      }
    }
  }
  entries
}

/// The replies of one Codex session log. It tells the running total of the session, so each reply is what the total grew by.
pub fn codex_entries(lines: impl Iterator<Item = String>, session: &str) -> Vec<Entry> {
  let mut entries = Vec::new();
  let mut model = String::new();
  let mut before = [0u64; 5];
  for line in lines {
    if !line.contains("token_count") && !line.contains("turn_context") {
      continue;
    }
    let Ok(row) = serde_json::from_str::<Value>(&line) else { continue };
    let kind = row.pointer("/type").and_then(Value::as_str);
    if kind == Some("turn_context") {
      if let Some(named) = row.pointer("/payload/model").and_then(Value::as_str) {
        model = named.into();
      }
      continue;
    }
    let Some(total) = row.pointer("/payload/info/total_token_usage") else { continue };
    let Some(at) = row.pointer("/timestamp").and_then(Value::as_str).and_then(parse_time) else { continue };
    let now = ["/input_tokens", "/cached_input_tokens", "/cache_write_input_tokens", "/output_tokens", "/reasoning_output_tokens"]
      .map(|path| count(total, path));
    // A total that went down starts over.
    if now.iter().zip(before).any(|(now, before)| *now < before) {
      before = [0; 5];
    }
    let [input, cached, written, output, thinking] = std::array::from_fn(|index| now[index] - before[index]);
    before = now;
    // Codex counts what was cached inside the input.
    let tokens =
      Tokens { input: input.saturating_sub(cached + written), cache_write: written, cache_write_long: 0, cache_read: cached, output, thinking };
    if tokens.total() > 0 {
      entries.push(Entry { at, agent: Agent("codex"), model: model.clone(), session: session.into(), tokens, key: None });
    }
  }
  entries
}

/// The logs already read, so that reading again only opens what changed.
#[derive(Default)]
pub struct Cache {
  files: HashMap<PathBuf, (SystemTime, u64, Vec<Entry>)>,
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
  scan_logs(homes, since, cache, |_| true)
}

/// Like [`scan`] for the logs of these sessions only. A log names its session in its path, so the others are never opened.
pub fn scan_sessions(homes: &[(Agent, PathBuf)], since: u64, cache: &mut Cache, sessions: &HashSet<String>) -> Vec<Entry> {
  scan_logs(homes, since, cache, |path| {
    let path = path.to_string_lossy();
    sessions.iter().any(|session| !session.is_empty() && path.contains(session.as_str()))
  })
}

/// The replies of the logs that `wanted` picks by their path.
fn scan_logs(homes: &[(Agent, PathBuf)], since: u64, cache: &mut Cache, wanted: impl Fn(&Path) -> bool) -> Vec<Entry> {
  let mut entries = Vec::new();
  let mut counted = HashSet::new();
  for (agent, home) in homes {
    let Some(source) = provider(agent.0).and_then(|provider| provider.logs()) else { continue };
    let mut files = Vec::new();
    for folder in source.folders {
      logs(&home.join(folder), since, &mut files);
    }
    files.retain(|(path, ..)| wanted(path));
    for (path, modified, length) in files {
      let fresh = cache.files.get(&path).is_some_and(|(at, size, _)| *at == modified && *size == length);
      if !fresh {
        let Ok(file) = std::fs::File::open(&path) else { continue };
        // A line that is not UTF-8 is skipped with the rest of the file left readable.
        let mut lines = BufReader::new(file).split(b'\n').map_while(Result::ok).map(|line| String::from_utf8_lossy(&line).into_owned());
        let read = (source.read)(&mut lines, &path.file_stem().unwrap_or_default().to_string_lossy());
        cache.files.insert(path.clone(), (modified, length, read));
      }
      let Some((_, _, read)) = cache.files.get(&path) else { continue };
      entries.extend(read.iter().filter(|entry| entry.at >= since && entry.key.as_ref().is_none_or(|key| counted.insert(key.clone()))).cloned());
    }
  }
  entries
}

/// The sum of many replies.
#[derive(Clone, Debug, Default)]
pub struct Sum {
  pub tokens: Tokens,
  pub cost: Cost,
  /// The tokens of models without a price, which `cost` leaves out.
  pub unpriced: u64,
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
    self.sessions.insert(entry.session.clone());
  }

  /// Takes another sum in.
  pub fn merge(&mut self, other: &Sum) {
    self.tokens.add(&other.tokens);
    self.cost.add(&other.cost);
    self.unpriced += other.unpriced;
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
  /// One per hour or day of the period, oldest first.
  pub buckets: Vec<BTreeMap<Agent, Sum>>,
}

/// Adds up the replies that fall in one of `count` buckets; `bucket` says which, and leaves out those outside the period.
pub fn report(entries: &[Entry], count: usize, bucket: impl Fn(u64) -> Option<usize>) -> Report {
  let mut report = Report { buckets: vec![BTreeMap::new(); count], ..Report::default() };
  for entry in entries {
    let Some(at) = bucket(entry.at).filter(|at| *at < count) else { continue };
    report.total.add(entry);
    report.agents.entry(entry.agent).or_default().add(entry);
    report.models.entry((entry.agent, entry.model.clone())).or_default().add(entry);
    report.buckets[at].entry(entry.agent).or_default().add(entry);
  }
  report
}
