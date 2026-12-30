//! The commands of the command line tool: list, add, categorize, describe, rename and remove secrets, and run a program with them.

use crate::{
  accounts::KeychainStore,
  secrets::{files_directory, Kind, Secrets},
};
use std::{
  io::{BufRead as _, IsTerminal as _},
  path::PathBuf,
  process::Command,
};

/// The usage text printed for `help` and for a command that is not understood.
const USAGE: &str = "Usage:
  secrets list [--category NAME]
  secrets set NAME [--category NAME] [--file PATH]   the value is read from standard input (a line) unless --file is given
  secrets describe NAME TEXT                         say what a secret is for (empty text removes it)
  secrets category NAME CATEGORY                     move a secret to a category (empty text removes it)
  secrets rename NAME NEW_NAME                       keep the content and the category under another name
  secrets remove NAME
  secrets env [--category NAME]                      print export lines for a shell: eval \"$(tool secrets env)\"
  secrets run [--category NAME] -- COMMAND [ARGS]    run a program with the secrets as environment variables";

/// Where the list of secrets is kept.
fn list_path() -> PathBuf {
  ws_storage::data_file(&ws_storage::data_dir(), "secrets.json")
}

/// Takes `--category NAME` out of `args` and returns the name.
fn take_category(args: &mut Vec<String>) -> Result<Option<String>, String> {
  let Some(position) = args.iter().position(|arg| arg == "--category") else { return Ok(None) };
  if position + 1 >= args.len() {
    return Err("--category needs a name".into());
  }
  let name = args.remove(position + 1);
  args.remove(position);
  Ok(Some(name))
}

/// A value in single quotes for a POSIX shell.
fn shell_quote(value: &str) -> String {
  format!("'{}'", value.replace('\'', "'\\''"))
}

/// Runs the tool for `args` (without the program name) and returns the exit status.
pub fn run(args: Vec<String>) -> i32 {
  match command(args) {
    Ok(status) => status,
    Err(message) => {
      eprintln!("error: {message}");
      1
    }
  }
}

/// The commands, each returning its exit status or an error message.
fn command(args: Vec<String>) -> Result<i32, String> {
  let mut args = args;
  if args.first().map(String::as_str) != Some("secrets") {
    println!("{USAGE}");
    return Ok(if args.is_empty() || args[0] == "help" { 0 } else { 2 });
  }
  args.remove(0);
  let Some(verb) = (!args.is_empty()).then(|| args.remove(0)) else {
    println!("{USAGE}");
    return Ok(2);
  };
  let path = list_path();
  let mut secrets = Secrets::load(&path);
  match verb.as_str() {
    "list" => {
      let category = take_category(&mut args)?;
      for item in secrets.items.iter().filter(|item| category.as_ref().is_none_or(|wanted| *wanted == item.category)) {
        let kind = if matches!(item.kind, Kind::File { .. }) { "file" } else { "text" };
        println!("{}\t{}\t{}\t{}", item.name, kind, item.category, item.description);
      }
      Ok(0)
    }
    "set" => {
      let category = take_category(&mut args)?;
      let file = args.iter().position(|arg| arg == "--file").map(|position| {
        let value = args.get(position + 1).cloned();
        args.drain(position..(position + 2).min(args.len()));
        value
      });
      let [name] = args.as_slice() else { return Err("set needs a NAME".into()) };
      // An existing secret keeps its category unless a new one is given.
      let category = category.or_else(|| secrets.items.iter().find(|item| &item.name == name).map(|item| item.category.clone())).unwrap_or_default();
      match file {
        Some(Some(file)) => secrets.set_file(name, &category, &PathBuf::from(file))?,
        Some(None) => return Err("--file needs a path".into()),
        None => {
          if std::io::stdin().is_terminal() {
            eprintln!("Value for {name} (it is shown while you type):");
          }
          let mut value = String::new();
          std::io::stdin().lock().read_line(&mut value).map_err(|error| error.to_string())?;
          secrets.set(name, &category, value.trim_end_matches(['\n', '\r']))?;
        }
      }
      Ok(0)
    }
    "category" => {
      let [name, category] = args.as_slice() else { return Err("category needs a NAME and a CATEGORY".into()) };
      if !secrets.items.iter().any(|item| &item.name == name) {
        return Err(format!("no secret named {name}"));
      }
      secrets.set_category(name, category)?;
      Ok(0)
    }
    "describe" => {
      let [name, description] = args.as_slice() else { return Err("describe needs a NAME and a TEXT".into()) };
      secrets.set_description(name, description)?;
      Ok(0)
    }
    "rename" => {
      let [old, new] = args.as_slice() else { return Err("rename needs a NAME and a NEW_NAME".into()) };
      secrets.rename(old, new)?;
      Ok(0)
    }
    "remove" => {
      let [name] = args.as_slice() else { return Err("remove needs a NAME".into()) };
      secrets.remove(name)?;
      Ok(0)
    }
    "env" | "run" => {
      let category = take_category(&mut args)?;
      let entries: Vec<_> = secrets
        .values_in(&KeychainStore::new(Some("secret".into())), &files_directory(&path))
        .into_iter()
        .filter(|entry| category.as_ref().is_none_or(|wanted| *wanted == entry.category))
        .collect();
      if verb == "env" {
        for entry in entries {
          println!("export {}={}", entry.name, shell_quote(&entry.value));
        }
        return Ok(0);
      }
      // Everything after `--` is the program and its arguments.
      let split = args.iter().position(|arg| arg == "--").ok_or("run needs -- before the command")?;
      let program: Vec<String> = args.split_off(split + 1);
      let [name, rest @ ..] = program.as_slice() else { return Err("run needs a command after --".into()) };
      let status = Command::new(name).args(rest).envs(entries.into_iter().map(|entry| (entry.name, entry.value))).status();
      match status {
        Ok(status) => Ok(status.code().unwrap_or(1)),
        Err(error) => Err(format!("could not start {name}: {error}")),
      }
    }
    _ => {
      println!("{USAGE}");
      Ok(2)
    }
  }
}
