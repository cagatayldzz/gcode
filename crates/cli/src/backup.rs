//! The backup commands of the command line tool: `backup create`, `verify`, `restore`, `restore-points` and `undo`. They use the same engine as
//! the app (`ws_storage` for the archive, the settings and the restore points, `ws_hosting::secrets_backup` for the sealed secrets), so an
//! archive made here restores in the app and the other way round. The password is read from a prompt, a file or the standard input, never
//! from an argument.

use serde_json::json;
use std::{
  io::{BufRead, IsTerminal as _},
  path::{Path, PathBuf},
};
pub use ws_hosting::backup::{create, restore, undo, verify, CreateArgs, Created, Environment, OnConflict, RestoreArgs, Restored, Undone, Verified};
use ws_hosting::secrets_backup::{points_store, secrets_store};
use ws_storage::{Archive, SECRETS_SECTION};

/// The text printed for `help` and for a command that is not understood.
const USAGE: &str = "Usage: backup COMMAND [ARGUMENTS] [--json]

Backs up and restores the settings, projects, accounts and (with a password) the secrets, in one file.

  create [--output PATH] [--include-secrets [--recovery-key]] [--include-history] [--include-recovery] [--include-terminals]
         [--profile ID]... [--force]
      Writes the archive (default: ./<name>-backup-<date>.json). Secrets are sealed under a password and left out without --include-secrets.
      --recovery-key makes a second key, shown once, that opens the secrets if the password is lost. A password cannot be reset.
  verify PATH
      Checks the manifest and the hashes without touching any data; with a password also that the secrets open.
  restore PATH [--section NAME]... [--merge NAME]... [--on-conflict keep|replace|rename] [--remap FROM=TO]...
               [--dry-run] [--yes] [--salvage] [--apply-trust]
      Shows what would change, then puts the sections back (a name like projects/work, or a kind like projects). --merge adds to what is
      here instead of replacing it. A restore point is made first; `undo` puts it back. Trusted projects and credential grants are only
      listed unless --apply-trust says you decided to trust them on this machine. Secrets need the password.
      --include-history, --include-recovery and --include-terminals add the saved versions of files, the unsaved editor drafts and the saved
      terminal layouts; they are left out otherwise.
  run
      Makes one automatic backup now, into the destination folder of the settings (Settings → Backup), and prunes the old automatic ones.
  status
      Shows the last backup, where it went, and whether it needs attention.
  schedule-password set|clear
      Keeps (or forgets) in the system's credential store the password that scheduled backups seal the secrets under.
  restore-points
      Lists the restore points.
  undo
      Undoes the newest restore: its files and its secrets.

The password is read from the terminal without echo, from a file (--password-file PATH, which may be /dev/fd/N) or from the first line of
the standard input (--password-stdin). It is never an argument.
Exit status: 0 done, 1 an error or a damaged archive, 2 a command that is not understood.";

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
      "warnings": created.warnings, "notes": created.notes, "recovery_key": created.recovery_key, "password_hint": created.password_hint,
    });
    return serde_json::to_string_pretty(&value).unwrap_or_default();
  }
  let mut out = format!("Backup written to {} ({} sections)\n", shown(&created.path, home), created.sections.len());
  match created.secrets {
    Some(count) => {
      out.push_str(&format!("Secrets: {count} sealed under the password\n"));
      if let Some(hint) = &created.password_hint {
        out.push_str(&format!("Password: {hint}\n"));
      }
      out.push_str("The password cannot be reset. Without it (or the recovery key) the secrets of this backup cannot be opened by anyone.\n");
    }
    None => out.push_str("Secrets: not included\n"),
  }
  if let Some(key) = &created.recovery_key {
    out.push_str(&format!("\nRecovery key (shown once; print it or keep it in a password manager):\n  {key}\n\n"));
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
      "created": verified.created, "sections": verified.sections, "problems": verified.problems, "damaged": verified.damaged,
      "intact": verified.intact, "unknown_sections": verified.unknown_sections, "secrets": verified.secrets,
      "secrets_count": verified.secrets_count,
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
  if !verified.damaged.is_empty() {
    out.push_str(&format!("Damaged: {}\nStill restorable with --salvage: {}\n", verified.damaged.join(", "), verified.intact.join(", ")));
  }
  out.push_str(if verified.problems.is_empty() { "The backup is intact.\n" } else { "The backup is damaged or incomplete.\n" });
  out
}

