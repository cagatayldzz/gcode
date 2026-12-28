//! The row under the message box: the project's branch, the account's limits and the issue the message names.

use super::{composer::Composer, *};
use crate::strings::{tr, trf};

impl Workspace {
  /// The row about where the conversation runs: the branch the project has checked out, how much of the account's limits is
  /// taken, and the issue it is about.
  pub(super) fn render_places(&self, composer: &Composer, cx: &mut Context<Self>) -> AnyElement {
    // The branch read for this box comes first; until then the one the lists already know.
    let branch = self.composer_project_branch(&composer.project).or_else(|| match &self.git {
      Some(git) if self.projects.active.as_ref() == Some(&composer.project) => Some(git.branch.clone().into()),
      _ => self.project_branches.get(&composer.project).cloned().map(Into::into),
    });
    // The branch opens the branch menu, as the one in the Git bar does.
    let branch = branch.map(|branch| self.render_composer_branch(branch, cx));
    // Read from the added item, or else from the text being written, so that removing either also removes the link.
    let typed = self.composer_input.read(cx).value();
    let issue = crate::components::issue_place(self.composer_context.as_ref().map_or(typed.as_ref(), |context| context.text.as_str()));
    // As wide as the message box, inset so that the icons line up with those inside it.
    h_flex()
      .w_full()
      .max_w(rems(46.))
      // The branch button brings its own padding, which lines its icon up.
      .when(branch.is_none(), |row| row.px_2())
      .gap_2()
      .items_center()
      .children(branch)
      .children(self.render_footer_usage(cx))
      .children(issue)
      .into_any_element()
  }

  /// The button naming the checked out branch, which opens the branch menu. Its place is measured, so the menu can hang from it.
  fn render_composer_branch(&self, branch: SharedString, cx: &mut Context<Self>) -> Div {
    let muted = cx.theme().muted_foreground;
    let switching = self.switching_branch.clone();
    let open = self.branch_menu_open && self.branch_menu_at_composer;
    let slot = self.composer_branch_bounds.clone();
    let label = switching.as_ref().map_or(branch, |target| trf("gitPanelSwitchingTarget", &[target]).into());
    let trigger = Button::new("composer-branch")
      .ghost()
      .small()
      .selected(open)
      .disabled(switching.is_some())
      .tooltip(tr("gitPanelCurrentBranch"))
      .child(
        h_flex()
          .gap_1p5()
          .items_center()
          .text_color(muted)
          .child(Icon::empty().path("icons/git-branch.svg").size_3p5())
          .child(Label::new(label))
          .child(Icon::empty().path("icons/chevron-down.svg").size_3p5()),
      )
      .on_click(cx.listener(|this, _, window, cx| this.open_composer_branch_menu(window, cx)));
    div().child(trigger).on_children_prepainted(move |bounds, _, _| {
      if let Some(bounds) = bounds.first() {
        slot.set(*bounds)
      }
    })
  }
}
