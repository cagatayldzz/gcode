//! Putting a backup archive back: the preview that says what a restore would do, the merge of sections that already exist, the remapping of
//! folders, and the transactional write with a restore point. A dry run and a real run build the same report; only the last step differs.

use crate::{
  backup::{split_name, Archive, KNOWN_KINDS, SECRETS_SECTION},
  backup_data::{profile_dir, read_object, rewrite_paths, PER_PROFILE, PROFILES_FILE, SHARED},
  backup_extras::{bundle_folder, bundle_of},
  profiles::valid_id,
  restore_points,
  schema::{document_version, migrate_document},
  workspace_export::local,
  Profile, ProfileList, Schema, DEFAULT_PROFILE,
};
use serde_json::{json, Map, Value};
use std::{
  fs,
  path::{Path, PathBuf},
};

/// What to do when an item of a merged section exists here as well.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Conflicts {
  /// Keep what is here.
  #[default]
  Keep,
  /// Take what the archive has.
  Replace,
}

/// What a restore is asked to do.
#[derive(Clone, Debug, Default)]
pub struct RestoreOptions {
  /// The sections to restore: a full name (`projects/work`) or a kind (`projects`). Empty means every section.
  pub sections: Vec<String>,
  /// Report what would change and write nothing.
  pub dry_run: bool,
  /// The user's explicit decision to trust the projects and grant the secrets the archive lists. Without it they are only reported.
  pub apply_trust: bool,
  /// The sections (named like `sections`) that are merged into what is here instead of replacing it.
  pub merge: Vec<String>,
  /// What a merge does with an item that exists here and differs.
  pub on_conflict: Conflicts,
  /// Folder remaps, `(from, to)`: a path that starts with `from` (after `~` is expanded) is moved under `to`. For a projects folder that
  /// has a different place on this machine.
  pub remap: Vec<(String, String)>,
  /// Restore the intact sections of a damaged archive instead of refusing it.
  pub salvage: bool,
  /// The time, in seconds since the epoch, that names the restore point.
  pub now: u64,
  /// For tests: stop as if the process died after writing this many files, leaving the restore point unfinished.
  pub interrupt_after: Option<usize>,
}

/// A project of the archive whose folder does not exist on this machine.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MissingProject {
  pub path: PathBuf,
  /// Where it was cloned from, so it can be cloned again.
  pub remote_url: Option<String>,
}

/// The trust an archive carries, which a restore shows for review instead of applying.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TrustReview {
  /// The projects the archive trusted, as folders on this machine.
  pub projects: Vec<PathBuf>,
  /// Those of them whose folder does not exist here.
  pub missing: Vec<PathBuf>,
  /// The credential grants, each as `SECRET for PROJECT (PROCESS)`.
  pub grants: Vec<String>,
}

/// One section as the preview lists it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SectionPreview {
  pub name: String,
  /// `replace` or `merge`.
  pub mode: &'static str,
  /// How many documents it holds.
  pub documents: usize,
  /// How many projects, accounts or trusted entries it holds (0 for settings).
  pub items: usize,
  /// The files here that it replaces.
  pub replaces: Vec<String>,
}

/// An item that exists here and in the archive with different content.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Conflict {
  pub section: String,
  pub what: String,
}

/// What a restore did, or with `dry_run` would do.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RestoreReport {
  /// The sections written (or that would be).
  pub restored: Vec<String>,
  /// Every selected section with what it holds and what it replaces: the preview.
  pub previews: Vec<SectionPreview>,
  /// Items that exist here and in the archive and differ.
  pub conflicts: Vec<Conflict>,
  /// Sections of a newer build that this one left alone.
  pub unknown_sections: Vec<String>,
  /// Documents written by a newer build: this build keeps the settings it does not know, but cannot show them.
  pub newer_documents: Vec<String>,
  /// Sections that were damaged and left out (only with `salvage`).
  pub damaged: Vec<String>,
  /// Whether the archive has secrets that the caller still has to open with the password.
  pub secrets_pending: bool,
  /// Restored projects whose folder does not exist on this machine.
  pub missing_projects: Vec<MissingProject>,
  /// Accounts that came back without a token and need to sign in again.
  pub sign_in: Vec<String>,
  /// The trust the archive carries (`None` when it has none or its section was not selected).
  pub trust: Option<TrustReview>,
  /// Whether the trust was written, which only `apply_trust` does.
  pub trust_applied: bool,
  /// Profiles that were added to the list because the archive brought their data.
  pub profiles_added: Vec<String>,
  /// The restore point made before the first write; `None` for a dry run or when nothing was written.
  pub restore_point: Option<String>,
  /// Restore points that were removed because newer ones took their place.
  pub pruned_points: Vec<String>,
}

