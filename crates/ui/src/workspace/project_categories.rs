//! Favorite projects and branches, the list the project menu shows, and releasing what a removed project runs.

use super::*;
use crate::components::KeyboardStop as _;
use crate::menu::MenuButton as _;
use crate::strings::tr;
impl Workspace {
  /// Release the project's shells and script jobs, and clear saved session visibility.
  pub(super) fn close_project_sessions(&mut self, path: &Path, cx: &mut Context<Self>) {
    self.clear_project_scripts(path, cx);
    // What the project still runs in the background (a push, a search) stops with it.
    self.jobs.cancel_owner(&path.to_string_lossy());
    self.terminal_tabs.remove(path);
    // A search still under way must not bring terminals to a project that left, and one added again is searched again.
    self.kept_discoveries.remove(path);
    #[cfg(unix)]
    self.adopted_terminals.remove(path);
    self.side_shells.retain(|shell| shell.root != path);
    self.side_views.forget(path);
    if let Some(view) = self.retained.view_mut(path) {
      view.terminal_open = false;
    }
  }

  /// Stars a project, or takes its star away: starred projects are listed first in the project filter menu.
  pub(crate) fn toggle_favorite_project(&mut self, path: &Path, cx: &mut Context<Self>) {
    let favorite = self.projects.projects.iter().any(|project| project.path == path && project.favorite);
    self.projects.set_favorite(path, !favorite);
    self.persist_projects(cx);
    cx.notify();
  }

  /// Stars a branch of the open project, or takes its star away: starred branches are listed first in the branch menu.
  pub(crate) fn toggle_favorite_branch(&mut self, branch: &str, cx: &mut Context<Self>) {
    let Some(path) = self.projects.active.clone() else { return };
    let favorite = self.projects.favorite_branches(&path).iter().any(|name| name == branch);
    self.projects.set_favorite_branch(&path, branch, !favorite);
    self.persist_projects(cx);
    cx.notify();
  }

  /// Pins a branch of the open project, or unpins it: pinned branches are listed right below the default one.
  pub(crate) fn toggle_pinned_branch(&mut self, branch: &str, cx: &mut Context<Self>) {
    let Some(path) = self.projects.active.clone() else { return };
    let pinned = self.projects.pinned_branches(&path).iter().any(|name| name == branch);
    self.projects.set_pinned_branch(&path, branch, !pinned);
    self.persist_projects(cx);
    cx.notify();
  }

  /// Changes the categories, keeps the result and draws it.
  fn change_categories(&mut self, change: impl FnOnce(&mut ProjectList), cx: &mut Context<Self>) {
    change(&mut self.projects);
    self.persist_projects(cx);
    cx.notify();
  }

  /// Folds a category of the project menu, or opens it again.
  pub(super) fn toggle_category(&mut self, id: &str, cx: &mut Context<Self>) {
    self.change_categories(|projects| projects.toggle_category(id), cx);
  }

  /// Folds the other projects of the project menu, or opens them again.
  fn toggle_other_projects(&mut self, cx: &mut Context<Self>) {
    self.change_categories(ProjectList::toggle_others, cx);
  }

  /// Asks for the new name of a category.
  fn rename_category(&mut self, id: String, name: String, window: &mut Window, cx: &mut Context<Self>) {
    self.ask_name(
      tr("projectCategoriesRenameCategory"),
      tr("commonName"),
      tr("projectCategoriesShownAbove"),
      &name,
      window,
      cx,
      move |this, name, _, cx| {
        if name.trim().is_empty() {
          return Err(tr("projectCategoriesCategoryNeeds").into());
        }
        this.change_categories(|projects| projects.rename_category(&id, name), cx);
        Ok(())
      },
    );
  }

  /// The row above a category's projects: folding it, and a menu to rename, order or delete it.
  pub(super) fn category_row(&self, category: &ws_storage::Category, cx: &Context<Self>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let (id, name, workspace) = (category.id.clone(), category.name.clone(), cx.entity());
    let label = if name.is_empty() { tr("projectCategoriesUnnamedCategory").to_owned() } else { name.clone() };
    let folded = category.collapsed;
    let menu = Button::new(SharedString::from(format!("project-category-menu-{id}")))
      .ghost()
      .xsmall()
      .icon(IconName::Ellipsis)
      .tooltip(tr("projectCategoriesCategoryActions"))
      .native_dropdown_menu(move |menu, _, _| {
        let (rename, up, down, delete) = (workspace.clone(), workspace.clone(), workspace.clone(), workspace.clone());
        let (rename_id, up_id, down_id, delete_id, name) = (id.clone(), id.clone(), id.clone(), id.clone(), name.clone());
        menu
          .item(PopupMenuItem::new(tr("commonRenameEllipsis")).on_click(move |_, window, cx| {
            rename.update(cx, |this, cx| {
              this.projects_menu_open = false;
              this.rename_category(rename_id.clone(), name.clone(), window, cx);
            })
          }))
          .item(
            PopupMenuItem::new(tr("projectCategoriesMoveUp"))
              .on_click(move |_, _, cx| up.update(cx, |this, cx| this.change_categories(|projects| projects.move_category(&up_id, true), cx))),
          )
          .item(
            PopupMenuItem::new(tr("projectCategoriesMoveDown"))
              .on_click(move |_, _, cx| down.update(cx, |this, cx| this.change_categories(|projects| projects.move_category(&down_id, false), cx))),
          )
          .item(
            PopupMenuItem::new(tr("projectCategoriesDeleteCategory"))
              .on_click(move |_, _, cx| delete.update(cx, |this, cx| this.change_categories(|projects| projects.remove_category(&delete_id), cx))),
          )
      });
    let id = category.id.clone();
    h_flex()
      .id(SharedString::from(format!("project-category-{id}")))
      .test_support()
      .keyboard_row(cx)
      .aria_label(label.clone())
      .gap_1()
      .px_3()
      .pt_2()
      .items_center()
      .cursor_pointer()
      .text_size(FONT_SIZE_SM)
      .text_color(muted)
      .child(Icon::new(if folded { IconName::ChevronRight } else { IconName::ChevronDown }).xsmall())
      .child(Label::new(label).flex_1().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD))
      // A press on the menu button must not fold the category as well.
      .child(div().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(menu))
      .on_click(cx.listener(move |this, _, _, cx| this.toggle_category(&id, cx)))
      .into_any_element()
  }

  /// The header of the projects that are neither starred nor in a category. It folds like a category, but has no actions: the
  /// group is not the user's to rename, move or delete.
  pub(super) fn other_projects_row(&self, cx: &Context<Self>) -> AnyElement {
    let label = tr("projectMenuOtherProjects");
    h_flex()
      .id("project-menu-others")
      .test_support()
      .keyboard_row(cx)
      .aria_label(label)
      .gap_1()
      .px_3()
      .pt_2()
      .items_center()
      .cursor_pointer()
      .text_size(FONT_SIZE_SM)
      .text_color(cx.theme().muted_foreground)
      .child(Icon::new(if self.projects.others_collapsed { IconName::ChevronRight } else { IconName::ChevronDown }).xsmall())
      .child(Label::new(label).flex_1().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD))
      .on_click(cx.listener(|this, _, _, cx| this.toggle_other_projects(cx)))
      .into_any_element()
  }

  /// The projects and categories the project menu shows.
  pub(crate) fn project_list(&self) -> &ProjectList {
    &self.projects
  }
}
