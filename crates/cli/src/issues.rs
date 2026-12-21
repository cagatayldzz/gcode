//! The issue commands of the command line tool: everything `gh issue` does, for GitHub, GitLab and Azure Boards, with the account that is
//! connected in the app for the repository's host. Agents and scripts use it instead of the `gh` program, so the token of the app is
//! the only credential involved and the same commands work on every service. The work is done by `ws_tracker`; this module reads the
//! arguments, picks the account and prints what came back.

use serde_json::{json, Value};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use ws_hosting::{repository_api_path, repository_request, Accounts, Connection, Provider, RepoRef};
use ws_storage::ProfileList;
use ws_tracker::{Comment, Edit, Issue, Label, Milestone, NewIssue, Query, Reason, Requester, Service, State, Tracker};

/// The text printed for `help` and for a command that is not understood.
const USAGE: &str = "Usage: issues COMMAND [ARGUMENTS] [--repo PATH] [--json]

Issues of the repository of PATH (the current folder) on GitHub, GitLab or Azure Boards, through the account connected in the app
(Settings → Git accounts). It replaces `gh issue`; no other program or token is needed. Every command takes --repo and --json.

Read
  list [--state open|closed|all] [--assignee USER|none|@me] [--author USER] [--label NAME]... [--milestone TITLE|none]
       [--search TEXT] [--limit N]                 --search takes words and label:, assignee:, author:, milestone: filters
  view NUMBER [--comments]                         one issue with its text, and its conversation with --comments
  assignees                                        who an issue can be assigned to

Change
  create --title TEXT [--body TEXT | --body-file FILE|-] [--label NAME]... [--assignee USER]... [--milestone TITLE] [--type KIND]
  edit NUMBER [--title TEXT] [--body TEXT | --body-file FILE|-] [--add-label NAME]... [--remove-label NAME]...
              [--add-assignee USER]... [--remove-assignee USER]... [--milestone TITLE | --remove-milestone]
  close NUMBER [--reason completed|not-planned|duplicate] [--comment TEXT]     a reason is kept by GitHub only
  reopen NUMBER [--comment TEXT]
  comment NUMBER (--body TEXT | --body-file FILE|-)                            adds a comment
  comment NUMBER --edit ID (--body TEXT | --body-file FILE|-)                  changes the comment with this id (see view --comments --json)
  comment NUMBER --delete ID
  lock NUMBER [--reason off-topic|too-heated|resolved|spam]                     GitHub and GitLab
  unlock NUMBER
  delete NUMBER --yes                                                           GitLab and Azure Boards; GitHub only closes

Labels and milestones
  label list | label create NAME [--color HEX] [--description TEXT] | label delete NAME --yes
  milestone list | milestone create TITLE [--description TEXT] [--due YYYY-MM-DD]
  milestone edit TITLE [--title TEXT] [--description TEXT] [--due YYYY-MM-DD|none]     GitHub and GitLab
  milestone delete TITLE --yes                     its issues stay, without a milestone; GitHub and GitLab

Azure Boards: labels are tags, milestones are iterations, an issue has one assignee and a kind (--type Bug|Task|…).";

/// The repository of a folder with the account that serves it: what the tracker sends its requests through.
pub struct Remote {
  connection: Connection,
  repository: RepoRef,
}

impl Remote {
  /// The remote of `connection` for `repository`.
  pub fn new(connection: Connection, repository: RepoRef) -> Self {
    Self { connection, repository }
  }

  /// The service of the account.
  pub fn service(&self) -> Service {
    match self.connection.account.provider {
      Provider::GitHub => Service::GitHub,
      Provider::GitLab => Service::GitLab,
      Provider::AzureDevOps => Service::AzureDevOps,
    }
  }

  /// The start of every API path of the repository.
  pub fn prefix(&self) -> Result<String, String> {
    repository_api_path(self.connection.account.provider, &self.repository)
      .ok_or_else(|| "This repository has no issues the app can reach.".to_string())
  }
}

impl Requester for Remote {
  /// A request limited to the repository, signed in with the account's token.
  fn request(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
    repository_request(&self.connection, &self.repository, method, path, body).map_err(String::from)
  }
}

/// The issue as JSON, for `--json`.
pub fn issue_json(issue: &Issue) -> Value {
  json!({
    "number": issue.number,
    "title": issue.title,
    "state": if issue.open { "open" } else { "closed" },
    "stateReason": issue.state_reason,
    "locked": issue.locked,
    "author": issue.author,
    "url": issue.url,
    "labels": issue.labels,
    "assignees": issue.assignees,
    "milestone": issue.milestone,
    "kind": issue.kind,
    "comments": issue.comments,
    "created": issue.created,
    "updated": issue.updated,
    "closed": issue.closed,
    "body": issue.body,
  })
}

