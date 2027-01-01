//! Work the assistant leaves running beside the conversation: it is shown on the message box until it ends, and the turn the
//! assistant then begins by itself is shown like any other.

use super::{composer::strip_frame, *};
use crate::components::thinking_dots;
use crate::strings::{tr, trf};
use ws_conversation::{set_background, BackgroundTask, Status};

/// How many tasks have a strip of their own; the rest are counted in one line, so that the box is never pushed off the view.
const SHOWN_TASKS: usize = 3;

/// How long a task has been running, such as "45s", "3m 05s" or "1h 02m".
fn running_for(seconds: u64) -> String {
  match seconds {
    0..60 => format!("{seconds}s"),
    60..3600 => format!("{}m {:02}s", seconds / 60, seconds % 60),
    _ => format!("{}h {:02}m", seconds / 3600, seconds % 3600 / 60),
  }
}

// Keeping the list and drawing it.
impl Chat {
  /// What runs in the background now. It ends with the process, however that was ended. Without a process of its own, the
  /// conversation shows what the assistant of another running app reports.
  pub(crate) fn background_tasks(&self) -> &[BackgroundTask] {
    match self.process {
      Some(_) => &self.background,
      None => &self.background_elsewhere,
    }
  }

  /// Takes in what another running app's assistant runs in the background, which is looked at once a second.
  pub(crate) fn set_background_elsewhere(&mut self, tasks: Vec<BackgroundTask>, cx: &mut Context<Self>) {
    // A process of this app, also one still starting, reports for itself.
    let tasks = if self.process.is_some() || self.connecting.is_some() { Vec::new() } else { tasks };
    let changed = self.background_elsewhere != tasks;
    // The running time moves although the list does not, and nothing else redraws this conversation between turns.
    let timed = !tasks.is_empty();
    self.background_elsewhere = tasks;
    if changed {
      cx.emit(ChatEvent::Changed);
    }
    if changed || timed {
      cx.notify();
    }
  }

  /// Where the user is told the conversation stands. Between turns, work left in the background still counts as working: nothing is
  /// to be approved until it ended and the assistant reported on it. A question that waits comes first. What can be done with the
  /// work is decided by [`Conversation::board_status`](ws_conversation::Conversation::board_status), so that a server left running
  /// does not hold back a push or a merge.
  pub(crate) fn shown_status(&self) -> Status {
    if self.conversation.waiting.is_empty() && !self.background_tasks().is_empty() {
      Status::Working
    } else {
      self.conversation.board_status()
    }
  }

  /// Drops what an earlier process reported.
  pub(super) fn forget_background(&mut self) {
    self.background.clear();
    self.had_background = false;
  }

  /// Takes in the list the assistant reports.
  pub(super) fn background_changed(&mut self, tasks: Vec<BackgroundTask>, cx: &mut Context<Self>) {
    let began = self.background.is_empty() && !tasks.is_empty();
    let finished = !self.background.is_empty() && tasks.is_empty();
    self.had_background |= !tasks.is_empty();
    self.background = tasks;
    if let Some(folder) = &self.relay {
      set_background(folder, &self.background);
    }
    // A running turn already redraws every second.
    if !self.conversation.working {
      if began {
        self.tick(cx);
      } else if finished {
        // The time without use counts from the end of the last task.
        self.rest(cx);
      }
    }
    cx.notify();
  }

  /// The assistant began a turn without a message, to report on background work. It counts as a turn like any other: it can be
  /// stopped, a message written meanwhile waits for it, and what it changes is tracked.
  pub(super) fn woke(&mut self, cx: &mut Context<Self>) {
    self._idle = None;
    self.stop = Stop::No;
    // A turn the assistant began by itself takes the work up again.
    self.conversation.held = false;
    self.conversation.working = true;
    self.mark_busy(true);
    cx.emit(ChatEvent::TurnBegan);
    self.tick(cx);
    self.changed(cx);
  }

  /// A strip for each running task, to sit on the top edge of the message box.
  pub(super) fn render_background(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
    let tasks = self.background_tasks();
    let (muted, running) = (cx.theme().muted_foreground, cx.theme().primary);
    let mut strips: Vec<AnyElement> = tasks
      .iter()
      .take(SHOWN_TASKS)
      .enumerate()
      .map(|(at, task)| {
        let description = match task.description.is_empty() {
          true => tr("backgroundUnnamed").to_string(),
          false => task.description.clone(),
        };
        // A start that was not reported leaves the time out.
        let time = (task.started > 0).then(|| running_for(now().saturating_sub(task.started)));
        strip_frame(thinking_dots("chat-background-dots", running), tr("backgroundRunning"), &description, at == 0, cx)
          .id(SharedString::from(format!("chat-background-{}", task.id)))
          .test_support()
          .aria_value(SharedString::from(description.clone()))
          .children(time.map(|time| div().flex_none().text_color(muted).child(time)))
          .into_any_element()
      })
      .collect();
    let more = tasks.len().saturating_sub(SHOWN_TASKS);
    if more > 0 {
      let words = trf("backgroundMore", &[&more]);
      strips.push(strip_frame(thinking_dots("chat-background-dots", running), tr("backgroundRunning"), &words, false, cx).into_any_element());
    }
    strips
  }
}
