//! The backup engine shared by the app and the command line tool: it joins the archive and the restore points of `ws_storage` with the sealed
//! secrets of [`crate::secrets_backup`]. Creating an archive, verifying it, restoring it (with a preview that is the report of the real
//! run) and undoing a restore all happen here, so an archive made by one restores in the other.

use crate::{
  secrets_backup::{
    assess_password, forget_snapshot_key, note_omitted, open_from, preview_from, restore_from, seal_into, snapshot_to, undo_from, SecretConflict,
  },
  Secrets, TokenStore,
};
use std::path::{Path, PathBuf};
use ws_storage::{
  add_extras, auto_name, check_destination, create_backup, ensure_space, prune_automatic, recover_restores, restore_backup, restore_point_dir,
  undo_restore, write_atomically, Archive, BackupSettings, BackupState, Conflicts, Extras, RestoreOptions, SECRETS_SECTION,
};

/// The machine a command works on: where the data folder and the home folder are and which credential stores hold the secrets.
pub struct Environment<'a> {
  /// The folder of the settings and projects.
  pub data_dir: PathBuf,
  /// The home folder, written as `~` in the archive.
  pub home: PathBuf,
  /// Where the values of the secrets are.
  pub store: &'a dyn TokenStore,
  /// Where the keys of the sealed secrets of the restore points are.
  pub points: &'a dyn TokenStore,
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
  /// Whether a recovery key is made for the secrets.
  pub recovery_key: bool,
  /// The profiles to include; all when empty.
  pub profiles: Vec<String>,
  /// Replace a file that exists.
  pub force: bool,
  /// The optional sections to include (saved versions, drafts, terminal layouts).
  pub extras: Extras,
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
  /// The recovery key, shown once and kept nowhere.
  pub recovery_key: Option<String>,
  /// The advice on the password, when secrets were sealed.
  pub password_hint: Option<String>,
}

/// The default name of an archive made at `now`.
fn default_name(now: u64) -> String {
  format!("{}-backup-{}.json", ws_product::slug(), ws_storage::file_stamp(now))
}

/// Everything that went into an archive besides its documents.
struct Assembled {
  archive: Archive,
  secrets: Option<usize>,
  unreadable: Vec<String>,
  warnings: Vec<String>,
  recovery_key: Option<String>,
  password_hint: Option<String>,
}

/// Collects the documents, the optional sections and (with a password) the sealed secrets into an archive, without writing it.
fn assemble(env: &Environment, args: &CreateArgs, password: Option<&str>) -> Result<Assembled, String> {
  if args.recovery_key && !args.include_secrets {
    return Err("--recovery-key belongs to the secrets: add --include-secrets.".into());
  }
  let made = create_backup(&env.data_dir, &env.home, &args.profiles, env!("CARGO_PKG_VERSION"), env.now)?;
  let (mut archive, mut warnings) = (made.archive, made.warnings);
  warnings.extend(add_extras(&mut archive, &env.data_dir, &env.home, args.extras));
  let (mut secrets, mut unreadable, mut recovery_key, mut password_hint) = (None, Vec::new(), None, None);
  if args.include_secrets {
    let password = password.ok_or("Secrets are sealed under a password; give one.")?;
    let list = Secrets::load(&env.data_dir.join("secrets.json"));
    let sealed = seal_into(&mut archive, &list, env.store, password, args.recovery_key)?;
    secrets = (sealed.included > 0).then_some(sealed.included);
    unreadable = sealed.unreadable;
    recovery_key = sealed.recovery_key;
    password_hint = Some(assess_password(password).hint);
  } else {
    note_omitted(&mut archive);
  }
  Ok(Assembled { archive, secrets, unreadable, warnings, recovery_key, password_hint })
}