/// A comment as JSON.
pub fn comment_json(comment: &Comment) -> Value {
  json!({"id": comment.id, "author": comment.author, "created": comment.created, "body": comment.body})
}

/// A label as JSON.
fn label_json(label: &Label) -> Value {
  json!({"name": label.name, "color": label.color, "description": label.description})
}

/// A milestone as JSON.
fn milestone_json(milestone: &Milestone) -> Value {
  json!({"id": milestone.id, "title": milestone.title, "state": if milestone.open { "open" } else { "closed" }, "due": milestone.due, "description": milestone.description})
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

/// One issue as text: its title line, who opened it and what is attached to it, then its text and, when given, its conversation.
pub fn format_issue(issue: &Issue, comments: &[Comment]) -> String {
  let state = if issue.open { "open" } else { "closed" };
  let reason = if issue.state_reason.is_empty() || issue.open { String::new() } else { format!(", {}", issue.state_reason) };
  let mut text = format!("#{} {} ({state}{reason}{})\n", issue.number, issue.title, if issue.locked { ", locked" } else { "" });
  text.push_str(&format!("by {} on {}\n", issue.author, issue.created));
  let none = |list: &[String]| if list.is_empty() { "none".to_string() } else { list.join(", ") };
  text.push_str(&format!("labels: {} · assignees: {}", none(&issue.labels), none(&issue.assignees)));
  if !issue.milestone.is_empty() {
    text.push_str(&format!(" · milestone: {}", issue.milestone));
  }
  if !issue.kind.is_empty() {
    text.push_str(&format!(" · type: {}", issue.kind));
  }
  text.push_str(&format!("\n{}\n", issue.url));
  if !issue.body.trim().is_empty() {
    text.push('\n');
    text.push_str(issue.body.trim_end());
    text.push('\n');
  }
  for comment in comments {
    text.push_str(&format!("\n--- {} commented on {} (comment {})\n{}\n", comment.author, comment.created, comment.id, comment.body.trim_end()));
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

/// Takes every `--flag VALUE` out of `args`; a value may hold several names separated by commas.
fn take_values(args: &mut Vec<String>, flag: &str) -> Result<Vec<String>, String> {
  let mut values = Vec::new();
  while let Some(value) = take_value(args, flag)? {
    values.extend(value.split(',').map(str::trim).filter(|name| !name.is_empty()).map(str::to_string));
  }
  Ok(values)
}

/// Takes a switch with no value out of `args`; whether it was there.
fn take_switch(args: &mut Vec<String>, flag: &str) -> bool {
  let before = args.len();
  args.retain(|arg| arg != flag);
  args.len() != before
}

/// The text of `--body` or of `--body-file` (`-` is the standard input); `None` when neither is given.
fn take_body(args: &mut Vec<String>) -> Result<Option<String>, String> {
  let body = take_value(args, "--body")?;
  let file = take_value(args, "--body-file")?;
  match (body, file) {
    (Some(_), Some(_)) => Err("Give --body or --body-file, not both.".into()),
    (Some(body), None) => Ok(Some(body)),
    (None, Some(file)) if file == "-" => {
      let mut text = String::new();
      std::io::stdin().read_to_string(&mut text).map_err(|error| format!("Could not read the standard input: {error}"))?;
      Ok(Some(text))
    }
    (None, Some(file)) => std::fs::read_to_string(&file).map(Some).map_err(|error| format!("Could not read {file}: {error}")),
    (None, None) => Ok(None),
  }
}

/// The number an issue command works on: the first argument, with or without `#`.
fn take_number(args: &mut Vec<String>, verb: &str) -> Result<u64, String> {
  if args.is_empty() {
    return Err(format!("{verb} needs a NUMBER"));
  }
  let word = args.remove(0);
  word.trim_start_matches('#').parse().map_err(|_| format!("\"{word}\" is not an issue number"))
}

/// Refuses what is left over, so that a mistyped flag is not silently ignored.
fn finish(args: &[String]) -> Result<(), String> {
  match args.first() {
    None => Ok(()),
    Some(extra) => Err(format!("Unexpected \"{extra}\". Run `issues help` for the commands.")),
  }
}

/// The result of a command: what to print, as text or as JSON.
fn show(json: bool, value: Value, text: impl FnOnce() -> String) -> String {
  if json {
    format!("{value}\n")
  } else {
    text()
  }
}

/// A one-line confirmation for a change, with the issue it concerns.
fn done(verb: &str, issue: &Issue) -> String {
  format!("{verb} #{} {}\n{}\n", issue.number, issue.title, issue.url)
}

/// Runs one issue command for `tracker` and returns what it prints. `args` are those after the verb, without `--repo`.
pub fn execute(tracker: &Tracker, verb: &str, mut args: Vec<String>, json: bool) -> Result<String, String> {
  let service = tracker.service();
  match verb {
    "list" => {
      let state = take_value(&mut args, "--state")?.unwrap_or_else(|| "open".into());
      let state = State::parse(&state).ok_or("--state is open, closed or all")?;
      let limit = take_value(&mut args, "--limit")?.map(|limit| limit.parse::<usize>().map_err(|_| "--limit is a number".to_string())).transpose()?;
      let query = Query {
        state,
        assignee: take_value(&mut args, "--assignee")?,
        author: take_value(&mut args, "--author")?,
        labels: take_values(&mut args, "--label")?,
        milestone: take_value(&mut args, "--milestone")?,
        search: take_value(&mut args, "--search")?.unwrap_or_default(),
        limit: limit.unwrap_or(100).max(1),
      };
      finish(&args)?;
      let listing = tracker.search(&query)?;
      let issues = listing.issues;
      // The scan stopped at its cap while the service had more: an empty or short list must not read as "nothing else matches".
      let note = format!(
        "(only the newest {} {}s were searched; older ones were not. Narrow the search with --label, --milestone or --state)\n",
        ws_tracker::SCAN_LIMIT,
        service.noun()
      );
      if listing.incomplete && json {
        // JSON output stays a plain array, so the warning goes to the error stream.
        eprint!("{note}");
      }
      Ok(show(json, Value::Array(issues.iter().map(issue_json).collect()), || {
        let mut text = format_list(&issues);
        if issues.len() >= query.limit {
          text.push_str(&format!("(the list is cut at {} {}s; --limit asks for more)\n", query.limit, service.noun()));
        }
        if listing.incomplete {
          text.push_str(&note);
        }
        text
      }))
    }
    // `show` is the older name of `view`.
    "view" | "show" => {
      let number = take_number(&mut args, verb)?;
      let with_comments = take_switch(&mut args, "--comments");
      finish(&args)?;
      let issue = tracker.get_issue(number)?;
      let comments = if with_comments { tracker.comments(number)? } else { Vec::new() };
      let mut value = issue_json(&issue);
      if with_comments {
        value["commentList"] = Value::Array(comments.iter().map(comment_json).collect());
      }
      Ok(show(json, value, || format_issue(&issue, &comments)))
    }
    "create" => {
      let title = take_value(&mut args, "--title")?.ok_or("create needs --title")?;
      let new = NewIssue {
        title,
        body: take_body(&mut args)?.unwrap_or_default(),
        labels: take_values(&mut args, "--label")?,
        assignees: take_values(&mut args, "--assignee")?,
        milestone: take_value(&mut args, "--milestone")?.unwrap_or_default(),
        kind: take_value(&mut args, "--type")?.unwrap_or_default(),
      };
      finish(&args)?;
      let issue = tracker.create(&new)?;
      Ok(show(json, issue_json(&issue), || done("Opened", &issue)))
    }
    "edit" => {
      let number = take_number(&mut args, verb)?;
      let remove_milestone = take_switch(&mut args, "--remove-milestone");
      let milestone = take_value(&mut args, "--milestone")?;
      if remove_milestone && milestone.is_some() {
        return Err("Give --milestone or --remove-milestone, not both.".into());
      }
      let edit = Edit {
        title: take_value(&mut args, "--title")?,
        body: take_body(&mut args)?,
        add_labels: take_values(&mut args, "--add-label")?,
        remove_labels: take_values(&mut args, "--remove-label")?,
        add_assignees: take_values(&mut args, "--add-assignee")?,
        remove_assignees: take_values(&mut args, "--remove-assignee")?,
        milestone: if remove_milestone { Some(String::new()) } else { milestone },
      };
      finish(&args)?;
      if edit.is_empty() {
        return Err(
          "edit needs something to change: --title, --body, --add-label, --remove-label, --add-assignee, --remove-assignee or --milestone".into(),
        );
      }
      let issue = tracker.edit(number, &edit)?;
      Ok(show(json, issue_json(&issue), || done("Edited", &issue)))
    }
    "close" => {
      let number = take_number(&mut args, verb)?;
      let reason = take_value(&mut args, "--reason")?
        .map(|word| Reason::parse(&word).ok_or("--reason is completed, not-planned or duplicate".to_string()))
        .transpose()?;
      let comment = take_value(&mut args, "--comment")?;
      finish(&args)?;
      if reason.is_some() && !service.has_close_reasons() {
        return Err("Only GitHub keeps a reason for closing; leave --reason out here.".into());
      }
      if let Some(comment) = comment {
        tracker.comment(number, &comment)?;
      }
      let issue = tracker.close(number, reason)?;
      Ok(show(json, issue_json(&issue), || done("Closed", &issue)))
    }
    "reopen" => {
      let number = take_number(&mut args, verb)?;
      let comment = take_value(&mut args, "--comment")?;
      finish(&args)?;
      if let Some(comment) = comment {
        tracker.comment(number, &comment)?;
      }
      let issue = tracker.reopen(number)?;
      Ok(show(json, issue_json(&issue), || done("Reopened", &issue)))
    }
    "comment" => {
      let number = take_number(&mut args, verb)?;
      let edit = take_value(&mut args, "--edit")?;
      let delete = take_value(&mut args, "--delete")?;
      let body = take_body(&mut args)?;
      finish(&args)?;
      match (edit, delete, body) {
        (None, Some(id), None) => {
          tracker.delete_comment(number, &id)?;
          Ok(show(json, json!({"deleted": id}), || format!("Deleted comment {id} of #{number}\n")))
        }
        (Some(id), None, Some(body)) => {
          let comment = tracker.edit_comment(number, &id, &body)?;
          Ok(show(json, comment_json(&comment), || format!("Edited comment {} of #{number}\n", comment.id)))
        }
        (None, None, Some(body)) => {
          let comment = tracker.comment(number, &body)?;
          Ok(show(json, comment_json(&comment), || format!("Commented on #{number} (comment {})\n", comment.id)))
        }
        _ => Err("comment needs --body or --body-file, with --edit ID to change a comment, or --delete ID alone.".into()),
      }
    }
    "lock" | "unlock" => {
      let number = take_number(&mut args, verb)?;
      let reason = take_value(&mut args, "--reason")?.map(|word| word.replace('-', " "));
      finish(&args)?;
      let issue = tracker.lock(number, verb == "lock", reason.as_deref())?;
      Ok(show(json, issue_json(&issue), || done(if verb == "lock" { "Locked" } else { "Unlocked" }, &issue)))
    }
    "delete" => {
      let number = take_number(&mut args, verb)?;
      // Deleting cannot be undone, so it is never done by a command that was not explicit about it.
      if !take_switch(&mut args, "--yes") {
        return Err(format!("Deleting #{number} cannot be undone. Run the command again with --yes to delete it."));
      }
      finish(&args)?;
      tracker.delete(number)?;
      Ok(show(json, json!({"deleted": number}), || format!("Deleted #{number}\n")))
    }
    "assignees" => {
      finish(&args)?;
      let people = tracker.assignable()?;
      Ok(show(json, json!(people), || people.iter().map(|name| format!("{name}\n")).collect()))
    }
    "label" => label_command(tracker, args, json),
    "milestone" => milestone_command(tracker, args, json),
    _ => Ok(format!("{USAGE}\n")),
  }
}

/// `label list|create|delete`.
fn label_command(tracker: &Tracker, mut args: Vec<String>, json: bool) -> Result<String, String> {
  let Some(action) = (!args.is_empty()).then(|| args.remove(0)) else { return Err("label needs list, create or delete".into()) };
  match action.as_str() {
    "list" => {
      finish(&args)?;
      let labels = tracker.labels()?;
      Ok(show(json, Value::Array(labels.iter().map(label_json).collect()), || {
        labels.iter().map(|label| format!("{}\t{}\t{}\n", label.name, label.color, label.description)).collect()
      }))
    }
    "create" => {
      let color = take_value(&mut args, "--color")?.unwrap_or_default();
      let description = take_value(&mut args, "--description")?.unwrap_or_default();
      let [name] = args.as_slice() else { return Err("label create needs a NAME".into()) };
      let label = tracker.create_label(&Label { name: name.clone(), color, description })?;
      Ok(show(json, label_json(&label), || format!("Created label {}\n", label.name)))
    }
    "delete" => {
      let confirmed = take_switch(&mut args, "--yes");
      let [name] = args.as_slice() else { return Err("label delete needs a NAME".into()) };
      if !confirmed {
        return Err(format!("Deleting the label {name} removes it from every issue. Run the command again with --yes."));
      }
      tracker.delete_label(name)?;
      Ok(show(json, serde_json::json!({"deleted": name}), || format!("Deleted label {name}\n")))
    }
    _ => Err("label needs list, create or delete".into()),
  }
}

/// `milestone list|create|edit|delete`.
fn milestone_command(tracker: &Tracker, mut args: Vec<String>, json: bool) -> Result<String, String> {
  let Some(action) = (!args.is_empty()).then(|| args.remove(0)) else { return Err("milestone needs list, create, edit or delete".into()) };
  match action.as_str() {
    "list" => {
      finish(&args)?;
      let milestones = tracker.milestones()?;
      Ok(show(json, Value::Array(milestones.iter().map(milestone_json).collect()), || {
        milestones.iter().map(|m| format!("{}\t{}\t{}\n", m.title, if m.open { "open" } else { "closed" }, m.due)).collect()
      }))
    }
    "create" => {
      let description = take_value(&mut args, "--description")?.unwrap_or_default();
      let due = take_value(&mut args, "--due")?.unwrap_or_default();
      let [title] = args.as_slice() else { return Err("milestone create needs a TITLE".into()) };
      let milestone = tracker.create_milestone(title, &description, &due)?;
      Ok(show(json, milestone_json(&milestone), || format!("Created milestone {}\n", milestone.title)))
    }
    "edit" => {
      // `--due none` removes the date; an option left out keeps what the milestone has.
      let title = take_value(&mut args, "--title")?;
      let description = take_value(&mut args, "--description")?;
      let due = take_value(&mut args, "--due")?.map(|due| if due == "none" { String::new() } else { due });
      let [name] = args.as_slice() else { return Err("milestone edit needs the TITLE of the milestone".into()) };
      let milestone = tracker.edit_milestone(name, title.as_deref(), description.as_deref(), due.as_deref())?;
      Ok(show(json, milestone_json(&milestone), || format!("Changed milestone {}\n", milestone.title)))
    }
    "delete" => {
      let confirmed = take_switch(&mut args, "--yes");
      let [name] = args.as_slice() else { return Err("milestone delete needs the TITLE of the milestone".into()) };
      // Deleting cannot be undone, so it is never done by a command that was not explicit about it.
      if !confirmed {
        return Err(format!("Deleting the milestone {name} takes it off every issue. Run the command again with --yes."));
      }
      tracker.delete_milestone(name)?;
      Ok(show(json, json!({"deleted": name}), || format!("Deleted milestone {name}\n")))
    }
    _ => Err("milestone needs list, create, edit or delete".into()),
  }
}

/// The account and repository for a folder: the folder's remote, and the first profile that has an account with a token for its
/// host, the last used profile first. The last used profile changes whenever the app opens another one, so asking it alone would
/// find the account only while the right profile happens to be the last one.
fn connect(folder: &Path) -> Result<Remote, String> {
  let url = ws_git::remote_url(folder).ok_or_else(|| format!("{} has no Git remote.", folder.display()))?;
  let list = ProfileList::load(&ProfileList::default_path());
  let last = list.last_used();
  let others: Vec<_> = list.profiles.iter().filter(|profile| profile.id != last.id).cloned().collect();
  for profile in std::iter::once(last).chain(others) {
    let accounts = Accounts::load_in(&profile.accounts_path(), profile.keychain_namespace());
    if let Some((connection, repository)) = accounts.for_remote(&url, &accounts.keychain()) {
      return Ok(Remote::new(connection, repository));
    }
  }
  Err(format!("No connected account (with a token) serves {url}: connect it in Settings → Git accounts."))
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
  if matches!(verb.as_str(), "help" | "--help" | "-h") {
    println!("{USAGE}");
    return Ok(0);
  }
  let folder = PathBuf::from(take_value(&mut args, "--repo")?.unwrap_or_else(|| ".".into()));
  let json = take_switch(&mut args, "--json");
  let known = ["list", "view", "show", "create", "edit", "close", "reopen", "comment", "lock", "unlock", "delete", "assignees", "label", "milestone"];
  if !known.contains(&verb.as_str()) {
    println!("{USAGE}");
    return Ok(2);
  }
  let remote = connect(&folder)?;
  let tracker = Tracker::new(remote.service(), remote.prefix()?, &remote);
  print!("{}", execute(&tracker, &verb, args, json)?);
  Ok(0)
}