/// Whether `selector` picks the section `name`: the full name, or its kind alone.
fn selects(selector: &str, name: &str) -> bool {
  selector == name || (!selector.contains('/') && split_name(name).0 == selector)
}

/// A document taken out of a section: its file name, how it is versioned and its content.
type Found = (&'static str, Option<&'static Schema>, Map<String, Value>);

/// The documents of a section, keeping only those this build knows by name, so a crafted archive cannot name any other file.
fn documents_of(archive: &Archive, name: &str) -> Result<Vec<Found>, String> {
  let text = archive.section(name).ok_or_else(|| format!("The backup has no section {name}."))?;
  let root: Value = serde_json::from_str(text).map_err(|_| format!("The section {name} is not readable."))?;
  let Some(Value::Object(documents)) = root.get("documents") else { return Err(format!("The section {name} holds no documents.")) };
  let (kind, _) = split_name(name);
  let allowed: Vec<(&'static str, Option<&'static Schema>)> = match name {
    "profiles" => vec![(PROFILES_FILE, Some(&crate::PROFILES))],
    "settings" => SHARED.iter().map(|document| (document.file, document.schema)).collect(),
    "terminals" => vec![("terminal_layouts.json", Some(&crate::TERMINAL_LAYOUTS))],
    _ => PER_PROFILE.iter().filter(|(section_kind, _)| *section_kind == kind).map(|(_, document)| (document.file, document.schema)).collect(),
  };
  Ok(allowed.into_iter().filter_map(|(file, schema)| Some((file, schema, documents.get(file)?.as_object()?.clone()))).collect())
}

/// The strings of an array field of an object.
fn strings_of(object: &Map<String, Value>, key: &str) -> Vec<String> {
  object.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(|item| item.as_str().map(str::to_owned)).collect()
}

/// Whether a folder is certainly gone (a folder that cannot be read for another reason is not counted).
fn is_gone(path: &Path) -> bool {
  matches!(fs::metadata(path), Err(error) if error.kind() == std::io::ErrorKind::NotFound)
}

/// A path with both kinds of separator as `/`, so that a folder written on one system matches on another.
fn normalized(text: &str) -> String {
  text.replace('\\', "/")
}

/// Moves `text` under another folder when it starts with `from` (compared part by part, with either separator). `to` may start with `~`.
fn remapped(text: &str, remap: &[(String, String)], home: &Path) -> String {
  let normal = normalized(text);
  for (from, to) in remap {
    let from = normalized(&local(from, home).to_string_lossy());
    let from = from.trim_end_matches('/');
    let Some(rest) = normal.strip_prefix(from).filter(|rest| rest.is_empty() || rest.starts_with('/')) else { continue };
    let target = local(to, home).to_string_lossy().into_owned();
    // The result keeps the separator style of the destination.
    return if target.contains('\\') {
      format!("{}{}", target.trim_end_matches('\\'), rest.replace('/', "\\"))
    } else {
      format!("{}{}", target.trim_end_matches('/'), rest)
    };
  }
  text.to_owned()
}

/// How an item of a list is named for a person.
fn label_of(item: &Value, fields: &[&str]) -> String {
  let parts: Vec<&str> = fields.iter().filter_map(|field| item.get(field).and_then(Value::as_str)).filter(|text| !text.is_empty()).collect();
  if parts.is_empty() {
    item.to_string()
  } else {
    parts.join(" ")
  }
}

/// Merges the list `key` of the archive into the one in `out`: items that are new are added; an item that exists (same `identity`
/// fields, or the same content when there are none) and differs is a conflict, and the archive's version wins only with `replace`.
fn merge_list(
  out: &mut Map<String, Value>,
  archive: &Map<String, Value>,
  key: &str,
  identity: &[&str],
  replace: bool,
  section: &str,
  conflicts: &mut Vec<Conflict>,
) {
  let Some(Value::Array(theirs)) = archive.get(key) else { return };
  let mut ours = out.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
  let same = |a: &Value, b: &Value| if identity.is_empty() { a == b } else { identity.iter().all(|field| a.get(field) == b.get(field)) };
  for item in theirs {
    match ours.iter().position(|existing| same(existing, item)) {
      None => ours.push(item.clone()),
      Some(index) if ours[index] != *item => {
        conflicts.push(Conflict {
          section: section.to_owned(),
          what: format!("{} exists here and differs", label_of(item, if identity.is_empty() { &[] } else { identity })),
        });
        if replace {
          ours[index] = item.clone();
        }
      }
      Some(_) => {}
    }
  }
  out.insert(key.to_owned(), Value::Array(ours));
}