/// The result of `restore`, which for a dry run is the preview.
pub fn format_restored(restored: &Restored, dry_run: bool, json: bool) -> String {
  let report = &restored.report;
  if json {
    let trust = report.trust.as_ref().map(|trust| json!({ "projects": trust.projects, "missing": trust.missing, "grants": trust.grants }));
    let previews: Vec<_> = report
      .previews
      .iter()
      .map(|preview| json!({ "name": preview.name, "mode": preview.mode, "documents": preview.documents, "items": preview.items, "replaces": preview.replaces }))
      .collect();
    let missing: Vec<_> = report.missing_projects.iter().map(|project| json!({ "path": project.path, "remote_url": project.remote_url })).collect();
    let conflicts: Vec<_> = report.conflicts.iter().map(|conflict| json!({ "section": conflict.section, "what": conflict.what })).collect();
    let value = json!({
      "dry_run": dry_run, "restored": report.restored, "sections": previews, "conflicts": conflicts, "unknown_sections": report.unknown_sections,
      "newer_documents": report.newer_documents, "damaged": report.damaged, "missing_projects": missing, "sign_in": report.sign_in,
      "trust": trust, "trust_applied": report.trust_applied, "profiles_added": report.profiles_added, "restore_point": report.restore_point,
      "recovered": restored.recovered, "secrets": restored.secrets, "secrets_total": restored.secrets_total,
      "secrets_conflicts": restored.secrets_conflicts, "secrets_added": restored.secrets_added, "secrets_replaced": restored.secrets_replaced,
      "secrets_skipped": restored.secrets_skipped, "secrets_renamed": restored.secrets_renamed,
    });
    return serde_json::to_string_pretty(&value).unwrap_or_default();
  }
  let mut out = String::new();
  for id in &restored.recovered {
    out.push_str(&format!("An interrupted restore ({id}) was rolled back.\n"));
  }
  let verb = if dry_run { "Would restore" } else { "Restored" };
  out.push_str(&format!("{verb}: {}\n", if report.restored.is_empty() { "nothing".to_owned() } else { report.restored.join(", ") }));
  for preview in &report.previews {
    let items = if preview.items > 0 { format!(", {} item(s)", preview.items) } else { String::new() };
    out.push_str(&format!("  {} [{}]: {} document(s){items}\n", preview.name, preview.mode, preview.documents));
    for file in &preview.replaces {
      out.push_str(&format!("    replaces {file}\n"));
    }
  }
  for conflict in &report.conflicts {
    out.push_str(&format!("Conflict in {}: {}\n", conflict.section, conflict.what));
  }
  for name in &report.unknown_sections {
    out.push_str(&format!("Left alone, written by a newer version: {name}\n"));
  }
  for name in &report.newer_documents {
    out.push_str(&format!("Written by a newer version, kept as it is: {name}\n"));
  }
  for name in &report.damaged {
    out.push_str(&format!("Damaged, left out: {name}\n"));
  }
  for project in &report.missing_projects {
    let clone = project.remote_url.as_ref().map(|url| format!(" (clone from {url})")).unwrap_or_default();
    out.push_str(&format!("Project folder not found on this machine: {}{clone}\n", project.path.display()));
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
    "checked" => {
      out.push_str(&format!(
        "Secrets: the password opens {} secret(s); {} exist here as well\n",
        restored.secrets_total,
        restored.secrets_conflicts.len()
      ));
      for name in &restored.secrets_conflicts {
        out.push_str(&format!("  conflict: {name}\n"));
      }
    }
    "restored" => out.push_str(&format!(
      "Secrets: {} added, {} replaced, {} skipped\n",
      restored.secrets_added,
      restored.secrets_replaced,
      restored.secrets_skipped.len()
    )),
    _ => {}
  }
  for (old, new) in &restored.secrets_renamed {
    out.push_str(&format!("  stored {old} as {new}\n"));
  }
  for skipped in &restored.secrets_skipped {
    out.push_str(&format!("  skipped: {skipped}\n"));
  }
  if let (Some(id), false) = (&report.restore_point, dry_run) {
    out.push_str(&format!("Restore point {id} made; `undo` puts everything back.\n"));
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

/// The home folder of the person running the tool.
fn home_dir() -> PathBuf {
  std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_default()
}

/// Asks a yes or no question on the terminal; anything but `y` or `yes` is no.
fn confirmed(question: &str) -> bool {
  eprint!("{question} [y/N] ");
  let mut answer = String::new();
  std::io::stdin().lock().read_line(&mut answer).is_ok() && matches!(answer.trim().to_lowercase().as_str(), "y" | "yes")
}

/// The commands, each returning its exit status or an error message.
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
  let (store, points) = (secrets_store(), points_store());
  let home = home_dir();
  let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs());
  let env = Environment { data_dir: ws_storage::data_dir(), home: home.clone(), store: &store, points: &points, now };
  match verb.as_str() {
    "create" => {
      let create_args = CreateArgs {
        output: take_values(&mut args, "--output")?.pop().map(PathBuf::from),
        include_secrets: take_switch(&mut args, "--include-secrets"),
        recovery_key: take_switch(&mut args, "--recovery-key"),
        profiles: take_values(&mut args, "--profile")?,
        force: take_switch(&mut args, "--force"),
        extras: ws_storage::Extras {
          history: take_switch(&mut args, "--include-history"),
          recovery: take_switch(&mut args, "--include-recovery"),
          terminals: take_switch(&mut args, "--include-terminals"),
        },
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
    "run" => {
      let settings = ws_storage::BackupSettings::load(&env.data_dir);
      let password = ws_hosting::secrets_backup::schedule_password(&ws_hosting::secrets_backup::schedule_store());
      match ws_hosting::backup::scheduled(&env, &settings, password.as_deref()) {
        ws_hosting::backup::Scheduled::Written(created) => {
          println!("{}", format_created(&created, &home, json).trim_end());
          Ok(0)
        }
        ws_hosting::backup::Scheduled::Skipped(reason) => Err(reason),
      }
    }
    "status" => {
      let settings = ws_storage::BackupSettings::load(&env.data_dir);
      let state = ws_storage::BackupState::load(&env.data_dir);
      let health = ws_storage::health(&settings, &state, now, std::fs::metadata(ws_storage::data_file(&env.data_dir, "secrets.json")).is_ok());
      let (kind, detail) = match &health {
        ws_storage::Health::Fine => ("fine", String::new()),
        ws_storage::Health::Missing => ("missing", "There are secrets and no backup yet.".to_owned()),
        ws_storage::Health::Stale(days) => ("stale", format!("The last backup is {days} day(s) old.")),
        ws_storage::Health::Failed(reason) => ("failed", reason.clone()),
      };
      if json {
        let value = json!({ "health": kind, "detail": detail, "last_backup": state.last_backup, "size": state.last_size, "destination": state.last_destination, "secrets_password_set": state.secrets_password_set });
        println!("{}", serde_json::to_string_pretty(&value).unwrap_or_default());
      } else {
        println!("Last backup: {}", state.last_backup.map_or("never".to_owned(), ws_storage::file_stamp));
        if let Some(place) = &state.last_destination {
          println!("Where: {}", shown(Path::new(place), &home));
        }
        println!("Status: {kind}{}", if detail.is_empty() { String::new() } else { format!(" ({detail})") });
      }
      Ok(i32::from(kind == "failed"))
    }
    "schedule-password" => {
      let store = ws_hosting::secrets_backup::schedule_store();
      match args.as_slice() {
        [action] if action == "clear" => {
          ws_hosting::secrets_backup::forget_schedule_password(&store);
          println!("The password of scheduled backups was forgotten; they leave the secrets out.");
          Ok(0)
        }
        [action] if action == "set" => {
          let source = source.as_ref().ok_or("Give the password with --password-file or --password-stdin, or run it in a terminal.")?;
          let password = read_password(source, true)?;
          let assessment = ws_hosting::secrets_backup::remember_schedule_password(&store, &password)?;
          println!(
            "The password was kept in the system's credential store. {} It cannot be reset: without it the sealed secrets cannot be opened.",
            assessment.hint
          );
          Ok(0)
        }
        _ => Err("schedule-password takes set or clear".into()),
      }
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
      let mut remap = Vec::new();
      for pair in take_values(&mut args, "--remap")? {
        let (from, to) = pair.split_once('=').filter(|(from, to)| !from.is_empty() && !to.is_empty()).ok_or("--remap takes FROM=TO")?;
        remap.push((from.to_owned(), to.to_owned()));
      }
      let restore_args = RestoreArgs {
        sections: take_values(&mut args, "--section")?,
        merge: take_values(&mut args, "--merge")?,
        on_conflict: take_values(&mut args, "--on-conflict")?.pop().map_or(Ok(OnConflict::Keep), |text| OnConflict::parse(&text))?,
        remap,
        dry_run: take_switch(&mut args, "--dry-run"),
        apply_trust: take_switch(&mut args, "--apply-trust"),
        salvage: take_switch(&mut args, "--salvage"),
      };
      let yes = take_switch(&mut args, "--yes");
      let [path] = args.as_slice() else { return Err("restore needs the PATH of a backup".into()) };
      let wants_secrets = Archive::read(Path::new(path)).is_ok_and(|archive| {
        archive.section(SECRETS_SECTION).is_some()
          && (restore_args.sections.is_empty() || restore_args.sections.iter().any(|name| name == SECRETS_SECTION))
      });
      let password = match (&source, wants_secrets) {
        (Some(source), true) => Some(read_password(source, false)?),
        _ => None,
      };
      // On a terminal the person sees the preview, which is what a dry run prints, and confirms before anything is written.
      if !restore_args.dry_run && !yes && std::io::stdin().is_terminal() && !json {
        let preview = restore(&env, Path::new(path), &RestoreArgs { dry_run: true, ..restore_args.clone() }, password.as_deref())?;
        println!("{}", format_restored(&preview, true, false).trim_end());
        if !confirmed("Restore this?") {
          println!("Nothing was changed.");
          return Ok(1);
        }
      }
      let restored = restore(&env, Path::new(path), &restore_args, password.as_deref())?;
      println!("{}", format_restored(&restored, restore_args.dry_run, json).trim_end());
      Ok(0)
    }
    "restore-points" => {
      let points = ws_storage::restore_points(&env.data_dir);
      if json {
        let list: Vec<_> = points
          .iter()
          .map(|point| json!({ "id": point.id, "created": point.created, "state": format!("{:?}", point.state).to_lowercase(), "files": point.files.len(), "secrets": point.secrets }))
          .collect();
        println!("{}", serde_json::to_string_pretty(&list).unwrap_or_default());
      } else {
        for point in &points {
          println!("{}\t{:?}\t{} file(s){}", point.id, point.state, point.files.len(), if point.secrets { ", secrets" } else { "" });
        }
      }
      Ok(0)
    }
    "undo" => {
      let undone = undo(&env)?;
      if json {
        println!("{}", json!({ "undone": undone.id, "files": undone.files, "secrets": undone.secrets }));
      } else {
        println!(
          "Undid restore {}: {} file(s){}",
          undone.id,
          undone.files,
          undone.secrets.map(|count| format!(", {count} secret(s)")).unwrap_or_default()
        );
      }
      Ok(0)
    }
    _ => {
      println!("{USAGE}");
      Ok(if verb == "help" { 0 } else { 2 })
    }
  }
}
