//! What the paired phone looks at: the files and the repository of a project or a conversation, and the terminals. A file can
//! also be saved, which goes through what the desktop's editors know about it. Folders are resolved from what the computer lists, so a phone never names a folder of its own.

use crate::host;
use crate::strings::{tr, trf};
use gpui_kit::*;
use serde_json::{json, Value};
use std::path::PathBuf;
use ws_remote::{BrowseError, DeviceAction, Method, Place, SaveError};

/// The rows of a terminal sent to the phone, from the end.
const SCREEN_LINES: usize = 500;

/// Work that answers a request off the interface thread.
pub(crate) type Job = Box<dyn FnOnce() -> Result<Value, String> + Send>;

/// The words for why something cannot be shown.
fn words(error: BrowseError) -> String {
  match error {
    BrowseError::Missing => tr("remoteNoFile"),
    BrowseError::Binary => tr("remoteNotText"),
    BrowseError::NoRepository => tr("remoteNoRepository"),
  }
  .to_string()
}

/// The folder a place means: a listed project, or where a conversation works.
pub(crate) fn root(place: &Place, cx: &App) -> Result<PathBuf, String> {
  if let Some(thread) = &place.thread {
    let (chat, _) = host::find(thread, cx)?;
    let conversation = &chat.read(cx).conversation;
    // The changed files a conversation lists are named from the top of their repository.
    let changed = conversation.current_turn().and_then(|turn| conversation.turn_changes.get(&turn));
    return Ok(changed.map_or_else(|| conversation.folder.clone(), |changes| changes.root.clone()));
  }
  let project = place.project.as_deref().unwrap_or_default();
  listed(project, cx)?;
  Ok(PathBuf::from(project))
}

/// Refuses a project the computer does not list.
pub(crate) fn listed(project: &str, cx: &App) -> Result<(), String> {
  if host::projects(cx).contains_key(project) {
    Ok(())
  } else {
    Err(tr("remoteNoProject").to_string())
  }
}

/// Where the user's snippets of the profile in front are kept.
fn snippets_file(cx: &App) -> Result<PathBuf, String> {
  let window = crate::host::windows(cx).into_iter().next().ok_or_else(|| tr("remoteNoProject").to_string())?;
  Ok(window.1.read(cx).remote_snippets_file(cx))
}

/// The words for why a file was not saved.
fn save_words(error: SaveError) -> String {
  match error {
    SaveError::Browse(error) => words(error),
    SaveError::TooLarge => tr("remoteTooLarge").to_string(),
    SaveError::ReadOnly => tr("remoteReadOnly").to_string(),
    SaveError::Io(error) => trf("remoteSaveFailed", &[&error]),
  }
}

/// The work for a request about one file. What the desktop's editors hold is taken now, on the interface thread; the disk is
/// read and written by the job.
fn file_job(method: &Method, place: &Place, relative: &str, cx: &App) -> Result<Job, String> {
  let root = root(place, cx)?;
  let path = root.join(relative);
  let windows: Vec<_> = host::windows(cx).into_iter().map(|(_, workspace)| workspace).collect();
  // The window that lists the project has its settings; any window may hold unsaved text.
  let listing = windows
    .iter()
    .find(|workspace| workspace.read(cx).remote_projects().iter().any(|(project, _)| root.as_path() == std::path::Path::new(project)))
    .or_else(|| windows.first())
    .ok_or_else(|| tr("remoteNoProject").to_string())?;
  let (mut unsaved, settings, history) = listing.read(cx).remote_file(&path, cx);
  if unsaved.is_none() {
    unsaved = windows.iter().find_map(|workspace| workspace.read(cx).remote_file(&path, cx).0);
  }
  let (method, relative) = (method.clone(), relative.to_string());
  Ok(Box::new(move || {
    let settings = crate::editor::indented(&path, settings);
    let desktop = ws_remote::Desktop { unsaved, endings: settings.line_endings, indent: settings.tab_size, tabs: settings.hard_tabs };
    let history = || history.ok_or_else(|| tr("remoteNoFile").to_string());
    match method {
      Method::Buffer { page, .. } => ws_remote::buffer(&root, &relative, page, &desktop).map_err(words),
      Method::Save { edit, .. } => ws_remote::save(&root, &relative, &edit, &desktop, history().ok().as_ref()).map_err(save_words),
      Method::History { .. } => ws_remote::versions(&root, &relative, &history()?).map_err(words),
      Method::Version { saved, .. } => ws_remote::version(&root, &relative, saved, &history()?).map_err(words),
      _ => Err(tr("remoteNoFile").to_string()),
    }
  }))
}

