//! The project rail.

use super::*;

impl Workspace {
  /// The left rail keeps the activity buttons at the top, and the update and the profile (whose menu holds Settings) at the bottom.
  pub(super) fn render_project_rail(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    v_flex()
      .h_full()
      .flex_none()
      .w(PROJECT_RAIL_WIDTH)
      .items_center()
      .bg(crate::theme::surface(palette.rail, cx))
      .pb_2()
      .gap_2()
      // A long list of extension buttons scrolls independently so the profile button stays reachable.
      .child(div().id("activity-buttons").flex_1().min_h_0().w_full().overflow_y_scroll().child(self.render_activity_row(cx)))
      // Keep the update visible below the scrollable activities and above the profile.
      .child(
        v_flex()
          .flex_none()
          .items_center()
          .gap_1()
          .children(self.render_update_button(cx))
          .child(self.render_profile_avatar(cx))
          // An account that lost a permission is told at the button that leads to it.
          .children(self.account_badge(cx)),
      )
  }

  /// The title band beside the window buttons: the project selector and, after it, where its repository stands. The profile's mark
  /// is at the bottom of the rail.
  pub(super) fn render_project_switcher(&self, cx: &mut Context<Self>) -> impl IntoElement {
    h_flex()
      .h_full()
      .flex_none()
      .items_center()
      .gap_2()
      .child(div().h_full().flex().items_center().flex_none().child(self.render_project_filter(false, cx)))
      // The branch beside the project; syncing it is the Git tab's main button.
      .children(self.git.as_ref().map(|git| {
        Button::new("title-branch")
          .ghost()
          .small()
          .cursor_pointer()
          .text_color(cx.theme().muted_foreground)
          .icon(Icon::empty().path("icons/git-branch.svg"))
          .label(git.branch.clone())
          .tooltip("Show changes")
          .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::ShowChangesPane), cx))
      }))
      .pr_2()
  }
}
