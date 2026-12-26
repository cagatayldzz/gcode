//! The row under the message box: the project's branch, the account's limits and the issue the message names.

use super::{composer::Composer, *};

impl Workspace {
  /// The row about where the conversation runs: the branch the project has checked out, how much of the account's limits is
  /// taken, and the issue it is about.
  pub(super) fn render_places(&self, composer: &Composer, cx: &mut Context<Self>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    // The branch read for this box comes first; until then the one the lists already know.
    let branch = self.composer_project_branch(&composer.project).or_else(|| match &self.git {
      Some(git) if self.projects.active.as_ref() == Some(&composer.project) => Some(git.branch.clone().into()),
      _ => self.project_branches.get(&composer.project).cloned().map(Into::into),
    });
    // Only told here: the branch is switched from the title band.
    let branch = branch.map(|branch| {
      h_flex().gap_1p5().items_center().text_color(muted).child(Icon::empty().path("icons/git-branch.svg").size_3p5()).child(Label::new(branch))
    });
    // Read from the added item, or else from the text being written, so that removing either also removes the link.
    let typed = self.composer_input.read(cx).value();
    let issue = crate::components::issue_place(self.composer_context.as_ref().map_or(typed.as_ref(), |context| context.text.as_str()));
    // As wide as the message box, inset so that the icons line up with those inside it.
    h_flex()
      .w_full()
      .max_w(rems(46.))
      .px_2()
      .gap_2()
      .items_center()
      .children(branch)
      .children(self.render_footer_usage(cx))
      .children(issue)
      .into_any_element()
  }
}
