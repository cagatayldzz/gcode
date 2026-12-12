//! Lists and shows the issues of a repository from the command line, with the account that is connected in the app for its host, so that
//! what the Issues panel shows can be read without a browser and without another tool. It only reads: nothing is opened, closed or edited.

use serde_json::Value;
use std::path::{Path, PathBuf};
use ws_hosting::{repository_api_path, repository_request, Accounts, Connection, Provider, RepoRef};
use ws_storage::ProfileList;

/// The text printed for `help` and for a command that is not understood.
const USAGE: &str = "Usage:
  issues list [--state open|closed|all] [--repo PATH] [--json]   the issues of the repository of PATH (the current folder)
  issues show NUMBER [--repo PATH] [--json]                      one issue with its text

The account connected in the app for the repository's host (Settings → Accounts) is used. Pull requests are not listed.
GitHub and GitLab are supported.";

/// How many issues one request asks for: the most GitHub gives. Longer lists are cut here and the output says so.
const PAGE: usize = 100;

/// One issue, with what the Issues panel shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
  /// The number in the repository (`#50`).
  pub number: u64,
  /// The title.
  pub title: String,
  /// Whether it is open.
  pub open: bool,
  /// The login of whoever opened it.
  pub author: String,
  /// The names of its labels.
  pub labels: Vec<String>,
  /// When it was opened, as the service says it (`2026-12-12T18:42:29Z`).
  pub created: String,
  /// The text of the issue; empty when it has none.
  pub body: String,
}

impl Issue {
  /// The issue as JSON, for `--json`.
  pub fn to_json(&self) -> Value {
    serde_json::json!({
      "number": self.number,
      "title": self.title,
      "state": if self.open { "open" } else { "closed" },
      "author": self.author,
      "labels": self.labels,
      "created": self.created,
      "body": self.body,
    })
  }
}

/// The issue in one answer of a service; `None` for what is not an issue (a pull request, which GitHub lists among them).
pub fn parse_issue(provider: Provider, item: &Value) -> Option<Issue> {
  let text = |value: Option<&Value>| value.and_then(Value::as_str).unwrap_or_default().to_string();
  match provider {
    Provider::GitHub => {
      if item.get("pull_request").is_some() {
        return None;
      }
      Some(Issue {
        number: item.get("number")?.as_u64()?,
        title: text(item.get("title")),
        open: item.get("state").and_then(Value::as_str) == Some("open"),
        author: text(item.pointer("/user/login")),
        labels: item.get("labels")?.as_array()?.iter().filter_map(|label| label.get("name").and_then(Value::as_str)).map(str::to_string).collect(),
        created: text(item.get("created_at")),
        body: text(item.get("body")),
      })
    }
    Provider::GitLab => Some(Issue {
      number: item.get("iid")?.as_u64()?,
      title: text(item.get("title")),
      open: item.get("state").and_then(Value::as_str) == Some("opened"),
      author: text(item.pointer("/author/username")),
      labels: item.get("labels")?.as_array()?.iter().filter_map(Value::as_str).map(str::to_string).collect(),
      created: text(item.get("created_at")),
      body: text(item.get("description")),
    }),
    // Work items of Azure DevOps are read with queries the app's script builds; they are not offered here.
    Provider::AzureDevOps => None,
  }
}

/// The issues in a list answer, newest first as the service gives them.
pub fn parse_issues(provider: Provider, answer: &Value) -> Vec<Issue> {
  answer.as_array().into_iter().flatten().filter_map(|item| parse_issue(provider, item)).collect()
}

/// The path of the list request, continuing the repository's API path. `state` is `open`, `closed` or `all`.
pub fn list_path(provider: Provider, repository: &RepoRef, state: &str) -> Result<String, String> {
  let prefix = repository_api_path(provider, repository).ok_or("This service does not offer issues here yet.")?;
  match provider {
    Provider::GitHub => Ok(format!("{prefix}/issues?state={state}&sort=created&direction=desc&per_page={PAGE}")),
    // GitLab calls an open issue `opened`.
    Provider::GitLab => {
      Ok(format!("{prefix}/issues?state={}&order_by=created_at&sort=desc&per_page={PAGE}", if state == "open" { "opened" } else { state }))
    }
    Provider::AzureDevOps => Err("Azure DevOps work items are not offered by this command yet.".into()),
  }
}

/// The issues of `repository` in `state` (`open`, `closed` or `all`).
pub fn list(connection: &Connection, repository: &RepoRef, state: &str) -> Result<Vec<Issue>, String> {
  let path = list_path(connection.account.provider, repository, state)?;
  let answer = repository_request(connection, repository, "GET", &path, None)?;
  Ok(parse_issues(connection.account.provider, &answer))
}

