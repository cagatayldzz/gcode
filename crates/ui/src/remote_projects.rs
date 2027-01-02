//! The project list as a paired phone manages it: favorites and recent projects, new projects in folders the user approved on the
//! computer (cloned, created, copied from a template or imported) and the actions of a project. Nothing here trusts a project or
//! asks anything on the computer, and what the windows show stays as it is.

use crate::{
  host,
  remote_views::{listed, Job},
  strings::tr,
  workspace::{merged, shared_actions_in, Workspace},
};
use gpui_kit::*;
use serde_json::{json, Value};
use std::{
  collections::BTreeSet,
  path::{Path, PathBuf},
  sync::{Arc, Mutex, PoisonError},
};
use ws_git::CancelToken;
use ws_remote::ProjectRefusal;
use ws_storage::Templates;

/// The finished tasks still told to the phone.
const KEPT: usize = 10;

/// How a clone or a new project stands.
enum State {
  Running,
  /// Done, with the folder of the project that is listed now.
  Done(PathBuf),
  Failed(String),
  Cancelled,
}

/// The work of making one project, which goes on whether or not the phone stays connected.
struct ProjectTask {
  /// Chosen by the phone.
  id: String,
  /// Where the project goes.
  target: PathBuf,
  /// The last line of Git's progress.
  progress: Arc<Mutex<String>>,
  /// Only a clone can be stopped.
  cancel: Option<CancelToken>,
  state: State,
}

/// The tasks phones started, oldest first.
#[derive(Default)]
struct ProjectTasks(Vec<ProjectTask>);

impl Global for ProjectTasks {}

/// The file with the folders in which phones may add projects.
fn folders_path() -> PathBuf {
  ws_storage::data_file(&ws_storage::data_dir(), "remote-folders.json")
}

/// The folders the user approved for projects added by a phone.
pub(crate) fn folders() -> Vec<PathBuf> {
  ws_remote::approved_folders(&folders_path())
}

/// Approves a folder, or takes the approval back.
pub(crate) fn set_folder(folder: PathBuf, approved: bool, cx: &mut App) {
  let mut folders = folders();
  folders.retain(|other| *other != folder);
  if approved {
    folders.push(folder);
  }
  if let Err(error) = ws_remote::save_approved_folders(&folders_path(), &folders) {
    crate::failures::save_failed(tr("remoteTheSettings"), error, cx);
  }
  cx.refresh_windows();
}

/// The words for why a request is refused.
fn words(refusal: ProjectRefusal) -> String {
  match refusal {
    ProjectRefusal::Destination => tr("remoteNoDestination"),
    ProjectRefusal::Address => tr("remoteCloneAddress"),
  }
  .to_string()
}

/// The window that lists a project, with its workspace.
fn window_of(project: &str, cx: &App) -> Result<(AnyWindowHandle, Entity<Workspace>), String> {
  let lists = |workspace: &Entity<Workspace>| workspace.read(cx).remote_projects().iter().any(|(path, _)| path == project);
  host::windows(cx).into_iter().find(|(_, workspace)| lists(workspace)).ok_or_else(|| tr("remoteNoProject").to_string())
}

/// The last part of a path, as a name.
fn folder_name(path: &Path) -> String {
  path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
}

/// One task as the phone is told about it.
fn told(task: &ProjectTask) -> Value {
  let progress = task.progress.lock().unwrap_or_else(PoisonError::into_inner).clone();
  let (state, error, project) = match &task.state {
    State::Running => ("running", None, None),
    State::Done(path) => ("done", None, Some(path.to_string_lossy().into_owned())),
    State::Failed(message) => ("failed", Some(message.clone()), None),
    State::Cancelled => ("cancelled", None, None),
  };
  let cancellable = task.cancel.is_some() && state == "running";
  json!({ "id": task.id, "name": folder_name(&task.target), "state": state, "progress": progress, "error": error, "project": project,
    "cancellable": cancellable })
}

