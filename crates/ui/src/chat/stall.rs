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
    self.conversation.running_tool().map_or_else(|| tr("stallWaitingModel").to_string(), |(name, summary)| format!("{name}: {summary}"))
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
    // An assistant stuck before it took the message has no step to interrupt: another one is started, and the message keeps
    // waiting for it instead of being given up.
    if !self.queued.is_empty() && self.checkpoint.is_none() {
      self.end_process();
      self.moved();
      cx.emit(ChatEvent::Connect);
      cx.notify();
      return;
    }
    if self.later.is_empty() {
      self.later.push(
        "The last step reported nothing for a long time, so I stopped it. Do not wait on it the same way again: continue differently, \
         or tell me what you need from me."
          .to_string(),
      );
    }
    self.interrupt_and_continue(cx);
  }

  /// Interrupts the running turn and has the first queued message follow it.
  fn interrupt_and_continue(&mut self, cx: &mut Context<Self>) {
    self.stop(cx);
    // Unlike a plain stop, the queue goes on after this one.
    self.stop = Stop::ToContinue;
    self.end_if_unanswered(cx);
  }

  /// Stops the running turn because its account is nearly used up, keeping what is queued. `false` when no turn of this app
  /// is under way, or its message has not left yet: stopping that one would drop the message.
  pub(crate) fn pause_for_limit(&mut self, cx: &mut Context<Self>) -> bool {
    let running = self.conversation.working && self.process.is_some() && self.checkpoint.is_none() && self.queued.is_empty();
    if running {
      // Set first, so that it is saved with whatever the stop brings.
      self.conversation.held = true;
      self.stop(cx);
      self.limit_paused = true;
      self.end_if_unanswered(cx);
    }
    running
  }

  /// Whether this conversation waits to be resumed after its account's limit.
  pub(crate) fn waits_for_limit(&self) -> bool {
    self.limit_paused
  }

  /// Has a turn stopped for its account's limit go on, on whatever is chosen for the app by now. What was queued follows it.
  pub(crate) fn resume_after_limit(&mut self, cx: &mut Context<Self>) {
    // Not one of those stopped, or the user has already written to it since. An unconfirmed message is the user's to decide first.
    if !std::mem::take(&mut self.limit_paused) || self.conversation.unconfirmed().is_some() {
      return;
    }
    let message = "The last turn was cut off because of the account's usage limit. Look at what is already there, then go on where you left off \
       and finish the work."
      .to_string();
    if self.conversation.working {
      // The stop has not been answered yet, so the message follows it.
      self.later.insert(0, message);
      self.stop = Stop::ToContinue;
    } else {
      self.take_up_choices(cx);
      self.send(message, cx);
    }
    cx.notify();
  }

  /// Has a turn that was cut off go on, on the account chosen for the app by now. What was queued follows it.
  pub(crate) fn resume_stopped(&mut self, cx: &mut Context<Self>) {
    if self.conversation.working {
      return;
    }
    let message = "The last turn was stopped before it finished. Look at what is already there, then go on where you left off and finish \
       the work."
      .to_string();
    self.take_up_choices(cx);
    self.send(message, cx);
    cx.notify();
  }

  /// Ends the process of an assistant that does not answer the request to stop; the next message resumes the session.
  fn end_if_unanswered(&mut self, cx: &mut Context<Self>) {
    let generation = self.generation;
    self._stopping = Some(cx.spawn(async move |this, cx| {
      cx.background_executor().timer(STOP_LIMIT).await;
      let _ = this.update(cx, |this, cx| {
        if this.generation != generation || !this.conversation.working {
          return;
        }
        this.generation += 1;
        this.drop_process();
        this.mark_busy(false);
        this.conversation.apply(Event::Closed(crate::strings::tr("stallAssistantNot").to_string()));
        cx.emit(ChatEvent::TurnEnded);
        // A plain stop pressed meanwhile holds the queue, and so does a message the assistant never confirmed.
        if this.stop == Stop::ToContinue && !this.later.is_empty() && this.conversation.unconfirmed().is_none() {
          let next = this.later.remove(0);
          this.take_up_choices(cx);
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
        .child(Label::new(trf("stallNoProgressMinutes", &[&minutes])).font_weight(FontWeight::SEMIBOLD))
        .child(div().text_xs().text_color(muted).truncate().child(self.stuck_step()))
        .child(
          h_flex()
            .gap_2()
            .justify_end()
            .child(Button::new("chat-stall-wait").small().outline().label(tr("stallKeepWaiting")).on_click(cx.listener(|this, _, _, cx| {
              this.moved();
              cx.notify();
            })))
            .child(
              Button::new("chat-stall-continue")
                .small()
                .primary()
                .label(tr("stallStopAndContinue"))
                .on_click(cx.listener(|this, _, _, cx| this.stop_and_continue(cx))),
            ),
        )
        .into_any_element(),
    )
  }
}
