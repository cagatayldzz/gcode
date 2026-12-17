//! The backup commands of the command line tool: `backup create`, `backup verify` and `backup restore`. They use the same engine as the app
//! (`ws_storage` for the archive and the settings, `ws_hosting::secrets_backup` for the sealed secrets), so an archive made here restores
//! in the app and the other way round. The password is read from a prompt, a file or the standard input, never from an argument.

use serde_json::json;
use std::{
  io::{BufRead, IsTerminal as _},
  path::{Path, PathBuf},
};
use ws_hosting::{
  secrets_backup::{note_omitted, open_from, restore_from, seal_into, secrets_store},
  Secrets, TokenStore,
};
use ws_storage::{create_backup, restore_backup, Archive, RestoreOptions, SECRETS_SECTION};

/// The text printed for `help` and for a command that is not understood.
const USAGE: &str = "Usage: backup COMMAND [ARGUMENTS] [--json]

Backs up and restores the settings, projects, accounts and (with a password) the secrets, in one file.

  create [--output PATH] [--include-secrets] [--profile ID]... [--force]
      Writes the archive (default: ./<name>-backup-<date>.json). Secrets are sealed under a password and left out without --include-secrets.
  verify PATH
      Checks the manifest and the hashes without touching any data; with a password also that the secrets open.
  restore PATH [--section NAME]... [--dry-run] [--apply-trust] [--overwrite-secrets]
      Puts the sections back (a name like projects/work, or a kind like projects). Trusted projects and credential grants are only listed
      unless --apply-trust says you decided to trust them on this machine. Secrets need the password and keep existing names unless
      --overwrite-secrets is given.

The password is read from the terminal without echo, from a file (--password-file PATH, which may be /dev/fd/N) or from the first line of
the standard input (--password-stdin). It is never an argument.
Exit status: 0 done, 1 an error or a damaged archive, 2 a command that is not understood.";

/// The machine a command works on: where the data folder and the home folder are and which credential store holds the secrets.
pub struct Environment<'a> {
  /// The folder of the settings and projects.
  pub data_dir: PathBuf,
  /// The home folder, written as `~` in the archive.
  pub home: PathBuf,
  /// Where the values of the secrets are.
  pub store: &'a dyn TokenStore,
  /// The time, in seconds since the Unix epoch.
  pub now: u64,
}

/// What `backup create` is asked to do.
#[derive(Clone, Debug, Default)]
pub struct CreateArgs {
  /// Where to write; `None` chooses a name in the current folder.
  pub output: Option<PathBuf>,
  /// Whether the secrets go into the archive (they need a password).
  pub include_secrets: bool,
  /// The profiles to include; all when empty.
  pub profiles: Vec<String>,
  /// Replace a file that exists.
  pub force: bool,
}

/// What `backup create` did.
#[derive(Clone, Debug)]
pub struct Created {
  pub path: PathBuf,
  pub sections: Vec<String>,
  /// How many secrets were sealed; `None` when the archive has none.
  pub secrets: Option<usize>,
  /// Secrets that had no value in the credential store.
  pub unreadable: Vec<String>,
  pub warnings: Vec<String>,
  pub notes: Vec<String>,
}

/// The default name of an archive made at `now`.
fn default_name(now: u64) -> String {
  format!("{}-backup-{}.json", ws_product::slug(), ws_storage::file_stamp(now))
}

/// Writes an archive of the data folder. A password is required with `include_secrets`, and a file that exists is kept unless `force`.
pub fn create(env: &Environment, args: &CreateArgs, password: Option<&str>) -> Result<Created, String> {
  let path = args.output.clone().unwrap_or_else(|| PathBuf::from(default_name(env.now)));
  if path.exists() && !args.force {
    return Err(format!("{} exists; use --force to replace it.", path.display()));
  }
  let made = create_backup(&env.data_dir, &env.home, &args.profiles, env!("CARGO_PKG_VERSION"), env.now)?;
  let (mut archive, warnings) = (made.archive, made.warnings);
  let mut secrets = None;
  let mut unreadable = Vec::new();
  if args.include_secrets {
    let password = password.ok_or("Secrets are sealed under a password; give one.")?;
    let list = Secrets::load(&env.data_dir.join("secrets.json"));
    let sealed = seal_into(&mut archive, &list, env.store, password)?;
    secrets = (sealed.included > 0).then_some(sealed.included);
    unreadable = sealed.unreadable;
  } else {
    note_omitted(&mut archive);
  }
  archive.write(&path).map_err(|error| format!("Could not write {}: {error}", path.display()))?;
  Ok(Created { path, sections: archive.section_names(), secrets, unreadable, warnings, notes: archive.manifest.notes })
}

