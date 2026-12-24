//! A turn that went quiet: the user is told, and chooses between waiting and stopping the step so that the assistant goes on.

use super::*;
use crate::strings::{tr, trf};

/// How long a turn may report nothing before the user is told.
const QUIET_LIMIT: Duration = Duration::from_secs(5 * 60);

/// The same while a shell command runs, which reports nothing until it ends. Builds and tests of conversations that share a folder
/// wait for each other, so this is longer than the ten minutes the assistant itself allows a command.
const COMMAND_QUIET_LIMIT: Duration = Duration::from_secs(15 * 60);

/// How long the assistant has to answer the request to stop before its process is ended.
const STOP_LIMIT: Duration = Duration::from_secs(15);

// Watching the running turn and acting on the user's choice.
impl Chat {
  /// Notes a sign of life of the running turn.
  pub(super) fn moved(&mut self) {
    self.heard = Instant::now();
    self.stall_told = false;
  }

  /// How long the turn has been quiet, once that is too long. A turn that waits for the user or for its turn on a
  /// file, or that another app runs, is not stuck.
  fn stalled_for(&self) -> Option<Duration> {
    let quiet = self.heard.elapsed();
    let ours = self.conversation.working && self.process.is_some() && self.conversation.waiting.is_empty() && self.blocked.is_empty();
    // A running command is silent by nature, so its silence says something much later than that of the model or another tool.
    let command = self.conversation.running_tool().is_some_and(|(name, _)| name == "Bash");
    let limit = if command { COMMAND_QUIET_LIMIT } else { QUIET_LIMIT };
    (ours && quiet >= limit).then_some(quiet)
  }

  /// What the quiet turn is busy with.
  fn stuck_step(&self) -> String {
    self.conversation.running_tool().map_or_else(|| tr("Waiting for the model").to_string(), |(name, summary)| format!("{name}: {summary}"))
  }

  /// Tells the user once per quiet spell.
  pub(super) fn watch_stall(&mut self, cx: &mut Context<Self>) {
    if self.stall_told || self.stalled_for().is_none() {
      return;
    }
    self.stall_told = true;
    ws_activity::record("chat", || "the running turn went quiet".to_string());
    cx.emit(ChatEvent::Stalled(self.stuck_step()));
  }

  /// Interrupts the stuck step and has the assistant go on. A message that already waits is sent instead of the standard one.
  fn stop_and_continue(&mut self, cx: &mut Context<Self>) {
    if self.later.is_empty() {
      self.later.push(
        "The last step reported nothing for a long time, so I stopped it. Do not wait on it the same way again: continue differently, \
         or tell me what you need from me."
          .to_string(),
      );
    }
    cx.emit(ChatEvent::StopTasks);
    self.interrupt_and_continue(cx);
  }

  /// Whether a queued message can cut into the running turn: the turn runs here and has taken its first message, so that
  /// interrupting it loses nothing.
  pub(super) fn can_interject(&self) -> bool {
    self.conversation.working && self.process.is_some() && self.ready && self.checkpoint.is_none()
  }

  /// Sends the queued message at this position now: the running step is interrupted and the message goes next, ahead of the
  /// others. Delegated tasks go on, since the user redirects the work and does not stop it.
  pub(super) fn send_now(&mut self, at: usize, cx: &mut Context<Self>) {
    if !self.can_interject() || at >= self.later.len() {
      return;
    }
    let message = self.later.remove(at);
    self.later.insert(0, message);
    // An interrupt already on its way takes the message now in front, so no second one is needed.
    if self.stop != Stop::ToContinue {
      self.interrupt_and_continue(cx);
    }
    self.stick_to_end();
    cx.notify();
  }

  /// Interrupts the running turn and has the first queued message follow it.
  fn interrupt_and_continue(&mut self, cx: &mut Context<Self>) {
    self.interrupt(cx);
    // Unlike a plain stop, the queue goes on after this one.
    self.stop = Stop::ToContinue;
    // An assistant that is stuck itself does not answer. Its process is then ended, and the next message resumes the session.
    let generation = self.generation;
    self._stopping = Some(cx.spawn(async move |this, cx| {
      cx.background_executor().timer(STOP_LIMIT).await;
      let _ = this.update(cx, |this, cx| {
        if this.generation != generation || !this.conversation.working {
          return;
        }
        this.generation += 1;
        this.process = None;
        this.mark_busy(false);
        this.conversation.apply(Event::Closed(crate::strings::tr("The assistant did not answer, so it was ended.").to_string()));
        cx.emit(ChatEvent::TurnEnded);
        // A plain stop pressed meanwhile holds the queue.
        if this.stop == Stop::ToContinue && !this.later.is_empty() {
          let next = this.later.remove(0);
          this.send(next, cx);
        }
        this.changed(cx);
      });
    }));
  }

  /// The card of a quiet turn: what it is doing, for how long, and what the user can do about it.
  pub(super) fn render_stall(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let minutes = self.stalled_for()?.as_secs() / 60;
    let muted = cx.theme().muted_foreground;
    Some(
      Self::request_card(cx)
        .child(Label::new(trf("No progress for {minutes} min", &[&minutes])).font_weight(FontWeight::SEMIBOLD))
        .child(div().text_xs().text_color(muted).truncate().child(self.stuck_step()))
        .child(
          h_flex()
            .gap_2()
            .justify_end()
            .child(Button::new("chat-stall-wait").small().outline().label(tr("Keep waiting")).on_click(cx.listener(|this, _, _, cx| {
              this.moved();
              cx.notify();
            })))
            .child(
              Button::new("chat-stall-continue")
                .small()
                .primary()
                .label(tr("Stop and continue"))
                .on_click(cx.listener(|this, _, _, cx| this.stop_and_continue(cx))),
            ),
        )
        .into_any_element(),
    )
  }
}
