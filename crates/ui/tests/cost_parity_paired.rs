//! The paired run: the same turns through the app and through the program alone, and what each was charged. It asks a real model
//! and spends the account's quota, so it is ignored, runs only when asked for and is capped. See `docs/cost-parity.md`.

// The window, the recorder and the record of its runs; the gate uses more of them than this does.
#[allow(dead_code)]
#[path = "common/parity.rs"]
mod parity;

use gpui_kit::TestAppContext;
use parity::{Desk, Run};
use serde_json::{json, Map, Value};
use std::{
  collections::{BTreeMap, BTreeSet},
  io::{BufRead, BufReader, Write},
  path::{Path, PathBuf},
  process::{Child, ChildStdin, Command, Stdio},
  sync::mpsc::{channel, Receiver},
  time::{Duration, Instant},
};
use ws_conversation::provider;

/// How long one turn of a real model is waited for.
const PATIENCE: Duration = Duration::from_secs(5 * 60);

/// The most pairs of runs and the most turns of the continuing conversation that can be asked for.
const MOST_RUNS: usize = 5;
const MOST_TURNS: usize = 50;

/// The word the tool call has to find.
const WORD: &str = "marigold";

/// The turns of one conversation. A resumed one is given its second turn by a new process.
struct Scenario {
  name: &'static str,
  turns: usize,
  resumed: bool,
}

/// Where the long message's paste ends and its question begins.
const LONG_ASK: &str = "Ignore the pasted lines and reply with";

/// One turn as it is asked and the word a correct answer holds. The mark keeps one side from being served the other's cache of
/// the messages, and is of the same length for both.
fn prompt(scenario: &str, turn: usize, mark: &str) -> (String, String) {
  let word = format!("{mark}t{turn}");
  match scenario {
    "long" => {
      let text: String = (1..=800).map(|line| format!("line {line} {mark}: the quick brown fox jumps over it\n")).collect();
      (format!("{text}{LONG_ASK} exactly the word {word} and nothing else."), word)
    }
    "tool" => (format!("Read the file word.txt in this folder and reply with the word in it, nothing else. ({word})"), WORD.to_string()),
    _ => (format!("Reply with exactly the word {word} and nothing else."), word),
  }
}

/// A number from the environment, between one and `most`.
fn setting(name: &str, fallback: usize, most: usize) -> usize {
  ws_product::env_var(name).and_then(|value| value.to_str()?.parse().ok()).unwrap_or(fallback).clamp(1, most)
}

/// What one side of one scenario was charged, and how long it took.
#[derive(Default)]
struct Side {
  /// The lines the program printed, one list for each process.
  processes: Vec<Vec<Value>>,
  /// Runs besides the conversation that were given a message.
  helpers: usize,
  turns: usize,
  correct: usize,
  dispatch: Duration,
  first_output: Duration,
  completion: Duration,
}

impl Side {
  /// The figures of this side. Token counts are those of the last result of each process, which hold its totals and include what
  /// the program asked of further models; reasoning is part of the output.
  fn figures(&self) -> BTreeMap<&'static str, f64> {
    let mut figures: BTreeMap<&'static str, f64> = BTreeMap::new();
    let mut requests = BTreeSet::new();
    let mut add = |name, value: f64| *figures.entry(name).or_default() += value;
    for lines in &self.processes {
      requests.extend(lines.iter().filter(|line| line["type"] == "assistant").filter_map(|line| line["message"]["id"].as_str()));
      let Some(last) = lines.iter().rev().find(|line| line["type"] == "result") else { continue };
      add("cost_usd", last["total_cost_usd"].as_f64().unwrap_or(f64::NAN));
      for model in last["modelUsage"].as_object().into_iter().flatten().map(|(_, model)| model) {
        for (name, key) in [
          ("input_tokens", "inputTokens"),
          ("cache_write_tokens", "cacheCreationInputTokens"),
          ("cache_read_tokens", "cacheReadInputTokens"),
          ("output_tokens", "outputTokens"),
        ] {
          add(name, model[key].as_f64().unwrap_or(f64::NAN));
        }
      }
    }
    figures.insert("requests", requests.len() as f64);
    figures.insert("helper_prompts", self.helpers as f64);
    figures.insert("turns", self.turns as f64);
    figures.insert("correct", self.correct as f64);
    // The program alone is written to directly, so only the app has a time to dispatch.
    figures.insert("dispatch_ms", self.dispatch.as_millis() as f64);
    figures.insert("first_output_ms", self.first_output.as_millis() as f64);
    figures.insert("completion_ms", self.completion.as_millis() as f64);
    figures
  }

  /// The models that answered.
  fn models(&self) -> impl Iterator<Item = &String> {
    self.processes.iter().flatten().filter_map(|line| line["modelUsage"].as_object()).flat_map(Map::keys)
  }

  /// Notes whether a finished turn answered what was asked.
  fn judge(&mut self, result: &Value, word: &str) {
    self.turns += 1;
    let right = result["is_error"] == false && result["result"].as_str().is_some_and(|said| said.contains(word));
    self.correct += usize::from(right);
  }
}

