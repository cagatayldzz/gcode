//! The pane beside the conversation, and what can be opened in it.

use super::*;

impl Chat {
  /// Opens the terminal under the conversation, as the header's button does.
  pub(crate) fn open_terminal_drawer(&mut self, cx: &mut Context<Self>) {
    if !self.terminal_open {
      self.terminal_open = true;
      cx.emit(ChatEvent::TerminalToggled);
      cx.notify();
    }
  }

  /// The list of what can open in the panel at the right; the window draws the panel around it, with its row of tabs.
  pub(crate) fn render_side(&self, cx: &mut Context<Self>) -> Div {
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
    v_flex().size_full().child(div().flex_1().min_h_0().child(surface_picker(surfaces, cx)))
  }
}
