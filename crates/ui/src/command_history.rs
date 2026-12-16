//! The command history of one terminal, from its shell integration: searchable, with each command's exit status and duration.
//! A command can be typed into the shell again (never run for the user), copied, or found in the output.

use crate::{
  components::soft_input,
  terminal::Terminal,
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{InputEvent, InputState},
    label::Label,
    v_flex, ActiveTheme as _, Sizable as _, WindowExt as _,
  },
  prelude::FluentBuilder as _,
  *,
};
use ws_terminal::CommandRecord;

/// The content of the dialog.
pub(crate) struct CommandHistory {
  terminal: WeakEntity<Terminal>,
  /// Newest first, as they were when the dialog opened.
  commands: Vec<CommandRecord>,
  search: Entity<InputState>,
  _search: Subscription,
}

impl CommandHistory {
  /// Read the terminal's commands and focus the search field.
  pub(crate) fn new(terminal: &Entity<Terminal>, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let mut commands = terminal.read(cx).commands();
    commands.reverse();
    let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search commands"));
    let subscription = cx.subscribe_in(&search, window, |_, _, _: &InputEvent, _, cx| cx.notify());
    search.update(cx, |search, cx| search.focus(window, cx));
    Self { terminal: terminal.downgrade(), commands, search, _search: subscription }
  }

  /// One command with its outcome and actions.
  fn row(&self, record: &CommandRecord, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let (outcome, color) = match record.status {
      Some(0) => ("✓".to_owned(), palette.new),
      Some(code) => (format!("✗ {code}"), palette.deleted),
      None => ("running".to_owned(), palette.modified),
    };
    let duration = record.duration.map(|duration| format!("{:.1} s", duration.as_secs_f32()));
    let (insert, copy, find) = (record.command.clone(), record.command.clone(), record.command.clone());
    let number = record.number;
    h_flex()
      .gap_2()
      .py_1()
      .child(div().w_12().flex_none().text_size(FONT_SIZE_SM).text_color(color).child(outcome))
      .child(
        div()
          .flex_1()
          .min_w_0()
          .font_family(cx.theme().mono_font_family.clone())
          .child(Label::new(record.command.clone()).whitespace_nowrap().overflow_hidden().text_ellipsis()),
      )
      .children(duration.map(|text| Label::new(text).text_size(FONT_SIZE_SM).text_color(cx.theme().muted_foreground)))
      .child(Button::new(("insert-command", number)).small().label("Insert").tooltip("Type it at the prompt without running it").on_click(
        cx.listener(move |this, _, window, cx| {
          window.close_dialog(cx);
          let _ = this.terminal.update(cx, |terminal, cx| terminal.insert_command(&insert, window, cx));
        }),
      ))
      .child(
        Button::new(("copy-command", number))
          .ghost()
          .small()
          .label("Copy")
          .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))),
      )
      .child(Button::new(("find-command", number)).ghost().small().label("Find").tooltip("Scroll to it in the output").on_click(cx.listener(
        move |this, _, window, cx| {
          window.close_dialog(cx);
          let _ = this.terminal.update(cx, |terminal, cx| terminal.reveal_text(&find, cx));
        },
      )))
  }
}

impl Render for CommandHistory {
  /// The search field and the matching commands.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let query = self.search.read(cx).value().to_lowercase();
    let found: Vec<CommandRecord> = self.commands.iter().filter(|record| record.command.to_lowercase().contains(&query)).cloned().collect();
    let rows: Vec<_> = found.iter().map(|record| self.row(record, cx).into_any_element()).collect();
    v_flex()
      .gap_2()
      .child(soft_input(&self.search, cx))
      .child(v_flex().id("command-history").h_80().overflow_y_scroll().children(rows))
      .when(self.commands.is_empty(), |view| {
        view.child(Label::new("No commands yet. They are recorded in zsh and bash with shell integration on.").text_color(muted))
      })
  }
}