/// The work for a request that reads the disk; `None` for every other request.
pub(crate) fn job(method: &Method, cx: &mut App) -> Option<Result<Job, String>> {
  Some(match method {
    Method::Usage { profile, days } => crate::remote_summary::usage(profile.as_deref(), *days, cx),
    Method::Settings { profile } => crate::remote_summary::settings(profile.as_deref(), cx),
    Method::Devices | Method::Device { .. } | Method::Frame { .. } | Method::Touch { .. } => devices(method.clone(), cx),
    Method::Projects => crate::remote_projects::overview(cx),
    Method::GitStatus { .. } | Method::GitDiff { .. } | Method::GitStage { .. } | Method::GitRun { .. } | Method::GitTask { .. } => {
      crate::remote_git::job(method, cx)
    }
    Method::Worktrees { project } => crate::remote_tasks::worktrees(project, cx),
    Method::TaskReview { thread, file } => crate::remote_tasks::review(thread, file.as_deref(), cx),
    Method::Work { thread, action } => crate::remote_work::job(thread, action.clone(), cx),
    Method::Continuation { action } => crate::remote_continuation::job(action, cx),
    Method::Repositories => repositories(cx),
    Method::FindThreads { query, archived } => crate::remote_threads::find(query, *archived, cx),
    Method::Shells { .. } | Method::OpenShell { .. } | Method::CloseShell { .. } | Method::ShellInput { .. } | Method::Console { .. } => {
      crate::remote_terminals::job(method, cx)
    }
    Method::Actions { project } => crate::remote_projects::actions(project, cx),
    Method::Packages { project } => listed(project, cx).map(|()| {
      let root = PathBuf::from(project);
      Box::new(move || Ok(ws_remote::project_packages(&root))) as Job
    }),
    // The user's snippets are those of the profile in front.
    Method::Snippets { language } => snippets_file(cx).map(|file| {
      let language = language.clone();
      Box::new(move || ws_remote::snippets(&language, &file)) as Job
    }),
    Method::Secrets { action } => crate::remote_admin::secrets(action, cx),
    Method::DeviceSetup { action } => crate::remote_accounts::devices(action, cx),
    Method::Design { project, action } => listed(project, cx).map(|()| {
      let (root, action) = (PathBuf::from(project), action.clone());
      Box::new(move || ws_remote::design(&root, &action)) as Job
    }),
    Method::Skills => crate::remote_admin::skills(cx),
    Method::Storage { clean } => crate::remote_admin::storage(clean.clone(), cx),
    Method::Backup { action } => crate::remote_admin::backups(action, cx),
    Method::ProjectTests { project } => crate::remote_projects::tests(project, cx),
    Method::Folder { place, path } => root(place, cx).map(|root| {
      let path = path.clone();
      Box::new(move || ws_remote::folder(&root, &path).map_err(words)) as Job
    }),
    Method::FindFiles { place, query } => root(place, cx).map(|root| {
      let query = query.clone();
      Box::new(move || Ok(ws_remote::find_files(&root, &query))) as Job
    }),
    // An attached picture lies with the app's attachments or in the folder of its conversation.
    Method::Attachment { thread, path } => root(&Place { thread: Some(thread.clone()), project: None }, cx).map(|root| {
      let (path, attachments) = (path.clone(), ws_storage::data_dir().join("attachments"));
      Box::new(move || ws_remote::read_picture(&root, &attachments, &path)) as Job
    }),
    Method::File { place, path } => root(place, cx).map(|root| {
      let path = path.clone();
      Box::new(move || ws_remote::file(&root, &path).map_err(words)) as Job
    }),
    Method::Buffer { place, path, .. } | Method::Save { place, path, .. } | Method::History { place, path } | Method::Version { place, path, .. } => {
      file_job(method, place, path, cx)
    }
    Method::Git { place } => root(place, cx).map(|root| Box::new(move || ws_remote::git_state(&root).map_err(words)) as Job),
    Method::Repository { project, action } => crate::remote_repository::job(project, action, cx),
    // A search is sent by the server, which only needs to know the folder.
    Method::Search { place, .. } => root(place, cx).map(|root| Box::new(move || Ok(json!({ "root": root }))) as Job),
    Method::ReplacePreview { place, .. } | Method::Replace { place, .. } | Method::PlanChange { place, .. } | Method::ChangeFile { place, .. } => {
      root(place, cx).map(|root| crate::remote_files::job(method.clone(), root, cx))
    }
    method => match method.hosted_project() {
      Some(project) => hosting(method.clone(), project, cx),
      None => return crate::remote_extensions::job(method, cx),
    },
  })
}

