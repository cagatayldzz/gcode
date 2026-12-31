//! Talking to the assistant program: starting it, reading its events and writing to it.

use super::*;
use crate::strings::{tr, trf};

/// How often the progress of a turn is written for other running apps.
const PROGRESS_SAVE: Duration = Duration::from_secs(2);

impl Chat {
  /// Puts a message in the transcript and hands it to the assistant.
  pub fn send(&mut self, message: String, cx: &mut Context<Self>) {
    // Any message takes this conversation off those to resume after its account's limit.
    self.limit_paused = false;
    // Two running apps must not drive one conversation: the message waits in the box of this one.
    if self.process.is_none() && self.relay_folder(cx).is_some_and(|folder| busy_elsewhere(&folder)) {
      cx.emit(ChatEvent::Elsewhere(message));
      return;
    }
    // Nor may the chat write to a session that a terminal holds.
    if crate::remote_continuation::held(&self.conversation.id, cx) {
      cx.emit(ChatEvent::Elsewhere(message));
      return;
    }
    // A process of the program as it was before an update is replaced; the session goes on in the new one.
    if self.process.is_some() && self.program_version != self.updates_seen(cx) {
      self.generation += 1;
      self.process = None;
      self.commands.clear();
    }
    // No process is started before the user agreed to it. The message is not part of the conversation until then.
    if self.process.is_none() {
      if let Some(permission) = self.permission_needed(cx) {
        cx.emit(ChatEvent::Held(message, permission));
        return;
      }
    }
    // The assistant must find its earlier work in the folder. Combining conflicts happens in copies and needs none of it.
    if self.resolving.is_none() && self.conversation.open_branch().is_some_and(|branch| branch.aside) {
      cx.emit(ChatEvent::Aside(message));
      return;
    }
    self._idle = None;
    ws_activity::record("chat", || format!("sending a message of {} characters", message.chars().count()));
    self.conversation.said(&message);
    // What was asked of an earlier turn does not count for this one.
    self.stop = Stop::No;
    // Nor does its id: a stop has to name this turn, which the assistant has not done yet.
    self.turn = None;
    cx.emit(ChatEvent::TurnBegan);
    self.tick(cx);
    // A conversation named by its id is read here: the assistant has no way to look it up.
    let mut outgoing = with_references(&message, &self.store, &self.conversation.id);
    if let Some(note) = self.conversation.take_withdrawn_note() {
      outgoing = format!("{note}\n\n{outgoing}");
    }
    if let Some(note) = self.conversation.take_handoff_note() {
      outgoing = format!("{note}\n\n{outgoing}");
    }
    if let Some(note) = self.conversation.take_discard_note() {
      outgoing = format!("{note}\n\n{outgoing}");
    }
    if let Some(note) = self.conversation.take_branch_note() {
      outgoing = format!("{note}\n\n{outgoing}");
    }
    // In front of everything, so that the new assistant reads what happened before what is asked now.
    if let Some(note) = self.conversation.carried_note() {
      outgoing = format!("{note}\n\n{outgoing}");
    }
    self.queued.push(self.protocol().user_line(&outgoing));
    // Before anything reaches the assistant, so that nothing of this turn is in it. Combining conflicts happens elsewhere.
    if self.resolving.is_none() {
      self.take_checkpoint(cx);
    }
    if self.process.is_some() {
      self.mark_busy(true);
      self.flush(cx);
    } else {
      cx.emit(ChatEvent::Connect);
    }
    self.changed(cx);
  }

  /// What the user has to agree to before the assistant of this conversation may start.
  pub(crate) fn permission_needed(&self, cx: &App) -> Option<crate::trust_gate::Permission> {
    let conversation = &self.conversation;
    let unrestricted = self.assistant(cx).is_some_and(|assistant| crate::assistants::unrestricted(&assistant.modes, conversation.mode.as_deref()));
    crate::trust_gate::needed(&self.settings.read(cx).trust, &conversation.project, &conversation.folder, unrestricted)
  }

  /// Whether a message was accepted and waits for the process.
  pub(crate) fn has_queued(&self) -> bool {
    !self.queued.is_empty()
  }