/// The work that answers `projects`: what the windows know is gathered here, and the approved folders are looked into off the
/// interface thread.
pub(crate) fn overview(cx: &mut App) -> Result<Job, String> {
  let projects = host::projects(cx);
  let mut favorites = BTreeSet::new();
  let mut trusted = BTreeSet::new();
  let mut profiles = Vec::new();
  for (_, workspace) in host::windows(cx) {
    let workspace = workspace.read(cx);
    favorites.extend(workspace.remote_favorites());
    let known = workspace.remote_projects();
    trusted.extend(known.into_iter().map(|(path, _)| path).filter(|path| workspace.remote_trusted(Path::new(path), cx)));
    profiles.push(workspace.remote_profile());
  }
  let mut recent = Vec::new();
  for profile in profiles {
    for path in crate::recent::projects(&profile, cx) {
      let path = path.to_string_lossy().into_owned();
      if projects.contains_key(&path) && !recent.contains(&path) {
        recent.push(path);
      }
    }
  }
  let tasks: Vec<Value> = cx.try_global::<ProjectTasks>().map(|tasks| tasks.0.iter().map(told).collect()).unwrap_or_default();
  let listed: Vec<PathBuf> = projects.keys().map(PathBuf::from).collect();
  let projects: Vec<Value> = projects
    .into_iter()
    .map(|(path, name)| json!({ "favorite": favorites.contains(&path), "trusted": trusted.contains(&path), "path": path, "name": name }))
    .collect();
  Ok(Box::new(move || {
    let approved = folders();
    let named = |path: &PathBuf| json!({ "path": path.to_string_lossy(), "name": folder_name(path) });
    let destinations: Vec<Value> = approved.iter().filter(|folder| folder.is_dir()).map(named).collect();
    let importable: Vec<Value> = ws_remote::importable(&approved, &listed).iter().map(named).collect();
    let templates: Vec<String> = Templates::load(&Templates::default_path()).items.into_iter().map(|template| template.name).collect();
    Ok(json!({ "projects": projects, "recent": recent, "destinations": destinations, "importable": importable, "templates": templates,
      "tasks": tasks }))
  }))
}

/// Stars or unstars a listed project in every window that lists it.
pub(crate) fn favorite(project: &str, favorite: bool, cx: &mut App) -> Result<(), String> {
  listed(project, cx)?;
  for (_, workspace) in host::windows(cx) {
    if workspace.read(cx).remote_projects().iter().any(|(path, _)| path == project) {
      workspace.update(cx, |this, cx| this.remote_set_favorite(Path::new(project), favorite, cx));
    }
  }
  Ok(())
}

/// Remembers a project the phone switched to as a recent one.
pub(crate) fn open(project: &str, cx: &mut App) -> Result<(), String> {
  let (_, workspace) = window_of(project, cx)?;
  let profile = workspace.read(cx).remote_profile();
  crate::recent::record_project(&profile, Path::new(project), cx);
  Ok(())
}

/// Lists a project in the window of the profile picked on the phone, else in the first window.
fn add(path: PathBuf, profile: Option<&str>, cx: &mut App) -> Result<(), String> {
  let gone = || tr("remoteNoProject").to_string();
  let mut windows = host::windows(cx);
  let picked = windows.iter().position(|(_, workspace)| Some(workspace.read(cx).profile().id.as_str()) == profile);
  if windows.is_empty() {
    return Err(gone());
  }
  let (window, workspace) = windows.swap_remove(picked.unwrap_or(0));
  window.update(cx, |_, window, cx| workspace.update(cx, |this, cx| this.remote_add_project(path, window, cx))).map_err(|_| gone())
}

/// Lists one of the repositories that `projects` offered.
pub(crate) fn import(named: &str, profile: Option<&str>, cx: &mut App) -> Result<Value, String> {
  let listed: Vec<PathBuf> = host::projects(cx).into_keys().map(PathBuf::from).collect();
  let found = ws_remote::importable(&folders(), &listed).into_iter().find(|path| path.to_string_lossy() == named);
  let path = found.ok_or_else(|| tr("remoteNoImport").to_string())?;
  add(path, profile, cx)?;
  Ok(json!({ "project": named }))
}

