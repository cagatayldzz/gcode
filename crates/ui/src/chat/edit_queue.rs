//! Taking turns on files: a tool that wants to change a file another conversation is changing waits here until that turn has ended,
//! then has its assistant read the file again, so that it builds on the other's work and does not write over it.

use super::*;
use crate::strings::{tr, trf};
use ws_conversation::Turn;

/// A tool that waits for its file.
pub(super) struct Blocked {
  /// The request of the assistant that is answered once it is this conversation's turn.
  id: String,
  file: PathBuf,
  /// The title of the conversation it waits for.
  holder: String,
}

// Letting tools through in turn and showing the wait.
impl Chat {
  /// A tool is about to change `file`: it goes on at once when the file is free, else it joins the line.
  pub(super) fn edit_requested(&mut self, id: String, file: PathBuf, cx: &mut Context<Self>) {
    match self.claim_file(&file) {
      Turn::Waiting(holder) => {
        ws_activity::record("chat", || "a change waits for another conversation".to_string());
        self.blocked.push(Blocked { id, file, holder });
        cx.notify();
      }
      // Nothing was waited for, so what the assistant read is still right.
      Turn::Granted | Turn::Circle => self.write(&self.protocol().proceed_line(&id), cx),
    }
  }

  /// Asks for the file of every waiting tool again, and lets through those whose turn has come.
  pub(super) fn retry_edits(&mut self, cx: &mut Context<Self>) {
    for mut waiting in std::mem::take(&mut self.blocked) {
      match self.claim_file(&waiting.file) {
        Turn::Waiting(holder) => {
          waiting.holder = holder;
          self.blocked.push(waiting);
        }
        Turn::Granted | Turn::Circle => self.write(&self.protocol().reread_line(&waiting.id, &waiting.file), cx),
      }
    }
  }

  /// The assistant no longer waits for the answer to `id`, such as after it was stopped.
  pub(super) fn withdraw_edit(&mut self, id: &str) {
    let Some(at) = self.blocked.iter().position(|waiting| waiting.id == id) else { return };
    let file = self.blocked.remove(at).file;
    if !self.blocked.iter().any(|waiting| waiting.file == file) {
      self.edits.forget(&file);
    }
  }

  /// Gives back the files of the turn and leaves every line.
  pub(super) fn release_edits(&mut self) {
    self.blocked.clear();
    self.edits.release();
  }

  /// The waiting tools, as a turn that is handed over keeps them.
  pub(super) fn blocked_edits(&self) -> Vec<(String, PathBuf)> {
    self.blocked.iter().map(|waiting| (waiting.id.clone(), waiting.file.clone())).collect()
  }

  /// Takes up the files and the waiting tools of a turn that was handed over.
  pub(super) fn restore_edits(&mut self, held: Vec<PathBuf>, blocked: Vec<(String, PathBuf)>) {
    for file in held {
      // One that was taken in between is left to its new holder; the next change of it asks again.
      if matches!(self.claim_file(&file), Turn::Waiting(_)) {
        self.edits.forget(&file);
      }
    }
    // They are asked for with the next tick, and have waited, so their assistant reads the file again.
    self.blocked = blocked.into_iter().map(|(id, file)| Blocked { id, file, holder: String::new() }).collect();
  }

  /// Asks for a file under the title the others are shown.
  fn claim_file(&mut self, file: &Path) -> Turn {
    let title = readable_title(&self.conversation.title).to_string();
    self.edits.claim(file, &title)
  }

  /// The card of a turn that waits for a file: which one, and whose turn it is.
  pub(super) fn render_edit_queue(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let waiting = self.blocked.first()?;
    let file = waiting.file.file_name().unwrap_or(waiting.file.as_os_str()).to_string_lossy();
    let holder = if waiting.holder.is_empty() { tr("another conversation").to_string() } else { format!("\"{}\"", waiting.holder) };
    Some(
      Self::request_card(cx)
        .child(Label::new(trf("Waiting for its turn on {file}", &[&file])).font_weight(FontWeight::SEMIBOLD))
        .child(
          div()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(trf("{holder} is changing it. The work goes on by itself when that turn ends.", &[&holder])),
        )
        .into_any_element(),
    )
  }
}
