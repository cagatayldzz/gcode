//! The project rail.

use super::*;
use crate::strings::{trf, trn};
use crate::tool_updates::UpdateProgress;
use ws_simulations::rail_badge;

impl Workspace {
  /// The left rail keeps the activity buttons at the top, and the updates and the profile (whose menu holds Settings) at the bottom.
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
      // Keep the updates visible below the scrollable activities and above the profile.
      .child(
        v_flex()
          .flex_none()
          .items_center()
          .gap_1()
          .children(self.render_tool_updates(cx))
          .children(self.render_update_button(cx))
          .child(self.render_profile_avatar(cx))
          // An account that lost a permission is told at the button that leads to it.
          .children(self.account_badge(cx)),
      )
  }

  /// Where the list of sessions, and with it the update card, is not shown: a badge for each assistant program with a newer
  /// version, like the app's own update, with its mark in the blue circle, a download arrow on the corner and a spinner while
  /// the new version is installed.
  fn render_tool_updates(&self, cx: &mut Context<Self>) -> Vec<Button> {
    let foreground = cx.theme().primary_foreground;
    let primary = cx.theme().primary;
    let palette = colors(cx);
    // The card says the same in more words, so the two are never on screen together.
    if self.navigator_shown() {
      return Vec::new();
    }
    let model = self.settings.read(cx);
    let tools = model.tools.shown(&model.preferences).filter(|tool| tool.state != UpdateProgress::Updated);
    let badges = tools.map(|tool| {
      let updating = tool.state == UpdateProgress::Updating;
      let id = tool.id.clone();
      // The mark tells the programs apart, so the arrow on its corner is what says that this is an update.
      let glyph = if updating {
        Spinner::new().small().color(foreground).into_any_element()
      } else {
        let arrow = div()
          .absolute()
          .right_neg_2()
          .bottom_neg_2()
          .size_3p5()
          .flex()
          .items_center()
          .justify_center()
          .rounded_full()
          .bg(palette.rail)
          .child(Icon::empty().path("icons/download.svg").size_2p5().text_color(primary));
        let mark = tool.icon.clone().unwrap_or_else(|| "icons/sparkles.svg".to_string());
        div().relative().child(Icon::empty().path(mark).size_4().text_color(foreground)).child(arrow).into_any_element()
      };
      let label = if updating { trf("renderProjectsUpdating", &[&tool.name]) } else { trf("projectsUpdateVersion", &[&tool.name, &tool.version]) };
      let click = cx.listener(move |this, _: &ClickEvent, window, cx| {
        this.settings.update(cx, |settings, cx| settings.update_tool(&id, true, window, cx));
      });
      rail_badge(SharedString::from(format!("tool-update-{}", tool.id)), glyph, label, updating, palette.rail_hover, cx, click)
    });
    badges.collect()
  }

  /// The title band beside the window buttons: one raised control holding the project selector and, after a divider, the commits
  /// of its repository waiting to be pushed. The profile's mark is at the bottom of the rail.
  pub(super) fn render_project_switcher(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    // Commits waiting to be pushed, told at the right of the project on every page; with none the control ends at the project.
    let unpushed = self.git.as_ref().and_then(|git| git.sync.as_ref()).map(|sync| sync.ahead).filter(|count| *count > 0).map(|count| {
      let tooltip = trn(count, "projectsCommitPush", "projectsCommitsPush");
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
    h_flex().h_full().flex_none().items_center().pr_2().child(
      // The fill belongs to the pair, so that the project and its waiting commits read as one thing while each keeps its own click.
      h_flex()
        .h_7()
        .flex_none()
        .items_center()
        .rounded_md()
        .bg(crate::theme::raised(palette.surface_alt, cx))
        .child(self.render_project_filter(false, cx))
        // The count is a part of its own, with a divider and the same hover fill as the project.
        .children(unpushed.map(|unpushed| h_flex().items_center().child(div().w_px().h_4().flex_none().bg(palette.border)).child(unpushed))),
    )
  }
}