/// The lines of an output that are JSON.
fn lines(output: &str) -> Vec<Value> {
  output.lines().filter_map(|line| serde_json::from_str(line).ok()).collect()
}

/// Whether a line is part of the answer, as it streams or whole.
fn answers(line: &Value) -> bool {
  line["type"] == "assistant" || line["event"]["type"] == "content_block_delta"
}

/// The conversation's processes that were given a message with one of these marks, in the order of the first one each was given.
/// One that resumed the session holds only the later ones.
fn processes_of(desk: &Desk, marks: &[String]) -> Vec<Run> {
  let mut found: Vec<(usize, Run)> = desk
    .runs()
    .into_iter()
    .filter_map(|run| {
      let given = run.messages();
      let first = marks.iter().position(|mark| given.iter().any(|message| message.contains(mark.as_str())))?;
      Some((first, run))
    })
    .collect();
  found.sort_by_key(|(first, _)| *first);
  found.into_iter().map(|(_, run)| run).collect()
}

/// The result of each finished turn of these processes.
fn results(runs: &[Run]) -> Vec<Value> {
  runs.iter().flat_map(|run| lines(&run.output)).filter(|line| line["type"] == "result").collect()
}

/// One scenario through the app.
fn through_app(desk: &Desk, cx: &mut TestAppContext, scenario: &Scenario, mark: &str) -> Side {
  desk.new_thread(cx);
  let before: usize = desk.messages().len();
  let (mut side, mut sent) = (Side::default(), Vec::new());
  for turn in 0..scenario.turns {
    if scenario.resumed && turn > 0 {
      // The idle limit ends the process, and the next message resumes the session in another.
      cx.executor().advance_clock(Duration::from_secs(3 * 60));
      parity::draw(cx);
    }
    let (message, word) = prompt(scenario.name, turn, mark);
    // What was there before this turn, so that only what it adds counts.
    let answered = |runs: &[Run]| runs.iter().flat_map(|run| lines(&run.output)).filter(answers).count();
    let before_turn = processes_of(desk, &sent);
    let (answered_before, ended_before) = (answered(&before_turn), results(&before_turn).len());
    let started = Instant::now();
    // The app sends a paste this long as a file the message names, while the program alone is given the text. That difference is
    // the app's own, so it is part of what is measured; only the question is sent as typed.
    match message.split_once(LONG_ASK) {
      Some((pasted, question)) => desk.paste_and_say(cx, pasted, &format!("{LONG_ASK}{question}")),
      None => desk.say(cx, &message),
    }
    // Each message holds this, as written or around a filed paste, and no other does.
    sent.push(format!("{mark}t{turn}"));
    parity::wait(cx, "the message to be given", PATIENCE, |_| processes_of(desk, &sent).iter().flat_map(Run::messages).count() >= sent.len());
    side.dispatch += started.elapsed();
    parity::wait(cx, "the answer to begin", PATIENCE, |_| answered(&processes_of(desk, &sent)) > answered_before);
    side.first_output += started.elapsed();
    parity::wait(cx, "the answer to end", PATIENCE, |_| results(&processes_of(desk, &sent)).len() > ended_before);
    side.completion += started.elapsed();
    parity::wait_for_the_turn_to_end(cx, desk.handle, PATIENCE);
    side.judge(results(&processes_of(desk, &sent)).last().expect("a result"), &word);
  }
  side.processes = processes_of(desk, &sent).iter().map(|run| lines(&run.output)).collect();
  // Every message the app gave any run during this scenario is one of those typed.
  side.helpers = desk.messages().len() - before - sent.len();
  side
}