/// Starts `work` off the interface thread and lists the folder it made. A task of an id that is known already is not started
/// again, and two tasks never make the same folder.
fn start(
  id: String,
  target: PathBuf,
  cancel: Option<CancelToken>,
  profile: Option<String>,
  work: impl FnOnce(&Mutex<String>) -> Result<PathBuf, String> + Send + 'static,
  cx: &mut App,
) -> Result<Value, String> {
  if host::windows(cx).is_empty() {
    return Err(tr("remoteNoProject").to_string());
  }
  let tasks = &mut cx.default_global::<ProjectTasks>().0;
  let answer = json!({ "task": id });
  if tasks.iter().any(|task| task.id == id) {
    return Ok(answer);
  }
  if tasks.iter().any(|task| task.target == target && matches!(task.state, State::Running)) {
    return Err(tr("remoteTaskBusy").to_string());
  }
  // The oldest finished ones make room.
  while tasks.len() >= KEPT {
    let Some(at) = tasks.iter().position(|task| !matches!(task.state, State::Running)) else { break };
    tasks.remove(at);
  }
  let progress = Arc::new(Mutex::new(String::new()));
  tasks.push(ProjectTask { id: id.clone(), target, progress: progress.clone(), cancel, state: State::Running });
  let work = cx.background_executor().spawn(async move { work(&progress) });
  cx.spawn(async move |cx| {
    let result = work.await;
    cx.update(|cx| {
      let result = result.and_then(|path| add(path.clone(), profile.as_deref(), cx).map(|()| path));
      let Some(task) = cx.default_global::<ProjectTasks>().0.iter_mut().find(|task| task.id == id) else { return };
      let cancelled = task.cancel.as_ref().is_some_and(CancelToken::is_cancelled);
      task.state = match result {
        Ok(path) => State::Done(path),
        Err(_) if cancelled => State::Cancelled,
        Err(message) => State::Failed(message),
      };
    });
  })
  .detach();
  Ok(answer)
}

/// Clones a repository into an approved folder, with the accounts of the window that will list it.
pub(crate) fn clone(destination: &str, url: &str, id: String, profile: Option<String>, cx: &mut App) -> Result<Value, String> {
  let approved = folders();
  let parent = ws_remote::destination(&approved, destination).map_err(words)?;
  let readable: Vec<PathBuf> = approved.into_iter().chain(host::projects(cx).into_keys().map(PathBuf::from)).collect();
  let (url, name) = ws_remote::clone_source(url, &readable).map_err(words)?;
  let accounts = host::windows(cx).first().map(|(_, workspace)| workspace.read(cx).remote_accounts(cx));
  let accounts = accounts.ok_or_else(|| tr("remoteNoProject").to_string())?;
  let token = CancelToken::default();
  let stop = token.clone();
  let work = move |progress: &Mutex<String>| {
    // A connected account's token is only sent over an encrypted connection.
    let credentials = url.starts_with("https://").then(|| crate::connections::credentials_for_url(&accounts, &url)).flatten();
    ws_git::with_cancel(&stop, || {
      ws_git::clone_with_progress(&url, &parent, credentials.as_ref(), |line| {
        let line = line.rsplit(['\r', '\n']).find(|part| !part.trim().is_empty()).unwrap_or(line);
        *progress.lock().unwrap_or_else(PoisonError::into_inner) = line.trim().to_string();
      })
    })
  };
  let target = Path::new(destination).join(name);
  start(id, target, Some(token), profile, work, cx)
}

/// Makes a new project in an approved folder, empty or from a template saved on the computer.
pub(crate) fn create(
  destination: &str,
  name: String,
  template: Option<String>,
  id: String,
  profile: Option<String>,
  cx: &mut App,
) -> Result<Value, String> {
  let parent = ws_remote::destination(&folders(), destination).map_err(words)?;
  let name = name.trim().to_string();
  if name.is_empty() || name.starts_with('.') || name.contains(['/', '\\']) {
    return Err(tr("remoteProjectName").to_string());
  }
  let template = match template {
    Some(chosen) => {
      let found = Templates::load(&Templates::default_path()).items.into_iter().find(|template| template.name == chosen);
      Some(found.ok_or_else(|| tr("remoteNoTemplate").to_string())?.folder)
    }
    None => None,
  };
  let target = parent.join(&name);
  let made = target.clone();
  let work = move |_: &Mutex<String>| match template {
    Some(template) => ws_storage::create_from_template(&template, &made).map(|_| made),
    None => ws_git::create_project(&parent, &name),
  };
  start(id, target, None, profile, work, cx)
}

/// Stops a running clone.
pub(crate) fn cancel(id: &str, cx: &mut App) -> Result<(), String> {
  let tasks = cx.try_global::<ProjectTasks>();
  let running = tasks.and_then(|tasks| tasks.0.iter().find(|task| task.id == id && matches!(task.state, State::Running)));
  let token = running.and_then(|task| task.cancel.as_ref()).ok_or_else(|| tr("remoteTaskOver").to_string())?;
  token.cancel();
  Ok(())
}

