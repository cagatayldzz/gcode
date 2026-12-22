//! The band over the conversation: its title, status and the switches of the panels.

use super::{turns::thinking_dots, *};

/// What a status means, under its name in the status list.
pub(super) fn status_meaning(status: Status) -> &'static str {
  match status {
    Status::Draft => "Nothing sent yet",
    Status::Working => "The assistant is at work",
    Status::Changed => "Code was changed, to be reviewed",
    Status::Approval => "Waiting for your answer",
    Status::Done => "Approved and finished",
  }
}

impl Chat {
  /// The header: the title with where it works under it, and at the right the verdict, the context figure and, in the drawer, its
  /// buttons.
  pub(super) fn render_header(&self, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let project = self.conversation.project.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let title = if self.conversation.title.is_empty() { "New conversation".to_string() } else { readable_title(&self.conversation.title) };
    let mut assistant = self.assistant(cx).map_or_else(|| self.conversation.assistant.clone(), |assistant| assistant.name);
    // A conversation on an added account says which one.
    if let Some(account) = self.conversation.account.as_deref().and_then(|id| self.account_name(id, cx)) {
      assistant = format!("{assistant} · {account}");
    }
    let fact = |icon: &'static str, text: SharedString| {
      h_flex().min_w_0().gap_1().items_center().child(Icon::empty().path(icon).size_3().flex_none()).child(div().min_w_0().truncate().child(text))
    };
    // A narrow column wraps the controls to a line of their own, so that neither side is squeezed out.
    h_flex()
      .flex_none()
      .flex_wrap()
      .w_full()
      .min_h(rems(3.5))
      .px_4()
      .py_2()
      .gap_3()
      .items_center()
      .border_b_1()
      .border_color(palette.border)
      .child(
        v_flex()
          .flex_1()
          .min_w_48()
          .gap_0p5()
          .child(
            h_flex()
              .gap_2()
              .items_center()
              .child(div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(title))
              .when(self.conversation.working, |row| row.child(thinking_dots("chat-title-thinking", cx.theme().primary))),
          )
          .child(
            h_flex()
              .min_w_0()
              .gap_3()
              .items_center()
              .text_xs()
              .text_color(muted)
              .child(fact("icons/folder.svg", project.into()))
              .children(Self::branch(&self.conversation.folder).map(|branch| fact("icons/git-branch.svg", branch)))
              .child(fact("icons/bot.svg", assistant.into())),
          ),
      )
      .child(
        h_flex()
          .flex_none()
          .gap_2()
          .items_center()
          // The status and the context share one frame, like the project and branch of the title band.
          .child(
            h_flex()
              .h_8()
              .px_0p5()
              .items_center()
              .rounded_lg()
              .border_1()
              .border_color(palette.border)
              .bg(crate::theme::raised(palette.surface_alt, cx))
              .child(self.status_button(cx))
              // The verdict on the work is given beside the status it changes.
              .children(self.render_approval(cx))
              .children(
                self.render_session(cx).map(|context| h_flex().items_center().child(div().mx_0p5().w_px().h_4().bg(palette.border)).child(context)),
              ),
          )
          .children(self.drawer_actions.as_ref().map(|actions| actions())),
      )
  }

  /// The check beside the status that approves an answered conversation.
  pub(super) fn render_approval(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let approvable = self.conversation.board_status().awaits_user() && self.conversation.waiting.is_empty();
    approvable.then(|| {
      Button::new("chat-approve")
        .ghost()
        .small()
        .h_6()
        .rounded_md()
        .cursor_pointer()
        .icon(Icon::empty().path("icons/check.svg").text_color(cx.theme().success))
        .tooltip("Approve")
        .accessibility_label("Approve")
        .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::Status(Status::Done))))
        .into_any_element()
    })
  }

  /// The status, as a button with the list that changes it.
  pub(super) fn status_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let status = self.conversation.board_status();
    let (icon, tint) = status_look(status, cx);
    let chat = cx.entity();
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
      .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
        menu = menu.label("Set status");
        // Working is what the assistant does, not something to pick.
        for (choice, (icon, tint)) in looks.into_iter().filter(|(choice, _)| *choice != Status::Working) {
          let chat = chat.clone();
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
            .on_click(move |_, _, cx| chat.update(cx, |_, cx| cx.emit(ChatEvent::Status(choice)))),
          );
        }
        menu
      })
  }

  /// The two switches of the terminal drawer and of the panel at the right, which the window shows at the end of its title band.
  pub(crate) fn layout_buttons(&self, cx: &mut Context<Self>) -> impl IntoElement {
    h_flex()
      .gap_1()
      .items_center()
      .child(
        Button::new("chat-terminal-button")
          .cursor_pointer()
          .ghost()
          .small()
          .size_7()
          .rounded_md()
          .icon(Icon::empty().path("icons/panel-bottom.svg"))
          .selected(self.terminal_open)
          .tooltip("Toggle terminal drawer")
          .on_click(cx.listener(|this, _, _, cx| {
            this.terminal_open = !this.terminal_open;
            cx.emit(ChatEvent::TerminalToggled);
            cx.notify();
          })),
      )
      .child(
        Button::new("chat-side-button")
          .cursor_pointer()
          .ghost()
          .small()
          .size_7()
          .rounded_md()
          .icon(Icon::empty().path("icons/panel-right.svg"))
          .selected(self.side_open)
          .tooltip("Toggle right panel")
          .on_click(cx.listener(|this, _, _, cx| {
            this.side_open = !this.side_open;
            cx.notify();
          })),
      )
  }
}
