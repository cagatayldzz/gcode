//! The band over the conversation: its title, status and the switches of the panels.

use super::{turns::thinking_dots, *};
use crate::components::layout_switch;
use crate::menu::MenuButton as _;

/// What a status means, under its name in the status list.
pub(super) fn status_meaning(status: Status) -> &'static str {
  match status {
    Status::Draft => "No code was changed yet",
    Status::Working => "The assistant is at work",
    Status::Changed => "You approved the code, and work goes on",
    Status::Approval => "New code or a question waits for you",
    Status::Branched => "Committed to a branch, not finished yet",
    Status::Done => "Finished, and ready to merge",
    Status::Merged => "Its work was merged",
  }
}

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
          // The status stands in a frame, like the project and branch of the title band.
          .child(
            h_flex()
              .h_7()
              .px_0p5()
              .items_center()
              .rounded_md()
              .border_1()
              .border_color(palette.border)
              .bg(crate::theme::raised(palette.surface_alt, cx))
              .child(self.status_button(cx))
              // The verdict on the work is given beside the status it changes.
              .children(self.render_approval(cx)),
          )
          // In the drawer the title band's switches are not there, so the details have their own here.
          .children(self.drawer_actions.is_some().then(|| self.details_switch(cx)))
          .children(self.drawer_actions.as_ref().map(|actions| actions())),
      )
  }

  /// The button beside the status that takes the conversation one step further: it approves new code, calls approved work done and
  /// merges what is done.
  pub(super) fn render_approval(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let status = self.conversation.board_status();
    let (next, label, icon) = match status {
      // A question for permission is answered in its card: approving the conversation would not answer it.
      Status::Approval if self.conversation.waiting.is_empty() => (self.conversation.approved(), "Approve", "icons/check.svg"),
      Status::Changed | Status::Branched => (Status::Done, "Mark as done", "icons/circle-check.svg"),
      // Merging asks in a dialog first.
      Status::Done if self.conversation.mergeable() => (Status::Merged, "Merge", "icons/git-merge.svg"),
      _ => return None,
    };
    Some(
      Button::new("chat-approve")
        .ghost()
        .small()
        .h_6()
        .rounded_md()
        .cursor_pointer()
        .icon(Icon::empty().path(icon).text_color(cx.theme().success))
        .tooltip(label)
        .accessibility_label(label)
        .on_click(cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::Status(next))))
        .into_any_element(),
    )
  }

  /// The status, as a button with the list that changes it.
  pub(super) fn status_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let status = self.conversation.board_status();
    let (icon, tint) = status_look(status, cx);
    let chat = cx.entity();
    let mergeable = self.conversation.mergeable();
    let looks = Status::ALL.map(|status| (status, status_look(status, cx)));
    Button::new("chat-status")
      .ghost()
      .small()
      .h_6()
      .rounded_md()
      .cursor_pointer()
      .icon(Icon::empty().path(icon).text_color(tint))
      .label(status.title())
      .dropdown_caret(true)
      .native_dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, cx| {
        menu = menu.label("Set status");
        // Working is what the assistant does, not something to pick.
        for (choice, (icon, tint)) in looks.into_iter().filter(|(choice, _)| *choice != Status::Working) {
          let chat = chat.clone();
          let native = crate::menu::are_system_menus(cx);
          menu = menu.item(
            // Each choice says what it means; the current one is ticked at the right, so that the rows stay aligned.
            PopupMenuItem::element(move |_, cx| {
              h_flex()
                .w(rems(15.))
                .py_1()
                .gap_2p5()
                .items_center()
                .child(
                  div()
                    .size_7()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_md()
                    .bg(tint.opacity(0.14))
                    .child(Icon::empty().path(icon).size_4().text_color(tint)),
                )
                .child(
                  v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_weight(FontWeight::MEDIUM).child(choice.title()))
                    .child(div().text_xs().text_color(cx.theme().muted_foreground).child(status_meaning(choice))),
                )
                .when(choice == status, |row| row.child(Icon::new(IconName::Check).size_4().flex_none().text_color(cx.theme().primary)))
            })
            .on_click(move |_, _, cx| chat.update(cx, |_, cx| cx.emit(ChatEvent::Status(choice))))
            // A system menu shows the name and ticks the current one itself; the drawn row has its own tick.
            .accessibility_label(choice.title())
            // Only work that is done can be merged.
            .disabled(choice == Status::Merged && !mergeable)
            .checked(native && choice == status),
          );
        }
        menu
      })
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
  pub(crate) fn layout_buttons(&self, cx: &mut Context<Self>) -> impl IntoElement {
    h_flex()
      .gap_1()
      .items_center()
      .child(self.details_switch(cx))
      .child(layout_switch("chat-terminal-button", "icons/panel-bottom.svg", self.terminal_open, "Toggle terminal drawer").on_click(cx.listener(
        |this, _, _, cx| {
          this.terminal_open = !this.terminal_open;
          cx.emit(ChatEvent::TerminalToggled);
          cx.notify();
        },
      )))
      .child(layout_switch("chat-side-button", "icons/panel-right.svg", self.side_open, "Toggle right panel").on_click(cx.listener(
        |this, _, _, cx| {
          this.side_open = !this.side_open;
          cx.notify();
        },
      )))
  }
}
