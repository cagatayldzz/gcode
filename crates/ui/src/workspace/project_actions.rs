//! A project's actions: the commands the user saved for it, listed on the card of a conversation and run in a terminal.

use super::*;
use crate::project_action_form::{ActionForm, ActionSaved};
use ws_storage::ProjectAction;
use ws_terminal::project_scripts::{add_tasks, discover, Script};

impl Workspace {
  /// The actions of the project at `root`.
  pub(super) fn actions_of(&self, root: &Path) -> &[ProjectAction] {
    self.projects.projects.iter().find(|project| project.path == root).map_or(&[], |project| project.actions.as_slice())
  }

  /// Opens the dialog for a new action.
  pub(super) fn add_project_action(&mut self, _: &crate::AddProjectAction, window: &mut Window, cx: &mut Context<Self>) {
    self.edit_project_action(None, window, cx);
  }

  /// Opens the dialog for the action at `index`, or for a new one. The project's scripts are read first, off the interface thread.
  pub(super) fn edit_project_action(&mut self, index: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else {
      window.push_notification(Notification::info("Open a project to add an action to it."), cx);
      return;
    };
    let action = index.and_then(|index| self.actions_of(&root).get(index).cloned()).unwrap_or_default();
    let work = cx.background_executor().spawn({
      let root = root.clone();
      async move {
        let tasks = ws_storage::ProjectConfig::load(&root).tasks;
        // A manifest that cannot be read only leaves the list short: the command can still be typed.
        let mut found = discover(&root).unwrap_or_default();
        // A task that repeats a script of a manifest is offered once.
        add_tasks(&mut found, tasks.into_iter().map(|task| (task.name, task.command)));
        found.into_iter().map(|script| (script.name.clone(), script.command())).collect::<Vec<_>>()
      }
    });
    cx.spawn_in(window, async move |this, cx| {
      let scripts = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        if this.projects.active.as_ref() != Some(&root) {
          return;
        }
        let title = if index.is_some() { "Edit Action" } else { "Add Action" };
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
      crate::failures::save_failed("the project's actions", error.to_string(), cx);
    }
    self.sync_card(cx);
    cx.notify();
  }

  /// Runs an action in a terminal of its own, or shows the one it is already running in.
  pub(super) fn run_project_action(&mut self, root: PathBuf, index: usize, window: &mut Window, cx: &mut Context<Self>) {
    let Some(action) = self.actions_of(&root).get(index).cloned() else { return };
    self.run_script(root, Script::shell_command("actions", action.name, action.command), action.right, window, cx);
  }
}
