//! The terminals that are running something, in every project: what runs, for how long, and the last line it printed. The list
//! follows the terminals while it is open, and each command can be stopped here.

use crate::strings::{tr, trf};
use crate::{
  terminal::Terminal,
  theme::{FONT_SIZE, FONT_SIZE_SM},
};
use gpui_kit::{
  component::{button::Button, h_flex, label::Label, scroll::ScrollableElement as _, v_flex, ActiveTheme as _, Sizable as _, WindowExt as _},
  prelude::FluentBuilder as _,
  *,
};
use std::{path::PathBuf, time::Duration};

/// How often elapsed times and last lines are read again.
const REFRESH: Duration = Duration::from_secs(1);

/// The content of the dialog.
pub(crate) struct RunningCommands {
  terminals: Vec<(PathBuf, Entity<Terminal>)>,
  _refresh: Task<()>,
}

impl RunningCommands {
  /// Watch the terminals that had a command running when the dialog opened.
  pub(crate) fn new(terminals: Vec<(PathBuf, Entity<Terminal>)>, cx: &mut Context<Self>) -> Self {
    let executor = cx.background_executor().clone();
    let refresh = cx.spawn(async move |this, cx| loop {
      executor.timer(REFRESH).await;
      if this.update(cx, |_, cx| cx.notify()).is_err() {
        break;
      }
    });
    Self { terminals, _refresh: refresh }
  }

  /// One terminal: the command, its project, how long it has run and its last line.
  fn row(&self, root: &std::path::Path, terminal: &Entity<Terminal>, cx: &App) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let mono = cx.theme().mono_font_family.clone();
    let shell = terminal.read(cx);
    // The shell integration knows the command line; without it the program's name is the best there is.
    let command = shell.commands().last().filter(|record| record.status.is_none()).map(|record| record.command.clone());
    let command: SharedString = command.map(SharedString::from).or_else(|| shell.program()).unwrap_or_else(|| shell.title());
    let project = root.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let about = format!("{project} · {}", elapsed(shell.idle_for()));
    let last = shell.last_line();
    let (stop, quit) = (terminal.clone(), terminal.clone());
    let id = terminal.entity_id().as_u64() as usize;
    h_flex()
      .gap_3()
      .py_1()
      .child(
        v_flex()
          .flex_1()
          .min_w_0()
          .child(Label::new(command).text_size(FONT_SIZE).whitespace_nowrap().overflow_hidden().text_ellipsis())
          .child(Label::new(about).text_size(FONT_SIZE_SM).text_color(muted))
          .when_some(last, |this, line| {
            this.child(div().font_family(mono).text_size(FONT_SIZE_SM).text_color(muted).whitespace_nowrap().overflow_hidden().child(line))
          }),
      )
      .child(Button::new(("stop-command", id)).small().label(tr("commonStop")).on_click(move |_, _, cx| stop.read(cx).interrupt()))
      .child(Button::new(("force-quit-command", id)).small().label(tr("runningCommandsForceQuit")).on_click(move |_, window, cx| {
        if let Err(error) = quit.read(cx).terminate() {
          window.push_notification(crate::failure(trf("runningCommandsCouldNotEndTheTerminalError", &[&error])), cx);
        }
      }))
  }
}

/// A duration as `1:05` or `2:03:04`.
fn elapsed(duration: Duration) -> String {
  let seconds = duration.as_secs();
  let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
  match hours {
    0 => format!("{minutes}:{seconds:02}"),
    _ => format!("{hours}:{minutes:02}:{seconds:02}"),
  }
}

impl Render for RunningCommands {
  /// Draw the terminals that are still busy; finished commands leave the list.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let rows: Vec<_> = self
      .terminals
      .iter()
      .filter(|(_, terminal)| terminal.read(cx).has_foreground_job())
      .map(|(root, terminal)| self.row(root, terminal, cx).into_any_element())
      .collect();
    v_flex()
      .max_h_96()
      .overflow_y_scrollbar()
      .when(rows.is_empty(), |this| this.child(Label::new(tr("runningCommandsEveryCommandHasEnded")).text_color(cx.theme().muted_foreground)))
      .children(rows)
  }
}