/// What `backup verify` found.
#[derive(Clone, Debug)]
pub struct Verified {
  pub format_version: u64,
  pub app_version: String,
  pub created: u64,
  pub sections: Vec<String>,
  pub problems: Vec<String>,
  pub unknown_sections: Vec<String>,
  /// What the check of the secrets found: `absent`, `not checked` (no password), `ok` or `refused`.
  pub secrets: &'static str,
  pub secrets_count: usize,
}

/// Checks an archive file against its manifest, and the secrets against `password` when one is given. Writes nothing.
pub fn verify(path: &Path, password: Option<&str>) -> Result<Verified, String> {
  let archive = Archive::read(path)?;
  let check = archive.verify();
  let mut problems = check.problems;
  let (mut secrets, mut secrets_count) = ("absent", 0);
  if archive.section(SECRETS_SECTION).is_some() {
    match password {
      None => secrets = "not checked",
      Some(password) => match open_from(&archive, password) {
        Ok(items) => (secrets, secrets_count) = ("ok", items.len()),
        Err(error) => {
          secrets = "refused";
          problems.push(error);
        }
      },
    }
  }
  Ok(Verified {
    format_version: archive.manifest.format_version,
    app_version: archive.manifest.app_version.clone(),
    created: archive.manifest.created,
    sections: archive.section_names(),
    problems,
    unknown_sections: check.unknown_sections,
    secrets,
    secrets_count,
  })
}

/// What `backup restore` is asked to do.
#[derive(Clone, Debug, Default)]
pub struct RestoreArgs {
  pub sections: Vec<String>,
  pub dry_run: bool,
  pub apply_trust: bool,
  pub overwrite_secrets: bool,
}

/// What `backup restore` did.
#[derive(Clone, Debug)]
pub struct Restored {
  pub report: ws_storage::RestoreReport,
  /// What happened to the secrets: `none`, `needs a password`, `checked` (a dry run), or `restored`.
  pub secrets: &'static str,
  pub secrets_added: usize,
  pub secrets_replaced: usize,
  pub secrets_skipped: Vec<String>,
}

/// Restores an archive. The secrets are restored only when the archive has them, they are selected and a password is given.
pub fn restore(env: &Environment, path: &Path, args: &RestoreArgs, password: Option<&str>) -> Result<Restored, String> {
  let archive = Archive::read(path)?;
  let options = RestoreOptions { sections: args.sections.clone(), dry_run: args.dry_run, apply_trust: args.apply_trust };
  // Everything else is checked and written first; the secrets follow, so a damaged archive changes nothing at all.
  let report = restore_backup(&archive, &env.data_dir, &env.home, &options)?;
  let mut result = Restored { report, secrets: "none", secrets_added: 0, secrets_replaced: 0, secrets_skipped: Vec::new() };
  if !result.report.secrets_pending {
    return Ok(result);
  }
  let Some(password) = password else {
    result.secrets = "needs a password";
    return Ok(result);
  };
  if args.dry_run {
    open_from(&archive, password)?;
    result.secrets = "checked";
    return Ok(result);
  }
  let mut list = Secrets::load(&env.data_dir.join("secrets.json"));
  let imported = restore_from(&archive, &mut list, env.store, password, args.overwrite_secrets)?;
  (result.secrets, result.secrets_added, result.secrets_replaced, result.secrets_skipped) =
    ("restored", imported.added, imported.replaced, imported.skipped);
  Ok(result)
}