/// Merges a document of the archive into the one that is here, by what the document holds.
fn merge_document(
  file: &str,
  ours: Map<String, Value>,
  theirs: &Map<String, Value>,
  replace: bool,
  section: &str,
  conflicts: &mut Vec<Conflict>,
) -> Map<String, Value> {
  let mut out = ours;
  match file {
    "projects.json" => {
      merge_list(&mut out, theirs, "projects", &["path"], replace, section, conflicts);
      merge_list(&mut out, theirs, "categories", &["id"], replace, section, conflicts);
      // The project that is open here stays open.
      if !out.contains_key("active") || out["active"].is_null() {
        if let Some(active) = theirs.get("active") {
          out.insert("active".to_owned(), active.clone());
        }
      }
    }
    "accounts.json" => merge_list(&mut out, theirs, "accounts", &["provider", "host", "organization", "username"], replace, section, conflicts),
    "trust.json" => {
      merge_list(&mut out, theirs, "projects", &[], replace, section, conflicts);
      merge_list(&mut out, theirs, "grants", &[], replace, section, conflicts);
    }
    _ => {
      for (key, value) in theirs {
        match out.get(key) {
          None => {
            out.insert(key.clone(), value.clone());
          }
          Some(existing) if existing != value && key != crate::VERSION_KEY => {
            conflicts.push(Conflict { section: section.to_owned(), what: format!("{file}: {key} exists here and differs") });
            if replace {
              out.insert(key.clone(), value.clone());
            }
          }
          Some(_) => {}
        }
      }
    }
  }
  // The version never goes down.
  let version = out.get(crate::VERSION_KEY).and_then(Value::as_u64).max(theirs.get(crate::VERSION_KEY).and_then(Value::as_u64));
  if let Some(version) = version {
    out.insert(crate::VERSION_KEY.to_owned(), version.into());
  }
  out
}

/// A file a restore is about to write.
struct Planned {
  /// Relative to the data folder.
  relative: String,
  value: Value,
  /// The bytes of a file that is not a JSON document (a saved version or a draft); `value` is unused then.
  raw: Option<Vec<u8>>,
  /// Written with the owner-only mode.
  private: bool,
}

/// Writes one planned file: private when it holds trust or a key reference, otherwise through the safe JSON writer that keeps the replaced
/// file as `<name>.bak`.
fn write_planned(data_dir: &Path, item: &Planned) -> Result<(), String> {
  let path = data_dir.join(&item.relative);
  let result = if let Some(bytes) = &item.raw {
    path.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| crate::write_private(&path, bytes))
  } else if item.private {
    let text = serde_json::to_string_pretty(&item.value).map_err(|error| error.to_string())? + "\n";
    path.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| crate::write_private(&path, text.as_bytes()))
  } else {
    crate::write_json(&path, &item.value)
  };
  result.map_err(|error| format!("Could not write {}: {error}", item.relative))
}

