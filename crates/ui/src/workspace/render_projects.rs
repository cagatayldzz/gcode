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

  /// The title band beside the window buttons: one raised control holding the project selector and, after dividers, the
  /// branch of its repository and the commits waiting to be pushed. The profile's mark is at the bottom of the rail.
  pub(super) fn render_project_switcher(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    // The branch half of the control; syncing the branch is the Git tab's main button.
    let branch = self.git.as_ref().map(|git| {
      let branch = SharedString::from(git.branch.clone());
      let open = self.branch_menu_open && self.branch_menu_from_title;
      Button::new("title-branch")
        .ghost()
        .h_7()
        .max_w_64()
        .px_2p5()
        .rounded_md()
        .cursor_pointer()
        .selected(open)
        .disabled(self.switching_branch.is_some())
        .child(
          h_flex()
            .min_w_0()
            .gap_1p5()
            .items_center()
            .text_color(muted)
            .child(Icon::empty().path("icons/git-branch.svg").size_4().flex_none())
            // A long branch name is cut rather than pushing the tabs of the band away.
            .child(div().min_w_0().truncate().child(branch))
            .child(Icon::empty().path("icons/chevron-down.svg").size_3p5().flex_none()),
        )
        .tooltip("Switch branch")
        .on_click(cx.listener(move |this, _, window, cx| {
          this.branch_menu_from_title = true;
          this.set_branch_menu(!open, window, cx);
        }))
    });
    // Commits waiting to be pushed, told at the right of the branch on every page; with none the control ends at the branch.
    let unpushed = self.git.as_ref().and_then(|git| git.sync.as_ref()).map(|sync| sync.ahead).filter(|count| *count > 0).map(|count| {
      let tooltip = format!("{count} {} to push", if count == 1 { "commit" } else { "commits" });
      Button::new("title-unpushed")
        .ghost()
        .h_7()
        .px_2p5()
        .rounded_md()
        .cursor_pointer()
        .accessibility_label(tooltip.clone())
        .tooltip(tooltip)
        .child(
          h_flex()
            .gap_1()
            .items_center()
            .text_color(muted)
            .child(Icon::empty().path("icons/arrow-up.svg").size_4().flex_none())
            .child(count.to_string()),
        )
        // The button only leads to the commits: pushing stays the Git tab's, so a click here never sends anything.
        .on_click(cx.listener(|this, _, window, cx| this.show_unpushed_commits(window, cx)))
    });
    // The menu hangs from where the button was drawn.
    let slot = self.title_branch_bounds.clone();
    h_flex().h_full().flex_none().items_center().pr_2().child(
      // The fill belongs to the pair, so that the project and its branch read as one thing while each keeps its own click.
      h_flex()
        .h_7()
        .flex_none()
        .items_center()
        .rounded_md()
        .bg(crate::theme::raised(palette.surface_alt, cx))
        .child(self.render_project_filter(false, cx))
        // A folder outside Git has no branch, and the control is then the project selector alone.
        .children(branch.map(|branch| {
          h_flex().items_center().child(div().w_px().h_4().flex_none().bg(palette.border)).child(div().child(branch).on_children_prepainted(
            move |bounds, _, _| {
              if let Some(bounds) = bounds.first() {
                slot.set(*bounds)
              }
            },
          ))
        }))
        // The count is a part of its own, with the same divider and hover fill as the project and the branch.
        .children(unpushed.map(|unpushed| h_flex().items_center().child(div().w_px().h_4().flex_none().bg(palette.border)).child(unpushed))),
    )
  }
}