/// A path as text, with the home folder written as `~` so that output shown to others does not carry it.
fn shown(path: &Path, home: &Path) -> String {
  match path.strip_prefix(home) {
    Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
    Ok(rest) => format!("~/{}", rest.display()),
    Err(_) => path.display().to_string(),
  }
}

/// The result of `create` for a person or, with `json`, for a script.
pub fn format_created(created: &Created, home: &Path, json: bool) -> String {
  if json {
    let value = json!({
      "path": created.path, "sections": created.sections, "secrets": created.secrets, "secrets_without_value": created.unreadable,
      "warnings": created.warnings, "notes": created.notes,
    });
    return serde_json::to_string_pretty(&value).unwrap_or_default();
  }
  let mut out = format!("Backup written to {} ({} sections)\n", shown(&created.path, home), created.sections.len());
  match created.secrets {
    Some(count) => out.push_str(&format!("Secrets: {count} sealed under the password\n")),
    None => out.push_str("Secrets: not included\n"),
  }
  for name in &created.unreadable {
    out.push_str(&format!("Left out, no value in the credential store: {name}\n"));
  }
  for warning in created.warnings.iter().chain(&created.notes) {
    out.push_str(&format!("Note: {warning}\n"));
  }
  out
}

/// The result of `verify`.
pub fn format_verified(verified: &Verified, json: bool) -> String {
  if json {
    let value = json!({
      "ok": verified.problems.is_empty(), "format_version": verified.format_version, "app_version": verified.app_version,
      "created": verified.created, "sections": verified.sections, "problems": verified.problems,
      "unknown_sections": verified.unknown_sections, "secrets": verified.secrets, "secrets_count": verified.secrets_count,
    });
    return serde_json::to_string_pretty(&value).unwrap_or_default();
  }
  let mut out = format!(
    "Format {} written by {}, {} sections, secrets: {}\n",
    verified.format_version,
    verified.app_version,
    verified.sections.len(),
    if verified.secrets == "ok" { format!("ok ({})", verified.secrets_count) } else { verified.secrets.to_owned() }
  );
  for name in &verified.unknown_sections {
    out.push_str(&format!("Unknown section, left alone by a restore: {name}\n"));
  }
  for problem in &verified.problems {
    out.push_str(&format!("Problem: {problem}\n"));
  }
  out.push_str(if verified.problems.is_empty() { "The backup is intact.\n" } else { "The backup is damaged or incomplete.\n" });
  out
}

/// The result of `restore`.
pub fn format_restored(restored: &Restored, dry_run: bool, json: bool) -> String {
  let report = &restored.report;
  if json {
    let trust = report.trust.as_ref().map(|trust| json!({ "projects": trust.projects, "missing": trust.missing, "grants": trust.grants }));
    let value = json!({
      "dry_run": dry_run, "restored": report.restored, "unknown_sections": report.unknown_sections, "missing_projects": report.missing_projects,
      "sign_in": report.sign_in, "trust": trust, "trust_applied": report.trust_applied, "profiles_added": report.profiles_added,
      "secrets": restored.secrets, "secrets_added": restored.secrets_added, "secrets_replaced": restored.secrets_replaced,
      "secrets_skipped": restored.secrets_skipped,
    });
    return serde_json::to_string_pretty(&value).unwrap_or_default();
  }
  let verb = if dry_run { "Would restore" } else { "Restored" };
  let mut out = format!("{verb}: {}\n", if report.restored.is_empty() { "nothing".to_owned() } else { report.restored.join(", ") });
  for name in &report.unknown_sections {
    out.push_str(&format!("Left alone, written by a newer version: {name}\n"));
  }
  for project in &report.missing_projects {
    out.push_str(&format!("Project folder not found on this machine: {}\n", project.display()));
  }
  for account in &report.sign_in {
    out.push_str(&format!("Sign in again (tokens are never backed up): {account}\n"));
  }
  if let Some(trust) = &report.trust {
    out.push_str(&format!(
      "Trust: {} project(s) and {} grant(s) {}\n",
      trust.projects.len(),
      trust.grants.len(),
      if report.trust_applied { "applied" } else { "NOT applied; review them and run again with --apply-trust to trust them here" }
    ));
    for project in &trust.projects {
      out.push_str(&format!("  trusted project: {}{}\n", project.display(), if trust.missing.contains(project) { " (folder missing)" } else { "" }));
    }
    for grant in &trust.grants {
      out.push_str(&format!("  grant: {grant}\n"));
    }
  }
  for id in &report.profiles_added {
    out.push_str(&format!("Profile added to the list: {id}\n"));
  }
  match restored.secrets {
    "needs a password" => out.push_str("Secrets: in the backup, not restored (no password given)\n"),
    "checked" => out.push_str("Secrets: the password opens them (nothing written)\n"),
    "restored" => out.push_str(&format!(
      "Secrets: {} added, {} replaced, {} skipped\n",
      restored.secrets_added,
      restored.secrets_replaced,
      restored.secrets_skipped.len()
    )),
    _ => {}
  }
  for skipped in &restored.secrets_skipped {
    out.push_str(&format!("  skipped: {skipped}\n"));
  }
  out
}

