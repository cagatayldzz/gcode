//! The row under the message box: the project's branch, and the name of the branch the new thread's work goes to.

use super::{composer::Composer, *};
use crate::assistants::configured;
use gpui_kit::component::input::Input;

impl Workspace {
  /// The row about where the conversation runs: the branch the project has checked out and, beside it, the field that names the
  /// thread's own.
  pub(super) fn render_places(&self, composer: &Composer, cx: &mut Context<Self>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    // The branch read for this box comes first; until then the one the lists already know.
    let branch = self.composer_project_branch(&composer.project).or_else(|| match &self.git {
      Some(git) if self.projects.active.as_ref() == Some(&composer.project) => Some(git.branch.clone().into()),
      _ => self.project_branches.get(&composer.project).cloned().map(Into::into),
    });
    // Only a conversation the app keeps has a branch of its own; an assistant in a terminal commits as it likes.
    let agents = &self.settings.read(cx).preferences.agents;
    let kept = agents.chat && configured(agents).iter().any(|assistant| assistant.id == composer.assistant && !assistant.chat.is_empty());
    let name = (branch.is_some() && kept).then(|| div().id("composer-branch").test_support().w_64().child(Input::new(&self.composer_branch).small()));
    // Only told here: the branch is switched from the title band.
    let branch = branch.map(|branch| {
      h_flex().gap_1p5().items_center().text_color(muted).child(Icon::empty().path("icons/git-branch.svg").size_3p5()).child(Label::new(branch))
    });
    // As wide as the message box, inset so that the icons line up with those inside it.
    h_flex().w_full().max_w(rems(46.)).px_2().gap_2().items_center().children(branch).children(name).into_any_element()
  }
}
