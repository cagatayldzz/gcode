//! A project's actions: the commands the user saved for it and those of the `tasks.json` in its config folder, listed on the card of a
//! conversation and run in a terminal.

use super::*;
use crate::project_action_form::{ActionForm, ActionSaved};
use crate::strings::tr;
use ws_storage::ProjectAction;
use ws_terminal::project_scripts::{add_tasks, discover, Script};

/// The actions of the `tasks.json` in the config folder of the project at `root`.
pub(crate) fn shared_actions_in(root: &Path) -> Vec<ProjectAction> {
  let tasks = ws_storage::ProjectConfig::load(root).tasks;
  tasks.into_iter().map(|task| ProjectAction { name: task.name, command: task.command, ..ProjectAction::default() }).collect()
}

/// The user's saved actions followed by the project's shared ones. A saved action replaces the file's one of the same name or
/// command, so that nothing is listed twice.
pub(crate) fn merged(mut actions: Vec<ProjectAction>, shared: impl IntoIterator<Item = ProjectAction>) -> Vec<ProjectAction> {
  let saved = actions.len();
  for shared in shared {
    if !actions[..saved].iter().any(|own| own.name == shared.name || own.command == shared.command) {
      actions.push(shared);
    }
  }
  actions
}

impl Workspace {
  /// The actions the user saved for the project at `root`.
  pub(super) fn saved_actions_of(&self, root: &Path) -> &[ProjectAction] {
    self.projects.projects.iter().find(|project| project.path == root).map_or(&[], |project| project.actions.as_slice())
  }

  /// The actions the card of the project at `root` lists, and how many of them, from the front, are the user's own. Only those can be
  /// edited or deleted here: the rest belong to the project's `tasks.json`.
  pub(super) fn actions_of(&self, root: &Path) -> (Vec<ProjectAction>, usize) {
    let actions = self.saved_actions_of(root).to_vec();
    let saved = actions.len();
    (merged(actions, self.shared_actions.get(root).into_iter().flatten().cloned()), saved)
  }

  /// Reads the `tasks.json` of the project at `root` off the interface thread, and renews the card when its commands changed.
  pub(super) fn read_shared_actions(&mut self, root: PathBuf, cx: &mut Context<Self>) {
    cx.spawn(async move |this, cx| {
      let folder = root.clone();
      let actions: Vec<ProjectAction> = cx.background_executor().spawn(async move { shared_actions_in(&folder) }).await;
      let _ = this.update(cx, |this, cx| {
        // Stopping here when nothing changed also ends the round trip with `sync_card`, which asks for this read.
        if this.shared_actions.get(&root).map_or(actions.is_empty(), |known| *known == actions) {
          return;
        }
        this.shared_actions.insert(root, actions);
        this.sync_card(cx);
        cx.notify();
      });
    })
    .detach();
  }

  /// Opens the dialog for a new action.
  pub(super) fn add_project_action(&mut self, _: &crate::AddProjectAction, window: &mut Window, cx: &mut Context<Self>) {
    self.edit_project_action(None, window, cx);
  }

  /// Opens the dialog for the action at `index`, or for a new one. The project's scripts are read first, off the interface thread.
  pub(super) fn edit_project_action(&mut self, index: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else {
      window.push_notification(Notification::info(tr("actionsOpenProjectAdd")), cx);
      return;
    };
    let action = index.and_then(|index| self.saved_actions_of(&root).get(index).cloned()).unwrap_or_default();
    let work = cx.background_executor().spawn({
      let root = root.clone();
      async move {
        let tasks = ws_storage::ProjectConfig::load(&root).tasks;
        // A manifest that cannot be read only leaves the list short: the command can still be typed.
        let mut found = discover(&root).unwrap_or_default();
        // A task that repeats a script of a manifest is offered once.
        add_tasks(&mut found, tasks.into_iter().map(|task| (task.name, task.command)));
        found
      }
    });
    cx.spawn_in(window, async move |this, cx| {
      let scripts = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        if this.projects.active.as_ref() != Some(&root) {
          return;
        }
        let title = if index.is_some() { tr("actionsEditAction") } else { tr("actionsAddAction") };
        let form = cx.new(|cx| ActionForm::new(action, scripts, window, cx));
        this._dialog_subscription = Some(cx.subscribe_in(&form, window, move |this, _, saved: &ActionSaved, _, cx| {
          let saved = saved.0.clone();
          this.change_actions(
            &root,
            |actions| {
              // The same command under the same name is not listed twice.
              let listed = actions.iter().any(|known| known.name == saved.name && known.command == saved.command);
              match index.and_then(|index| actions.get_mut(index)) {
                Some(known) => *known = saved,
                None if listed => {}
                None => actions.push(saved),
              }
            },
            cx,
          );
        }));
        window.open_dialog(cx, move |dialog, _, _| dialog.centered_modal().title(title).p_4().child(form.clone()));
      });
    })
    .detach();
  }

  /// Changes the actions of a project and saves the list of projects.
  pub(super) fn change_actions(&mut self, root: &Path, change: impl FnOnce(&mut Vec<ProjectAction>), cx: &mut Context<Self>) {
    let Some(project) = self.projects.projects.iter_mut().find(|project| project.path == root) else { return };
    change(&mut project.actions);
    if let Err(error) = self.projects.save(&self.profile.projects_path()) {
      crate::failures::save_failed(tr("actionsProjectsActions"), error.to_string(), cx);
    }
    self.sync_card(cx);
    cx.notify();
  }

  /// Runs an action in a terminal of its own, or shows the one it is already running in.
  pub(super) fn run_project_action(&mut self, root: PathBuf, index: usize, window: &mut Window, cx: &mut Context<Self>) {
    let Some(action) = self.actions_of(&root).0.get(index).cloned() else { return };
    self.run_script(root, Script::shell_command("actions", action.name, action.command), action.right, window, cx);
  }
}
