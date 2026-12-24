//! Opening the dashboard of all projects, and going from it to a project or a match.

use super::*;
use crate::strings::tr;
use crate::{project_search::Match, projects_overview::ProjectsOverview};

impl Workspace {
  /// Shows where every project stands, with a search through all of them.
  pub(super) fn show_projects_dashboard(&mut self, _: &crate::ShowProjectsDashboard, window: &mut Window, cx: &mut Context<Self>) {
    let projects: Vec<(PathBuf, String)> = self.navigator_projects().into_iter().map(|project| (project.path.clone(), project.name())).collect();
    if projects.is_empty() {
      window.push_notification(Notification::info(tr("overviewAddAProjectToSeeIt")), cx);
      return;
    }
    let workspace = cx.weak_entity();
    let view = cx.new(|cx| ProjectsOverview::new(projects, workspace, window, cx));
    window.open_dialog(cx, move |dialog, _, _| {
      dialog
        .text_size(crate::theme::FONT_SIZE)
        .centered_modal()
        .title(tr("commonAllProjects"))
        .width(crate::components::MODAL_WIDE)
        .p_5()
        .child(view.clone())
    });
  }

  /// Opens a project chosen in the dashboard, and with `found` the file of that match at its line.
  pub(crate) fn open_from_overview(&mut self, project: PathBuf, found: Option<&Match>, window: &mut Window, cx: &mut Context<Self>) {
    if self.projects.active.as_ref() != Some(&project) {
      self.open_listed_project(project.clone(), window, cx);
    }
    // A project that could not be opened (its folder is gone) keeps the file closed.
    if let Some(found) = found.filter(|_| self.projects.active.as_ref() == Some(&project)) {
      self.open_search_result(found, window, cx);
    }
  }
}