/// Stops every running clone, when mobile access is switched off or its secret renewed.
pub(crate) fn cancel_all(cx: &mut App) {
  for task in cx.try_global::<ProjectTasks>().into_iter().flat_map(|tasks| &tasks.0) {
    if let (State::Running, Some(token)) = (&task.state, &task.cancel) {
      token.cancel();
    }
  }
}

/// The work that answers `actions`: how the runs stand is read here, the project's shared actions off the interface thread.
pub(crate) fn actions(project: &str, cx: &App) -> Result<Job, String> {
  let (_, workspace) = window_of(project, cx)?;
  let root = PathBuf::from(project);
  let saved = workspace.read(cx).remote_saved_actions(&root);
  let trusted = workspace.read(cx).remote_trusted(&root, cx);
  // A run belongs to the window that started it, which may be any of those that list the project.
  let mut runs = std::collections::BTreeMap::new();
  for (_, workspace) in host::windows(cx) {
    runs.extend(workspace.read(cx).remote_action_runs(&root, cx));
  }
  Ok(Box::new(move || {
    let listed: Vec<Value> = merged(saved, shared_actions_in(&root))
      .into_iter()
      .map(|action| json!({ "name": action.name, "command": action.command, "run": runs.get(&action.name) }))
      .collect();
    Ok(json!({ "trusted": trusted, "actions": listed }))
  }))
}

/// Runs the action of this name, if it still has the command the phone showed.
pub(crate) fn run_action(project: &str, name: &str, command: &str, cx: &mut App) -> Result<(), String> {
  let (window, workspace) = window_of(project, cx)?;
  let root = PathBuf::from(project);
  // The config folder's small file is read here, so that what runs is what it says now.
  let actions = merged(workspace.read(cx).remote_saved_actions(&root), shared_actions_in(&root));
  let action = actions.into_iter().find(|action| action.name == name && action.command == command);
  let action = action.ok_or_else(|| tr("remoteNoAction").to_string())?;
  let ran = window.update(cx, |_, window, cx| workspace.update(cx, |this, cx| this.remote_run_action(root, action, window, cx)));
  ran.map_err(|_| tr("remoteNoProject").to_string())?
}

/// Stops the running action of this name, in whichever window runs it.
pub(crate) fn stop_action(project: &str, name: &str, cx: &mut App) -> Result<(), String> {
  listed(project, cx)?;
  for (window, workspace) in host::windows(cx) {
    let stopped = window.update(cx, |_, window, cx| workspace.update(cx, |this, cx| this.remote_stop_action(Path::new(project), name, window, cx)));
    if stopped.unwrap_or(false) {
      return Ok(());
    }
  }
  Err(tr("remoteTaskOver").to_string())
}

/// The work that answers `project_tests`: how the runs stand is read here, the files off the interface thread.
pub(crate) fn tests(project: &str, cx: &App) -> Result<Job, String> {
  let (_, workspace) = window_of(project, cx)?;
  let root = PathBuf::from(project);
  let trusted = workspace.read(cx).remote_trusted(&root, cx);
  // A test runs as an action of its own name, so its state is found among the actions' runs.
  let mut runs = std::collections::BTreeMap::new();
  for (_, workspace) in host::windows(cx) {
    runs.extend(workspace.read(cx).remote_action_runs(&root, cx));
  }
  Ok(Box::new(move || {
    let (found, truncated) = ws_remote::project_tests(&root);
    let tests: Vec<Value> = found
      .into_iter()
      .map(|(id, test)| json!({ "id": id, "file": test.file.to_string_lossy(), "name": test.name, "line": test.line, "run": runs.get(&id) }))
      .collect();
    Ok(json!({ "trusted": trusted, "truncated": truncated, "tests": tests }))
  }))
}

/// Runs one test in a terminal of the project, if its file still declares it. It is stopped like an action of the same name.
pub(crate) fn run_test(project: &str, file: &str, name: &str, line: usize, cx: &mut App) -> Result<(), String> {
  let (window, workspace) = window_of(project, cx)?;
  let root = PathBuf::from(project);
  let (id, command) = ws_remote::test_run(&root, file, name, line).ok_or_else(|| tr("remoteNoAction").to_string())?;
  let action = ws_storage::ProjectAction { name: id, command, ..Default::default() };
  let ran = window.update(cx, |_, window, cx| workspace.update(cx, |this, cx| this.remote_run_action(root, action, window, cx)));
  ran.map_err(|_| tr("remoteNoProject").to_string())?
}
