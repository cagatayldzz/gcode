//! A project's actions: the commands the user saved for it, shown in the title band, run by their shortcut and in a terminal.

use super::*;
use crate::project_action_form::{action_icon, ActionForm, ActionSaved};
use gpui_kit::component::menu::PopupMenuItem;
use ws_storage::ProjectAction;
use ws_terminal::project_scripts::{discover, Script};

impl Workspace {
  /// The actions of the open project.
  fn actions_here(&self) -> &[ProjectAction] {
    let active = self.projects.active.as_ref();
    self.projects.projects.iter().find(|project| Some(&project.path) == active).map_or(&[], |project| project.actions.as_slice())
  }

  /// Opens the dialog for a new action.
  pub(super) fn add_project_action(&mut self, _: &crate::AddProjectAction, window: &mut Window, cx: &mut Context<Self>) {
    self.edit_project_action(None, window, cx);
  }

  /// Opens the dialog for the action at `index`, or for a new one. The project's scripts are read first, off the interface thread.
  fn edit_project_action(&mut self, index: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else {
      window.push_notification(Notification::info("Open a project to add an action to it."), cx);
      return;
    };
    let action = index.and_then(|index| self.actions_here().get(index).cloned()).unwrap_or_default();
    let work = cx.background_executor().spawn({
      let root = root.clone();
      async move {
        let tasks = ws_storage::ProjectConfig::load(&root).tasks;
        // A manifest that cannot be read only leaves the list short: the command can still be typed.
        let found = discover(&root).unwrap_or_default();
        found
          .into_iter()
          .map(|script| (script.name.clone(), script.command()))
          .chain(tasks.into_iter().map(|task| (task.name, task.command)))
          .collect::<Vec<_>>()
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
            |actions| match index.and_then(|index| actions.get_mut(index)) {
              Some(known) => *known = saved,
              None => actions.push(saved),
            },
            cx,
          );
        }));
        window.open_dialog(cx, move |dialog, _, _| dialog.centered_modal().title(title).width(px(520.)).p_5().child(form.clone()));
      });
    })
    .detach();
  }

  /// Changes the actions of a project and saves the list of projects.
  fn change_actions(&mut self, root: &Path, change: impl FnOnce(&mut Vec<ProjectAction>), cx: &mut Context<Self>) {
    let Some(project) = self.projects.projects.iter_mut().find(|project| project.path == root) else { return };
    change(&mut project.actions);
    if let Err(error) = self.projects.save(&self.profile.projects_path()) {
      crate::failures::save_failed("the project's actions", error.to_string(), cx);
    }
    cx.notify();
  }

  /// Runs an action in a terminal of its own, or shows the one it is already running in.
  fn run_project_action(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
    let (Some(root), Some(action)) = (self.projects.active.clone(), self.actions_here().get(index).cloned()) else { return };
    self.run_script(root, Script::shell_command("actions", action.name, action.command), window, cx);
  }

  /// Runs the action whose shortcut was pressed. Returns whether there was one.
  pub(super) fn action_key(&mut self, stroke: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
    // A dialog has the keyboard to itself.
    if window.has_active_dialog(cx) || !stroke.modifiers.modified() {
      return false;
    }
    let pressed = stroke.unparse(cx.platform_info().os);
    let Some(index) = self.actions_here().iter().position(|action| action.key == pressed) else { return false };
    self.run_project_action(index, window, cx);
    true
  }

  /// The open project's actions beside its name in the title band, each with a menu to change or delete it, and the button that
  /// adds one.
  pub(super) fn render_project_actions(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    self.projects.active.as_ref()?;
    let muted = cx.theme().muted_foreground;
    let workspace = cx.entity();
    let os = cx.platform_info().os;
    let buttons = self.actions_here().iter().enumerate().map(|(index, action)| {
      let shortcut = Keystroke::parse_with_os(&action.key, os).ok().filter(|_| !action.key.is_empty());
      let tooltip = shortcut.map_or_else(|| action.command.clone(), |stroke| format!("{} ({})", action.command, stroke.display(os)));
      let button = Button::new(SharedString::from(format!("project-action-{}", action.name)))
        .ghost()
        .small()
        .h_7()
        .cursor_pointer()
        .icon(Icon::empty().path(action_icon(&action.icon)).text_color(muted))
        .label(action.name.clone())
        .tooltip(tooltip)
        .on_click(cx.listener(move |this, _, window, cx| this.run_project_action(index, window, cx)));
      let workspace = workspace.clone();
      div().id(("project-action-menu", index)).child(button).context_menu(move |menu, _, _| {
        let (edit, delete) = (workspace.clone(), workspace.clone());
        menu
          .item(
            PopupMenuItem::new("Edit…")
              .icon(Icon::empty().path("icons/pencil.svg"))
              .on_click(move |_, window, cx| edit.update(cx, |this, cx| this.edit_project_action(Some(index), window, cx))),
          )
          .item(PopupMenuItem::new("Delete").icon(Icon::empty().path("icons/trash.svg")).on_click(move |_, _, cx| {
            delete.update(cx, |this, cx| {
              let Some(root) = this.projects.active.clone() else { return };
              this.change_actions(
                &root,
                |actions| {
                  if index < actions.len() {
                    actions.remove(index);
                  }
                },
                cx,
              );
            })
          }))
      })
    });
    let buttons: Vec<_> = buttons.collect();
    let add = Button::new("project-action-add")
      .ghost()
      .small()
      .h_7()
      .cursor_pointer()
      .icon(Icon::new(IconName::Plus).text_color(muted))
      .tooltip("Add an action")
      .accessibility_label("Add an action")
      .on_click(cx.listener(|this, _, window, cx| this.edit_project_action(None, window, cx)));
    Some(h_flex().min_w_0().overflow_hidden().gap_1().items_center().children(buttons).child(add).into_any_element())
  }
}