/// Puts the selected sections of `archive` back into `data_dir` for the machine whose home folder is `home`.
///
/// The archive is verified first and nothing is written if it is damaged (unless `salvage` takes the intact sections). Documents from an
/// older build go through the schema migrations. Before the first write the files that will change are copied to a restore point; the
/// files are then replaced one by one, and a failure puts every one back. The trust and credential grants are never applied unless
/// `options.apply_trust` says the user decided so, and accounts come back without tokens. The `secrets` section is not handled here: the
/// report says whether it is pending. The report of a dry run is the report of the real run.
pub fn restore(archive: &Archive, data_dir: &Path, home: &Path, options: &RestoreOptions) -> Result<RestoreReport, String> {
  let verification = archive.verify();
  let mut report = RestoreReport::default();
  if !verification.is_ok() {
    if !options.salvage {
      return Err(format!("{} Restore the intact sections with --salvage.", verification.problems.join(" ")));
    }
    report.damaged = verification.damaged.clone();
  }
  let names = archive.section_names();
  for selector in &options.sections {
    if !names.iter().any(|name| selects(selector, name)) {
      return Err(format!("The backup has no section {selector}."));
    }
  }
  let from_archive = |text: &str| remapped(&local(text, home).to_string_lossy(), &options.remap, home);
  let mut plan: Vec<Planned> = Vec::new();
  let mut needed_profiles: Vec<String> = Vec::new();
  let chosen = names.iter().filter(|name| options.sections.is_empty() || options.sections.iter().any(|selector| selects(selector, name)));
  for name in chosen {
    let (kind, profile) = split_name(name);
    if report.damaged.contains(name) {
      continue;
    }
    if !KNOWN_KINDS.contains(&kind) {
      report.unknown_sections.push(name.clone());
      continue;
    }
    if name == SECRETS_SECTION {
      report.secrets_pending = true;
      continue;
    }
    // A profile id names a folder, so an id that could leave the data folder is refused.
    if profile.is_some_and(|profile| !valid_id(profile)) {
      return Err(format!("The section {name} names a profile that is not valid."));
    }
    let folder = profile.map_or_else(|| data_dir.to_path_buf(), |id| profile_dir(data_dir, id));
    // Archive names stay stable while restore points record the actual destination.
    let prefix = folder.strip_prefix(data_dir).expect("profile folders are inside the data directory");
    let merging = options.merge.iter().any(|selector| selects(selector, name));
    let mut preview =
      SectionPreview { name: name.clone(), mode: if merging { "merge" } else { "replace" }, documents: 0, items: 0, replaces: Vec::new() };
    let mut written = false;
    // History and drafts are bundles of files: each is written under the profile's folder, replacing a file of the same name.
    if let Some(folder_name) = bundle_folder(kind) {
      let Some(profile) = profile else { return Err(format!("The section {name} names no profile.")) };
      let text = archive.section(name).ok_or_else(|| format!("The backup has no section {name}."))?;
      for (relative, bytes) in bundle_of(text, name)? {
        let target = prefix.join(folder_name).join(relative).to_string_lossy().into_owned();
        preview.documents += 1;
        if data_dir.join(&target).is_file() {
          preview.replaces.push(target.clone());
        }
        plan.push(Planned { relative: target, value: Value::Null, raw: Some(bytes), private: true });
      }
      report.restored.push(name.clone());
      report.previews.push(preview);
      if profile != DEFAULT_PROFILE && !needed_profiles.iter().any(|known| known == profile) {
        needed_profiles.push(profile.to_owned());
      }
      continue;
    }
    for (file, schema, mut contents) in documents_of(archive, name)? {
      // A document of an older build is migrated before it is written; one of a newer build is kept as it is.
      if let Some(schema) = schema {
        if document_version(&contents) > schema.version() {
          report.newer_documents.push(format!("{name}: {file}"));
        }
        contents = migrate_document(schema, contents);
      }
      rewrite_paths(file, &mut contents, &from_archive);
      preview.documents += 1;
      match kind {
        "profiles" => {
          // The profile list is merged below, never replaced: the profiles of this machine stay.
          written = true;
          continue;
        }
        "projects" => {
          let items = contents.get("projects").and_then(Value::as_array).cloned().unwrap_or_default();
          preview.items += items.len();
          for item in &items {
            let Some(path) = item.get("path").and_then(Value::as_str) else { continue };
            if is_gone(Path::new(path)) && !report.missing_projects.iter().any(|known| known.path == Path::new(path)) {
              let remote_url = item.get("remote_url").and_then(Value::as_str).map(str::to_owned);
              report.missing_projects.push(MissingProject { path: PathBuf::from(path), remote_url });
            }
          }
        }
        "accounts" => {
          for item in contents.get("accounts").and_then(Value::as_array).into_iter().flatten() {
            preview.items += 1;
            let text = |key: &str| item.get(key).and_then(Value::as_str).unwrap_or_default();
            report.sign_in.push(format!("{} {} {}", text("provider"), text("host"), text("username")).trim().to_owned());
          }
        }
        "trust" => {
          let projects: Vec<PathBuf> = strings_of(&contents, "projects").into_iter().map(PathBuf::from).collect();
          let grants: Vec<String> = contents
            .get("grants")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|grant| {
              let text = |key: &str| grant.get(key).and_then(Value::as_str);
              format!(
                "{} for {} ({})",
                text("secret").unwrap_or("?"),
                text("project").unwrap_or("every trusted project"),
                text("process").unwrap_or("every process")
              )
            })
            .collect();
          preview.items += projects.len() + grants.len();
          let missing = projects.iter().filter(|project| is_gone(project)).cloned().collect();
          report.trust = Some(TrustReview { projects, missing, grants });
          // Trust is a decision of the person on this machine: without it, the document is shown and not written.
          if !options.apply_trust {
            continue;
          }
          report.trust_applied = true;
        }
        _ => {}
      }
      let target = if profile.is_some() { folder.join(file) } else { crate::data_file(data_dir, file) };
      let relative = target.strip_prefix(data_dir).expect("documents are inside the data directory").to_string_lossy().into_owned();
      if merging {
        let ours = read_object(&target, schema).unwrap_or_default();
        contents = merge_document(file, ours, &contents, options.on_conflict == Conflicts::Replace, name, &mut report.conflicts);
      } else if target.is_file() {
        preview.replaces.push(relative.clone());
      }
      plan.push(Planned { relative, value: Value::Object(contents), raw: None, private: matches!(file, "trust.json" | "commit.json") });
      written = true;
    }
    if written {
      report.restored.push(name.clone());
    }
    report.previews.push(preview);
    if let Some(profile) = profile.filter(|profile| *profile != DEFAULT_PROFILE) {
      if written && !needed_profiles.iter().any(|known| known == profile) {
        needed_profiles.push(profile.to_owned());
      }
    }
  }
  // The profiles the restored data belongs to must be in the list, or their folders would never be opened. The profiles of the archive
  // that the list lacks are added when the list itself is restored; the local ones are never removed or renamed.
  let wanted_all = report.restored.iter().any(|name| name == "profiles");
  let list_path = crate::data_file(data_dir, PROFILES_FILE);
  let mut list = ProfileList::load(&list_path);
  for entry in &archive.manifest.profiles {
    let needed = wanted_all || needed_profiles.contains(&entry.id);
    if needed && valid_id(&entry.id) && list.get(&entry.id).is_none() {
      list.profiles.push(Profile { id: entry.id.clone(), name: entry.name.clone() });
      report.profiles_added.push(entry.id.clone());
    }
  }
  if !report.profiles_added.is_empty() {
    let items: Vec<Value> = list.profiles.iter().map(|profile| json!({ "id": profile.id, "name": profile.name })).collect();
    let value = crate::stamped(&list_path, &crate::PROFILES, json!({ "profiles": items, "last": list.last }));
    let relative = list_path.strip_prefix(data_dir).expect("the registry is inside the data directory").to_string_lossy().into_owned();
    plan.push(Planned { relative, value, raw: None, private: false });
  }
  if options.dry_run || plan.is_empty() {
    return Ok(report);
  }
  apply(data_dir, &plan, options, &mut report)?;
  Ok(report)
}

