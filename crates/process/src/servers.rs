//! The local servers this app's own programs are running: what `lsof` says listens, among the processes the app started.

use crate::{run, Invocation};
use std::{
  collections::{BTreeMap, HashMap, HashSet},
  path::{Path, PathBuf},
  time::Duration,
};

/// The longest a look at the system may take; a slower answer is not worth waiting for.
const LOOK: Duration = Duration::from_secs(4);

/// A program listening on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
  pub port: u16,
  /// The program's name, such as `node`.
  pub program: String,
  /// It may be stopped from the list: see [`may_stop`].
  pub stoppable: bool,
  /// A stop was asked for and it has not gone yet.
  pub stopping: bool,
}

/// How long a server is given to end by itself before it is forced to.
const GRACE: Duration = Duration::from_secs(3);

/// Programs that are assistants: one that listens is part of a running conversation, which stopping it would end.
const ASSISTANTS: [&str; 8] = ["claude", "codex", "gemini", "opencode", "aider", "copilot", "cursor-agent", "amp"];

/// The most letters of a program's name `lsof` reports.
const NAME_LETTERS: usize = 9;

/// Whether a listening process may be stopped: the app's own direct children are assistants and shells, so only what those
/// started qualifies, and never a program that is an assistant.
pub fn may_stop(process: u32, program: &str, table: &str, root: u32) -> bool {
  let direct = table.lines().any(|line| {
    let mut words = line.split_whitespace().map(str::parse::<u32>);
    matches!((words.next(), words.next()), (Some(Ok(child)), Some(Ok(parent))) if child == process && parent == root)
  });
  let assistant = ASSISTANTS.iter().any(|name| *name == program || (program.len() >= NAME_LETTERS && name.starts_with(program)));
  !direct && !assistant && descendants(table, root).contains(&process)
}

/// Asks the system a question; an answer that does not come is an empty one.
fn ask(program: &str, arguments: &[&str]) -> String {
  let invocation = Invocation::new(program).args(arguments.iter().copied()).timeout(LOOK).label("Look for local servers").routine();
  run(&invocation, None).map(|output| output.stdout).unwrap_or_default()
}

/// The listening sockets of the app's own processes that work inside `folder`, each as its process, program and port, with the
/// table of processes they were found in.
fn own_sockets(folder: &Path) -> (Vec<(u32, String, u16)>, String) {
  // The processes come first, so that `lsof` looks only at the app's own. Scanning every socket of the system takes several times
  // as long, and this look repeats every few seconds.
  let table = ask("ps", &["-axo", "pid=,ppid="]);
  let ours = descendants(&table, std::process::id());
  if ours.is_empty() {
    return Default::default();
  }
  let ids = ours.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
  // `-a` requires both conditions: one of these processes and a listening TCP socket. A process that ended meanwhile is skipped.
  let mut sockets = parse_sockets(&ask("lsof", &["-nP", "-a", "-p", &ids, "-iTCP", "-sTCP:LISTEN", "-Fpcn"]));
  if sockets.is_empty() {
    return Default::default();
  }
  // Which of them work in this project: another project's server belongs on that project's card.
  let processes = sockets.iter().map(|(process, ..)| process.to_string()).collect::<Vec<_>>().join(",");
  let folders = parse_folders(&ask("lsof", &["-a", "-d", "cwd", "-Fpn", "-p", &processes]));
  sockets.retain(|(process, ..)| folders.get(process).is_some_and(|works| works.starts_with(folder)));
  (sockets, table)
}

/// The servers started from this app, in its terminals or by its assistants, that work inside `folder`; the lowest port first.
/// Blocks for the time the system takes to answer. A system without `lsof` has none to show.
pub fn listening(folder: &Path) -> Vec<Server> {
  let (sockets, table) = own_sockets(folder);
  let found: BTreeMap<u16, (u32, String)> = sockets.into_iter().map(|(process, program, port)| (port, (process, program))).collect();
  found
    .into_iter()
    .map(|(port, (process, program))| {
      let stoppable = may_stop(process, &program, &table, std::process::id());
      Server { port, program, stoppable, stopping: false }
    })
    .collect()
}

/// Ends the server on `port` in `folder`: asks its process to end and forces it when it has not after a moment. It looks again
/// before doing so, since the port and the process may have changed hands since the list was read. Blocks while it waits.
pub fn stop_server(folder: &Path, port: u16) -> Result<(), String> {
  let (sockets, table) = own_sockets(folder);
  let targets: HashSet<u32> = sockets
    .into_iter()
    .filter(|(process, program, found)| *found == port && may_stop(*process, program, &table, std::process::id()))
    .map(|(process, ..)| process)
    .collect();
  if targets.is_empty() {
    return Err(format!("No server this app may stop listens on port {port}."));
  }
  let signal = |name: &str, process: u32| {
    let invocation = Invocation::new("kill").args([name, &process.to_string()]).timeout(LOOK).label("Stop a local server");
    run(&invocation, None).is_ok_and(|output| output.success)
  };
  let running = |process: &u32| signal("-0", *process);
  for process in &targets {
    signal("-TERM", *process);
  }
  let asked = std::time::Instant::now();
  while targets.iter().any(running) && asked.elapsed() < GRACE {
    std::thread::sleep(Duration::from_millis(100));
  }
  for process in targets.iter().filter(|process| running(process)) {
    if !signal("-KILL", *process) && running(process) {
      return Err(format!("The server on port {port} could not be stopped."));
    }
  }
  Ok(())
}

/// Each listening socket as its process, the program's name and the port, from the field output of `lsof -Fpcn`.
pub fn parse_sockets(text: &str) -> Vec<(u32, String, u16)> {
  let (mut process, mut program) = (0, String::new());
  let mut found = Vec::new();
  for line in text.lines() {
    let value = line.get(1..).unwrap_or_default();
    match line.chars().next() {
      Some('p') => process = value.parse().unwrap_or_default(),
      Some('c') => program = value.to_string(),
      Some('n') => {
        if let Some(port) = value.rsplit_once(':').and_then(|(_, port)| port.parse().ok()) {
          found.push((process, program.clone(), port));
        }
      }
      _ => {}
    }
  }
  found
}

/// The working folder of each process, from the field output of `lsof -d cwd -Fpn`.
pub fn parse_folders(text: &str) -> HashMap<u32, PathBuf> {
  let mut process = 0;
  let mut found = HashMap::new();
  for line in text.lines() {
    let value = line.get(1..).unwrap_or_default();
    match line.chars().next() {
      Some('p') => process = value.parse().unwrap_or_default(),
      Some('n') => {
        found.insert(process, PathBuf::from(value));
      }
      _ => {}
    }
  }
  found
}

/// The processes that descend from `root`, from lines of a process and its parent.
pub fn descendants(table: &str, root: u32) -> HashSet<u32> {
  let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
  for line in table.lines() {
    let mut words = line.split_whitespace().map(str::parse::<u32>);
    if let (Some(Ok(process)), Some(Ok(parent))) = (words.next(), words.next()) {
      children.entry(parent).or_default().push(process);
    }
  }
  let mut found = HashSet::new();
  let mut open = vec![root];
  while let Some(parent) = open.pop() {
    for child in children.get(&parent).into_iter().flatten() {
      if found.insert(*child) {
        open.push(*child);
      }
    }
  }
  found
}
