//! Running the `git` program: credentials, progress, cancellation and messages a person can act on.

use crate::*;
use std::path::Path;

/// The Git command as the activity log shows it: the repository and the arguments, never credentials.
pub(crate) fn describe_git(path: &Path, arguments: &[&str]) -> String {
  format!("git -C {} {}", path.display(), arguments.join(" "))
}

/// How a finished Git command ended, for the activity log.
pub(crate) fn describe_output(output: &Result<std::process::Output, String>) -> String {
  match output {
    Ok(output) if output.status.success() => "ok".into(),
    Ok(output) => format!("failed ({}): {}", output.status, last_line(&String::from_utf8_lossy(&output.stderr))),
    Err(error) => format!("not run: {error}"),
  }
}

/// A user name and a password (an access token) for Git over HTTPS, given to `git` for one command through a credential
/// helper that reads them from the environment, so they never appear in a command line or a file.
#[derive(Clone)]
pub struct Credentials {
  /// The server the login belongs to (`https://host[:port]`). Git is offered the login for this server only.
  server: String,
  username: String,
  password: String,
}

// A login is built from the address it was chosen for.
impl Credentials {
  /// The login for the server of `url`; `None` when `url` is not an HTTP(S) address.
  pub fn for_url(url: &str, username: String, password: String) -> Option<Self> {
    let (scheme, rest) = url.split_once("://")?;
    if !matches!(scheme, "https" | "http") {
      return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    // A user name in the address is not part of the server.
    let host = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    (!host.is_empty()).then(|| Self { server: format!("{scheme}://{host}"), username, password })
  }
}

impl std::fmt::Debug for Credentials {
  /// Keep secrets out of debug output while displaying the credential metadata.
  fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    formatter.debug_struct("Credentials").field("server", &self.server).field("username", &self.username).field("password", &"…").finish()
  }
}

/// The credential helper `git` is given: it answers a `get` with the user name and password from the environment.
pub const CREDENTIAL_HELPER: &str =
  "!f() { test \"$1\" = get && printf 'username=%s\\npassword=%s\\n' \"$WS_GIT_USERNAME\" \"$WS_GIT_PASSWORD\"; }; f";

/// The options that make `git` use `credentials` for the command: the user's own helpers are replaced for this command only.
pub(crate) fn credential_options(command: &mut std::process::Command, credentials: Option<&Credentials>) {
  let Some(credentials) = credentials else { return };
  command
    .args(["-c", "credential.helper=", "-c"])
    // Scoped to the server: a push address or redirect elsewhere is offered nothing.
    .arg(format!("credential.{}.helper={CREDENTIAL_HELPER}", credentials.server))
    .env("WS_GIT_USERNAME", &credentials.username)
    .env("WS_GIT_PASSWORD", &credentials.password);
}

/// Runs the `git` program in `path` with `--progress` and hands each line it reports (git redraws progress lines with a carriage
/// return) to `on_progress` while it runs. It never asks for input, so the user's own credentials apply and a login prompt becomes
/// git's error message. Returns whether it succeeded and the combined output from git and its hooks.
pub(crate) fn run_git(
  path: &Path,
  arguments: &[&str],
  credentials: Option<&Credentials>,
  on_progress: impl FnMut(&str),
) -> Result<(bool, String), String> {
  ws_activity::timed(
    "git",
    || describe_git(path, arguments),
    || run_git_untimed(path, arguments, credentials, on_progress),
    |result| match result {
      Ok((true, _)) => "ok".into(),
      Ok((false, output)) => format!("failed: {}", last_line(output)),
      Err(error) => format!("not run: {error}"),
    },
  )
}

