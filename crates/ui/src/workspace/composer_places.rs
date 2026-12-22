//! The row under the message box: the project's branch and the permissions.

use super::{composer::Composer, *};

impl Workspace {
  /// The row about where the conversation runs: the branch the project has checked out and the permissions, at the right.
  pub(super) fn render_places(&self, composer: &Composer, cx: &mut Context<Self>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let branch = match &self.git {
      Some(git) if self.projects.active.as_ref() == Some(&composer.project) => Some(git.branch.clone()),
      _ => self.project_branches.get(&composer.project).cloned(),
    };
    // Only told here: the branch is switched from the title band.
    let branch = branch.map(|branch| {
      h_flex().gap_1p5().items_center().text_color(muted).child(Icon::empty().path("icons/git-branch.svg").size_3p5()).child(Label::new(branch))
    });
    // As wide as the message box, inset so that the icons line up with those inside it.
    h_flex()
      .w_full()
      .max_w(rems(46.))
      .px_2()
      .gap_2()
      .items_center()
      .justify_end()
      .children(branch)
      .children(self.render_permissions(composer, cx))
      .into_any_element()
  }
}
