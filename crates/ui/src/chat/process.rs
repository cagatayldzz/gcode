//! Talking to the assistant program: starting it, reading its events and writing to it.

use super::*;

impl Chat {
  /// Puts a message in the transcript and hands it to the assistant.
  pub fn send(&mut self, message: String, cx: &mut Context<Self>) {
    // A process of the program as it was before an update is replaced; the session goes on in the new one.
    if self.process.is_some() && self.program_version != self.updates_seen(cx) {
      self.generation += 1;
      self.process = None;
      self.commands.clear();
    }
    ws_activity::record("chat", || format!("sending a message of {} characters", message.chars().count()));
    self.conversation.said(&message);
    // The assistant also changes files with commands, which name none, so the folder is looked at before and after the turn.
    let folder = self.conversation.folder.clone();
    self.turn_start = Some(cx.background_executor().spawn(async move { ws_git::snapshot(&folder) }));
    self.tick(cx);
    // A conversation named by its id is read here: the assistant has no way to look it up.
    let mut outgoing = with_references(&message, &self.store, &self.conversation.id);
    if let Some(note) = self.conversation.take_withdrawn_note() {
      outgoing = format!("{note}\n\n{outgoing}");
    }
    self.queued.push(user_line(&outgoing));
    if self.process.is_some() {
      self.flush(cx);
    } else {
      cx.emit(ChatEvent::Connect);
    }
    self.changed(cx);
  }