/// The program on its own, talked to in JSON lines.
struct Direct {
  child: Child,
  input: Option<ChildStdin>,
  output: Receiver<String>,
  lines: Vec<Value>,
}

impl Direct {
  /// Starts it with the options the app has without its additions, which the gate checks.
  fn start(program: &Path, folder: &Path, session: Option<&str>) -> Self {
    let mut command = Command::new(program);
    command.args(parity::words(&parity::assistant("claude")["chat"]));
    if let Some(session) = session {
      command.args(["--resume", session]);
    }
    let mut child = command.current_dir(folder).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("start");
    let mut input = child.stdin.take().expect("a pipe");
    let protocol = provider("claude").and_then(|provider| provider.protocol()).expect("the protocol");
    writeln!(input, "{}", protocol.initialize_line()).expect("write to the program");
    let output = child.stdout.take().expect("a pipe");
    let (sender, receiver) = channel();
    std::thread::spawn(move || {
      for line in BufReader::new(output).lines().map_while(Result::ok) {
        if sender.send(line).is_err() {
          break;
        }
      }
    });
    Self { child, input: Some(input), output: receiver, lines: Vec::new() }
  }

  /// Gives it one message and reads until the turn ends.
  fn turn(&mut self, message: &str, side: &mut Side) -> Value {
    // The name of a submission, which this program's lines do not carry.
    let line = provider("claude").and_then(|provider| provider.protocol()).expect("the protocol").user_line(message, "paired");
    let started = Instant::now();
    writeln!(self.input.as_mut().expect("a pipe"), "{line}").expect("write to the program");
    let mut first = None;
    loop {
      let line = self.output.recv_timeout(PATIENCE.saturating_sub(started.elapsed())).expect("the answer to end");
      let Ok(value) = serde_json::from_str::<Value>(&line) else { continue };
      if answers(&value) {
        first.get_or_insert_with(|| started.elapsed());
      }
      self.lines.push(value.clone());
      if value["type"] == "result" {
        side.first_output += first.unwrap_or_else(|| started.elapsed());
        side.completion += started.elapsed();
        return value;
      }
    }
  }

  /// Ends it and gives what it printed.
  fn end(mut self) -> Vec<Value> {
    drop(self.input.take());
    let _ = self.child.wait();
    std::mem::take(&mut self.lines)
  }
}

impl Drop for Direct {
  /// Ends it also when a check failed on the way.
  fn drop(&mut self) {
    drop(self.input.take());
    let _ = self.child.kill();
    let _ = self.child.wait();
  }
}

/// One scenario through the program alone, in the same folder.
fn through_program(program: &Path, folder: &Path, scenario: &Scenario, mark: &str) -> Side {
  let mut side = Side::default();
  let mut direct = Direct::start(program, folder, None);
  for turn in 0..scenario.turns {
    if scenario.resumed && turn > 0 {
      let session = direct.lines.iter().find_map(|line| line["session_id"].as_str()).expect("a session").to_string();
      let resumed = Direct::start(program, folder, Some(&session));
      side.processes.push(std::mem::replace(&mut direct, resumed).end());
    }
    let (message, word) = prompt(scenario.name, turn, mark);
    let result = direct.turn(&message, &mut side);
    side.judge(&result, &word);
  }
  side.processes.push(direct.end());
  side
}

/// The median, smallest and largest of some ratios.
fn spread(mut ratios: Vec<f64>) -> Value {
  ratios.retain(|ratio| ratio.is_finite());
  ratios.sort_by(f64::total_cmp);
  let (Some(min), Some(max)) = (ratios.first().copied(), ratios.last().copied()) else { return Value::Null };
  let half = ratios.len() / 2;
  let median = if ratios.len() % 2 == 0 { (ratios[half - 1] + ratios[half]) / 2.0 } else { ratios[half] };
  json!({ "median": median, "min": min, "max": max })
}

/// The program to measure: the one named, else the one on the `PATH`.
fn program() -> PathBuf {
  if let Some(program) = ws_product::env_var("PARITY_PROGRAM") {
    return program.into();
  }
  let path = std::env::var_os("PATH").unwrap_or_default();
  std::env::split_paths(&path).map(|folder| folder.join("claude")).find(|program| program.is_file()).expect("`claude` is on the PATH")
}