/// Where the password comes from.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PasswordSource {
  /// The first line of a file (or of `/dev/fd/N`).
  File(PathBuf),
  /// The first line of the standard input.
  Stdin,
  /// A prompt on the terminal, without echo.
  Prompt,
}

/// Reads the first line of a reader, without its line break.
fn first_line(reader: &mut impl BufRead) -> Result<String, String> {
  let mut line = String::new();
  reader.read_line(&mut line).map_err(|error| format!("Could not read the password: {error}"))?;
  Ok(line.trim_end_matches(['\n', '\r']).to_owned())
}

/// Reads a line from the terminal with the echo turned off, and turns it back on afterwards.
#[cfg(unix)]
fn prompt(label: &str) -> Result<String, String> {
  use rustix::termios::{tcgetattr, tcsetattr, LocalModes, OptionalActions};
  let input = rustix::stdio::stdin();
  let original = tcgetattr(input).map_err(|error| format!("Could not read the terminal: {error}"))?;
  let mut silent = original.clone();
  silent.local_modes.remove(LocalModes::ECHO);
  tcsetattr(input, OptionalActions::Flush, &silent).map_err(|error| format!("Could not turn the echo off: {error}"))?;
  eprint!("{label}");
  let line = first_line(&mut std::io::stdin().lock());
  // The echo comes back even when reading failed.
  let _ = tcsetattr(input, OptionalActions::Flush, &original);
  eprintln!();
  line
}

/// Without a terminal API the password must come from a file or the standard input.
#[cfg(not(unix))]
fn prompt(_label: &str) -> Result<String, String> {
  Err("Use --password-file or --password-stdin on this system.".into())
}

/// Reads the password from its source; a prompt for a new password asks twice.
pub fn read_password(source: &PasswordSource, confirm: bool) -> Result<String, String> {
  let password = match source {
    PasswordSource::File(path) => {
      let file = std::fs::File::open(path).map_err(|error| format!("Could not read the password file: {error}"))?;
      first_line(&mut std::io::BufReader::new(file))?
    }
    PasswordSource::Stdin => first_line(&mut std::io::stdin().lock())?,
    PasswordSource::Prompt => {
      let first = prompt("Password: ")?;
      if confirm && prompt("Repeat the password: ")? != first {
        return Err("The passwords differ.".into());
      }
      first
    }
  };
  if password.is_empty() {
    return Err("The password is empty.".into());
  }
  Ok(password)
}

/// Takes a switch out of `args` and says whether it was there.
fn take_switch(args: &mut Vec<String>, name: &str) -> bool {
  let before = args.len();
  args.retain(|arg| arg != name);
  args.len() != before
}

/// Takes every `name VALUE` pair out of `args`.
fn take_values(args: &mut Vec<String>, name: &str) -> Result<Vec<String>, String> {
  let mut values = Vec::new();
  while let Some(position) = args.iter().position(|arg| arg == name) {
    if position + 1 >= args.len() {
      return Err(format!("{name} needs a value"));
    }
    values.push(args.remove(position + 1));
    args.remove(position);
  }
  Ok(values)
}

