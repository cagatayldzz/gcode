//! Favorite projects and branches, the list the project menu shows, and releasing what a removed project runs.

use super::*;
impl Workspace {
  /// Release the project's shells and script jobs, and clear saved session visibility.
  pub(super) fn close_project_sessions(&mut self, path: &Path, cx: &mut Context<Self>) {
    self.clear_project_scripts(path, cx);
    // What the project still runs in the background (a push, a search) stops with it.
    self.jobs.cancel_owner(&path.to_string_lossy());
    self.terminal_tabs.remove(path);
    self.side_shells.retain(|(project, _)| project != path);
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

  /// The projects and categories the project menu shows.
  pub(crate) fn project_list(&self) -> &ProjectList {
    &self.projects
  }
}
