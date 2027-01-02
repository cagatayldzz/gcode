//! The dialog that orders, changes and deletes the actions the user saved for a project.

use super::*;
use crate::strings::{tr, trf};
use gpui_kit::component::dialog::{DialogButtonProps, DialogFooter};
use ws_storage::ProjectAction;

/// The action whose row is being dragged, found by what it is, not where it was.
#[derive(Clone)]
struct DragAction(ProjectAction);

/// The name that follows the pointer while a row is dragged.
struct ActionDragLabel(SharedString);

/// The drag preview of an action's row.
impl Render for ActionDragLabel {
  /// A filled tag, so the name stays readable over the dialog.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    div().px_2().py_1().rounded_md().bg(cx.theme().muted).child(Label::new(self.0.clone()))
  }
}

/// The rows of the dialog. It keeps no copy of the actions, so it always shows what is saved.
struct ActionList {
  workspace: WeakEntity<Workspace>,
  root: PathBuf,
  _changed: Option<Subscription>,
}

impl ActionList {
  /// Moves the dragged action to the place of `target` and saves the new order.
  fn move_to(&self, dragged: &ProjectAction, target: &ProjectAction, cx: &mut Context<Self>) {
    let _ = self.workspace.update(cx, |workspace, cx| {
      let actions = workspace.saved_actions_of(&self.root);
      let from = actions.iter().position(|action| action == dragged);
      let to = actions.iter().position(|action| action == target);
      // A drop on the row it came from changes nothing, so nothing is written.
      let Some((from, to)) = from.zip(to).filter(|(from, to)| from != to) else { return };
      workspace.change_actions(
        &self.root,
        |actions| {
          let action = actions.remove(from);
          actions.insert(to, action);
        },
        cx,
      );
    });
  }

  /// Asks before deleting, since a saved action cannot be brought back.
  fn confirm_delete(&self, action: ProjectAction, window: &mut Window, cx: &mut Context<Self>) {
    let (workspace, root) = (self.workspace.clone(), self.root.clone());
    window.open_alert_dialog(cx, move |dialog, _, _| {
      let (workspace, root, action) = (workspace.clone(), root.clone(), action.clone());
      dialog
        .centered_modal()
        .title(trf("actionsDeleteTitle", &[&action.name]))
        .description(action.command.clone())
        .confirm()
        .button_props(DialogButtonProps::default().ok_text(tr("commonDelete")).ok_variant(ButtonVariant::Danger))
        .on_ok(move |_, _, cx| {
          let _ = workspace.update(cx, |workspace, cx| {
            workspace.change_actions(
              &root,
              |actions| {
                if let Some(at) = actions.iter().position(|known| *known == action) {
                  actions.remove(at);
                }
              },
              cx,
            );
          });
          true
        })
    });
  }
}

impl Render for ActionList {
  /// One row per saved action: a grip to drag it by, its icon, name and command, and the buttons to change or delete it.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let actions = self.workspace.upgrade().map(|workspace| workspace.read(cx).saved_actions_of(&self.root).to_vec()).unwrap_or_default();
    let (muted, highlight) = (cx.theme().muted_foreground, cx.theme().muted);
    let empty = actions.is_empty().then(|| Label::new(tr("actionsNoSaved")).text_color(muted));
    let rows = actions.into_iter().map(|action| {
      let name = SharedString::from(action.name.clone());
      let key = format!("{}-{}", action.name, action.command);
      let (dragged, target, edited, deleted) = (DragAction(action.clone()), action.clone(), action.clone(), action.clone());
      h_flex()
        .id(SharedString::from(format!("action-row-{key}")))
        .test_support()
        .gap_2()
        .items_center()
        .px_2()
        .py_1()
        .rounded_md()
        .cursor_grab()
        .drag_over::<DragAction>(move |row, _, _, _| row.bg(highlight))
        .on_drag(dragged, {
          let name = name.clone();
          move |_, _, _, cx| cx.new(|_| ActionDragLabel(name.clone()))
        })
        .on_drop(cx.listener(move |this, dragged: &DragAction, _, cx| this.move_to(&dragged.0, &target, cx)))
        .child(Icon::empty().path("icons/grip-vertical.svg").size_4().text_color(muted))
        .child(Icon::empty().path(crate::project_action_form::action_icon(&action.icon)).size_4())
        .child(
          v_flex()
            .flex_1()
            .min_w_0()
            .child(Label::new(name).truncate())
            .child(Label::new(action.command.clone()).text_sm().text_color(muted).truncate()),
        )
        .child(
          Button::new(SharedString::from(format!("action-edit-{key}")))
            .small()
            .ghost()
            .icon(Icon::empty().path("icons/pencil.svg"))
            .tooltip(tr("commonEdit"))
            .on_click(cx.listener(move |this, _, window, cx| {
              // The place is looked up at the click, as the order may have changed since the row was drawn.
              let _ = this.workspace.update(cx, |workspace, cx| {
                let at = workspace.saved_actions_of(&this.root).iter().position(|known| *known == edited);
                if let Some(at) = at {
                  workspace.edit_project_action(Some(at), window, cx);
                }
              });
            })),
        )
        .child(
          Button::new(SharedString::from(format!("action-delete-{key}")))
            .small()
            .ghost()
            .icon(Icon::empty().path("icons/trash.svg"))
            .tooltip(tr("commonDelete"))
            .on_click(cx.listener(move |this, _, window, cx| this.confirm_delete(deleted.clone(), window, cx))),
        )
    });
    v_flex()
      .gap_3()
      .child(Label::new(tr("actionsDragReorder")).text_size(crate::theme::FONT_SIZE_SM).text_color(muted))
      .children(empty)
      .child(v_flex().gap_1().max_h_80().children(rows).overflow_y_scrollbar())
  }
}

impl Workspace {
  /// Opens the dialog of the saved actions of the open project.
  pub(super) fn manage_project_actions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    let workspace = cx.entity();
    let list = cx.new(|cx| ActionList {
      workspace: workspace.downgrade(),
      root,
      // The rows are read from the workspace, so they are drawn again whenever it changes.
      _changed: Some(cx.observe(&workspace, |_, _, cx| cx.notify())),
    });
    let focus = self.focus_handle.clone();
    window.open_dialog(cx, move |dialog, _, _| {
      let focus = focus.clone();
      dialog.centered_modal().title(tr("footerEditActions")).p_4().child(list.clone()).footer(
        DialogFooter::new()
          // The form of a new action opens over this list, which shows it once saved.
          .child(
            Button::new("action-list-add")
              .small()
              .outline()
              .label(tr("componentsAddAction"))
              .on_click(move |_, window, cx| focus.dispatch_action(&crate::AddProjectAction, window, cx)),
          )
          .child(Button::new("action-list-close").small().primary().label(tr("commonClose")).on_click(|_, window, cx| window.close_dialog(cx))),
      )
    });
  }
}