/// The work for a request about a simulator or emulator. They belong to the Simulator extension, so a phone reaches them only
/// while that is on.
fn devices(method: Method, cx: &App) -> Result<Job, String> {
  let hub = cx.try_global::<crate::remote::RemoteAccess>().and_then(|remote| remote.devices());
  let hub = hub.filter(|_| crate::extensions::is_active("simulator", cx)).ok_or_else(|| tr("remoteNoDevices").to_string())?;
  // Builds are looked for in a project, which has to be one the computer lists.
  if let Method::Device { action: DeviceAction::Builds { project } | DeviceAction::Install { project, .. }, .. } = &method {
    listed(project, cx)?;
  }
  Ok(Box::new(move || match method {
    Method::Devices => Ok(hub.list()),
    Method::Frame { device, max, quality } => hub.frame(&device, max, quality),
    Method::Touch { device, stroke, x, y, width, height } => hub.touch(&device, stroke, x, y, width, height),
    Method::Device { device, action } => {
      let logs = action == DeviceAction::Logs;
      let mut answer = hub.act(&device, action)?;
      // A log can hold what an app printed by mistake, so what looks like a secret is replaced as on a terminal's screen.
      if let Some(text) = answer["text"].as_str().filter(|_| logs) {
        answer["text"] = ws_terminal::redact(text, &[]).into();
      }
      Ok(answer)
    }
    _ => Err(tr("remoteNoDevices").to_string()),
  }))
}

/// The work for a request about the hosting service of a listed project, with the accounts of the window that lists it.
fn hosting(method: Method, project: &str, cx: &App) -> Result<Job, String> {
  let gone = || tr("remoteNoProject").to_string();
  // Merging changes the shared repository for everyone, so it needs the switch that reviewed work is merged under.
  if matches!(method, Method::MergePull { .. }) && !cx.try_global::<crate::remote::RemoteAccess>().is_some_and(|remote| remote.merge_allowed()) {
    return Err(tr("remoteMergeOff").to_string());
  }
  let accounts = host::windows(cx)
    .into_iter()
    .map(|(_, workspace)| workspace)
    .find(|workspace| workspace.read(cx).remote_projects().iter().any(|(path, _)| path == project))
    .map(|workspace| workspace.read(cx).remote_accounts(cx))
    .ok_or_else(gone)?;
  let root = PathBuf::from(project);
  // The remote, the Keychain and the service are all read off the interface thread.
  Ok(Box::new(move || {
    let target = ws_git::remote_url(&root).and_then(|url| accounts.for_remote(&url, &accounts.keychain()));
    let (connection, repository) = target.ok_or_else(|| tr("commonNoConnected").to_string())?;
    ws_remote::hosted(&method, &root, &connection, &repository)
  }))
}

/// The work for listing the repositories a phone can handle issues in, each project once, with the accounts of the window that
/// lists it.
fn repositories(cx: &App) -> Result<Job, String> {
  let mut projects: Vec<(String, String, ws_hosting::Accounts)> = Vec::new();
  for (_, workspace) in host::windows(cx) {
    let workspace = workspace.read(cx);
    let accounts = workspace.remote_accounts(cx);
    for (path, name) in workspace.remote_projects() {
      if !projects.iter().any(|(known, ..)| *known == path) {
        projects.push((path, name, accounts.clone()));
      }
    }
  }
  // The remotes and the Keychain are read off the interface thread.
  Ok(Box::new(move || Ok(ws_remote::repositories(&projects, |accounts| Box::new(accounts.keychain())))))
}

/// The folder whose terminals a request means: a listed project's, or the home folder for an empty name.
fn terminal_root(project: &str, cx: &App) -> Result<PathBuf, String> {
  if project.is_empty() {
    return std::env::home_dir().ok_or_else(|| tr("remoteNoProject").to_string());
  }
  listed(project, cx)?;
  Ok(PathBuf::from(project))
}

/// The open terminals of a project, in every window.
pub(crate) fn terminals(project: &str, cx: &App) -> Result<Value, String> {
  let root = terminal_root(project, cx)?;
  let listed: Vec<Value> = host::windows(cx)
    .into_iter()
    .flat_map(|(_, workspace)| workspace.read(cx).remote_terminals(&root))
    .map(|terminal| {
      let id = terminal.entity_id().as_u64().to_string();
      let terminal = terminal.read(cx);
      let program = terminal.program().filter(|_| terminal.has_foreground_job());
      json!({ "id": id, "title": terminal.title(), "program": program })
    })
    .collect();
  Ok(json!({ "terminals": listed }))
}

/// What one terminal shows now.
pub(crate) fn screen(project: &str, id: &str, cx: &App) -> Result<Value, String> {
  let root = terminal_root(project, cx)?;
  host::windows(cx)
    .into_iter()
    .flat_map(|(_, workspace)| workspace.read(cx).remote_terminals(&root))
    .find(|terminal| terminal.entity_id().as_u64().to_string() == id)
    .map(|terminal| json!({ "text": terminal.read(cx).redacted_tail(SCREEN_LINES) }))
    .ok_or_else(|| tr("remoteNoTerminal").to_string())
}
