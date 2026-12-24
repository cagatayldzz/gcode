//! The card under the list of sessions that says newer assistant programs are out, and the list of them that opens over it.

use super::*;
use crate::model_card::agent_icon;
use crate::strings::{tr, trf};
use crate::tool_updates::{update_summary, ToolUpdate, UpdateProgress};
use gpui_kit::component::popover::Popover;

/// What one row of the list shows, copied out of the settings so the elements can be built while the workspace is borrowed.
struct Offer {
  id: String,
  name: SharedString,
  icon: Option<String>,
  versions: SharedString,
  command: SharedString,
  state: UpdateProgress,
}

impl Offer {
  /// Copies the parts of an offer that are drawn.
  fn new(tool: &ToolUpdate) -> Self {
    Self {
      id: tool.id.clone(),
      name: tool.name.clone().into(),
      icon: tool.icon.clone(),
      versions: format!("{} → {}", tool.installed, tool.version).into(),
      command: trf("toolUpdateCardVia", &[&tool.command]).into(),
      state: tool.state,
    }
  }
}

impl Workspace {
  /// The offers on the card.
  fn tool_offers(&self, cx: &App) -> Vec<Offer> {
    let model = self.settings.read(cx);
    model.tools.shown(&model.preferences).map(Offer::new).collect()
  }

  /// The card, or nothing while no program has an offer.
  pub(super) fn render_tool_update_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let offers = self.tool_offers(cx);
    let first = offers.first()?;
    let palette = colors(cx);
    let count = |state| offers.iter().filter(|offer| offer.state == state).count();
    let summary = update_summary(count(UpdateProgress::Updating), count(UpdateProgress::Updated), offers.len());
    // The room at the right is for the close button, which lies over the card.
    let face = h_flex()
      .w_full()
      .min_w_0()
      .gap_2p5()
      .pr_7()
      .items_center()
      .child(
        div()
          .size_7()
          .flex()
          .flex_none()
          .items_center()
          .justify_center()
          .rounded_md()
          .bg(palette.hover)
          .child(agent_icon(first.icon.as_deref(), cx).size_4()),
      )
      .child(
        v_flex()
          .min_w_0()
          .items_start()
          .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(tr("toolUpdateCardAgentUpdates")))
          .child(div().text_xs().text_color(cx.theme().muted_foreground).child(summary.clone())),
      );
    let trigger = Button::new("tool-updates-card")
      .ghost()
      .w_full()
      .h_auto()
      .justify_start()
      .p_2()
      .rounded_lg()
      .bg(palette.surface_alt)
      .accessibility_label(SharedString::from(trf("toolUpdateCardAgentUpdatesSummary", &[&summary])))
      .child(face);
    let workspace = cx.entity();
    let popover = Popover::new("tool-updates-popover")
      // Opens upward: the card is at the bottom of the window.
      .anchor(Anchor::BottomLeft)
      .p_0()
      .rounded_lg()
      .trigger(trigger)
      .content(move |_, _, cx| {
        let entity = workspace.clone();
        workspace.update(cx, |this, cx| this.render_tool_update_list(entity, cx))
      });
    // Beside the popover's trigger, not inside it, so that closing the card does not also open the list.
    let close = Button::new("tool-updates-dismiss")
      .ghost()
      .xsmall()
      .icon(IconName::Close)
      .accessibility_label(tr("toolUpdateCardHideTheAgentUpdates"))
      .on_click(cx.listener(|this, _, _, cx| {
        this.settings.update(cx, |settings, cx| settings.dismiss_tool_updates(cx));
      }));
    Some(
      div()
        .flex_none()
        .px_2()
        .pb_2()
        .child(div().relative().child(popover).child(div().absolute().top_0().bottom_0().right_2().flex().items_center().child(close)))
        .into_any_element(),
    )
  }

  /// The list over the card: every offer with its command, and what can be done with all of them.
  fn render_tool_update_list(&self, workspace: Entity<Self>, cx: &App) -> AnyElement {
    let offers = self.tool_offers(cx);
    let muted = cx.theme().muted_foreground;
    let palette = colors(cx);
    // While something installs, the actions for all offers are put away.
    let idle = !offers.iter().any(|offer| offer.state == UpdateProgress::Updating);
    let waiting = offers.iter().any(|offer| offer.state == UpdateProgress::Pending);
    let update_all = (idle && waiting).then(|| {
      let workspace = workspace.clone();
      Button::new("tool-updates-all").primary().small().label(tr("toolUpdateCardUpdateAll")).on_click(move |_, window, cx| {
        workspace.update(cx, |this, cx| this.settings.update(cx, |settings, cx| settings.update_all_tools(window, cx)));
      })
    });
    let skip = (idle && waiting).then(|| {
      let workspace = workspace.clone();
      Button::new("tool-updates-skip").ghost().xsmall().label(tr("toolUpdateCardSkipTheseVersions")).on_click(move |_, _, cx| {
        workspace.update(cx, |this, cx| this.settings.update(cx, |settings, cx| settings.skip_tool_versions(cx)));
      })
    });
    let rows = offers.into_iter().map(|offer| {
      let end = match offer.state {
        UpdateProgress::Pending => {
          let (workspace, id) = (workspace.clone(), offer.id.clone());
          Button::new(SharedString::from(format!("tool-updates-one-{}", offer.id)))
            .small()
            .label(tr("commonUpdate"))
            .on_click(move |_, window, cx| {
              workspace.update(cx, |this, cx| this.settings.update(cx, |settings, cx| settings.update_tool(&id, false, window, cx)));
            })
            .into_any_element()
        }
        UpdateProgress::Updating => Spinner::new().small().into_any_element(),
        UpdateProgress::Updated => h_flex()
          .gap_1p5()
          .items_center()
          .text_sm()
          .child(tr("toolUpdateCardUpdated"))
          .child(Icon::new(IconName::CircleCheck).size_4().text_color(cx.theme().success))
          .into_any_element(),
      };
      h_flex()
        .gap_2p5()
        .items_center()
        .child(agent_icon(offer.icon.as_deref(), cx).size_4().flex_none())
        .child(
          v_flex()
            .flex_1()
            .min_w_0()
            .child(
              h_flex()
                .gap_2()
                .items_center()
                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(offer.name))
                .child(div().text_xs().text_color(muted).child(offer.versions)),
            )
            .child(div().truncate().text_xs().font_family(cx.theme().mono_font_family.clone()).text_color(muted).child(offer.command)),
        )
        .child(div().flex_none().child(end))
    });
    v_flex()
      .w_96()
      .p_3()
      .gap_3()
      .child(
        h_flex()
          .h_7()
          .items_center()
          .justify_between()
          .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(tr("toolUpdateCardAgentUpdates")))
          .children(update_all),
      )
      .children(rows)
      .child(
        h_flex()
          .pt_2()
          .gap_2()
          .items_center()
          .justify_between()
          .border_t_1()
          .border_color(palette.border)
          .child(div().flex_1().text_xs().text_color(muted).child(tr("toolUpdateCardEachRunsOnThisComputerWith")))
          .children(skip),
      )
      .into_any_element()
  }
}
