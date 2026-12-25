//! What the footer lists about delegated tasks: handing one out, how each stands and stopping them.

use super::*;
use crate::components::status_mark;
use crate::strings::tr;

/// One related conversation as the list shows it.
#[derive(Clone, PartialEq)]
pub(crate) struct TaskRow {
  pub id: String,
  pub title: SharedString,
  pub status: ws_conversation::Status,
  /// The logo of its assistant, shown when it was only talk.
  pub logo: Option<String>,
  /// It is at work or waits for its turn.
  pub unfinished: bool,
}

impl Chat {
  /// Takes in the tasks of this conversation and, for a task, the conversation that handed it out.
  pub(crate) fn set_tasks(&mut self, tasks: Vec<TaskRow>, parent: Option<TaskRow>, cx: &mut Context<Self>) {
    if self.tasks != tasks || self.task_parent != parent {
      (self.tasks, self.task_parent) = (tasks, parent);
      cx.notify();
    }
  }

  /// How many tasks were handed out from here, for the button that lists them.
  pub(crate) fn task_count(&self) -> usize {
    self.tasks.len()
  }

  /// One row that opens a related conversation.
  fn task_row(prefix: &str, row: &TaskRow, cx: &mut Context<Self>) -> AnyElement {
    let id = row.id.clone();
    h_flex()
      .id(SharedString::from(format!("{prefix}-{}", row.id)))
      .test_support()
      .gap_2()
      .px_2()
      .py_0p5()
      .items_center()
      .rounded_md()
      .cursor_pointer()
      .hover(|line| line.bg(colors(cx).hover))
      .child(status_mark(row.status, false, row.logo.as_deref(), cx))
      .child(div().min_w_0().truncate().child(row.title.clone()))
      .on_click(cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::OpenTask(id.clone()))))
      .into_any_element()
  }

  /// The tasks handed out from here with what can be done about them, or where this task came from.
  pub(crate) fn render_tasks(&self, cx: &mut Context<Self>) -> Div {
    let muted = cx.theme().muted_foreground;
    let heading = |title: &'static str| h_flex().px_2().h_8().items_center().child(Label::new(title).flex_1().text_color(muted));
    let section = v_flex().w(rems(17.)).p_1p5();
    // A task hands out none of its own, which keeps the number of assistants at work bounded.
    if let Some(parent) = &self.task_parent {
      return section.child(heading(tr("tasksDelegatedFrom"))).child(Self::task_row("task-parent", parent, cx));
    }
    let add = Button::new("task-delegate")
      .ghost()
      .small()
      .icon(IconName::Plus)
      .tooltip(tr("tasksDelegateATask"))
      .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::Delegate)));
    let stop = self.tasks.iter().any(|task| task.unfinished).then(|| {
      Button::new("task-stop-all").ghost().small().label(tr("tasksStopAll")).on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::StopTasks)))
    });
    let rows: Vec<AnyElement> = self.tasks.iter().map(|task| Self::task_row("task", task, cx)).collect();
    section.child(heading(tr("tasksTasks")).children(stop).child(add)).children(rows)
  }
}