/// Remembers a backup that was written: when, how big, where, and whether it has a password and a recovery key; never the password or the key.
fn remember(env: &Environment, path: &Path, assembled: &Assembled) {
  let size = std::fs::metadata(path).map(|metadata| metadata.len()).ok();
  let state = BackupState {
    last_backup: Some(env.now),
    secrets_password_set: assembled.secrets.is_some(),
    recovery_key_made: assembled.recovery_key.is_some(),
    last_attempt: Some(env.now),
    last_size: size,
    last_destination: Some(path.to_string_lossy().into_owned()),
    last_error: None,
  };
  let _ = state.save(&env.data_dir);
}

/// What a finished assembly reports.
fn finished(path: PathBuf, assembled: Assembled) -> Created {
  Created {
    path,
    sections: assembled.archive.section_names(),
    secrets: assembled.secrets,
    unreadable: assembled.unreadable,
    warnings: assembled.warnings,
    notes: assembled.archive.manifest.notes,
    recovery_key: assembled.recovery_key,
    password_hint: assembled.password_hint,
  }
}

/// Writes an archive of the data folder. A password is required with `include_secrets`, and a file that exists is kept unless `force`.
pub fn create(env: &Environment, args: &CreateArgs, password: Option<&str>) -> Result<Created, String> {
  let path = args.output.clone().unwrap_or_else(|| PathBuf::from(default_name(env.now)));
  if path.exists() && !args.force {
    return Err(format!("{} exists; use --force to replace it.", path.display()));
  }
  let assembled = assemble(env, args, password)?;
  assembled.archive.write(&path).map_err(|error| format!("Could not write {}: {error}", path.display()))?;
  remember(env, &path, &assembled);
  Ok(finished(path, assembled))
}

/// What a scheduled backup did.
#[derive(Clone, Debug)]
pub enum Scheduled {
  /// A backup was written.
  Written(Created),
  /// Nothing was written, for a reason that is not a failure of the app (no destination, the folder is offline).
  Skipped(String),
}

/// Writes one automatic backup into the destination folder of the settings, prunes the old ones the app made, and records the outcome in
/// the backup state. The secrets go in only when the settings ask for them and the password kept for scheduled backups opens them; a
/// backup without them says so in its notes. A destination that is missing (a disk that is not mounted) is never created: the backup is
/// skipped and the state says why, once.
pub fn scheduled(env: &Environment, settings: &BackupSettings, password: Option<&str>) -> Scheduled {
  let Some(destination) = settings.destination.clone() else { return Scheduled::Skipped("No destination folder is chosen.".into()) };
  let fail = |reason: String| {
    let mut state = BackupState::load(&env.data_dir);
    state.last_attempt = Some(env.now);
    state.last_error = Some(reason.clone());
    let _ = state.save(&env.data_dir);
    Scheduled::Skipped(reason)
  };
  if let Err(reason) = check_destination(&destination) {
    return fail(reason);
  }
  let args = CreateArgs {
    include_secrets: settings.include_secrets && password.is_some(),
    extras: Extras { history: settings.include_history, recovery: settings.include_recovery, terminals: settings.include_terminals },
    ..CreateArgs::default()
  };
  let assembled = match assemble(env, &args, password) {
    Ok(assembled) => assembled,
    Err(reason) => return fail(reason),
  };
  // A full disk is found before anything is written.
  if let Err(reason) = ensure_space(&destination, assembled.archive.to_text().len() as u64) {
    return fail(reason);
  }
  let name = auto_name(&ws_product::slug(), env.now);
  if let Err(error) = write_atomically(&destination, &name, &assembled.archive, &|| {}) {
    return fail(format!("Could not write the backup to {}: {error}", destination.display()));
  }
  let path = destination.join(&name);
  remember(env, &path, &assembled);
  // Old automatic backups beyond the retention rules are removed; files the app did not make are never touched.
  let _ = prune_automatic(&destination, &ws_product::slug(), settings);
  Scheduled::Written(finished(path, assembled))
}

/// What `backup verify` found.
#[derive(Clone, Debug)]
pub struct Verified {
  pub format_version: u64,
  pub app_version: String,
  pub created: u64,
  pub sections: Vec<String>,
  pub problems: Vec<String>,
  /// The sections that are damaged, and the ones a restore can still take.
  pub damaged: Vec<String>,
  pub intact: Vec<String>,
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
    damaged: check.damaged,
    intact: check.intact,
    unknown_sections: check.unknown_sections,
    secrets,
    secrets_count,
  })
}

