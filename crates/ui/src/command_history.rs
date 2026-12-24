//! The command history of one terminal, from its shell integration: searchable, with each command's exit status and duration.
//! A command can be typed into the shell again (never run for the user), copied, or found in the output.

use crate::strings::{tr, trf};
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

/// The most lines of output drawn in the list; copying takes all of them.
const SHOWN_LINES: usize = 500;

/// The content of the dialog.
pub(crate) struct CommandHistory {
  terminal: WeakEntity<Terminal>,
  /// Newest first, as they were when the dialog opened.
  commands: Vec<CommandRecord>,
  search: Entity<InputState>,
  /// The command whose output is open, with what it printed.
  opened: Option<(u64, SharedString)>,
  _search: Subscription,
}

impl CommandHistory {
  /// Read the terminal's commands and focus the search field.
  pub(crate) fn new(terminal: &Entity<Terminal>, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let mut commands = terminal.read(cx).commands();
    commands.reverse();
    let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr("commonSearchCommands")));
    let subscription = cx.subscribe_in(&search, window, |_, _, _: &InputEvent, _, cx| cx.notify());
    search.update(cx, |search, cx| search.focus(window, cx));
    Self { terminal: terminal.downgrade(), commands, search, opened: None, _search: subscription }
  }

  /// Show or hide what command `number` printed. Output that has left the history is said to be gone.
  fn toggle_output(&mut self, number: u64, cx: &mut Context<Self>) {
    if self.opened.as_ref().is_some_and(|(opened, _)| *opened == number) {
      self.opened = None;
    } else {
      let output = self.terminal.read_with(cx, |terminal, _| terminal.block_output(number)).ok().flatten();
      let text = match output {
        Some(text) if text.is_empty() => tr("commandHistoryItPrintedNothing").to_owned(),
        Some(text) => text,
        None => tr("commandHistoryItsOutputIsNoLongerIn").to_owned(),
      };
      self.opened = Some((number, text.into()));
    }
    cx.notify();
  }

  /// The output of the open command, under its row.
  fn output(&self, number: u64, cx: &mut Context<Self>) -> Option<impl IntoElement> {
    let (_, text) = self.opened.as_ref().filter(|(opened, _)| *opened == number)?;
    let copy = text.clone();
    Some(
      v_flex()
        .gap_1()
        .pl_12()
        .pb_2()
        .child(
          div()
            .id(("command-output", number))
            .max_h_48()
            .overflow_scroll()
            .font_family(cx.theme().mono_font_family.clone())
            .text_size(FONT_SIZE_SM)
            .children(
              text.lines().take(SHOWN_LINES).map(|line| div().whitespace_nowrap().child(SharedString::from(line.to_owned()))).collect::<Vec<_>>(),
            ),
        )
        .child(
          h_flex().child(
            Button::new(("copy-output", number))
              .ghost()
              .small()
              .label(tr("commandHistoryCopyOutput"))
              .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copy.to_string()))),
          ),
        ),
    )
  }

  /// One command with its outcome and actions.
  fn row(&self, record: &CommandRecord, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let (outcome, color) = match record.status {
      Some(0) => ("✓".to_owned(), palette.new),
      Some(code) => (trf("commandHistoryCode", &[&code]), palette.deleted),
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
      .child(
        Button::new(("show-output", number))
          .ghost()
          .small()
          .label(tr("commonOutput"))
          .on_click(cx.listener(move |this, _, _, cx| this.toggle_output(number, cx))),
      )
      .child(
        Button::new(("insert-command", number)).small().label(tr("commonInsert")).tooltip(tr("commandHistoryTypeItAtThePromptWithout")).on_click(
          cx.listener(move |this, _, window, cx| {
            window.close_dialog(cx);
            let _ = this.terminal.update(cx, |terminal, cx| terminal.insert_command(&insert, window, cx));
          }),
        ),
      )
      .child(
        Button::new(("copy-command", number))
          .ghost()
          .small()
          .label(tr("commonCopy"))
          .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))),
      )
      .child(
        Button::new(("find-command", number)).ghost().small().label(tr("commonFind")).tooltip(tr("commandHistoryScrollToItInTheOutput")).on_click(
          cx.listener(move |this, _, window, cx| {
            window.close_dialog(cx);
            let _ = this.terminal.update(cx, |terminal, cx| {
              // The block mark is exact; a search of the text is the fallback for a command without one.
              if !terminal.reveal_command(number, cx) {
                terminal.reveal_text(&find, cx);
              }
            });
          }),
        ),
      )
  }
}

impl Render for CommandHistory {
  /// The search field and the matching commands.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let query = self.search.read(cx).value().to_lowercase();
    let found: Vec<CommandRecord> = self.commands.iter().filter(|record| record.command.to_lowercase().contains(&query)).cloned().collect();
    let rows: Vec<_> =
      found.iter().map(|record| v_flex().child(self.row(record, cx)).children(self.output(record.number, cx)).into_any_element()).collect();
    v_flex()
      .gap_2()
      .child(soft_input(&self.search, cx))
      .child(v_flex().id("command-history").h_80().overflow_y_scroll().children(rows))
      .when(self.commands.is_empty(), |view| view.child(Label::new(tr("commandHistoryNoCommandsYetTheyAreRecorded")).text_color(muted)))
  }
}