/// Stream Git output to progress listeners while retaining the command result.
pub(crate) fn run_git_untimed(
  path: &Path,
  arguments: &[&str],
  credentials: Option<&Credentials>,
  mut on_progress: impl FnMut(&str),
) -> Result<(bool, String), String> {
  use std::io::Read as _;
  let token = cancel::current();
  if token.as_ref().is_some_and(CancelToken::is_cancelled) {
    return Err(CANCELLED.into());
  }
  let trusted = guard::is_trusted(path);
  let mut command = guard::git_command(path)?;
  // An untrusted repository's commands never carry a stored login.
  credential_options(&mut command, credentials.filter(|_| trusted));
  // Git takes the first of these programs it is told, so a setting cannot replace the repository's; the option does.
  let mut arguments = arguments.to_vec();
  if !trusted {
    match arguments.first() {
      Some(&"fetch" | &"pull") => arguments.insert(1, "--upload-pack=git-upload-pack"),
      Some(&"push") => arguments.insert(1, "--receive-pack=git-receive-pack"),
      _ => {}
    }
  }
  // Some hooks print their diagnostics to stdout. A shared pipe streams both channels without blocking either one.
  let (mut output, writer) = std::io::pipe().map_err(|error| format!("Could not capture git's output: {error}"))?;
  let stdout = writer.try_clone().map_err(|error| format!("Could not capture git's output: {error}"))?;
  // Options must precede `--`, which clone uses to protect repository names and URLs.
  let separator = arguments.iter().position(|argument| *argument == "--").unwrap_or(arguments.len());
  // A cancellable command leads its own process group, so that stopping it also stops the helpers it started (ssh, hooks).
  if token.is_some() {
    cancel::own_group(&mut command);
  }
  let mut child = command
    .args(&arguments[..separator])
    .arg("--progress")
    .args(&arguments[separator..])
    .env("GIT_TERMINAL_PROMPT", "0")
    .stdin(std::process::Stdio::null())
    .stdout(stdout)
    .stderr(writer)
    .spawn()
    .map_err(|error| format!("Could not run git: {error}"))?;
  drop(command);
  // Watches the token while this thread reads the output; dropped (and so stopped) when the command has ended.
  let watch = token.as_ref().map(|token| token.watch(child.id()));
  let (mut all, mut line, mut buffer) = (Vec::new(), Vec::new(), [0u8; 512]);
  loop {
    let read = output.read(&mut buffer).map_err(|error| format!("Could not read git's output: {error}"))?;
    if read == 0 {
      break;
    }
    all.extend_from_slice(&buffer[..read]);
    for byte in &buffer[..read] {
      if matches!(byte, b'\r' | b'\n') {
        let text = String::from_utf8_lossy(&line).trim().to_string();
        if !text.is_empty() {
          on_progress(&text);
        }
        line.clear();
      } else {
        line.push(*byte);
      }
    }
  }
  let rest = String::from_utf8_lossy(&line);
  if !rest.trim().is_empty() {
    on_progress(rest.trim());
  }
  let status = child.wait().map_err(|error| format!("Could not run git: {error}"))?;
  drop(watch);
  // A command that finished in spite of the request succeeded; only a stopped one is reported as cancelled.
  if !status.success() && token.is_some_and(|token| token.is_cancelled()) {
    return Err(CANCELLED.into());
  }
  Ok((status.success(), String::from_utf8_lossy(&all).to_string()))
}

/// The last line git wrote, ignoring the redrawn progress states (`\r`-separated) before it.
pub(crate) fn last_line(text: &str) -> String {
  text.split(['\r', '\n']).rev().find(|line| !line.trim().is_empty()).unwrap_or("").trim().to_string()
}

/// What the message of a failed push says when the server accepted the login but refused commits that change workflow files
/// (GitHub does so unless the token may change workflows): the interface looks for it to mark the account as having a problem.
pub const WORKFLOWS_REFUSED: &str = "Workflows: Read and write";

/// Whether a line is git's progress report ("Resolving deltas:  43% (20/46)", "Counting objects: …"), not something to tell the user.
pub(crate) fn is_progress(line: &str) -> bool {
  const STEPS: [&str; 7] =
    ["Resolving deltas", "Counting objects", "Compressing objects", "Enumerating objects", "Writing objects", "Delta compression", "Total "];
  STEPS.iter().any(|step| line.starts_with(step)) || line.contains("% (")
}

/// How many of a hook's last lines the message of a failed push repeats: enough for a type checker's errors, not a whole build log.
pub(crate) const HOOK_LINES: usize = 10;