/// What a restore does with a secret or an item that exists here and in the backup.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum OnConflict {
  /// Keep what is here.
  #[default]
  Keep,
  /// Take what the backup has.
  Replace,
  /// Keep both (a secret of the backup gets a new name; projects and settings are kept).
  Rename,
}

impl OnConflict {
  /// Reads the value of `--on-conflict`.
  pub fn parse(text: &str) -> Result<Self, String> {
    match text {
      "keep" => Ok(Self::Keep),
      "replace" => Ok(Self::Replace),
      "rename" => Ok(Self::Rename),
      other => Err(format!("--on-conflict is keep, replace or rename, not {other}")),
    }
  }
}

/// What `backup restore` is asked to do.
#[derive(Clone, Debug, Default)]
pub struct RestoreArgs {
  pub sections: Vec<String>,
  pub dry_run: bool,
  pub apply_trust: bool,
  /// The sections that are merged into what is here.
  pub merge: Vec<String>,
  pub on_conflict: OnConflict,
  /// `(from, to)` folder remaps.
  pub remap: Vec<(String, String)>,
  /// Restore the intact sections of a damaged archive.
  pub salvage: bool,
}

/// What `backup restore` did.
#[derive(Clone, Debug)]
pub struct Restored {
  pub report: ws_storage::RestoreReport,
  /// What happened to the secrets: `none`, `needs a password`, `checked` (a dry run), or `restored`.
  pub secrets: &'static str,
  /// How many secrets the backup holds (known once the password opened them).
  pub secrets_total: usize,
  /// The secrets that exist here as well.
  pub secrets_conflicts: Vec<String>,
  pub secrets_added: usize,
  pub secrets_replaced: usize,
  pub secrets_skipped: Vec<String>,
  /// `(name in the backup, name here)` of the secrets that were stored under a new name.
  pub secrets_renamed: Vec<(String, String)>,
  /// Restores that were interrupted and rolled back before this one started.
  pub recovered: Vec<String>,
}