  /// Takes back the last message, sent by mistake: the assistant is ended, and the words and pictures return to the box.
  pub(super) fn withdraw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if !self.later.is_empty() {
      return;
    }
    let Some(message) = self.conversation.withdraw() else { return };
    // The process goes at once, so that nothing more of its answer arrives; the next message starts another.
    self.generation += 1;
    self.process = None;
    self.queued.clear();
    self.restore_to_box(&message, window, cx);
    self.changed(cx);
  }

  /// Compares the folder with what it held when the turn began, and reports the files that changed. Reading it is slow in a large
  /// repository, so it happens off the interface thread, and only when a tool ran.
  fn compare_folder(&mut self, cx: &mut Context<Self>) {
    let Some(before) = self.turn_start.take().filter(|_| self.conversation.used_tools()) else { return };
    let folder = self.conversation.folder.clone();
    let work = cx.background_executor().spawn(async move {
      let before = before.await?;
      Some(ws_git::changed_between(&before, &ws_git::snapshot(&folder)?))
    });
    self._comparing = Some(cx.spawn(async move |this, cx| {
      let files = work.await.unwrap_or_default();
      if !files.is_empty() {
        let _ = this.update(cx, |_, cx| cx.emit(ChatEvent::Touched(files)));
      }
    }));
  }

  /// Redraws every second until the turn ends.
  fn tick(&mut self, cx: &mut Context<Self>) {
    self._ticking = Some(cx.spawn(async move |this, cx| loop {
      cx.background_executor().timer(Duration::from_secs(1)).await;
      let working = this.update(cx, |this, cx| {
        cx.notify();
        this.conversation.working
      });
      if !matches!(working, Ok(true)) {
        break;
      }
    }));
  }

  /// Saves the conversation and redraws what lists it, after its title was changed.
  pub(crate) fn rename(&mut self, cx: &mut Context<Self>) {
    // Unlike other changes this one leaves the reader where they are.
    if let Err(error) = save(&self.store, &self.conversation) {
      crate::failures::save_failed("the conversation", error, cx);
    }
    cx.emit(ChatEvent::Changed);
    cx.notify();
  }

  /// Starts the process the workspace decided on and hands it what waits.
  pub fn connect(&mut self, start: Result<Start, String>, cx: &mut Context<Self>) {
    let (process, events) = match start.and_then(|start| Process::start(&start)) {
      Ok(started) => started,
      Err(error) => return self.failed(format!("Could not start the assistant: {error}"), cx),
    };
    ws_activity::record("chat", || "the assistant started".to_string());
    self.generation += 1;
    self.process = Some(process);
    self.program_version = self.updates_seen(cx);
    self.read(events, self.generation, cx);
    // Asked first, so that the commands are known whether or not a message follows.
    self.queued.insert(0, initialize_line());
    self.flush(cx);
  }

  /// The message could not be delivered: the transcript says why.
  pub fn failed(&mut self, reason: String, cx: &mut Context<Self>) {
    ws_activity::error("chat", || reason.clone());
    self.queued.clear();
    self.conversation.apply(Event::Closed(reason));
    self.changed(cx);
  }

  /// Takes in the events of one process until it ends.
  pub(super) fn read(&mut self, mut events: UnboundedReceiver<Event>, generation: u64, cx: &mut Context<Self>) {
    self._reading = Some(cx.spawn(async move |this, cx| {
      while let Some(event) = events.next().await {
        let alive = this.update(cx, |this, cx| {
          if this.generation != generation {
            return false;
          }
          let ended = matches!(event, Event::Closed(_));
          // Only these change what the list of conversations shows.
          let listed = matches!(event, Event::Permission(_) | Event::Withdrawn(_) | Event::Finished { .. } | Event::Closed(_));
          // A reader who scrolled up stays there.
          let follow = this.scroll.max_offset().y + this.scroll.offset().y < rems(4.).to_pixels(FONT_SIZE);
          if ended {
            this.process = None;
          }
          let finished = matches!(event, Event::Finished { .. });
          if let Event::Commands(commands) = event {
            this.commands = commands;
            this.refresh_completion(cx);
          } else if let Some(line) = this.allowed_line(&event) {
            // The user already said this tool may always run, so the request is answered without a card.
            this.write(&line, cx);
          } else {
            this.conversation.apply(event);
          }
          // Before a waiting message starts the next turn, which looks at the folder anew.
          if finished || ended {
            this.compare_folder(cx);
          }
          // A process that died leaves the queue to the next one.
          if (finished || ended) && !this.later.is_empty() {
            let next = this.later.remove(0);
            this.send(next, cx);
          }
          if follow {
            this.scroll.scroll_to_bottom();
          }
          if listed {
            this.changed(cx);
          }
          cx.notify();
          !ended
        });
        if !matches!(alive, Ok(true)) {
          break;
        }
      }
    }));
  }

  /// How often the assistant's program was updated while the app ran.
  pub(super) fn updates_seen(&self, cx: &App) -> u64 {
    self.settings.read(cx).tools.installed.get(&self.conversation.assistant).copied().unwrap_or_default()
  }

  /// Writes the lines that wait.
  pub(super) fn flush(&mut self, cx: &mut Context<Self>) {
    let lines = std::mem::take(&mut self.queued);
    for line in lines {
      self.write(&line, cx);
    }
  }

  /// Writes one line to the process; a broken pipe ends the turn with the reason.
  pub(super) fn write(&mut self, line: &str, cx: &mut Context<Self>) {
    let Some(process) = self.process.as_mut() else { return };
    if let Err(error) = process.send(line) {
      self.process = None;
      self.failed(format!("The assistant cannot be reached: {error}"), cx);
    }
  }

  /// Asks the assistant to stop the turn.
  pub(super) fn stop(&mut self, cx: &mut Context<Self>) {
    let line = interrupt_line(self.generation);
    self.write(&line, cx);
    cx.notify();
  }

  /// Answers the request with the given id.
  pub(crate) fn answer(&mut self, id: &str, allowed: bool, cx: &mut Context<Self>) {
    let Some(at) = self.conversation.waiting.iter().position(|request| request.id == id) else { return };
    let request = self.conversation.waiting.remove(at);
    let line = if allowed { allow_line(&request) } else { deny_line(&request) };
    self.write(&line, cx);
    self.changed(cx);
  }

  /// Allows the request and every later one of the same tool in this conversation. The assistant is also handed the rules it
  /// offered to remember, but those often cover one exact command only, so the choice is kept here as well.
  pub(super) fn allow_always(&mut self, id: &str, cx: &mut Context<Self>) {
    let Some(at) = self.conversation.waiting.iter().position(|request| request.id == id) else { return };
    let request = self.conversation.waiting.remove(at);
    self.conversation.allowed_tools.insert(request.tool.clone());
    self.write(&allow_always_line(&request), cx);
    // Others of the tool that are already waiting are allowed with it.
    let (same, others) = std::mem::take(&mut self.conversation.waiting).into_iter().partition(|other| other.tool == request.tool);
    self.conversation.waiting = others;
    let same: Vec<Request> = same;
    for other in same {
      self.write(&allow_line(&other), cx);
    }
    self.changed(cx);
  }

  /// The answer to a permission request of a tool that is always allowed here; `None` leaves the request to the user.
  fn allowed_line(&self, event: &Event) -> Option<String> {
    match event {
      Event::Permission(request) if self.conversation.allowed_tools.contains(&request.tool) => Some(allow_line(request)),
      _ => None,
    }
  }
}
