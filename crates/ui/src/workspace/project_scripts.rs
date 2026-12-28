//! The project's explicitly launched scripts, displayed in the existing terminal.

use super::*;
use crate::strings::{tr, trf};
use gpui_kit::component::dialog::DialogFooter;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use ws_storage::ProjectAction;
use ws_terminal::project_scripts::{add_tasks, discover, Script};

/// The source a project's actions run under, which tells them apart from the scripts of its manifests.
const ACTIONS: &str = "actions";

/// The rows of an action's terminal sent to the phone, from the end.
const PHONE_LINES: usize = 40;

/// The commands of the project at `root`: its own list (`tasks.json` in its config folder) with the ones found in its
/// manifests, each once. Reads files, so it belongs off the interface thread.
pub(crate) fn listed_scripts(root: &Path) -> Result<Vec<Script>, String> {
  let config = ws_storage::ProjectConfig::load(root);
  discover(root).map(|mut scripts| {
    add_tasks(&mut scripts, config.tasks.into_iter().map(|task| (task.name, task.command)));
    scripts.sort_by(|left, right| (left.source, &left.name).cmp(&(right.source, &right.name)));
    scripts
  })
}

/// The name a task goes by for the phone.
pub(crate) fn task_id(script: &Script) -> String {
  format!("{}:{}", script.source, script.name)
}

/// Identifies a script within the project that discovered it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct ScriptKey {
  root: PathBuf,
  source: &'static str,
  name: String,
}

impl ScriptKey {
  /// Key a script by both its task identity and project root.
  fn new(root: PathBuf, script: &Script) -> Self {
    Self { root, source: script.source, name: script.name.clone() }
  }
}

/// What a list of commands holds.
#[derive(Clone, Copy)]
pub(super) enum ScriptList {
  Scripts,
  /// Tests; `more` says that the project has more than are listed.
  Tests {
    more: bool,
  },
}

/// Tracks whether a task is active or has exited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScriptStatus {
  Running,
  Stopping,
  Stopped,
  Exited(Option<i32>),
}

/// Associates a script invocation with its terminal and current state.
pub(super) struct ScriptRun {
  terminal: Option<Entity<Terminal>>,
  status: ScriptStatus,
  restart: Option<Script>,
  /// Its terminal was asked for in the panel at the right, where a restart puts the next one too.
  right: bool,
  stop_task: Option<Task<()>>,
}

/// Identifies a command to run or manage a script.
#[derive(Clone, Copy, PartialEq)]
enum Control {
  Run,
  Stop,
  Restart,
  Output,
}

impl Control {
  /// Name the requested script action in the task controls.
  fn label(self) -> &'static str {
    match self {
      Self::Run => tr("commonRun"),
      Self::Stop => tr("commonStop"),
      Self::Restart => tr("commonRestart"),
      Self::Output => tr("scriptsShowOutput"),
    }
  }
}

/// Identifies the requested control and its original project task.
#[derive(Action, Clone, PartialEq)]
#[action(namespace = app, no_json)]
pub(super) struct ControlScript {
  key: ScriptKey,
  script: Script,
  control: Control,
}