/// Restores an archive. The secrets are restored only when the archive has them, they are selected and a password is given. A dry run
/// produces the same report as the real run and writes nothing.
pub fn restore(env: &Environment, path: &Path, args: &RestoreArgs, password: Option<&str>) -> Result<Restored, String> {
  let archive = Archive::read(path)?;
  // The password is tried before anything is written: a wrong one must not leave a half restore behind.
  let wants_secrets =
    archive.section(SECRETS_SECTION).is_some() && (args.sections.is_empty() || args.sections.iter().any(|name| name == SECRETS_SECTION));
  let mut list = Secrets::load(&env.data_dir.join("secrets.json"));
  let secrets_preview = match (wants_secrets, password) {
    (true, Some(password)) => Some(preview_from(&archive, &list, password)?),
    _ => None,
  };
  // A restore that was interrupted earlier is rolled back before anything else (a dry run changes nothing, so it leaves it alone).
  let recovered: Vec<String> = if args.dry_run {
    Vec::new()
  } else {
    recover_restores(&env.data_dir)
      .map_err(|error| format!("Could not finish an interrupted restore: {error}"))?
      .into_iter()
      .map(|point| point.id)
      .collect()
  };
  let options = RestoreOptions {
    sections: args.sections.clone(),
    dry_run: args.dry_run,
    apply_trust: args.apply_trust,
    merge: args.merge.clone(),
    on_conflict: if args.on_conflict == OnConflict::Replace { Conflicts::Replace } else { Conflicts::Keep },
    remap: args.remap.clone(),
    salvage: args.salvage,
    now: env.now,
    interrupt_after: None,
  };
  // Everything else is checked and written first; the secrets follow, so a damaged archive changes nothing at all.
  let report = restore_backup(&archive, &env.data_dir, &env.home, &options)?;
  let mut result = Restored {
    report,
    secrets: "none",
    secrets_total: 0,
    secrets_conflicts: Vec::new(),
    secrets_added: 0,
    secrets_replaced: 0,
    secrets_skipped: Vec::new(),
    secrets_renamed: Vec::new(),
    recovered,
  };
  for id in &result.report.pruned_points {
    forget_snapshot_key(id, env.points);
  }
  if !result.report.secrets_pending {
    return Ok(result);
  }
  let (Some(password), Some(preview)) = (password, secrets_preview) else {
    result.secrets = "needs a password";
    return Ok(result);
  };
  (result.secrets_total, result.secrets_conflicts) = (preview.total, preview.conflicts);
  if args.dry_run {
    result.secrets = "checked";
    return Ok(result);
  }
  // The current secrets are sealed into the restore point before any of them is replaced; a restore that wrote no file gets a point too.
  let id = match result.report.restore_point.clone() {
    Some(id) => id,
    None => {
      let point = ws_storage::begin_restore_point(&env.data_dir, &[], env.now).map_err(|error| format!("Could not make a restore point: {error}"))?;
      result.report.pruned_points = ws_storage::finish_restore_point(&env.data_dir, &point.id).map_err(|error| error.to_string())?;
      for pruned in &result.report.pruned_points {
        forget_snapshot_key(pruned, env.points);
      }
      result.report.restore_point = Some(point.id.clone());
      point.id
    }
  };
  // A failure from here on puts the files and the secrets back, so a restore never ends half done.
  let undone = |env: &Environment, error: String| match undo(env) {
    Ok(_) => format!("{error} Everything this restore changed was put back."),
    Err(problem) => format!("{error} Putting things back failed too ({problem}); run the undo command."),
  };
  if let Err(error) = snapshot_to(&restore_point_dir(&env.data_dir, &id), &id, &list, env.store, env.points) {
    return Err(undone(env, error));
  }
  let policy = match args.on_conflict {
    OnConflict::Keep => SecretConflict::Keep,
    OnConflict::Replace => SecretConflict::Replace,
    OnConflict::Rename => SecretConflict::Rename,
  };
  let restored = match restore_from(&archive, &mut list, env.store, password, policy) {
    Ok(restored) => restored,
    Err(error) => return Err(undone(env, error)),
  };
  // A secret the credential store refused is a failure of the restore, not a detail: everything is put back. A secret kept because it
  // exists is no failure. The message gives the reason and the count, never a name.
  let failed: Vec<&String> = restored.report.skipped.iter().filter(|text| !text.ends_with(": already exists")).collect();
  if let Some(first) = failed.first() {
    let reason = first.split_once(": ").map_or(first.as_str(), |(_, reason)| reason);
    return Err(undone(env, format!("{} secret(s) could not be stored ({reason}).", failed.len())));
  }
  result.secrets = "restored";
  (result.secrets_added, result.secrets_replaced, result.secrets_skipped) =
    (restored.report.added, restored.report.replaced, restored.report.skipped);
  result.secrets_renamed = restored.renamed;
  Ok(result)
}

/// What `backup undo` put back.
#[derive(Clone, Debug)]
pub struct Undone {
  /// The restore point that was undone.
  pub id: String,
  /// How many files were put back or removed.
  pub files: usize,
  /// How many secrets were put back (`None` when the point held none).
  pub secrets: Option<usize>,
}

/// Undoes the newest restore: its files, and its secrets when the restore point holds them.
pub fn undo(env: &Environment) -> Result<Undone, String> {
  let point = undo_restore(&env.data_dir)?;
  let mut secrets = None;
  if point.secrets {
    let mut list = Secrets::load(&env.data_dir.join("secrets.json"));
    secrets = Some(undo_from(&restore_point_dir(&env.data_dir, &point.id), &point.id, &mut list, env.store, env.points)?);
    forget_snapshot_key(&point.id, env.points);
  }
  Ok(Undone { id: point.id, files: point.files.len(), secrets })
}
