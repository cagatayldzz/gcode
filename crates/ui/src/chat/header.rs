//! The band over the conversation: its title, status and the switches of the panels.

use super::{turns::thinking_dots, *};
use crate::components::layout_switch;

impl Chat {
  /// The header: the project and the title as one path, and at the right the verdict, the context figure and, in the drawer, its
  /// buttons.
  pub(super) fn render_header(&self, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let title = if self.conversation.title.is_empty() { "New conversation".to_string() } else { readable_title(&self.conversation.title) };
    // A narrow column wraps the controls to a line of their own, so that neither side is squeezed out.
    h_flex()
      .flex_none()
      .flex_wrap()
      .w_full()
      // As tall as the rows of tabs beside it.
      .min_h_10()
      .px_4()
      .py_1()
      .gap_3()
      .items_center()
      .border_b_1()
      .border_color(palette.border)
      .child(
        h_flex()
          .flex_1()
          .min_w_48()
          .gap_2()
          .items_center()
          .children(self.project.as_ref().map(|project| {
            let look = crate::components::avatar_look(project, false, cx);
            div()
              .size_4()
              .flex()
              .flex_none()
              .items_center()
              .justify_center()
              .rounded_md()
              .text_xs()
              .bg(crate::theme::raised(palette.surface_alt, cx))
              .text_color(look.text)
              .when_some(look.fill, |avatar, fill| avatar.bg(fill))
              .child(look.letter)
          }))
          .children(self.project.as_ref().map(|project| div().flex_none().text_color(muted).child(project.name())))
          .children(self.project.is_some().then(|| div().flex_none().text_color(muted).child("/")))
          .child(div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(title))
          .when(self.conversation.working, |row| row.child(thinking_dots("chat-title-thinking", cx.theme().primary))),
      )
      .child(
        h_flex()
          .flex_none()
          .gap_2()
          .items_center()
          .child(self.render_status(cx))
          .children(self.render_approval(cx))
          // In the drawer the title band's switches are not there, so the details have their own here.
          .children(self.drawer_actions.is_some().then(|| self.details_switch(cx)))
          .children(self.drawer_actions.as_ref().map(|actions| actions())),
      )
  }

  /// The button that approves the changed code or its pull request. It is there only while one of them waits for that, and spins
  /// while the approved step runs, which is all that is said about it.
  pub(super) fn render_approval(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    (self.conversation.approvable() || self.conversation.pushing).then(|| {
      let label = approval_label(&self.conversation);
      Button::new("chat-approve")
        .outline()
        .small()
        .h_7()
        .rounded_md()
        .cursor_pointer()
        .icon(Icon::new(IconName::Check).text_color(cx.theme().success))
        .label(label)
        .loading(self.conversation.pushing)
        .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::Approve)))
        .into_any_element()
    })
  }

  /// The status, as text only: it follows what happens to the conversation, so there is nothing to click.
  pub(super) fn render_status(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let status = self.conversation.board_status();
    let (icon, tint) = status_look(status, cx);
    h_flex()
      .id("chat-status")
      .test_support()
      .h_7()
      .px_2()
      .gap_1p5()
      .items_center()
      .rounded_md()
      .border_1()
      .border_color(colors(cx).border)
      .text_sm()
      .child(Icon::empty().path(icon).size_4().text_color(tint))
      .child(status.title())
  }

  /// Opens and closes the thread details at the right: actions, repository, the session and its context.
  fn details_switch(&self, cx: &mut Context<Self>) -> Button {
    layout_switch("chat-card-button", "icons/layout-list.svg", self.summary_open, "Toggle thread details").on_click(cx.listener(|this, _, _, cx| {
      this.summary_open = !this.summary_open;
      if this.summary_open {
        cx.emit(ChatEvent::DetailsOpened);
      }
      cx.notify();
    }))
  }

  /// The switches of the thread details, the terminal drawer and the panel at the right, which the window shows at the end of its
  /// title band.
  pub(crate) fn layout_buttons(&self, drawer_open: bool, side_open: bool, cx: &mut Context<Self>) -> impl IntoElement {
    h_flex()
      .gap_1()
      .items_center()
      .child(self.details_switch(cx))
      .child(
        layout_switch("chat-terminal-button", "icons/panel-bottom.svg", drawer_open, "Toggle terminal drawer")
          .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::ToggleDrawer))),
      )
      .child(
        layout_switch("chat-side-button", "icons/panel-right.svg", side_open, "Toggle right panel")
          .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::ToggleSide))),
      )
  }
}
