//! The computer's settings pages as a paired phone uses them: trust, environments, secrets, profiles, skills, storage, backups and
//! the project list. Secrets and variable values only travel towards the computer. What changes something that cannot simply be
//! set back needs the user's trust in paired phones.

use crate::{
  host,
  remote::RemoteAccess,
  remote_views::{listed, Job},
  strings::tr,
};
use gpui_kit::*;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use ws_hosting::{backup, Secrets};
use ws_remote::{BackupAction, EnvironmentAction, ProfileAction, SecretAction};

/// Refuses what only a trusted phone may do.
fn trusted(cx: &App) -> Result<(), String> {
  if cx.try_global::<RemoteAccess>().is_some_and(RemoteAccess::phones_trusted) {
    Ok(())
  } else {
    Err(tr("remoteTrustOff").to_string())
  }
}

/// The projects trusted in any window's profile, each by folder.
pub(crate) fn trust_list(cx: &App) -> Value {
  let mut found = std::collections::BTreeSet::new();
  for (_, workspace) in host::windows(cx) {
    found.extend(workspace.read(cx).remote_trust_list(cx));
  }
  let projects: Vec<Value> = found
    .into_iter()
    .map(|path| {
      let name = path.file_name().map(|name| name.to_string_lossy().into_owned());
      json!({ "path": path.to_string_lossy(), "name": name })
    })
    .collect();
  json!({ "projects": projects })
}

/// Takes a project's trust back in every window, which stops what it allowed.
pub(crate) fn distrust(project: &str, cx: &mut App) -> Result<Value, String> {
  for (window, workspace) in host::windows(cx) {
    let root = PathBuf::from(project);
    window
      .update(cx, |_, window, cx| workspace.update(cx, |this, cx| this.revoke_trust_for(root, window, cx)))
      .map_err(|_| tr("remoteNoProject").to_string())?;
  }
  Ok(trust_list(cx))
}

/// Reads or changes the environment profiles of a listed project; only the names of variables are answered.
pub(crate) fn environment(project: &str, action: &EnvironmentAction, cx: &App) -> Result<Value, String> {
  listed(project, cx)?;
  let root = crate::trust_gate::key(Path::new(project));
  let path = ws_storage::Environments::default_path();
  let mut environments = ws_storage::Environments::load(&path);
  if *action != EnvironmentAction::List {
    trusted(cx)?;
    match action {
      EnvironmentAction::Set { profile, name, value } => {
        // A value that looks like a credential belongs among the secrets, as on the computer.
        if ws_terminal::is_credential_name(name) {
          return Err(crate::strings::trf("gitToolsNameLooksLike", &[name]));
        }
        environments.set(&root, profile, name, value)?;
      }
      EnvironmentAction::Remove { profile, name } => {
        environments.remove(&root, profile, name);
      }
      EnvironmentAction::Activate { profile } => environments.activate(&root, profile)?,
      EnvironmentAction::List => {}
    }
    environments.save(&path).map_err(|error| crate::strings::trf("gitToolsSaveEnvironmentFailed", &[&error]))?;
  }
  let (_, active) = environments.profile_names(&root);
  let profiles: Vec<Value> = environments.projects.get(&root).map_or_else(Vec::new, |project| {
    project.profiles.iter().map(|(name, variables)| json!({ "name": name, "variables": variables.keys().collect::<Vec<_>>() })).collect()
  });
  Ok(json!({ "active": active, "profiles": profiles }))
}

/// Reads or changes the named secrets off the interface thread, since the credential store can take a while.
pub(crate) fn secrets(action: &SecretAction, cx: &App) -> Result<Job, String> {
  if *action != SecretAction::List {
    trusted(cx)?;
  }
  let action = action.clone();
  Ok(Box::new(move || {
    let mut secrets = Secrets::load(&crate::secrets_list::secrets_path());
    match &action {
      SecretAction::List => {}
      SecretAction::Set { name, category, value } => secrets.set(name, category, value)?,
      SecretAction::Remove { name } => secrets.remove(name)?,
    }
    let listed: Vec<Value> =
      secrets.items.iter().map(|secret| json!({ "name": secret.name, "category": secret.category, "description": secret.description })).collect();
    Ok(json!({ "secrets": listed }))
  }))
}

/// Lists the app's profiles, or adds, renames or deletes one.
pub(crate) fn profiles(action: &ProfileAction, cx: &mut App) -> Result<Value, String> {
  if *action != ProfileAction::List {
    trusted(cx)?;
  }
  let named = |name: &str| Some(name.trim().to_string()).filter(|name| !name.is_empty()).ok_or_else(|| tr("profilesEnterName").to_string());
  match action {
    ProfileAction::List => {}
    ProfileAction::Add { name } => {
      let name = named(name)?;
      crate::profiles::update_profiles(cx, |list| list.add(&name)).ok_or_else(|| tr("profilesEnterName").to_string())?;
    }
    ProfileAction::Rename { profile: id, name } => {
      let name = named(name)?;
      crate::profiles::update_profiles(cx, |list| list.rename(id, &name));
    }
    ProfileAction::Delete { profile: id } => {
      let (window, workspace) = host::windows(cx).into_iter().next().ok_or_else(|| tr("remoteNoProject").to_string())?;
      window
        .update(cx, |_, window, cx| workspace.update(cx, |this, cx| this.remote_delete_profile(id, window, cx)))
        .map_err(|_| tr("remoteNoProject").to_string())??;
    }
  }
  let open: Vec<String> = host::windows(cx).into_iter().map(|(_, workspace)| workspace.read(cx).remote_profile()).collect();
  let list = crate::profiles::profile_list(cx);
  let profiles: Vec<Value> = list
    .profiles
    .iter()
    .map(|profile| json!({ "id": profile.id, "name": profile.name, "open": open.contains(&profile.id), "default": profile.is_default() }))
    .collect();
  Ok(json!({ "profiles": profiles }))
}

