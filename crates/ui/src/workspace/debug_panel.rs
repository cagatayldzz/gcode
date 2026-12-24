//! The debugger's panel under the editor: its controls, the call stack, the variables and the program's output.

use super::debugging::{Debugging, Status};
use super::*;
use crate::strings::{tr, trf};

/// The most lines of output the panel draws.
const SHOWN_LINES: usize = 200;

/// One row of the variables list: a scope or a variable at its depth.
struct Row {
  key: String,
  depth: usize,
  text: SharedString,
  /// Whether it has contents, and whether they are shown.
  open: Option<bool>,
}

/// The scopes and the open variables as the rows that are drawn.
fn rows(debugging: &Debugging) -> Vec<Row> {
  let mut rows = Vec::new();
  // Read from the end, so the first scope and the first variable are pushed last.
  let mut waiting: Vec<(String, usize, String, i64, bool)> =
    debugging.scopes.iter().rev().map(|scope| (scope.name.clone(), 0, scope.name.clone(), scope.reference, !scope.expensive)).collect();
  while let Some((key, depth, text, reference, open_at_start)) = waiting.pop() {
    let open = (reference != 0).then(|| debugging.is_open(&key, open_at_start));
    if let Some(variables) = debugging.children.get(&reference).filter(|_| open == Some(true)) {
      waiting.extend(variables.iter().rev().map(|variable| {
        let text = format!("{} = {}", variable.name, variable.value);
        (format!("{key}/{}", variable.name), depth + 1, text, variable.reference, false)
      }));
    }
    rows.push(Row { key, depth, text: text.into(), open });
  }
  rows
}

impl Workspace {
  /// A button of the debugger's controls, which runs the command of the menu and the keys.
  fn debug_button(&self, id: &'static str, icon: &'static str, tooltip: &'static str, enabled: bool, action: Box<dyn Action>) -> Button {
    Button::new(id)
      .ghost()
      .xsmall()
      .icon(Icon::empty().path(icon))
      .tooltip(tooltip)
      .disabled(!enabled)
      .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
  }

  /// The panel of the open project's session, while there is one.
  pub(super) fn render_debug_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let debugging = self.debugging.as_ref().filter(|debugging| self.projects.active.as_ref() == Some(&debugging.root))?;
    let palette = colors(cx);
    let paused = matches!(debugging.status, Status::Paused(_));
    let running = debugging.status == Status::Running;
    let status: SharedString = match &debugging.status {
      Status::Preparing => tr("debugPanelBuildingAndStarting").into(),
      Status::Running => tr("commonRunning").into(),
      Status::Paused(reason) => trf("debugPanelPausedReason", &[&reason]).into(),
      Status::Ended(message) => message.clone(),
    };
    let header = h_flex()
      .flex_none()
      .px_3()
      .py_1()
      .gap_1()
      .items_center()
      .child(Label::new(tr("commonDebug")).font_weight(FontWeight::SEMIBOLD))
      .child(Label::new(debugging.title.clone()).text_size(FONT_SIZE_SM))
      .child(Label::new(status).flex_1().min_w_0().text_ellipsis().text_size(FONT_SIZE_SM).text_color(palette.text_secondary))
      .child(if running {
        self.debug_button("debug-pause", "icons/pause.svg", tr("debugPanelPause"), true, Box::new(crate::DebugPause))
      } else {
        self.debug_button("debug-continue", "icons/play.svg", tr("debugPanelContinueF8"), paused, Box::new(crate::DebugContinue))
      })
      .child(self.debug_button("debug-over", "icons/redo-dot.svg", tr("debugPanelStepOverF10"), paused, Box::new(crate::DebugStepOver)))
      .child(self.debug_button("debug-into", "icons/arrow-down-to-dot.svg", tr("debugPanelStepIntoF11"), paused, Box::new(crate::DebugStepInto)))
      .child(self.debug_button("debug-out", "icons/arrow-up-from-dot.svg", tr("debugPanelStepOutShiftF11"), paused, Box::new(crate::DebugStepOut)))
      .child(self.debug_button("debug-stop", "icons/x.svg", tr("debugPanelStopAndCloseShiftF5"), true, Box::new(crate::DebugStop)));
    let mut stack = v_flex().id("debug-stack").size_full().overflow_y_scrollbar();
    for frame in &debugging.frames {
      let id = frame.id;
      let place = frame.path.as_ref().and_then(|path| path.file_name()).map(|name| format!("{}:{}", name.to_string_lossy(), frame.line + 1));
      stack = stack.child(
        h_flex()
          .id(SharedString::from(format!("debug-frame:{id}")))
          .px_3()
          .gap_2()
          .cursor_pointer()
          .hover(|row| row.bg(palette.hover))
          .when(debugging.selected == Some(id), |row| row.bg(palette.hover))
          .child(Label::new(frame.name.clone()).min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis())
          .children(place.map(|place| Label::new(place).flex_none().text_size(FONT_SIZE_SM).text_color(palette.text_secondary)))
          .on_click(cx.listener(move |this, _, window, cx| this.select_debug_frame(id, window, cx))),
      );
    }
    let mut variables = v_flex().id("debug-variables").size_full().overflow_y_scrollbar();
    for row in rows(debugging) {
      let key = row.key.clone();
      let chevron = row.open.map(|open| if open { "icons/chevron-down.svg" } else { "icons/chevron-right.svg" });
      variables = variables.child(
        h_flex()
          .id(SharedString::from(format!("debug-variable:{}", row.key)))
          .pr_3()
          .gap_1()
          .items_center()
          // A step of indentation for each level of nesting.
          .pl(rems(0.75 + row.depth as f32))
          .child(div().size_4().flex_none().children(chevron.map(|path| Icon::empty().path(path).size_4())))
          .child(Label::new(row.text).min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis())
          .when(row.open.is_some(), |element| {
            element
              .cursor_pointer()
              .hover(|row| row.bg(palette.hover))
              .on_click(cx.listener(move |this, _, _, cx| this.toggle_debug_row(key.clone(), cx)))
          }),
      );
    }
    let mut output = v_flex().id("debug-output").size_full().px_3().font_family(cx.theme().mono_font_family.clone()).overflow_y_scrollbar();
    let lines: Vec<&str> = debugging.output.lines().collect();
    for line in &lines[lines.len().saturating_sub(SHOWN_LINES)..] {
      output = output.child(div().text_size(FONT_SIZE_SM).child(SharedString::from(line.to_string())));
    }
    let column = |content: AnyElement| div().flex_1().min_w_0().min_h_0().h_full().child(content);
    Some(
      v_flex()
        .flex_none()
        .h_64()
        .w_full()
        .bg(crate::theme::surface(palette.background, cx))
        .border_t_1()
        .border_color(palette.border)
        .child(header)
        .child(
          h_flex()
            .flex_1()
            .min_h_0()
            .items_stretch()
            .child(column(stack.into_any_element()))
            .child(column(variables.into_any_element()).border_l_1().border_color(palette.border))
            .child(column(output.into_any_element()).border_l_1().border_color(palette.border)),
        )
        .into_any_element(),
    )
  }
}