impl Workspace {
  /// Open the task picker for the active project.
  pub(super) fn show_project_scripts(&mut self, _: &crate::ShowProjectScripts, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else {
      window.push_notification(Notification::info(tr("scriptsOpenProjectSee")), cx);
      return;
    };
    let work = cx.background_executor().spawn({
      let root = root.clone();
      async move { listed_scripts(&root) }
    });
    self.scripts_discovery = Some(cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.scripts_discovery = None;
        if this.projects.active.as_ref() != Some(&root) {
          return;
        }
        match result {
          Ok(scripts) => this.show_scripts(root, scripts, ScriptList::Scripts, window, cx),
          Err(error) => window.push_notification(crate::failure(error), cx),
        }
      });
    }));
  }

  /// Shows the commands found in the project, each with what can be done with it.
  pub(super) fn show_scripts(&self, root: PathBuf, scripts: Vec<Script>, list: ScriptList, window: &mut Window, cx: &mut Context<Self>) {
    let workspace = cx.entity().downgrade();
    let focus = self.focus_handle.clone();
    window.open_alert_dialog(cx, move |dialog, _, cx| {
      let dialog = dialog.text_size(crate::theme::FONT_SIZE);
      let mut rows = v_flex().gap_2();
      if scripts.is_empty() {
        rows = rows.child(Label::new(match list {
          ScriptList::Scripts => tr("scriptsNoProject"),
          ScriptList::Tests { .. } => tr("scriptsNoTestsFound"),
        }));
      }
      let workspace = workspace.upgrade();
      let mut source = "";
      for script in &scripts {
        if source != script.source {
          source = script.source;
          rows = rows.child(div().pt_2().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(cx.theme().muted_foreground).child(source));
        }
        let key = ScriptKey::new(root.clone(), script);
        let run = workspace.as_ref().and_then(|workspace| workspace.read(cx).script_runs.get(&key));
        let status = match run.map(|run| run.status) {
          None => tr("commonReady").into(),
          Some(ScriptStatus::Running) => tr("commonRunning").into(),
          Some(ScriptStatus::Stopping) => tr("commonStopping").into(),
          Some(ScriptStatus::Stopped) => tr("commonStopped").into(),
          Some(ScriptStatus::Exited(Some(code))) => trf("projectScriptsExitCode", &[&code]),
          Some(ScriptStatus::Exited(None)) => tr("projectScriptsExited").into(),
        };
        let controls: &[Control] = match run.map(|run| run.status) {
          Some(ScriptStatus::Running) => &[Control::Output, Control::Stop, Control::Restart],
          Some(ScriptStatus::Stopping) => &[Control::Output],
          _ if run.is_some_and(|run| run.terminal.is_some()) => &[Control::Output, Control::Run],
          _ => &[Control::Run],
        };
        rows = rows.child(
          h_flex()
            .gap_2()
            .items_center()
            .child(
              v_flex().flex_1().min_w_0().child(Label::new(script.name.clone()).truncate()).child(
                Label::new(match &script.body {
                  Some(body) => format!("{} · {}", script.command(), body.lines().collect::<Vec<_>>().join(" ")),
                  None => script.command(),
                })
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .truncate(),
              ),
            )
            // A script that was never started needs no word about it.
            .when(run.is_some(), |row| row.child(Label::new(status).text_sm()))
            .children(controls.iter().map(|control| {
              let action = ControlScript { key: key.clone(), script: script.clone(), control: *control };
              let focus = focus.clone();
              Button::new(SharedString::from(format!("script-{}-{}-{}", script.source, script.name, control.label())))
                .small()
                .label(control.label())
                .on_click(move |_, window, cx| {
                  window.close_dialog(cx);
                  focus.dispatch_action(&action, window, cx);
                })
            })),
        );
      }
      if matches!(list, ScriptList::Tests { more: true }) {
        rows = rows.child(Label::new(tr("scriptsOnlyFirstTests")).text_sm().text_color(cx.theme().muted_foreground));
      }
      let focus = focus.clone();
      // Saving an action belongs to the list of scripts.
      let add = matches!(list, ScriptList::Scripts).then(|| {
        Button::new("project-scripts-add").label(tr("scriptsAddAction")).on_click(move |_, window, cx| {
          window.close_dialog(cx);
          focus.dispatch_action(&crate::AddProjectAction, window, cx);
        })
      });
      dialog
        .centered_modal()
        .title(match list {
          ScriptList::Scripts => tr("scriptsProjectScripts"),
          ScriptList::Tests { .. } => tr("scriptsProjectTests"),
        })
        .width(crate::components::MODAL_WIDE)
        .confirm()
        .child(rows.max_h_80().overflow_y_scrollbar())
        .footer(
          DialogFooter::new()
            .children(add)
            .child(Button::new("project-scripts-close").label(tr("commonClose")).on_click(|_, window, cx| window.close_dialog(cx))),
        )
    });
  }

  /// Starts a command of a project, or shows the terminal it is already running in. With `right` a new terminal opens in the panel
  /// at the right.
  pub(super) fn run_script(&mut self, root: PathBuf, script: Script, right: bool, window: &mut Window, cx: &mut Context<Self>) {
    let key = ScriptKey::new(root, &script);
    if self.script_runs.get(&key).is_some_and(|run| matches!(run.status, ScriptStatus::Running | ScriptStatus::Stopping)) {
      self.show_script_terminal(&key, window, cx);
    } else {
      self.start_script(key, script, right, true, window, cx);
    }
  }

  /// How the actions of the project at `root` that were run in this window stand, by name, with the end of what each printed.
  pub(crate) fn remote_action_runs(&self, root: &Path, cx: &App) -> BTreeMap<String, Value> {
    let runs = self.script_runs.iter().filter(|(key, _)| key.root == root && key.source == ACTIONS);
    runs
      .map(|(key, run)| {
        let (state, code) = match run.status {
          ScriptStatus::Running => ("running", None),
          ScriptStatus::Stopping => ("stopping", None),
          ScriptStatus::Stopped => ("stopped", None),
          ScriptStatus::Exited(code) => ("exited", code),
        };
        let terminal = run.terminal.as_ref();
        let output = terminal.map(|terminal| terminal.read(cx).redacted_tail(PHONE_LINES));
        (key.name.clone(), json!({ "state": state, "code": code, "output": output }))
      })
      .collect()
  }

  /// Runs an action for a paired phone, without changing what the window shows and without asking anything: a project that is
  /// not trusted is refused. An action that runs already is left running.
  pub(crate) fn remote_run_action(
    &mut self,
    root: PathBuf,
    action: ProjectAction,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if !self.project_trusted(&root, cx) {
      return Err(tr("remoteNeedsPermission").to_string());
    }
    let script = Script::shell_command(ACTIONS, action.name, action.command);
    let key = ScriptKey::new(root, &script);
    let running = |this: &Self| this.script_runs.get(&key).is_some_and(|run| run.status == ScriptStatus::Running);
    if !running(self) {
      // The shell the user has in front stays there; the action's tab is added behind it.
      let shown = self.terminal_tabs.get(&key.root).and_then(|tabs| tabs.tabs.get(tabs.active)).and_then(|tab| tab.panes().first().cloned().cloned());
      self.start_script(key.clone(), script, false, false, window, cx);
      if let (Some(shown), Some(tabs)) = (shown, self.terminal_tabs.get_mut(&key.root)) {
        if let Some(at) = tabs.tabs.iter().position(|tab| tab.contains(&shown)) {
          tabs.select(at);
        }
      }
    }
    if running(self) {
      Ok(())
    } else {
      Err(tr("remoteActionNotStarted").to_string())
    }
  }

  /// Stops an action a paired phone names. False when it does not run here.
  pub(crate) fn remote_stop_action(&mut self, root: &Path, name: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
    let key = ScriptKey { root: root.to_path_buf(), source: ACTIONS, name: name.to_string() };
    if !self.script_runs.get(&key).is_some_and(|run| run.status == ScriptStatus::Running) {
      return false;
    }
    self.stop_script(&key, None, window, cx);
    true
  }

  /// How each task that ran in the project at `root` stands: its id, its state and the status it exited with.
  pub(crate) fn remote_task_statuses(&self, root: &Path) -> Vec<(String, &'static str, Option<i32>)> {
    let runs = self.script_runs.iter().filter(|(key, _)| key.root == root && key.source != ACTIONS);
    runs
      .map(|(key, run)| {
        let (state, code) = match run.status {
          ScriptStatus::Running => ("running", None),
          ScriptStatus::Stopping => ("stopping", None),
          ScriptStatus::Stopped => ("stopped", None),
          ScriptStatus::Exited(code) => ("exited", code),
        };
        (format!("{}:{}", key.source, key.name), state, code)
      })
      .collect()
  }

  /// Runs a listed task for a phone, or finds the terminal it already runs in. Only in a trusted project, since the phone
  /// cannot be asked to trust one. The tab in use stays in use.
  pub(super) fn remote_run_task(&mut self, root: PathBuf, task: &str, window: &mut Window, cx: &mut Context<Self>) -> Result<EntityId, String> {
    if !self.project_trusted(&root, cx) {
      return Err(tr("remoteNeedsPermission").to_string());
    }
    let script = listed_scripts(&root)?.into_iter().find(|script| task_id(script) == task).ok_or_else(|| tr("remoteNoTask").to_string())?;
    let key = ScriptKey::new(root.clone(), &script);
    let running = self.script_runs.get(&key).is_some_and(|run| matches!(run.status, ScriptStatus::Running | ScriptStatus::Stopping));
    if !running {
      let shown = self.terminal_tabs.get(&root).map(|tabs| tabs.active);
      self.start_script(key.clone(), script, false, false, window, cx);
      if let (Some(shown), Some(tabs)) = (shown, self.terminal_tabs.get_mut(&root)) {
        tabs.select(shown);
      }
    }
    // A run that could not start leaves no terminal; one that ended earlier and could not start again is not running.
    let run = self.script_runs.get(&key).filter(|run| run.status == ScriptStatus::Running || running);
    run.and_then(|run| run.terminal.as_ref()).map(|terminal| terminal.entity_id()).ok_or_else(|| tr("remoteTerminalFailed").to_string())
  }

  /// Dispatch the requested script operation for the project that owns it.
  pub(super) fn control_script(&mut self, action: &ControlScript, window: &mut Window, cx: &mut Context<Self>) {
    let key = &action.key;
    if self.projects.active.as_ref() != Some(&key.root) {
      return;
    }
    match action.control {
      Control::Run => {
        let right = self.script_runs.get(key).is_some_and(|run| run.right);
        self.start_script(key.clone(), action.script.clone(), right, true, window, cx)
      }
      Control::Output => self.show_script_terminal(key, window, cx),
      Control::Stop => self.stop_script(key, None, window, cx),
      Control::Restart => self.stop_script(key, Some(action.script.clone()), window, cx),
    }
  }

  /// Create a terminal to run the selected project script. With `reveal` the window shows it when its project is the open one.
  fn start_script(&mut self, key: ScriptKey, script: Script, right: bool, reveal: bool, window: &mut Window, cx: &mut Context<Self>) {
    if self.script_runs.get(&key).is_some_and(|run| matches!(run.status, ScriptStatus::Running | ScriptStatus::Stopping)) {
      return;
    }
    // A script is the project's own code: it runs only in a project the user trusts, which is asked once.
    if !self.project_trusted(&key.root, cx) {
      let (key, script) = (key.clone(), script.clone());
      self.ask_to_trust(
        key.root.clone(),
        tr("scriptsRunScripts"),
        move |this, window, cx| {
          // A script is shown with its project, so it does not start after the user went elsewhere.
          if this.projects.active.as_ref() == Some(&key.root) {
            this.start_script(key.clone(), script.clone(), right, reveal, window, cx)
          }
        },
        window,
        cx,
      );
      return;
    }
    // The new tab replaces the script's earlier one, which is closed below; only a project that is full without it is refused.
    let replaced = self.script_runs.get(&key).and_then(|run| run.terminal.clone());
    let full = self.terminal_tabs.get(&key.root).map(|tabs| {
      let mut tabs = tabs.clone();
      if let Some(old) = &replaced {
        tabs.remove(old);
      }
      tabs.room_for_tab(ws_storage::MAX_TABS, ws_storage::MAX_PANES)
    });
    // The panel at the right keeps its own shells, apart from the drawer's limit.
    if let Some(Err(_)) = full.filter(|_| !right) {
      window.push_notification(crate::failure(tr("scriptsProjectMany")), cx);
      return;
    }
    // Start a new tab after the previous output has been dismissed. Commands are passed as literal arguments.
    let shell = std::env::var("SHELL")
      .ok()
      .filter(|shell| Path::new(shell).file_name().and_then(|name| name.to_str()).is_some_and(|name| matches!(name, "zsh" | "bash" | "sh" | "ksh")))
      .unwrap_or_else(|| "/bin/sh".into());
    let Some(terminal) = self.start_program(
      key.root.clone(),
      Some(script.invocation(shell)),
      Launch { project: key.root.clone(), kind: ProcessKind::Script },
      &script.name,
      window,
      cx,
    ) else {
      return;
    };
    if let Some(old) = self.script_runs.remove(&key).and_then(|run| run.terminal) {
      if let Some(tabs) = self.terminal_tabs.get_mut(&key.root) {
        tabs.remove(&old);
      }
      self.drop_side_shell(&old, window, cx);
    }
    terminal.update(cx, |terminal, cx| terminal.set_title(script.name.clone().into(), cx));
    // Without a conversation on screen there is no panel to hold it.
    if let Some(owner) = self.side_owner(cx).filter(|_| right) {
      self.side_shells.push(super::side_panel::SideShell { owner, root: key.root.clone(), terminal: terminal.clone() });
    } else {
      self.terminal_tabs.entry(key.root.clone()).or_insert_with(Arrangement::new).add_tab(terminal.clone());
    }
    let run = ScriptRun { terminal: Some(terminal), status: ScriptStatus::Running, restart: None, right, stop_task: None };
    self.script_runs.insert(key.clone(), run);
    if reveal && self.projects.active.as_ref() == Some(&key.root) {
      self.show_script_terminal(&key, window, cx);
    }
    cx.notify();
  }

  /// Reveal the terminal that belongs to the selected invocation.
  fn show_script_terminal(&mut self, key: &ScriptKey, window: &mut Window, cx: &mut Context<Self>) {
    let Some(terminal) = self.script_runs.get(key).and_then(|run| run.terminal.clone()) else { return };
    if let Some(at) = self.side_shells.iter().position(|shell| shell.terminal == terminal) {
      if self.open_side(cx) {
        // Run from another conversation, it comes to the panel of this one.
        if let Some(owner) = self.side_owner(cx) {
          self.side_panels.entry(owner.clone()).or_default().shell = Some(terminal.entity_id());
          self.side_shells[at].owner = owner;
        }
        self.focus_pane(&terminal, window, cx);
        cx.notify();
        return;
      }
      // Away from a conversation there is no panel at the right, so the terminal moves to the others, to be seen.
      self.side_shells.remove(at);
      self.terminal_tabs.entry(key.root.clone()).or_insert_with(Arrangement::new).add_tab(terminal.clone());
    }
    let Some(tabs) = self.terminal_tabs.get_mut(&key.root) else { return };
    let Some(index) = tabs.tabs.iter().position(|tab| tab.contains(&terminal)) else { return };
    tabs.select(index);
    self.system_terminal = false;
    self.drawer_browser = None;
    // Under a conversation, or one being written, the output opens in the drawer and the page stays.
    let drawer = self.shown_chat.is_some() || self.composer.is_some();
    self.drawer_open |= drawer;
    if drawer {
      self.focus_pane(&terminal, window, cx);
      cx.notify();
      return;
    }
    if !self.terminal_open {
      self.terminal_place = TerminalPlace::Bottom;
    }
    self.app_settings = None;
    self.show_terminal(window, cx);
    self.focus_pane(&terminal, window, cx);
  }

  /// Stop the process associated with the task's terminal.
  fn stop_script(&mut self, key: &ScriptKey, restart: Option<Script>, window: &mut Window, cx: &mut Context<Self>) {
    let Some(run) = self.script_runs.get_mut(key).filter(|run| run.status == ScriptStatus::Running) else { return };
    let Some(terminal) = &run.terminal else { return };
    run.status = ScriptStatus::Stopping;
    run.restart = restart;
    terminal.read(cx).interrupt();
    let key = key.clone();
    let session = terminal.entity_id();
    run.stop_task = Some(cx.spawn_in(window, async move |this, cx| {
      cx.background_executor().timer(Duration::from_secs(2)).await;
      let _ = this.update_in(cx, |this, window, cx| {
        let Some(run) = this.script_runs.get_mut(&key) else { return };
        let Some(terminal) = run.terminal.as_ref().filter(|terminal| terminal.entity_id() == session) else { return };
        if let Err(error) = terminal.read(cx).terminate() {
          run.status = ScriptStatus::Running;
          run.restart = None;
          window.push_notification(crate::failure(trf("scriptsStopFailed", &[&key.name, &error])), cx);
          cx.notify();
        }
      });
    }));
    cx.notify();
  }

  /// Record completion without discarding the task output.
  pub(super) fn script_exited(&mut self, terminal: &Entity<Terminal>, code: Option<i32>, window: &mut Window, cx: &mut Context<Self>) -> bool {
    let Some((key, run)) = self.script_runs.iter_mut().find(|(_, run)| run.terminal.as_ref() == Some(terminal)) else { return false };
    let key = key.clone();
    run.status = if run.status == ScriptStatus::Stopping { ScriptStatus::Stopped } else { ScriptStatus::Exited(code) };
    run.stop_task = None;
    let right = run.right;
    if let Some(script) = run.restart.take() {
      self.start_script(key, script, right, true, window, cx);
    }
    cx.notify();
    true
  }

  /// Remove the association when its terminal closes.
  pub(super) fn script_terminal_closed(&mut self, terminal: &Entity<Terminal>, cx: &App) {
    if let Some(run) = self.script_runs.values_mut().find(|run| run.terminal.as_ref() == Some(terminal)) {
      run.terminal = None;
      run.restart = None;
      run.stop_task = None;
      if matches!(run.status, ScriptStatus::Running | ScriptStatus::Stopping) {
        let _ = terminal.read(cx).terminate();
        run.status = ScriptStatus::Stopped;
      }
    }
  }

  /// Drop script state when the owning project is removed.
  pub(super) fn clear_project_scripts(&mut self, root: &Path, cx: &App) {
    self.script_runs.retain(|key, run| {
      if key.root != root {
        return true;
      }
      if matches!(run.status, ScriptStatus::Running | ScriptStatus::Stopping) {
        if let Some(terminal) = &run.terminal {
          let _ = terminal.read(cx).terminate();
        }
      }
      false
    });
  }
}