/// The skill folders of the assistants and of the project in front, read off the interface thread.
pub(crate) fn skills(cx: &App) -> Result<Job, String> {
  let project = host::windows(cx).first().and_then(|(_, workspace)| workspace.read(cx).active_project());
  Ok(Box::new(move || {
    let home = std::env::home_dir().unwrap_or_default();
    let mut folders = vec![
      ("Claude Code", home.join(".claude/skills")),
      ("Codex", home.join(".codex/skills")),
      ("Codex", home.join(".codex/skills/.system")),
      ("Shared", home.join(".agents/skills")),
    ];
    folders.extend(project.map(|project| ("Project", project.join(".claude/skills"))));
    let mut found = Vec::new();
    for (owner, folder) in folders {
      let Ok(entries) = std::fs::read_dir(folder) else { continue };
      for entry in entries.flatten() {
        let Ok(text) = std::fs::read_to_string(entry.path().join("SKILL.md")) else { continue };
        let fallback = entry.file_name().to_string_lossy().into_owned();
        let skill = crate::chat::completion::read_skill(&text, fallback, "");
        found.push((owner, skill.name.to_string(), skill.description.to_string()));
      }
    }
    found.sort();
    let skills: Vec<Value> =
      found.into_iter().map(|(owner, name, description)| json!({ "owner": owner, "name": name, "description": description })).collect();
    Ok(json!({ "skills": skills }))
  }))
}

/// Measures the app's data, after removing the named leftover when one is given.
pub(crate) fn storage(clean: Option<String>, cx: &App) -> Result<Job, String> {
  if clean.is_some() {
    trusted(cx)?;
  }
  Ok(Box::new(move || crate::settings_window::remote_storage(clean.as_deref())))
}

/// Works on the newest backup off the interface thread. Restoring writes what the app loads when it next starts.
pub(crate) fn backups(action: &BackupAction, cx: &App) -> Result<Job, String> {
  if matches!(action, BackupAction::Restore { .. } | BackupAction::Undo) {
    trusted(cx)?;
  }
  let action = action.clone();
  Ok(Box::new(move || {
    let newest = || {
      ws_storage::BackupState::load(&ws_storage::data_dir())
        .last_destination
        .map(PathBuf::from)
        .filter(|path| path.is_file())
        .ok_or_else(|| tr("remoteNoBackup").to_string())
    };
    match action {
      BackupAction::Check => {
        let found = backup::verify(&newest()?, None)?;
        Ok(json!({ "created": found.created, "sections": found.sections, "problems": found.problems.len() }))
      }
      BackupAction::Preview | BackupAction::Restore { .. } => {
        let path = newest()?;
        let merge = matches!(action, BackupAction::Restore { merge: true });
        let mut args = backup::RestoreArgs { dry_run: action == BackupAction::Preview, ..Default::default() };
        if merge {
          // Merging needs the sections named; those of a preview are all of them.
          let all = backup::verify(&path, None)?.sections;
          (args.merge, args.sections, args.on_conflict) = (all.clone(), all, backup::OnConflict::Keep);
        }
        let done = crate::workspace::run_engine(|env| backup::restore(env, &path, &args, None))?;
        let sections: Vec<Value> = done
          .report
          .previews
          .iter()
          .map(|section| json!({ "name": section.name, "items": section.items.max(section.documents), "replaces": section.replaces.len() }))
          .collect();
        Ok(json!({ "sections": sections, "restored": !args.dry_run, "sign_in": done.report.sign_in.len() }))
      }
      BackupAction::Undo => {
        let undone = crate::workspace::run_engine(backup::undo)?;
        Ok(json!({ "files": undone.files }))
      }
    }
  }))
}

/// The project list as the file the computer exports.
pub(crate) fn export_workspace(cx: &App) -> Result<Value, String> {
  let (_, workspace) = host::windows(cx).into_iter().next().ok_or_else(|| tr("remoteNoProject").to_string())?;
  Ok(json!({ "text": workspace.read(cx).remote_export_workspace() }))
}

/// Adds the projects of an exported list to the first window.
pub(crate) fn import_workspace(text: &str, cx: &mut App) -> Result<Value, String> {
  trusted(cx)?;
  let home = std::env::home_dir().unwrap_or_default();
  let imported = ws_storage::import_workspace(text, &home)?;
  let missing = imported.missing.len();
  let (_, workspace) = host::windows(cx).into_iter().next().ok_or_else(|| tr("remoteNoProject").to_string())?;
  let added = workspace.update(cx, |this, cx| this.remote_import_projects(imported, cx));
  Ok(json!({ "added": added, "missing": missing }))
}
