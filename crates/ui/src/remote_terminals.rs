//! What a paired phone does with terminals: lists them with what can be started, opens and closes them, types into them and
//! follows one. It works on the terminals the windows hold, so coming back to one never starts a second program. Everything
//! but looking needs the switch under Settings → Mobile.

use crate::host;
use crate::remote::{RemoteAccess, TerminalWatch};
use crate::remote_views::{listed, Job};
use crate::strings::tr;
use crate::terminal::{Terminal, TerminalOutput};
use crate::workspace::{listed_scripts, shell_id, task_id, Workspace};
use gpui_kit::*;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use ws_remote::{Method, ShellKind, Signal};

/// How many opened terminals are remembered by the id of their request.
const REMEMBERED: usize = 32;

/// The folder whose terminals a request means: a listed project's, or the home folder for an empty name.
pub(crate) fn root(project: &str, cx: &App) -> Result<PathBuf, String> {
  if project.is_empty() {
    return std::env::home_dir().ok_or_else(|| tr("remoteNoProject").to_string());
  }
  listed(project, cx)?;
  Ok(PathBuf::from(project))
}

/// Whether the user lets phones type into terminals and open them.
fn allowed(cx: &App) -> bool {
  cx.try_global::<RemoteAccess>().is_some_and(RemoteAccess::terminals_allowed)
}

/// Refuses what needs the switch while it is off.
fn require(cx: &App) -> Result<(), String> {
  if allowed(cx) {
    Ok(())
  } else {
    Err(tr("remoteTerminalsOff").to_string())
  }
}

/// The window a new terminal of `root` belongs to: the one that has that project open, else one that lists it.
fn window_for(root: &Path, cx: &App) -> Result<(AnyWindowHandle, Entity<Workspace>), String> {
  let windows = host::windows(cx);
  let at = windows
    .iter()
    .position(|(_, workspace)| workspace.read(cx).active_project().as_deref() == Some(root))
    .or_else(|| windows.iter().position(|(_, workspace)| workspace.read(cx).remote_projects().iter().any(|(path, _)| Path::new(path) == root)))
    // The home folder is in every window.
    .unwrap_or(0);
  windows.into_iter().nth(at).ok_or_else(|| tr("remoteNoProject").to_string())
}

/// One terminal of a folder, with the window that holds it.
fn find(project: &str, id: &str, cx: &App) -> Result<(AnyWindowHandle, Entity<Workspace>, Entity<Terminal>), String> {
  let root = root(project, cx)?;
  host::windows(cx)
    .into_iter()
    .find_map(|(window, workspace)| {
      let terminal = workspace.read(cx).remote_terminals(&root).into_iter().find(|terminal| shell_id(terminal) == id)?;
      Some((window, workspace, terminal))
    })
    .ok_or_else(|| tr("remoteNoTerminal").to_string())
}

/// The work that answers one of the terminal requests. All but the reading of a project's tasks is done at once.
pub(crate) fn job(method: &Method, cx: &mut App) -> Result<Job, String> {
  let answer = match method {
    Method::Shells { project } => return shells(project, cx),
    Method::OpenShell { project, request, what } => open(project, request, what, cx)?,
    Method::CloseShell { project, terminal } => {
      require(cx)?;
      let (window, workspace, terminal) = find(project, terminal, cx)?;
      window
        .update(cx, |_, window, cx| workspace.update(cx, |this, cx| this.close_pane(terminal, window, cx)))
        .map_err(|_| tr("remoteNoTerminal").to_string())?;
      json!({})
    }
    Method::ShellInput { project, terminal, typed } => {
      require(cx)?;
      let (_, _, terminal) = find(project, terminal, cx)?;
      terminal.update(cx, |terminal, cx| terminal.type_from_phone(typed, cx));
      json!({})
    }
    Method::Console { project, terminal, history, .. } => {
      let (_, _, terminal) = find(project, terminal, cx)?;
      let mut console = terminal.read(cx).console(*history);
      console["input"] = json!(allowed(cx));
      console
    }
    _ => return Err(tr("remoteNoTerminal").to_string()),
  };
  Ok(Box::new(move || Ok(answer)))
}