/// Every scenario through the app and through the program alone, and the ratios of what they were charged.
#[cfg(unix)]
#[gpui_kit::test]
#[ignore = "asks a real model and spends the account's quota; see docs/cost-parity.md"]
fn paired_run_against_the_program(cx: &mut TestAppContext) {
  assert!(ws_product::env_var("PARITY_LIVE").is_some_and(|value| value == "1"), "set {} to 1", ws_product::env_name("PARITY_LIVE"));
  let runs = setting("PARITY_RUNS", 1, MOST_RUNS);
  let scenarios = [
    Scenario { name: "short", turns: 1, resumed: false },
    Scenario { name: "long", turns: 1, resumed: false },
    Scenario { name: "continuing", turns: setting("PARITY_TURNS", 10, MOST_TURNS), resumed: false },
    Scenario { name: "tool", turns: 1, resumed: false },
    Scenario { name: "resumed", turns: 2, resumed: true },
  ];
  let turns: usize = scenarios.iter().map(|scenario| scenario.turns).sum();
  println!("This asks for {} turns: {turns} on each side, {runs} times.", 2 * turns * runs);
  let program = program();
  // The app names its tool servers by its own executable, which here is the test; the built app has to stand in for it.
  let test = std::env::current_exe().expect("the test's path");
  let server = ws_product::env_var("PARITY_TOOL_SERVER")
    .map(PathBuf::from)
    .unwrap_or_else(|| test.ancestors().nth(2).expect("the build folder").join("ws-desktop"));
  // The app's tools are measured only when asked for, as a first start does not have them.
  let tools = ws_product::env_var("PARITY_APP_TOOLS").is_some_and(|value| value == "1");
  assert!(!tools || server.is_file(), "build the app first: cargo build -p ws-desktop");
  let model = ws_product::env_var("PARITY_MODEL").map_or_else(|| "haiku".to_string(), |model| model.to_string_lossy().into_owned());
  // Both sides inherit the model, so neither depends on what the account would pick.
  let variables =
    [("ANTHROPIC_MODEL", model.clone()), ("PARITY_SERVER_FROM", test.display().to_string()), ("PARITY_SERVER_TO", server.display().to_string())];
  let version = Command::new(&program).arg("--version").output().map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string());
  let desk = Desk::open_with(cx, "claude", &program, &variables, |preferences| preferences.app_tools = tools);
  cx.update(|cx| cx.set_global(ws_ui::warm_sessions::IdleLimit(Duration::from_secs(2 * 60))));
  std::fs::write(desk.project().join("word.txt"), format!("{WORD}\n")).expect("write the file the tool reads");
  // Names the two sides apart from those of an earlier run, whose messages may still be cached.
  let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |age| age.as_secs() % 100_000);
  let mut records = Vec::new();
  let mut ratios: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
  let mut models = BTreeSet::new();
  for run in 0..runs {
    for (number, scenario) in scenarios.iter().enumerate() {
      let mark = |side: &str| format!("w{side}{stamp:05}r{run}s{number}");
      // Who goes first is taken in turns, as the second finds the shared prefix in the cache.
      let app_first = (run + number) % 2 == 0;
      let early = (!app_first).then(|| through_program(&program, &desk.project(), scenario, &mark("d")));
      let app = through_app(&desk, cx, scenario, &mark("a"));
      let direct = early.unwrap_or_else(|| through_program(&program, &desk.project(), scenario, &mark("d")));
      models.extend(app.models().chain(direct.models()).cloned());
      let (app, direct) = (app.figures(), direct.figures());
      ratios.entry(scenario.name).or_default().push(app["cost_usd"] / direct["cost_usd"]);
      records.push(json!({ "run": run, "scenario": scenario.name, "app_first": app_first, "app": app, "program": direct }));
    }
  }
  // Numbers, versions and model names only: no message, path or account goes into the report.
  let report = json!({
    "program": version.unwrap_or_default(),
    "model": model,
    "models": models,
    "runs": runs,
    "app_tools": tools,
    "cost_ratio": ratios.into_iter().map(|(name, ratios)| (name.to_string(), spread(ratios))).collect::<Map<_, _>>(),
    "records": records,
  });
  let report = serde_json::to_string_pretty(&report).expect("write the report");
  match ws_product::env_var("PARITY_REPORT") {
    Some(path) => std::fs::write(path, report).expect("save the report"),
    None => println!("{report}"),
  }
}