/// The message for a push (or another command) that a hook turned down, when the hook's own words are all there is to go on. They keep
/// their line breaks: a type checker or a linter prints one finding on each line, and run together they cannot be read. A Husky hook
/// ends with `husky - pre-push script failed (code 1)`, which names the hook and its exit code; other hooks print nothing of the kind.
pub(crate) fn hook_failure_message(lines: &[&str]) -> String {
  let marker = lines.iter().rev().find_map(|line| {
    let rest = line.strip_prefix("husky - ")?;
    let (name, after) = rest.split_once(" script failed")?;
    let code = after.trim().trim_start_matches('(').trim_end_matches(')').strip_prefix("code ").map(str::to_string);
    Some((name.to_string(), code))
  });
  // What the hook printed, without Husky's own closing line, which the heading already says.
  let printed: Vec<&str> = lines.iter().copied().filter(|line| !line.starts_with("husky - ")).collect();
  let shown = &printed[printed.len().saturating_sub(HOOK_LINES)..];
  let heading = match marker {
    Some((name, Some(code))) => format!("The {name} hook stopped this (exit code {code}). It printed:"),
    Some((name, None)) => format!("The {name} hook stopped this. It printed:"),
    None => "A Git hook stopped this. It printed:".to_string(),
  };
  format!("{heading}\n{}\nFix what it reports and try again; nothing was pushed.", shown.join("\n"))
}

/// A hook (Husky, for one) that stopped because a program it runs is not found: `.husky/pre-push: line 1: bun: command not found`.
pub(crate) fn missing_hook_command(stderr: &str) -> Option<String> {
  stderr.lines().find_map(|line| {
    let (hook, rest) = line.trim().split_once(": line ")?;
    let (_, rest) = rest.split_once(": ")?;
    let program = rest.strip_suffix(": command not found")?;
    let name = hook.rsplit('/').next().unwrap_or(hook);
    Some(format!(
      "The {name} hook could not run `{program}`: it is not installed or not on your PATH. Install it, or add it to your login shell's PATH (for example in ~/.zprofile), then try again."
    ))
  })
}

/// What the message of a refused pull, merge or checkout says when local changes are in the way: the interface offers to stash them.
pub const LOCAL_CHANGES_IN_THE_WAY: &str = "would be overwritten by";

/// What git says when the remote has commits the branch lacks: the push was turned down until they are fetched.
pub const FETCH_FIRST: &str = "fetch first";

/// The refusal of a merge, pull or checkout that would overwrite local changes: git lists the files on indented lines after the
/// `error:` line, which a one-line message would lose. The message names them and says what to do.
pub(crate) fn overwritten_files_message(stderr: &str) -> Option<String> {
  let mut lines = stderr.lines();
  let heading = lines.find(|line| line.contains("would be overwritten by"))?.trim().trim_start_matches("error:").trim().trim_end_matches(':');
  let files: Vec<&str> = lines.take_while(|line| line.starts_with(['\t', ' '])).map(str::trim).filter(|line| !line.is_empty()).collect();
  if files.is_empty() {
    return None;
  }
  let list: String = files.iter().map(|file| format!("\n• {file}")).collect();
  Some(format!("{heading}:{list}\nCommit or stash your changes, then try again."))
}

/// Why a git command failed, in a sentence. git ends its output with a line such as "failed to push some refs", which says nothing;
/// the reason is in the line about the rejected branch or in what the remote said.
pub(crate) fn failure_reason(stderr: &str, failure: &str) -> String {
  if let Some(message) = missing_hook_command(stderr) {
    return message;
  }
  if let Some(message) = overwritten_files_message(stderr) {
    return message;
  }
  let lines: Vec<&str> = stderr.split(['\r', '\n']).map(str::trim).filter(|line| !line.is_empty()).collect();
  // A ref the remote did not report on (`[remote failure]`) is told by its own line too, never taken for a hook's words.
  let refused = ["[remote rejected]", "[rejected]", "[remote failure]"];
  let mut message = match lines.iter().find(|line| refused.iter().any(|mark| line.contains(mark))) {
    Some(rejected) => {
      // The remote's own words, when it said any, come with the rejection.
      let mut said: Vec<&str> =
        lines.iter().filter_map(|line| line.strip_prefix("remote:")).map(str::trim).filter(|line| !line.is_empty() && !is_progress(line)).collect();
      said.dedup();
      let rejected = rejected.trim_start_matches('!').trim();
      if said.is_empty() {
        rejected.to_string()
      } else {
        format!("{rejected}: {}", said.join(" "))
      }
    }
    None => {
      // git's closing "failed to push some refs" says nothing; what comes before it (the remote's words, `fatal:` and `error:` lines) does.
      let quiet: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|line| !line.starts_with("error: failed to push some refs") && !line.starts_with("hint:") && !is_progress(line))
        .collect();
      let mut details: Vec<&str> = quiet
        .iter()
        .copied()
        .filter(|line| line.starts_with("remote:") || line.starts_with("fatal:") || line.starts_with("error:"))
        .map(|line| line.strip_prefix("remote:").map_or(line, str::trim))
        .filter(|line| !line.is_empty())
        .collect();
      // Nothing from git or the remote: a hook (pre-push) turned the push down, and what it printed is the reason.
      let from_hook = details.is_empty();
      if from_hook {
        details = quiet.iter().rev().take(6).rev().copied().collect();
      }
      details.dedup();
      match last_line(stderr) {
        line if line.is_empty() => failure.to_string(),
        line if details.is_empty() => line,
        _ if from_hook => hook_failure_message(&quiet),
        _ => details.join(" "),
      }
    }
  };
  let lowered = stderr.to_lowercase();
  if lowered.contains("workflow") && (lowered.contains("scope") || lowered.contains("permission")) {
    message.push_str(&format!(
      " The token needs the {WORKFLOWS_REFUSED} permission (a classic token, the `workflow` scope), because the commits change files in .github/workflows."
    ));
  }
  message
}