/// Runs a `backup` command for `args` (without the word `backup`) on the real machine and returns the exit status.
pub fn run(args: Vec<String>) -> i32 {
  match command(args) {
    Ok(status) => status,
    Err(message) => {
      eprintln!("error: {message}");
      1
    }
  }
}

/// The three commands, each returning its exit status or an error message.
fn command(args: Vec<String>) -> Result<i32, String> {
  let mut args = args;
  let json = take_switch(&mut args, "--json");
  let stdin_password = take_switch(&mut args, "--password-stdin");
  let password_file = take_values(&mut args, "--password-file")?.pop();
  let source = match (password_file, stdin_password) {
    (Some(path), _) => Some(PasswordSource::File(PathBuf::from(path))),
    (None, true) => Some(PasswordSource::Stdin),
    (None, false) => std::io::stdin().is_terminal().then_some(PasswordSource::Prompt),
  };
  let Some(verb) = (!args.is_empty()).then(|| args.remove(0)) else {
    println!("{USAGE}");
    return Ok(2);
  };
  let store = secrets_store();
  let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
  let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs());
  let env = Environment { data_dir: ws_storage::data_dir(), home: home.clone(), store: &store, now };
  match verb.as_str() {
    "create" => {
      let create_args = CreateArgs {
        output: take_values(&mut args, "--output")?.pop().map(PathBuf::from),
        include_secrets: take_switch(&mut args, "--include-secrets"),
        profiles: take_values(&mut args, "--profile")?,
        force: take_switch(&mut args, "--force"),
      };
      if !args.is_empty() {
        return Err(format!("unexpected argument {}", args[0]));
      }
      let password = match (&create_args.include_secrets, &source) {
        (true, Some(source)) => Some(read_password(source, true)?),
        (true, None) => return Err("Secrets are sealed under a password: use --password-file or --password-stdin, or run it in a terminal.".into()),
        (false, _) => None,
      };
      let created = create(&env, &create_args, password.as_deref())?;
      println!("{}", format_created(&created, &home, json).trim_end());
      Ok(0)
    }
    "verify" => {
      let [path] = args.as_slice() else { return Err("verify needs the PATH of a backup".into()) };
      // The password is only needed when the archive holds secrets, so a prompt is not shown for a backup without them.
      let has_secrets = Archive::read(Path::new(path)).is_ok_and(|archive| archive.section(SECRETS_SECTION).is_some());
      let password = match (&source, has_secrets) {
        (Some(source), true) => Some(read_password(source, false)?),
        _ => None,
      };
      let verified = verify(Path::new(path), password.as_deref())?;
      println!("{}", format_verified(&verified, json).trim_end());
      Ok(i32::from(!verified.problems.is_empty()))
    }
    "restore" => {
      let restore_args = RestoreArgs {
        sections: take_values(&mut args, "--section")?,
        dry_run: take_switch(&mut args, "--dry-run"),
        apply_trust: take_switch(&mut args, "--apply-trust"),
        overwrite_secrets: take_switch(&mut args, "--overwrite-secrets"),
      };
      let [path] = args.as_slice() else { return Err("restore needs the PATH of a backup".into()) };
      let wants_secrets = Archive::read(Path::new(path)).is_ok_and(|archive| {
        archive.section(SECRETS_SECTION).is_some()
          && (restore_args.sections.is_empty() || restore_args.sections.iter().any(|name| name == SECRETS_SECTION))
      });
      let password = match (&source, wants_secrets) {
        (Some(source), true) => Some(read_password(source, false)?),
        _ => None,
      };
      let restored = restore(&env, Path::new(path), &restore_args, password.as_deref())?;
      println!("{}", format_restored(&restored, restore_args.dry_run, json).trim_end());
      Ok(0)
    }
    _ => {
      println!("{USAGE}");
      Ok(if verb == "help" { 0 } else { 2 })
    }
  }
}
