//! Project categories, ordering, favorites and removing a project from the list.

use super::*;
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

impl Workspace {
  /// Asks for a name and adds a category at the top of the list. The projects below the name can be ticked: they are in the new
  /// category as soon as it exists, so it does not start empty.
  pub(crate) fn create_category(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    // The ticks live outside the dialog, which is drawn again after each click.
    let ticked: Rc<RefCell<HashSet<PathBuf>>> = Rc::default();
    let choices: Vec<(PathBuf, SharedString, SharedString)> = self
      .projects
      .projects
      .iter()
      .map(|project| (project.path.clone(), SharedString::from(project.name()), SharedString::from(crate::components::display_path(&project.path))))
      .collect();
    let list =
      {
        let ticked = ticked.clone();
        move |_: &mut Window, cx: &mut App| -> Option<AnyElement> {
          if choices.is_empty() {
            return None;
          }
          let muted = cx.theme().muted_foreground;
          let rows: Vec<AnyElement> =
            choices
              .iter()
              .map(|(path, name, folder)| {
                let toggled = path.clone();
                let ticked = ticked.clone();
                let on = ticked.borrow().contains(path);
                h_flex()
                  .id(SharedString::from(format!("category-pick-{}", path.display())))
                  .gap_2()
                  .px_2()
                  .py_1()
                  .rounded_md()
                  .items_center()
                  .cursor_pointer()
                  .child(Checkbox::new(SharedString::from(format!("category-pick-check-{}", path.display()))).checked(on))
                  .child(v_flex().flex_1().min_w_0().child(Label::new(name.clone()).overflow_hidden().whitespace_nowrap().text_ellipsis()).child(
                    Label::new(folder.clone()).text_size(FONT_SIZE_SM).text_color(muted).overflow_hidden().whitespace_nowrap().text_ellipsis(),
                  ))
                  .on_click(move |_, window, _| {
                    // Ticking again takes the project out of the choice.
                    let mut ticked = ticked.borrow_mut();
                    if !ticked.remove(&toggled) {
                      ticked.insert(toggled.clone());
                    }
                    drop(ticked);
                    window.refresh();
                  })
                  .into_any_element()
              })
              .collect();
          Some(
            v_flex()
              .gap_1()
              .child(Label::new("Add projects to it").text_size(FONT_SIZE_SM).text_color(muted))
              .child(v_flex().max_h_64().children(rows).overflow_y_scrollbar())
              .into_any_element(),
          )
        }
      };
    self.ask_name_with("New category", "Category name", "Press Enter to add the category.", "", list, window, cx, move |this, name, _, cx| {
      if name.trim().is_empty() {
        return Err("Enter a name for the category.".into());
      }
      let id = this.projects.add_category(name);
      // The list order is kept: the ticked projects join the category where they are.
      let chosen: Vec<PathBuf> =
        this.projects.projects.iter().filter(|project| ticked.borrow().contains(&project.path)).map(|p| p.path.clone()).collect();
      for path in chosen {
        this.projects.set_category(&path, Some(&id));
      }
      this.persist_projects();
      cx.notify();
      Ok(())
    });
  }

  /// Puts a project in the place and the category of another one: dragging a row in the project list in Settings.
  pub(crate) fn move_project_before(&mut self, dragged: &Path, target: &Path, cx: &mut Context<Self>) {
    if self.projects.move_project_before(dragged, target) {
      self.persist_projects();
      cx.notify();
    }
  }

  /// Swaps two projects in the project bar while one is dragged over the other.
  /// Swaps two project tabs, and has every tab that moved slide from where it was to its new place.
  pub(crate) fn swap_projects(&mut self, first: &Path, second: &Path, gap: Pixels, cx: &mut Context<Self>) {
    let favorites = |this: &Self| this.projects.favorites().map(|project| project.path.clone()).collect::<Vec<_>>();
    if self.tab_swapped_at.is_some_and(|at| at.elapsed() < render_projects::TAB_SLIDE) {
      return;
    }
    let before = favorites(self);
    if self.projects.swap_projects(first, second) {
      self.tab_swapped_at = Some(Instant::now());
      let after = favorites(self);
      let bounds = self.tab_bounds.borrow();
      if let Some(origin) = before.first().and_then(|path| bounds.get(path)).map(|bounds| bounds.left()) {
        // Lay the new order out from the same starting point, one tab after the other.
        let mut left = origin;
        let mut arrived = HashMap::new();
        for path in &after {
          let Some(tab) = bounds.get(path) else { break };
          arrived.insert(path.clone(), left);
          left += tab.size.width + gap;
        }
        self.tab_swaps += 1;
        for (path, to) in arrived {
          if let Some(from) = bounds.get(&path).map(|bounds| bounds.left()) {
            let shift = f32::from(from - to);
            if shift.abs() > 0.5 {
              self.tab_slides.insert(path, (shift, self.tab_swaps));
            }
          }
        }
      }
      drop(bounds);
      self.persist_projects();
      cx.notify();
    }
  }

