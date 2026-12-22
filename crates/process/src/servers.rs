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
}

/// The servers started from this app, in its terminals or by its assistants, that work inside `folder`; the lowest port first.
/// Blocks for the time the system takes to answer. A system without `lsof` has none to show.
pub fn listening(folder: &Path) -> Vec<Server> {
  let ask = |program: &str, arguments: &[&str]| {
    let invocation = Invocation::new(program).args(arguments.iter().copied()).timeout(LOOK).label("Look for local servers").routine();
    run(&invocation, None).map(|output| output.stdout).unwrap_or_default()
  };
  let sockets = parse_sockets(&ask("lsof", &["-nP", "-iTCP", "-sTCP:LISTEN", "-Fpcn"]));
  if sockets.is_empty() {
    return Vec::new();
  }
  let ours = descendants(&ask("ps", &["-axo", "pid=,ppid="]), std::process::id());
  let sockets: Vec<_> = sockets.into_iter().filter(|(process, ..)| ours.contains(process)).collect();
  if sockets.is_empty() {
    return Vec::new();
  }
  // Which of them work in this project: another project's server belongs on that project's card.
  let processes = sockets.iter().map(|(process, ..)| process.to_string()).collect::<Vec<_>>().join(",");
  let folders = parse_folders(&ask("lsof", &["-a", "-d", "cwd", "-Fpn", "-p", &processes]));
  let found: BTreeMap<u16, String> = sockets
    .into_iter()
    .filter(|(process, ..)| folders.get(process).is_some_and(|works| works.starts_with(folder)))
    .map(|(_, program, port)| (port, program))
    .collect();
  found.into_iter().map(|(port, program)| Server { port, program }).collect()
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