/// One issue of `repository` by its number.
pub fn show(connection: &Connection, repository: &RepoRef, number: u64) -> Result<Issue, String> {
  let prefix = repository_api_path(connection.account.provider, repository).ok_or("This service does not offer issues here yet.")?;
  if connection.account.provider == Provider::AzureDevOps {
    return Err("Azure DevOps work items are not offered by this command yet.".into());
  }
  let answer = repository_request(connection, repository, "GET", &format!("{prefix}/issues/{number}"), None)?;
  parse_issue(connection.account.provider, &answer).ok_or_else(|| format!("#{number} is not an issue (a pull request?)."))
}

/// The list as lines of text: number, state, title, labels and author, separated by tabs.
pub fn format_list(issues: &[Issue]) -> String {
  issues
    .iter()
    .map(|issue| {
      format!("#{}\t{}\t{}\t{}\t{}\n", issue.number, if issue.open { "open" } else { "closed" }, issue.title, issue.labels.join(","), issue.author)
    })
    .collect()
}

/// One issue as text: its title line, its labels and author, then its text.
pub fn format_issue(issue: &Issue) -> String {
  let state = if issue.open { "open" } else { "closed" };
  let mut text = format!("#{} {} ({state})\n", issue.number, issue.title);
  text.push_str(&format!(
    "by {} on {} · labels: {}\n",
    issue.author,
    issue.created,
    if issue.labels.is_empty() { "none".into() } else { issue.labels.join(", ") }
  ));
  if !issue.body.trim().is_empty() {
    text.push('\n');
    text.push_str(issue.body.trim_end());
    text.push('\n');
  }
  text
}

/// Takes `--flag VALUE` out of `args` and returns the value.
fn take_value(args: &mut Vec<String>, flag: &str) -> Result<Option<String>, String> {
  let Some(position) = args.iter().position(|arg| arg == flag) else { return Ok(None) };
  if position + 1 >= args.len() {
    return Err(format!("{flag} needs a value"));
  }
  let value = args.remove(position + 1);
  args.remove(position);
  Ok(Some(value))
}

/// Takes a switch with no value out of `args`; whether it was there.
fn take_switch(args: &mut Vec<String>, flag: &str) -> bool {
  let before = args.len();
  args.retain(|arg| arg != flag);
  args.len() != before
}

/// The account and repository for a folder: the folder's remote, and the account of the last used profile that serves its host.
fn connect(folder: &Path) -> Result<(Connection, RepoRef), String> {
  let url = ws_git::remote_url(folder).ok_or_else(|| format!("{} has no Git remote.", folder.display()))?;
  let profile = ProfileList::load(&ProfileList::default_path()).last_used();
  let accounts = Accounts::load_in(&profile.accounts_path(), profile.keychain_namespace());
  accounts
    .for_remote(&url, &accounts.keychain())
    .ok_or_else(|| format!("No connected account (with a token) serves {url}: connect it in Settings → Accounts."))
}

/// Runs the issues commands for `args` (without the word `issues`) and returns the exit status.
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
  let Some(verb) = (!args.is_empty()).then(|| args.remove(0)) else {
    println!("{USAGE}");
    return Ok(2);
  };
  if verb == "help" {
    println!("{USAGE}");
    return Ok(0);
  }
  let folder = PathBuf::from(take_value(&mut args, "--repo")?.unwrap_or_else(|| ".".into()));
  let json = take_switch(&mut args, "--json");
  match verb.as_str() {
    "list" => {
      let state = take_value(&mut args, "--state")?.unwrap_or_else(|| "open".into());
      if !matches!(state.as_str(), "open" | "closed" | "all") {
        return Err("--state is open, closed or all".into());
      }
      let (connection, repository) = connect(&folder)?;
      let issues = list(&connection, &repository, &state)?;
      if json {
        println!("{}", Value::Array(issues.iter().map(Issue::to_json).collect()));
      } else {
        print!("{}", format_list(&issues));
        if issues.len() >= PAGE {
          eprintln!("note: the list is cut at {PAGE} issues.");
        }
      }
      Ok(0)
    }
    "show" => {
      let [number] = args.as_slice() else { return Err("show needs a NUMBER".into()) };
      let number: u64 = number.trim_start_matches('#').parse().map_err(|_| "the NUMBER is not a number".to_string())?;
      let (connection, repository) = connect(&folder)?;
      let issue = show(&connection, &repository, number)?;
      if json {
        println!("{}", issue.to_json());
      } else {
        print!("{}", format_issue(&issue));
      }
      Ok(0)
    }
    _ => {
      println!("{USAGE}");
      Ok(2)
    }
  }
}