  /// Toggle the project star and close its running sessions when it leaves favorites. An open project that leaves favorites hands the
  /// window to the first remaining favorite, or to no project when none is left, so no tab stays in the title bar for an unstarred project.
  pub(crate) fn toggle_favorite(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
    let favorite = self.projects.projects.iter().find(|project| project.path == path).is_some_and(|project| project.favorite);
    self.projects.set_favorite(path, !favorite);
    if favorite {
      self.close_project_sessions(path, cx);
      if self.projects.active.as_deref() == Some(path) && self.terminal_open {
        self.hide_terminal(window, cx);
      }
      // The title bar lists favorites only; the project being unstarred must not stay behind as a lead tab.
      if self.projects.active.as_deref() == Some(path) {
        let next = self.projects.favorites().next().map(|project| project.path.clone());
        match next {
          Some(next) => self.select_project(next, window, cx),
          // With no favorite left, no project stays open; the window shows that no project is selected.
          None => self.switch_project(window, cx, |projects| projects.active = None),
        }
      }
    }
    self.persist_projects();
    cx.notify();
  }

  /// Release the project's shells and script jobs, and clear saved session visibility.
  pub(super) fn close_project_sessions(&mut self, path: &Path, cx: &mut Context<Self>) {
    self.clear_project_scripts(path, cx);
    // What the project still runs in the background (a push, a search) stops with it.
    self.jobs.cancel_owner(&path.to_string_lossy());
    self.terminal_tabs.remove(path);
    if let Some(view) = self.retained.view_mut(path) {
      view.terminal_open = false;
    }
  }

  /// Stars a branch of the open project, or takes its star away: starred branches are listed first in the branch menu.
  pub(crate) fn toggle_favorite_branch(&mut self, branch: &str, cx: &mut Context<Self>) {
    let Some(path) = self.projects.active.clone() else { return };
    let favorite = self.projects.favorite_branches(&path).iter().any(|name| name == branch);
    self.projects.set_favorite_branch(&path, branch, !favorite);
    self.persist_projects();
    cx.notify();
  }

  /// Makes a category from a project, unnamed: the menu's way to start one without a second project.
  pub(crate) fn new_category(&mut self, project: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    self.ask_name("New category", "Category name", "Press Enter to add the category.", "", window, cx, move |this, name, _, cx| {
      let id = this.projects.add_category(name);
      this.projects.set_category(&project, Some(&id));
      this.persist_projects();
      cx.notify();
      Ok(())
    });
  }

  /// Renames a category. An empty name makes it unnamed again.
  pub(crate) fn rename_category(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
    let initial = self.projects.categories.iter().find(|category| category.id == id).map(|category| category.name.clone()).unwrap_or_default();
    self.ask_name("Rename category", "Category name", "Press Enter to rename the category.", &initial, window, cx, move |this, name, _, cx| {
      this.projects.rename_category(&id, name);
      this.persist_projects();
      cx.notify();
      Ok(())
    });
  }

  /// Remove the project group from the profile's organization.
  pub(crate) fn delete_category(&mut self, id: &str, cx: &mut Context<Self>) {
    self.projects.remove_category(id);
    self.persist_projects();
    cx.notify();
  }

  /// Update the project ordering or category when a row is moved.
  pub(crate) fn move_project(&mut self, path: &Path, category: Option<&str>, cx: &mut Context<Self>) {
    self.projects.set_category(path, category);
    self.persist_projects();
    cx.notify();
  }

  /// The projects and categories the project menu shows.
  pub(crate) fn project_list(&self) -> &ProjectList {
    &self.projects
  }

  /// Moves a project up or down among the projects of its category.
  pub(crate) fn move_project_by(&mut self, path: &Path, delta: isize, cx: &mut Context<Self>) {
    self.projects.move_project_by(path, delta);
    self.persist_projects();
    cx.notify();
  }

  /// Moves a category up or down in the menu.
  pub(crate) fn move_category_by(&mut self, id: &str, delta: isize, cx: &mut Context<Self>) {
    self.projects.move_category_by(id, delta);
    self.persist_projects();
    cx.notify();
  }
}