/// Replaces the planned files under a restore point: an error puts every file back, and a restore that is interrupted leaves the point
/// `applying`, which the next start rolls back (see [`restore_points::recover`]).
fn apply(data_dir: &Path, plan: &[Planned], options: &RestoreOptions, report: &mut RestoreReport) -> Result<(), String> {
  restore_points::recover(data_dir).map_err(|error| format!("Could not finish an interrupted restore: {error}"))?;
  let relative: Vec<String> = plan.iter().map(|item| item.relative.clone()).collect();
  let point = restore_points::begin(data_dir, &relative, options.now).map_err(|error| format!("Could not make a restore point: {error}"))?;
  for (index, item) in plan.iter().enumerate() {
    if options.interrupt_after == Some(index) {
      return Err("The restore was interrupted.".into());
    }
    if let Err(error) = write_planned(data_dir, item) {
      let undone = restore_points::rollback(data_dir, &point.id);
      return Err(match undone {
        Ok(_) => format!("{error} Nothing was changed."),
        Err(problem) => format!("{error} The files could not all be put back ({problem}); the next start tries again."),
      });
    }
  }
  report.pruned_points = restore_points::finish(data_dir, &point.id).map_err(|error| format!("Could not finish the restore point: {error}"))?;
  report.restore_point = Some(point.id);
  Ok(())
}
