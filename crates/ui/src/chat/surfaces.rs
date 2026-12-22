//! The pane beside the conversation, and what can be opened in it.

use super::*;

impl Chat {
  /// Opens the terminal under the conversation, as the header's button does.
  pub(super) fn open_terminal_drawer(&mut self, cx: &mut Context<Self>) {
    if !self.terminal_open {
      self.terminal_open = true;
      cx.emit(ChatEvent::TerminalToggled);
      cx.notify();
    }
  }

  /// What fills the panel at the right while nothing is open in it, built like the second editor group: a strip with the plus button
  /// that opens a surface, and under it the list of what can open. The window draws the panel around it and its maximize button.
  pub(crate) fn render_side(&self, cx: &mut Context<Self>) -> Div {
    let chat = cx.entity();
    let add = Button::new("chat-side-add")
      .ghost()
      .small()
      .size_7()
      .rounded_md()
      .icon(IconName::Plus)
      .tooltip("Open in this pane")
      .accessibility_label("Open in this pane")
      .dropdown_menu(move |menu, _, _| {
        let terminal = chat.clone();
        menu
          .item(
            PopupMenuItem::new("Terminal")
              .icon(Icon::empty().path("icons/terminal.svg"))
              .on_click(move |_, _, cx| terminal.update(cx, |this, cx| this.open_terminal_drawer(cx))),
          )
          .item(PopupMenuItem::new("Browser").icon(Icon::empty().path("icons/globe.svg")).on_click({
            let chat = chat.clone();
            move |_, _, cx| chat.update(cx, |_, cx| cx.emit(ChatEvent::Browse))
          }))
          .item(PopupMenuItem::new("Device").icon(Icon::empty().path("icons/smartphone.svg")).action(Box::new(crate::ShowSimulatorPane)))
      });
    let chat = cx.entity();
    let browse = cx.entity();
    let surfaces = vec![
      Surface {
        id: "chat-surface-terminal",
        title: "Terminal",
        about: "A shell beside the conversation",
        icon: "icons/terminal.svg",
        open: Box::new(move |_, cx| chat.update(cx, |this, cx| this.open_terminal_drawer(cx))),
      },
      Surface {
        id: "chat-surface-browser",
        title: "Browser",
        about: "A page, such as your local server",
        icon: "icons/globe.svg",
        open: Box::new(move |_, cx| browse.update(cx, |_, cx| cx.emit(ChatEvent::Browse))),
      },
      Surface {
        id: "chat-surface-device",
        title: "Device",
        about: "A simulator or an emulator",
        icon: "icons/smartphone.svg",
        open: Box::new(|window, cx| window.dispatch_action(Box::new(crate::ShowSimulatorPane), cx)),
      },
    ];
    v_flex()
      .size_full()
      .child(h_flex().flex_none().h_10().px_2().items_center().child(add))
      .child(div().flex_1().min_h_0().child(surface_picker(surfaces, cx)))
  }
}