/// The terminals of a folder, and what can be started there. The project's tasks are read off the interface thread.
fn shells(project: &str, cx: &mut App) -> Result<Job, String> {
  let root = root(project, cx)?;
  let (window, workspace) = window_for(&root, cx)?;
  // What the session host kept is brought back first; it shows up in a later answer.
  let _ = window.update(cx, |_, window, cx| workspace.update(cx, |this, cx| this.remote_adopt(&root, window, cx)));
  let terminals: Vec<Value> = host::windows(cx)
    .into_iter()
    .flat_map(|(_, workspace)| workspace.read(cx).remote_places(&root))
    .map(|(terminal, place)| {
      let id = shell_id(&terminal);
      let terminal = terminal.read(cx);
      let program = terminal.program().filter(|_| terminal.has_foreground_job());
      json!({
        "id": id,
        "title": terminal.title(),
        "program": program,
        "tab": place.map(|(tab, _)| tab),
        "pane": place.map(|(_, pane)| pane),
      })
    })
    .collect();
  let granted = allowed(cx);
  let trusted = !project.is_empty() && workspace.read(cx).remote_trusted(&root, cx);
  let ssh: Vec<String> = if granted {
    ws_storage::SshProfiles::load(&ws_storage::SshProfiles::default_path()).profiles.into_iter().map(|profile| profile.name).collect()
  } else {
    Vec::new()
  };
  let offers_tasks = granted && !project.is_empty();
  // How tasks stand is known by the windows only, so it is taken here for every one that ran.
  let runs: Vec<Entity<Workspace>> = host::windows(cx).into_iter().map(|(_, workspace)| workspace).collect();
  let scripts = cx.background_executor().spawn({
    let root = root.clone();
    async move { offers_tasks.then(|| listed_scripts(&root).unwrap_or_default()).unwrap_or_default() }
  });
  // Waiting here would hold up the window, so the statuses are read before the job and matched by name in it.
  let statuses: Vec<(String, &'static str, Option<i32>)> = runs.iter().flat_map(|workspace| workspace.read(cx).remote_task_statuses(&root)).collect();
  Ok(Box::new(move || {
    let tasks: Vec<Value> = futures::executor::block_on(scripts)
      .into_iter()
      .map(|script| {
        let id = task_id(&script);
        let run = statuses.iter().find(|(task, ..)| *task == id);
        json!({
          "id": id,
          "name": script.name,
          "command": ws_terminal::redact(&script.command(), &[]),
          "state": run.map(|(_, state, _)| state),
          "code": run.and_then(|(_, _, code)| *code),
        })
      })
      .collect();
    Ok(json!({ "granted": granted, "trusted": trusted, "terminals": terminals, "tasks": tasks, "ssh": ssh }))
  }))
}

/// Opens what was asked for, once per request id: a phone that did not hear the answer asks again and gets the same terminal.
fn open(project: &str, request: &str, what: &ShellKind, cx: &mut App) -> Result<Value, String> {
  require(cx)?;
  if let Some(terminal) = cx.global::<RemoteAccess>().opened(request) {
    return Ok(json!({ "terminal": terminal }));
  }
  let root = root(project, cx)?;
  let (window, workspace) = window_for(&root, cx)?;
  let opened = window
    .update(cx, |_, window, cx| workspace.update(cx, |this, cx| this.remote_open_terminal(root, what, window, cx)))
    .map_err(|_| tr("remoteNoProject").to_string())??;
  let terminal = opened.as_u64().to_string();
  cx.global_mut::<RemoteAccess>().remember_opened(request.to_string(), terminal.clone(), REMEMBERED);
  Ok(json!({ "terminal": terminal }))
}

/// Follows one terminal for a watching connection: its output raises `changes`, and the phone's size is its size while the
/// connection lasts.
pub(crate) fn follow(method: &Method, changes: Signal, cx: &mut App) {
  let Method::Console { project, terminal, columns, lines, .. } = method else { return };
  let Ok((_, _, terminal)) = find(project, terminal, cx) else { return };
  let watching = changes.watching();
  if let (Some(columns), Some(lines), true) = (columns, lines, allowed(cx)) {
    terminal.update(cx, |terminal, cx| terminal.lend_size(watching.clone(), *columns, *lines, cx));
  }
  let (changed, printed) = (changes.clone(), changes);
  let subscriptions = vec![
    cx.observe(&terminal, move |_, _| {
      changed.raise();
    }),
    cx.subscribe(&terminal, move |_, _: &TerminalOutput, _| {
      printed.raise();
    }),
  ];
  cx.global_mut::<RemoteAccess>().add_watch(TerminalWatch { watching, subscriptions });
}