  /// Takes back the last message, sent by mistake: the assistant is ended, and the words and pictures return to the box.
  pub(super) fn withdraw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if !self.later.is_empty() {
      return;
    }
    let Some(message) = self.conversation.withdraw() else { return };
    self.mark_busy(false);
    // The process goes at once, so that nothing more of its answer arrives; the next message starts another.
    self.generation += 1;
    self.process = None;
    self.queued.clear();
    self.checkpoint = None;
    self.restore_to_box(&message, window, cx);
    self.changed(cx);
  }

  /// Redraws every second until the turn and the work in the background end.
  pub(super) fn tick(&mut self, cx: &mut Context<Self>) {
    self.moved();
    self._ticking = Some(cx.spawn(async move |this, cx| loop {
      cx.background_executor().timer(Duration::from_secs(1)).await;
      let working = this.update(cx, |this, cx| {
        this.retry_edits(cx);
        this.watch_stall(cx);
        cx.notify();
        // The time of background work moves after the turn too.
        this.conversation.working || !this.background_tasks().is_empty()
      });
      if !matches!(working, Ok(true)) {
        break;
      }
    }));
  }

  /// Starts the process the workspace decided on and hands it what waits.
  pub fn connect(&mut self, start: Result<(Start, Vec<String>), String>, cx: &mut Context<Self>) {
    let (process, events, opening) =
      match start.and_then(|(start, opening)| Process::start(&start).map(|(process, events)| (process, events, opening))) {
        Ok(started) => started,
        Err(error) => return self.failed(trf("processStartAssistantFailed", &[&error]), cx),
      };
    ws_activity::record("chat", || "the assistant started".to_string());
    self.generation += 1;
    self.process = Some(process);
    self.forget_background();
    self.relay = self.relay_folder(cx);
    self.position = 0;
    // A process started only for the list of commands has no turn to show.
    self.mark_busy(self.conversation.working);
    self.program_version = self.updates_seen(cx);
    self.read(events, self.generation, cx);
    // Written first, so that the commands are known whether or not a message follows.
    self.ready = !self.protocol().waits_for_session();
    self.turn = None;
    for line in opening {
      self.write(&line, cx);
    }
    self.flush(cx);
    // One started only for the commands rests from the beginning.
    if !self.conversation.working {
      self.rest(cx);
    }
  }

  /// Ends the assistant after [`IDLE_LIMIT`](crate::warm_sessions::IDLE_LIMIT) without a turn, or sooner when too many others rest (see `warm_sessions.rs`). The
  /// list of commands is kept, so `/` still offers it.
  pub(super) fn rest(&mut self, cx: &mut Context<Self>) {
    // A test may have set a shorter limit than the app's.
    let limit = cx.try_global::<crate::warm_sessions::IdleLimit>().map_or(crate::warm_sessions::IDLE_LIMIT, |limit| limit.0);
    self._idle = Some(cx.spawn(async move |this, cx| {
      cx.background_executor().timer(limit).await;
      let _ = this.update(cx, |this, _| this.end_resting());
    }));
    // Deferred, so that no conversation is in an update when the others are looked at, and a queued message has been sent.
    let chat = cx.weak_entity();
    cx.defer(move |cx| crate::warm_sessions::rested(chat, cx));
  }

  /// Whether there is an assistant that can be ended without losing anything: no turn, no message or question that waits, and no
  /// background work, which would end with the process.
  pub(crate) fn is_resting(&self) -> bool {
    let waits = !self.conversation.waiting.is_empty() || !self.queued.is_empty() || self.checkpoint.is_some();
    self.process.is_some() && !self.conversation.working && !waits && self.background_tasks().is_empty()
  }

  /// Ends the assistant if it rests; the next message resumes the session in another.
  pub(crate) fn end_resting(&mut self) {
    if self.is_resting() {
      ws_activity::record("chat", || "an idle assistant was ended".to_string());
      self.end_process();
    }
  }

  /// The process whose memory the assistant of this conversation is counted by.
  pub(crate) fn process_id(&self) -> Option<u32> {
    self.process.as_ref().and_then(Process::id)
  }

  /// The message could not be delivered: the transcript says why. Messages still waiting their turn are held.
  pub fn failed(&mut self, reason: String, cx: &mut Context<Self>) {
    ws_activity::error("chat", || reason.clone());
    self.queued.clear();
    self._stopping = None;
    self.mark_busy(false);
    // Read before the event ends the turn. A process started only for the list of commands has none to end.
    let running = self.conversation.working;
    self.conversation.apply(Event::Closed(reason));
    // Whoever was told that the turn began is also told that it ended.
    if running {
      cx.emit(ChatEvent::TurnEnded);
    }
    self.changed(cx);
  }

  /// Ends a turn whose message never left.
  fn failed_quietly(&mut self, cx: &mut Context<Self>) {
    self.mark_busy(false);
    self.conversation.working = false;
    self.conversation.items.push(Item::failure(tr("processStoppedBefore")));
    cx.emit(ChatEvent::TurnEnded);
    self.changed(cx);
  }

  /// Takes in the events of one process until it ends.
  pub(super) fn read(&mut self, mut events: Events, generation: u64, cx: &mut Context<Self>) {
    self._reading = Some(cx.spawn(async move |this, cx| {
      while let Some(event) = events.next().await {
        let alive = this.update(cx, |this, cx| {
          if this.generation != generation {
            return false;
          }
          // Whatever arrives shows that the turn moves.
          this.moved();
          // A run reports a line at a time, with how far it is read.
          match event {
            Event::Line(events, position) => {
              this.position = position;
              // Every one of them is taken in, also after one that ends the process.
              let mut alive = true;
              for event in events {
                alive &= this.take_in(event, cx);
              }
              alive
            }
            event => this.take_in(event, cx),
          }
        });
        if !matches!(alive, Ok(true)) {
          break;
        }
      }
    }));
  }

  /// Takes in one event; returns whether the process goes on.
  fn take_in(&mut self, event: Event, cx: &mut Context<Self>) -> bool {
    // A write that failed after it was handed over ends the turn like one that fails at once.
    if let Event::Unwritable(error) = &event {
      self.unreachable(error, cx);
      return false;
    }
    let ended = matches!(event, Event::Closed(_));
    // Pieces of an answer still being written arrive many times a frame and change nothing but the text on screen.
    let streamed = matches!(event, Event::Delta(_) | Event::Pondering(_));
    // Only these change what the list of conversations shows.
    let listed = matches!(event, Event::Permission(_) | Event::Withdrawn(_) | Event::Finished { .. } | Event::Closed(_));
    // Other running apps read the saved file, so the progress of a turn is written now and then.
    let progress = matches!(event, Event::Reply(_) | Event::Tool { .. } | Event::Output { .. });
    if ended {
      self.process = None;
    }
    let completed = matches!(event, Event::Finished { error: None, .. });
    let out_of_limit = matches!(&event, Event::Finished { error: Some(error), .. } | Event::Closed(error) if limit_reached(error));
    // A session the program no longer keeps would fail every further message the same way.
    let lost = self.conversation.session.is_some()
      && matches!(&event, Event::Finished { error: Some(error), .. } | Event::Closed(error) if self.protocol().session_lost(error));
    // A process that closes between turns ends none.
    let turn_ended = (matches!(event, Event::Finished { .. }) || ended) && self.conversation.working;
    // A program that could not open its session never takes the message that waits for it.
    let refused = !self.ready && matches!(event, Event::Finished { error: Some(_), .. });
    // The turn of a message that never left ends with its process. Kept, the message would reach the assistant later, along with
    // the next one, although the user was told that it failed.
    if refused || ended {
      self.queued.clear();
    }
    if refused {
      self.end_process();
    }
    // A turn cut off without being asked to is stopped like one the user stopped: the queue waits for them.
    if matches!(event, Event::Interrupted) && self.stop == Stop::No {
      self.stop = Stop::ByUser;
    }
    let started = matches!(event, Event::Started { .. });
    // Before the event is applied, so that what follows belongs to a running turn.
    if started && self.had_background && !self.conversation.working {
      self.woke(cx);
    }
    let answered = if let Event::Output { id, .. } = &event { Some(id.clone()) } else { None };
    if let Event::Withdrawn(id) = &event {
      self.withdraw_edit(id);
    }
    if let Event::EditRequest { id, file } = event {
      self.edit_requested(id, file, cx);
    } else if let Event::Background(tasks) = event {
      self.background_changed(tasks, cx);
    } else if let Event::Turn(turn) = event {
      self.turn = Some(turn);
      // A stop asked for before the turn had a name could not be addressed to it, so it goes now.
      if self.stop != Stop::No && self.conversation.working {
        let line = self.protocol().interrupt_line(self.generation);
        self.write(&line, cx);
      }
    } else if let Event::Commands(commands) = event {
      self.commands = commands;
      self.refresh_completion(cx);
    } else if let Some(line) = self.allowed_line(&event) {
      // The user already said this tool may always run, so the request is answered without a card.
      self.write(&line, cx);
    } else {
      let limits = matches!(event, Event::Usage(_));
      self.conversation.apply(event);
      // The window asks what to do when this fills the account up.
      if limits {
        cx.emit(ChatEvent::LimitsReported);
      }
    }
    // The message that waited for the session goes now that it is known.
    if started && !self.ready {
      self.ready = true;
      self.flush(cx);
    }
    if lost {
      self.conversation.forget_session();
      // The running process was asked for that session too.
      self.end_process();
    }
    // The folder is looked at right after each tool, before another conversation changes more.
    if let Some(reach) = answered.and_then(|id| self.conversation.reach(&id)) {
      cx.emit(ChatEvent::ToolFinished(reach));
    }
    // Before a waiting message starts the next turn.
    if turn_ended {
      // The turn stopped on its own, so the assistant need not be ended.
      self._stopping = None;
      self.mark_busy(false);
      cx.emit(ChatEvent::TurnEnded);
      // The work is left half done, so it is kept to be handed to an account with room. A stop the user asked for stays one.
      let used_up = !completed && self.conversation.limits.five_hours.is_some_and(|limit| limit.used >= 1.);
      if self.stop == Stop::No && (out_of_limit || used_up) {
        self.limit_paused = true;
        self.conversation.held = true;
        cx.emit(ChatEvent::LimitReached);
      }
      // Before the next message is sent, which calls the rest off again.
      if !ended {
        self.rest(cx);
      }
    }
    // The queue goes on by itself only after a turn that completed, or one stopped in order to go on. After a stop by the user, an
    // error such as a used up limit, or a process that died, it would spend tokens or run into the same error again.
    let goes_on = turn_ended
      && match self.stop {
        Stop::No => completed,
        Stop::ByUser => false,
        Stop::ToContinue => true,
      };
    if goes_on && !self.later.is_empty() {
      let next = self.later.remove(0);
      // What was chosen while the turn ran starts with this message.
      self.take_up_choices(cx);
      self.send(next, cx);
    }
    if listed {
      self.changed(cx);
    } else if progress && self.saved.elapsed() >= PROGRESS_SAVE {
      self.saved = Instant::now();
      self.save_later(cx);
    }
    // Anything else is drawn at once, and takes the text that waits for its frame with it.
    if streamed {
      cx.emit(super::remote::TextStreamed);
      self.text_streamed(cx);
    } else {
      self.end_frame();
      cx.notify();
    }
    !ended
  }

  /// The relay folder of this conversation, when assistants outlive the app.
  pub(crate) fn relay_folder(&self, cx: &App) -> Option<PathBuf> {
    cx.try_global::<crate::background_chats::BackgroundChats>().map(|background| background.folder(&self.conversation.id))
  }

  /// Tells other running apps whether a turn runs here. A turn that ends gives its files to the next in line.
  pub(super) fn mark_busy(&mut self, busy: bool) {
    if !busy {
      self.release_edits();
    }
    if let Some(folder) = &self.relay {
      set_busy(folder, busy);
    }
  }

  /// Takes over the turn an earlier version of the app left running, if there is one.
  pub(crate) fn resume(&mut self, cx: &mut Context<Self>) {
    let Some(folder) = self.relay_folder(cx) else { return };
    let Some((process, events, handoff)) = Process::attach(&folder, self.protocol()) else { return };
    ws_activity::record("chat", || "a running turn was taken over".to_string());
    self.generation += 1;
    self.process = Some(process);
    self.relay = Some(folder);
    self.program_version = self.updates_seen(cx);
    self.position = handoff.position;
    self.had_background = !handoff.background.is_empty();
    self.background = handoff.background;
    self.ready = true;
    self.turn = handoff.turn;
    self.later = handoff.later.into();
    self.restore_edits(handoff.held, handoff.blocked);
    let conversation = &mut self.conversation;
    (conversation.working, conversation.writing, conversation.pondering, conversation.waiting) =
      (true, handoff.writing, handoff.pondering, handoff.waiting);
    self.mark_busy(true);
    cx.emit(ChatEvent::TurnBegan);
    self.tick(cx);
    self.read(events, self.generation, cx);
    cx.emit(ChatEvent::Changed);
  }

  /// Leaves a running turn to the next version of the app. Every other process ends with this one.
  pub(crate) fn hand_over(&mut self, cx: &mut Context<Self>) {
    if !self.conversation.working {
      self.end_process();
      return;
    }
    // A message still waiting for its checkpoint is sent now, so that the next version does not lose it.
    if self.checkpoint.take().is_some() {
      self.flush(cx);
    }
    // A message that still waits for the session cannot be left to the next version, so the turn is not handed over.
    if !self.queued.is_empty() {
      self.failed_quietly(cx);
      self.end_process();
      return;
    }
    let Some(process) = self.process.take() else { return };
    self.generation += 1;
    let conversation = &self.conversation;
    let handoff = Handoff {
      run: String::new(),
      position: self.position,
      writing: conversation.writing.clone(),
      pondering: conversation.pondering.clone(),
      waiting: conversation.waiting.clone(),
      turn: self.turn.clone(),
      background: self.background.clone(),
      later: self.later.texts(),
      // Held messages stay in `later`.
      unsent: Vec::new(),
      held: self.edits.held(),
      blocked: self.blocked_edits(),
    };
    // The transcript and the position are written together, so that the next version repeats and loses nothing.
    let left = save(&self.store, conversation).and_then(|()| process.hand_over(handoff));
    if let Err(error) = left {
      ws_activity::error("chat", || format!("a running turn could not be handed over: {error}"));
      crate::failures::save_failed(tr("processRunningConversation"), error, cx);
    }
    // The next version takes the files again.
    self.release_edits();
  }

  /// Ends the assistant, unless it was handed over.
  pub(crate) fn end_process(&mut self) {
    if self.process.take().is_some() {
      self.generation += 1;
      // The mark of an idle conversation may be another app's.
      if self.conversation.working {
        self.mark_busy(false);
      }
    }
  }

  /// Whether another running app drives the turn that shows here.
  pub(super) fn works_elsewhere(&self) -> bool {
    self.conversation.working && self.process.is_none() && self.queued.is_empty()
  }

  /// The same, for what decides outside the conversation whether its work may be touched.
  pub(crate) fn open_elsewhere(&self) -> bool {
    self.works_elsewhere()
  }

  /// Takes in the saved conversation after another running app changed it. A turn that runs here is left alone.
  /// `false` when the copy could not be taken yet and has to be offered again.
  pub(crate) fn refresh(&mut self, mut saved: Conversation, cx: &mut Context<Self>) -> bool {
    let current = &self.conversation;
    let ours = self.process.is_some() && current.working;
    // An older file than what is held is a read that lost a race with a save from here.
    if saved.updated < current.updated {
      return true;
    }
    // Work of this app comes first; the copy is asked for again once it is over.
    if ours || !self.queued.is_empty() || current.pushing || self.save_pending() {
      return false;
    }
    // Reading it in any window or app counts, so the mark of the same work only ever goes away: a copy that still has it must not
    // bring it back, and one without it clears it here. Only later work brings its own mark.
    if saved.updated == current.updated {
      saved.unseen &= current.unseen;
    }
    // The mark alone is no change that should end the assistant, so it is taken in before the two are compared.
    if self.conversation.unseen != saved.unseen {
      self.conversation.unseen = saved.unseen;
      cx.emit(ChatEvent::Changed);
      cx.notify();
    }
    let current = &self.conversation;
    // The box on this screen is what its user sees, so it is not replaced by what another app saved.
    saved.unsent = current.unsent.clone();
    // Most changes add an entry or later work, which tells without writing both transcripts out to compare them.
    if saved.items.len() == current.items.len()
      && saved.updated == current.updated
      && serde_json::to_value(&saved).ok() == serde_json::to_value(current).ok()
    {
      return true;
    }
    // An idle assistant of this app knows nothing of what was said elsewhere; the next message resumes the session anew. A new
    // title or place in the list is nothing it was told, so then it stays, and with it what it has cached.
    let listing_only = current.differs_in_listing_only(&saved);
    if !listing_only {
      self.end_process();
    }
    let current = &self.conversation;
    saved.working = current.working;
    (saved.limits, saved.limits_at) = (current.limits, current.limits_at);
    // What the running assistant has gathered goes with it.
    if !listing_only {
      self.unclear = saved.loose_files();
      self.turn_parts = Default::default();
    }
    self.conversation = saved;
    cx.emit(ChatEvent::Changed);
    cx.notify();
    true
  }

  /// Shows whether another running app is at work in this conversation.
  pub(crate) fn set_elsewhere(&mut self, busy: bool, cx: &mut Context<Self>) {
    if self.process.is_none() && self.queued.is_empty() && self.conversation.working != busy {
      self.conversation.working = busy;
      cx.emit(ChatEvent::Changed);
      cx.notify();
    }
  }

  /// How often the assistant's program was updated while the app ran.
  pub(super) fn updates_seen(&self, cx: &App) -> u64 {
    self.settings.read(cx).tools.installed.get(&self.conversation.assistant).copied().unwrap_or_default()
  }

  /// Writes the lines that wait.
  pub(super) fn flush(&mut self, cx: &mut Context<Self>) {
    // Sent once the files are saved and the program can take it.
    if self.checkpoint.is_some() || !self.ready {
      return;
    }
    let lines = std::mem::take(&mut self.queued);
    for line in lines {
      self.write(&line, cx);
    }
  }

  /// Writes one line to the process; a broken pipe ends the turn with the reason.
  pub(super) fn write(&mut self, line: &str, cx: &mut Context<Self>) {
    // The quiet time starts over: the assistant was just given something to do, such as an answer it had waited long for.
    self.moved();
    let addressed = self.protocol().address(line.to_string(), self.conversation.session.as_deref(), self.turn.as_deref());
    let Some(line) = addressed.filter(|line| !line.is_empty()) else { return };
    let Some(process) = self.process.as_mut() else { return };
    if let Err(error) = process.send(&line) {
      self.unreachable(&error, cx);
    }
  }

  /// Ends the process and the turn because nothing can be written to the assistant.
  fn unreachable(&mut self, error: &str, cx: &mut Context<Self>) {
    self.process = None;
    self.failed(trf("processAssistantReachedFailed", &[&error]), cx);
  }

  /// Asks the assistant to stop the turn.
  pub(crate) fn stop(&mut self, cx: &mut Context<Self>) {
    // Remembered here, since an interrupted turn does not always end with an error.
    self.stop = Stop::ByUser;
    // The message has not left yet, whether the files are still being saved or the assistant has not opened its session, so there
    // is no turn to interrupt: it is simply not sent, also when the assistant becomes ready later.
    if self.checkpoint.take().is_some() || !self.queued.is_empty() {
      self.queued.clear();
      self.failed_quietly(cx);
      // One that is already running waits for the next message like after any other turn.
      if self.process.is_some() {
        self.rest(cx);
      }
      return;
    }
    let line = self.protocol().interrupt_line(self.generation);
    self.write(&line, cx);
    cx.notify();
  }

  /// Answers the request with the given id.
  pub(crate) fn answer(&mut self, id: &str, allowed: bool, cx: &mut Context<Self>) {
    let Some(at) = self.conversation.waiting.iter().position(|request| request.id == id) else { return };
    let request = self.conversation.waiting.remove(at);
    let line = if allowed { self.protocol().allow_line(&request) } else { self.protocol().deny_line(&request) };
    self.write(&line, cx);
    self.changed(cx);
  }

  /// Sends the first of the held messages now. The others follow once its turn completes.
  pub(super) fn send_held(&mut self, at: usize, cx: &mut Context<Self>) {
    if self.conversation.working || at >= self.later.len() {
      return;
    }
    let message = self.later.remove(at);
    self.stick_to_end();
    self.take_up_choices(cx);
    self.send(message, cx);
    cx.notify();
  }

  /// Allows the request and every later one of the same tool in this conversation. The assistant is also handed the rules it
  /// offered to remember, but those often cover one exact command only, so the choice is kept here as well.
  pub(super) fn allow_always(&mut self, id: &str, cx: &mut Context<Self>) {
    let Some(at) = self.conversation.waiting.iter().position(|request| request.id == id) else { return };
    let request = self.conversation.waiting.remove(at);
    self.conversation.allowed_tools.insert(request.tool.clone());
    self.write(&self.protocol().allow_always_line(&request), cx);
    // Others of the tool that are already waiting are allowed with it.
    let (same, others) = std::mem::take(&mut self.conversation.waiting).into_iter().partition(|other| other.tool == request.tool);
    self.conversation.waiting = others;
    let same: Vec<Request> = same;
    for other in same {
      self.write(&self.protocol().allow_line(&other), cx);
    }
    self.changed(cx);
  }

  /// The answer to a permission request of a tool that is always allowed here; `None` leaves the request to the user.
  fn allowed_line(&self, event: &Event) -> Option<String> {
    match event {
      Event::Permission(request) if self.conversation.allowed_tools.contains(&request.tool) => Some(self.protocol().allow_line(request)),
      _ => None,
    }
  }
}
