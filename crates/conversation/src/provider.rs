//! Everything the app has to know about one assistant program. An assistant is added by writing one adapter here and listing it in
//! [`PROVIDERS`]; its name, icon, options and models stay data in the interface's assistant list.

mod app_server;
mod app_server_protocol;
mod stream_json;

use crate::{Event, Line, Reading, Reply, Request, Usage};
use serde::{Deserialize, Serialize};
use std::{
  ffi::OsString,
  path::{Path, PathBuf},
  process::Command,
};

pub use app_server_protocol::AppServerProtocol;
pub use stream_json::StreamJsonProtocol;

/// Where a conversation is about to be opened, and the session it goes on with.
#[derive(Clone, Copy, Debug)]
pub struct Opening<'a> {
  pub folder: &'a Path,
  pub project: &'a Path,
  pub session: Option<&'a str>,
}

/// Where a program keeps the logs of what it used, and how one of them is read.
#[derive(Clone, Copy)]
pub struct Logs {
  /// The variable that moves the program's folder, and the folder in the home folder without it.
  pub variable: &'static str,
  pub home: &'static str,
  /// The folders below it that hold the logs.
  pub folders: &'static [&'static str],
  /// Reads one line of a log; the second argument is the file's name without its ending, the third what the lines before it said.
  pub read: fn(&str, &str, &Reading) -> Line,
}

/// One model as its program describes it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
  /// The value the program is given to use the model.
  pub name: String,
  /// What the program calls it.
  pub title: String,
  /// The reasoning levels it takes, as the program names them.
  pub efforts: Vec<String>,
  /// The program lists it among the further ones, mostly earlier models.
  pub more: bool,
}

/// How a program is talked to while a conversation runs: what its output means and how it is answered. Starting and resuming
/// are options of the program, which the assistant list names.
pub trait Protocol: Sync + std::fmt::Debug {
  /// The events one line of output carries.
  fn parse(&self, line: &str) -> Vec<Event>;

  /// Whether a line only says that the program is still there, which is no progress of the turn.
  fn is_heartbeat(&self, line: &str) -> bool;

  /// The first line of a process, which asks what it offers.
  fn initialize_line(&self) -> String;

  /// The options the program is started with and the lines written to it before any message, from the options of the
  /// assistant list.
  fn launch(&self, arguments: Vec<String>, _opening: &Opening) -> (Vec<String>, Vec<String>) {
    (arguments, vec![self.initialize_line()])
  }

  /// Whether messages have to wait until the program has named its session.
  fn waits_for_session(&self) -> bool {
    false
  }

  /// Fills into a line, as it is written, what was not known when it was made; `None` drops a line that cannot be addressed.
  fn address(&self, line: String, _session: Option<&str>, _turn: Option<&str>) -> Option<String> {
    Some(line)
  }

  /// A message of the user, under the name of its submission for a program that can keep it.
  fn user_line(&self, message: &str, submission: &str) -> String;

  /// Asks whether the session already has the message of a submission; `None` for a program that cannot tell.
  fn lookup_line(&self, _submission: &str) -> Option<String> {
    None
  }

  /// Asks to stop the turn; `number` tells one request from another.
  fn interrupt_line(&self, number: u64) -> String;

  /// Lets the tool of a permission request run.
  fn allow_line(&self, request: &Request) -> String;

  /// Lets it run and has the program remember what it offered to.
  fn allow_always_line(&self, request: &Request) -> String;

  /// The user's answers to the program's questions.
  fn answers_line(&self, request: &Request, answers: &[(String, String)]) -> String;

  /// Refuses the tool.
  fn deny_line(&self, request: &Request) -> String;

  /// Lets a tool that was held before changing a file go on.
  fn proceed_line(&self, id: &str) -> String;

  /// Turns the held tool down, so that the program reads the file again.
  fn reread_line(&self, id: &str, file: &Path) -> String;

  /// Whether the error says that the program no longer has the session that was to be resumed.
  fn session_lost(&self, error: &str) -> bool;
}

/// One assistant program.
pub trait Provider: Sync {
  /// The id of the assistant in the assistant list.
  fn id(&self) -> &'static str;

