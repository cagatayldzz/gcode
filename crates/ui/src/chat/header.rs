//! The band over the conversation: its title, status and the switches of the panels.

use super::*;
use crate::components::{layout_switch, status_about, status_icon, status_mark, terminal_switch};
use crate::menu::MenuButton as _;
use crate::strings::tr;
use gpui_kit::component::{menu::PopupMenuItem, separator::Separator, Side};
use ws_conversation::Status;

impl Chat {
  /// The header: the status, the project and the title as one path.
  pub(super) fn render_header(&self, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let title = if self.conversation.title.is_empty() { tr("headerNewConversation").to_string() } else { readable_title(&self.conversation.title) };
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
          // Where the conversation stands leads the path, as an icon alone.
          .child(self.status_control(cx))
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
          // Named for tests, which check that the conversation was handed its project.
          .children(self.project.as_ref().map(|project| div().id("chat-project").test_support().flex_none().text_color(muted).child(project.name())))
          .children(self.project.is_some().then(|| div().flex_none().text_color(muted).child("/")))
          .child(div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(title)),
      )
      .children(self.header_actions.clone())
  }

  /// The mark of the status. Where the user decides about done or closed, it is a button with a menu of what it can be.
  fn status_control(&self, cx: &mut Context<Self>) -> AnyElement {
    let status = self.shown_status();
    // Only a finished conversation with nothing left to send can be closed, and a closed one can be opened again.
    let closing = status == Status::Closed || (status == Status::Done && self.later.is_empty());
    // Work that runs, waits or was merged says itself where it stands, so there is nothing to choose.
    if status == Status::Working || !(self.conversation.closable() || closing) {
      return status_mark(status, self.conflicted, cx).test_support().into_any_element();
    }
    let chat = cx.entity().downgrade();
    // Without the mark, work that was not merged waits for approval and talk is open.
    let otherwise = if self.conversation.unmerged() { Status::Changed } else { Status::Chat };
    let mut choices = Vec::new();
    // A closed conversation goes back to done first; merged work is done by itself and cannot be opened by hand.
    if status != Status::Closed && self.conversation.closable() {
      choices.push(otherwise);
    }
    choices.push(Status::Done);
    if closing {
      choices.push(Status::Closed);
    }
    Button::new("chat-status")
      .ghost()
      .xsmall()
      .flex_none()
      .cursor_pointer()
      .icon(status_icon(status, false, cx))
      .tooltip(status_about(status))
      .accessibility_label(status.title())
      .native_dropdown_menu_with_anchor(Anchor::TopLeft, move |menu, _, _| {
        // The menu is built when it opens, so its tick is that of the moment.
        choices.iter().copied().fold(menu.check_side(Side::Right), |menu, choice| {
          let chat = chat.clone();
          menu.item(PopupMenuItem::new(choice.title()).checked(choice.shown() == status.shown()).on_click(move |_, window, cx| {
            let _ = chat.update(cx, |chat, cx| chat.choose_status(choice, window, cx));
          }))
        })
      })
      .into_any_element()
  }

  /// The button of the title band that opens the changes, with how many lines the conversation's work added and removed.
  /// It is filled, like the panel switches, while those changes are on screen.
  fn changes_button(&self, open: bool, cx: &mut Context<Self>) -> Button {
    let palette = colors(cx);
    Button::new("chat-changes")
      .ghost()
      .small()
      .flex_none()
      .cursor_pointer()
      // Shaped and sized like the panel switches beside it: an icon alone, in a square while there are no numbers to show.
      .h_7()
      .min_w_7()
      .rounded_md()
      // Muted like the icons of the footer's action buttons, so that the numbers beside it are what stands out.
      .icon(Icon::empty().path("panel/changes.svg").text_color(palette.text_secondary))
      .selected(open)
      .accessibility_label(tr("commonChanges"))
      .tooltip(tr("commonChanges"))
      // The numbers are in the colors of the diff the button opens; with nothing changed the button stands alone.
      .children(self.changed_lines.map(|(added, removed)| {
        h_flex()
          .id("chat-changed-lines")
          .test_support()
          .gap_1()
          .text_size(FONT_SIZE_SM)
          .child(div().text_color(palette.new).child(format!("+{added}")))
          .child(div().text_color(palette.deleted).child(format!("-{removed}")))
      }))
      .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::Review)))
  }

  /// The button of the changes and the switches of the terminal drawer and the panel at the right, which the window shows at the
  /// end of its title band.
  pub(crate) fn layout_buttons(
    &self,
    drawer_open: bool,
    has_shell: bool,
    side_open: bool,
    changes_open: bool,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    h_flex()
      .gap_1()
      .items_center()
      // Outside a repository there is nothing to compare, so there is nothing to open.
      .children(self.checked_out.is_some().then(|| self.changes_button(changes_open, cx)))
      // A line parts the changes from the switches of the panels, which are about the window rather than the work.
      .children(self.checked_out.is_some().then(|| Separator::vertical().h_4().mx_1().color(colors(cx).border)))
      .child(terminal_switch(
        layout_switch("chat-terminal-button", "icons/panel-bottom.svg", drawer_open, tr("commonToggleTerminal"))
          .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::ToggleDrawer))),
        has_shell,
        cx,
      ))
      .child(
        layout_switch("chat-side-button", "icons/panel-right.svg", side_open, tr("commonToggleRightPanel"))
          .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::ToggleSide))),
      )
  }
}