/// Turn a Git exit result into output or a diagnostic with a fallback message.
pub(crate) fn finish(result: (bool, String), failure: &str) -> Result<String, String> {
  let (success, output) = result;
  if success {
    return Ok(last_line(&output));
  }
  Err(failure_reason(&output, failure))
}

/// What the message of a failed push, fetch or pull says when the server turned down the connected account's token (and the user's own
/// login could not be used either): the interface looks for it to mark the account as having a problem.
/// What the message says when no login could be given to Git at all: no account serves the address, or its token is missing
/// from the Keychain.
pub const NO_LOGIN: &str = "The app had no login to give Git";

pub const TOKEN_REFUSED: &str = "refused the token of the connected account";

/// Added to a refused login when the connected account was held back.
pub const UNTRUSTED_LOGIN: &str = "The connected account is not used in a project you have not trusted. Run Trust This Project, then try again.";

/// Whether git's message says the server turned the login down (rather than, say, a network failure).
pub(crate) fn login_refused(message: &str) -> bool {
  ["403", "401", "Authentication failed", "denied", "could not read Username", "could not read Password", "Permission to"]
    .iter()
    .any(|sign| message.contains(sign))
}

/// Runs a command that talks to the remote with the connected account's token; if the server refuses that login, it is run
/// once more with the user's own Git login (SSH key, credential helper), which is what happened before an account was
/// connected. When both are refused, the message says so.
pub(crate) fn with_login(
  path: &Path,
  credentials: Option<&Credentials>,
  mut command: impl FnMut(Option<&Credentials>) -> Result<String, String>,
) -> Result<String, String> {
  // Without trust the stored login stays where it is; only the user's own Git login is tried, and a refusal says why.
  if credentials.is_some() && !guard::is_trusted(path) {
    return command(None).map_err(|error| if login_refused(&error) { format!("{} {UNTRUSTED_LOGIN}", error.trim_end()) } else { error });
  }
  match (command(credentials), credentials) {
    (Err(first), Some(_)) if login_refused(&first) => command(None).map_err(|second| {
      if login_refused(&second) {
        format!(
          "The server {TOKEN_REFUSED} ({}). Your own Git login could not be used either ({}). Give the token write access in Settings → Git accounts (reconnect the account with a new token), or sign in once with `git push` in a terminal.",
          first.trim_end_matches('.'),
          second.trim_end_matches('.')
        )
      } else {
        second
      }
    }),
    // Nothing to give git: no account serves the address, or its token is not in the Keychain. git's own words ("could not read
    // Username") do not say what to do about it.
    (Err(error), None) if login_refused(&error) => Err(format!(
      "{} {NO_LOGIN} (no account is connected for this address, or the account's token is missing from the Keychain), and your own Git login has no saved password. Connect the account again in Settings → Git accounts, or sign in once with `git push` in a terminal.",
      error.trim_end()
    )),
    (result, _) => result,
  }
}