  /// How a conversation with it is shown; `None` when it only runs in a terminal.
  fn protocol(&self) -> Option<&'static dyn Protocol> {
    None
  }

  /// What the program reads on its input when asked for its models with the arguments of the assistant list.
  fn models_request(&self) -> Option<&'static str> {
    None
  }

  /// The models in the program's answer; empty when it cannot be read.
  fn models(&self, output: &str) -> Vec<Found>;

  /// The options that resume `session` interactively in a terminal. `options` are those a conversation's process is given,
  /// which the adapter translates where its terminal takes them differently. `None` for a program that cannot.
  fn terminal_arguments(&self, _session: &str, _options: Vec<String>, _opening: &Opening) -> Option<Vec<String>> {
    None
  }

  /// The options that ask for a reasoning level.
  fn effort_arguments(&self, level: &str) -> Vec<String>;

  /// The options that make the program answer how much of its limits are used, without spending any.
  fn usage_arguments(&self) -> Vec<String>;

  /// Runs `command`, which holds [`Self::usage_arguments`], and reads the account's usage from it.
  fn read_usage(&self, command: Command) -> Option<Usage>;

  /// The session logs on this computer that say what was used; `None` for a program that keeps none that can be read.
  fn logs(&self) -> Option<Logs> {
    None
  }

  /// The options that ask one question without keeping a session or using tools, such as for a title; `None` when the program
  /// has no way to.
  fn question_arguments(&self, _question: &str, _system: &str) -> Option<Vec<String>> {
    None
  }

  /// The options that answer one longer request read from the input and print only the answer, without keeping a session or
  /// using tools, such as for a commit message; `None` when the program has no way to. `model` is the one the user chose;
  /// without it the adapter's default writes.
  fn writing_arguments(&self, _system: &str, _model: Option<&str>) -> Option<Vec<String>> {
    None
  }

  /// The model [`Self::writing_arguments`] asks for when none is chosen; `None` leaves it to the program.
  fn default_writing_model(&self) -> Option<&'static str> {
    None
  }

  /// What is written to the input of a program started with [`Self::writing_arguments`].
  fn writing_input(&self, _system: &str, request: &str) -> String {
    request.to_string()
  }

  /// Takes apart what a program started with [`Self::question_arguments`] or [`Self::writing_arguments`] printed. Output in
  /// another form is all words, with unknown usage.
  fn reply(&self, output: &str) -> Reply {
    Reply::plain(output)
  }

  /// Whether the program loads the project's own file of tool servers; one that does not is given the allowed ones of it.
  fn reads_project_servers(&self) -> bool {
    false
  }

  /// The options that keep the project's tool servers named in `blocked` from starting and add the servers in `added`.
  fn tool_server_arguments(&self, _blocked: &[String], _added: &serde_json::Map<String, serde_json::Value>) -> Vec<String> {
    Vec::new()
  }

  /// The variables a conversation's process is given besides the user's own, as name and value.
  fn conversation_environment(&self) -> &'static [(&'static str, &'static str)] {
    &[]
  }

  /// The file that describes a sign-in: that of the account kept in `folder`, or the program's own without one.
  fn sign_in_file(&self, folder: Option<PathBuf>, variable: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf>;

  /// The full name of the person in that file, when it says.
  fn person_name(&self, sign_in: &serde_json::Value) -> Option<String>;

  /// The email and the plan in that file, for an assistant whose status command does not say them.
  fn email_and_plan(&self, _sign_in: &serde_json::Value) -> (Option<String>, Option<String>) {
    (None, None)
  }
}

/// Every assistant the app knows more of than how to start it in a terminal.
pub const PROVIDERS: [&dyn Provider; 2] = [&stream_json::StreamJson, &app_server::AppServer];

/// The adapter of the assistant with this id.
pub fn provider(id: &str) -> Option<&'static dyn Provider> {
  PROVIDERS.into_iter().find(|provider| provider.id() == id)
}

/// The folder an account is kept in: the one given, else the one the variable names, else `fallback` in the home folder.
fn account_folder(folder: Option<PathBuf>, variable: &dyn Fn(&str) -> Option<OsString>, name: &str, fallback: &str) -> Option<PathBuf> {
  folder.or_else(|| variable(name).map(PathBuf::from)).or_else(|| Some(std::env::home_dir()?.join(fallback)))
}

/// Whether a session name can be a word of a command line without being read as an option.
fn usable_session(session: &str) -> bool {
  !session.is_empty() && !session.starts_with('-') && session.chars().all(|one| one.is_ascii_alphanumeric() || "-_".contains(one))
}

/// Keeps only models whose names can be words of a command: the answer of a program is not trusted to be one.
fn usable_only(models: Vec<Found>) -> Vec<Found> {
  let usable =
    |name: &str| !name.is_empty() && !name.starts_with('-') && name.chars().all(|one| one.is_ascii_alphanumeric() || "._:/-[]".contains(one));
  models.into_iter().filter(|model| usable(&model.name) && model.efforts.iter().all(|effort| usable(effort))).collect()
}
