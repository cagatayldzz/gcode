//! The branches of the design on screen: the menu that switches between them, and making, merging and removing one.

use super::*;
use crate::components::CenteredModal as _;
use crate::menu::{Menu, MenuButton as _};
use gpui_kit::component::{
  button::{Button, ButtonVariant, ButtonVariants as _},
  dialog::DialogFooter,
  input::Input,
  menu::PopupMenuItem,
  Sizable as _,
};

impl DesignView {
  /// Which version is on screen, with the others and what can be done with it.
  pub(super) fn branch_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let view = cx.entity().downgrade();
    let shown = self.file.clone().unwrap_or_default();
    let current = branches::name_of(&shown).map(str::to_string);
    let label = current.clone().unwrap_or_else(|| tr("designMain").to_string());
    Button::new("design-branch").ghost().small().label(label).dropdown_caret(true).native_dropdown_menu(move |mut menu: Menu, _, _| {
      let main = branches::main_of(&shown);
      let versions = std::iter::once(None).chain(branches::list(&main).into_iter().map(Some));
      for name in versions {
        let label = name.clone().unwrap_or_else(|| tr("designMain").to_string());
        let file = name.as_deref().map_or_else(|| main.clone(), |name| branches::path(&main, name));
        let view = view.clone();
        menu = menu.item(PopupMenuItem::new(label).checked(name == current).on_click(move |_, window, cx| {
          let _ = view.update(cx, |this, cx| this.switch(file.clone(), window, cx));
        }));
      }
      let create = view.clone();
      menu = menu.separator().item(PopupMenuItem::new(tr("pushWorkCreates")).on_click(move |_, window, cx| {
        let _ = create.update(cx, |this, cx| this.ask_branch_name(window, cx));
      }));
      let Some(name) = current.clone() else { return menu };
      let (merge, delete, removed) = (view.clone(), view.clone(), name.clone());
      menu
        .item(PopupMenuItem::new(tr("designMerge")).on_click(move |_, window, cx| {
          let _ = merge.update(cx, |this, cx| this.merge(name.clone(), None, window, cx));
        }))
        .item(PopupMenuItem::new(tr("designDeleteBranch")).on_click(move |_, window, cx| {
          let _ = delete.update(cx, |this, cx| this.confirm_delete_branch(removed.clone(), window, cx));
        }))
    })
  }

  /// Shows another version of the same design, at the same place, so that the two can be compared.
  fn switch(&mut self, file: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    if self.file.as_ref() == Some(&file) {
      return;
    }
    let (page, camera) = (self.page.clone(), self.camera);
    self.open(file, window, cx);
    if self.document.as_ref().is_some_and(|document| document.pages().iter().any(|(id, _)| *id == page)) {
      self.page = page;
      self.camera = camera;
      self.fitted = true;
      self.redraw(window, cx);
    }
  }

  /// Asks what the new branch is to be called.
  fn ask_branch_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(file) = &self.file else { return };
    let suggested = branches::free_name(&branches::main_of(file));
    let input = cx.new(|cx| InputState::new(window, cx));
    input.update(cx, |input, cx| input.set_value(suggested, window, cx));
    let view = cx.entity();
    let field = input.clone();
    window.open_dialog(cx, move |dialog, _, _| {
      let (view, name) = (view.clone(), field.clone());
      dialog.centered_modal().title(tr("pushWorkCreates")).p_5().child(Input::new(&field)).footer(
        DialogFooter::new()
          .child(Button::new("design-branch-cancel").outline().label(tr("commonCancel")).on_click(|_, window, cx| window.close_dialog(cx)))
          .child(Button::new("design-branch-create").primary().label(tr("renderPanelsConfirm")).on_click(move |_, window, cx| {
            let name = name.read(cx).value().to_string();
            window.close_dialog(cx);
            view.update(cx, |this, cx| this.branch(&name, window, cx));
          })),
      )
    });
    let focus = input.read(cx).focus_handle(cx);
    window.defer(cx, move |window, cx| focus.focus(window, cx));
  }

  /// Makes a branch from what is on screen and goes to it.
  fn branch(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
    self.flush(cx);
    let (Some(document), Some(file)) = (&self.document, &self.file) else { return };
    match branches::create(file, document, name) {
      Ok(branch) => self.switch(branch, window, cx),
      Err(error) => window.push_notification(crate::failure(error), cx),
    }
  }

  /// Merges a branch into main; where both changed the same thing, asks whose to take.
  fn merge(&mut self, name: String, prefer: Option<Side>, window: &mut Window, cx: &mut Context<Self>) {
    self.flush(cx);
    let Some(main) = self.file.as_deref().map(branches::main_of) else { return };
    // Main as it is before the merge stays in its history, also when it was changed while it was not on screen.
    let before =
      Document::load(&main).and_then(|document| files::keep(&self.history, &main, &document, DesignChange::File).map_err(|error| error.to_string()));
    match before.and_then(|()| branches::merge(&main, &name, prefer)) {
      Ok(Merge::Done) => {
        self.switch(main, window, cx);
        window.push_notification(Notification::info(trf("designMerged", &[&name])), cx);
      }
      Ok(Merge::Conflicts(conflicts)) => self.ask_side(name, conflicts, window, cx),
      Err(error) => window.push_notification(crate::failure(error), cx),
    }
  }

  /// Asks whose version to take of what both main and the branch changed.
  fn ask_side(&mut self, name: String, conflicts: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
    let words = SharedString::from(trf("designConflicts", &[&conflicts.join(", ")]));
    let view = cx.entity();
    window.open_dialog(cx, move |dialog, _, _| {
      let take = |id: &'static str, label: &'static str, side: Side| {
        let (view, name) = (view.clone(), name.clone());
        Button::new(id).outline().label(label).on_click(move |_, window, cx| {
          window.close_dialog(cx);
          view.update(cx, |this, cx| this.merge(name.clone(), Some(side), window, cx));
        })
      };
      dialog.centered_modal().title(tr("designMerge")).p_5().child(words.clone()).footer(
        DialogFooter::new()
          .child(Button::new("design-merge-cancel").outline().label(tr("commonCancel")).on_click(|_, window, cx| window.close_dialog(cx)))
          .child(take("design-merge-main", tr("designKeepMain"), Side::Main))
          .child(take("design-merge-branch", tr("designTakeBranch"), Side::Branch)),
      )
    });
  }

  /// Asks before a branch and its changes are thrown away.
  fn confirm_delete_branch(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
    let title = SharedString::from(trf("designDeleteBranchQuestion", &[&name]));
    let view = cx.entity();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (view, name) = (view.clone(), name.clone());
      alert
        .centered_modal()
        .title(title.clone())
        .description(tr("designDeleteBranchWarning"))
        .confirm()
        .ok_text(tr("commonDelete"))
        .ok_variant(ButtonVariant::Danger)
        .on_ok(move |_, window, cx| {
          view.update(cx, |this, cx| this.delete_branch(&name, window, cx));
          true
        })
    });
  }

  /// Removes a branch and goes back to main.
  fn delete_branch(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
    self.flush(cx);
    let Some(main) = self.file.as_deref().map(branches::main_of) else { return };
    match branches::delete(&main, name) {
      Ok(()) => self.switch(main, window, cx),
      Err(error) => window.push_notification(crate::failure(error), cx),
    }
  }
}
