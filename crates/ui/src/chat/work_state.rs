//! What the workspace tells a conversation about its work: files, branch, pull request and place in the list.

use super::*;
use crate::strings::trf;
use ws_conversation::TurnFile;

impl Chat {
  /// Shows that the approved work is on its way to the remote, or that this ended.
  pub fn set_pushing(&mut self, pushing: bool, cx: &mut Context<Self>) {
    if self.conversation.pushing != pushing {
      self.conversation.pushing = pushing;
      cx.notify();
    }
  }

  /// Takes in how the folder and the pull request stand against `origin`.
  pub fn set_base_state(&mut self, behind: Option<ws_git::BehindBase>, conflicted: bool, cx: &mut Context<Self>) {
    if (&self.behind, self.conflicted) == (&behind, conflicted) {
      return;
    }
    (self.behind, self.conflicted) = (behind, conflicted);
    cx.emit(ChatEvent::Changed);
    cx.notify();
  }

  /// Takes in what one of its tools changed in the repository at `root` during the turn `turn`, and returns the files of that turn
  /// whose lines need counting.
  pub fn claim(&mut self, turn: Option<u64>, root: &Path, parts: Vec<ws_git::Part>, cx: &mut Context<Self>) -> Vec<TurnFile> {
    self.conversation.touch(parts.iter().map(|part| root.join(&part.file)).collect());
    let id = |version: ws_git::Version| version.map(|(id, _)| id.to_string());
    let changes =
      parts.iter().map(|part| TurnFile { path: part.file.clone(), before: id(part.before), after: id(part.after), ..Default::default() }).collect();
    let stale = turn.map(|turn| self.conversation.record_changes(turn, root.to_path_buf(), changes)).unwrap_or_default();
    self.turn_parts.add(parts);
    self.changed(cx);
    stale
  }

  /// Lets go of removals in the repository at `root` whose files came back as they were: they leave the turns that listed them
  /// and no longer wait for a commit.
  pub fn retract_removals(&mut self, root: &Path, removals: &[ws_git::Part], cx: &mut Context<Self>) {
    let held: Vec<(PathBuf, String)> = removals.iter().filter_map(|part| part.before.map(|(id, _)| (part.file.clone(), id.to_string()))).collect();
    let listed = self.conversation.retract_removals(root, &held);
    let waiting = self.turn_parts.retract(removals);
    // A conversation that was never given these keeps its files as they are.
    if listed.is_empty() && waiting.is_empty() {
      return;
    }
    let files: Vec<PathBuf> = listed.iter().chain(waiting.iter().map(|part| &part.file)).map(|file| root.join(file)).collect();
    self.place(&files, &[], cx);
  }

  /// Takes in how many lines the files of a turn gained and lost.
  pub fn set_line_counts(&mut self, turn: u64, counted: &[TurnFile], cx: &mut Context<Self>) {
    self.conversation.set_line_counts(turn, counted);
    self.changed(cx);
  }

  /// These changes and files are committed or need no commit. Files that changed again meanwhile still wait.
  pub fn place(&mut self, files: &[PathBuf], parts: &[ws_git::Part], cx: &mut Context<Self>) {
    self.turn_parts.committed(parts);
    let mut loose = self.conversation.loose_files();
    loose.retain(|file| !files.contains(file) || self.turn_parts.holds(file));
    self.unclear.retain(|file| loose.contains(file));
    self.conversation.loose = Some(loose);
    self.changed(cx);
  }

  /// The branch of the work is on the remote.
  pub fn mark_pushed(&mut self, cx: &mut Context<Self>) {
    self.conversation.pushed();
    self.changed(cx);
  }

  /// Remembers the pull request that was opened for its branch.
  pub fn set_pull_request(&mut self, number: u64, cx: &mut Context<Self>) {
    if let Some(branch) = &mut self.conversation.branch {
      branch.pull_request = Some(number);
      self.changed(cx);
    }
  }

  /// Remembers the stage its issue was moved to.
  pub fn set_issue_stage(&mut self, stage: ws_conversation::IssueStage, cx: &mut Context<Self>) {
    self.conversation.issue_stage = Some(stage);
    // Work that goes on again has to reach the base anew before its issue is closed a second time.
    if stage == ws_conversation::IssueStage::InProgress {
      self.conversation.delivered = None;
      self.conversation.issue_check.resolved = None;
    }
    self.changed(cx);
  }

  /// Asks the assistant whether `tip`, the pushed `branch`, resolves the issue, when a push since the last look calls for it.
  pub fn check_issue(&mut self, branch: &str, tip: &str, cx: &mut Context<Self>) {
    let before = self.conversation.issue_check.clone();
    let due = self.conversation.issue_check_due(tip);
    // A question nobody asked for must not raise a dialog or bring work back into the folder; a later look tries again.
    let blocked = self.works_elsewhere()
      || (self.process.is_none() && self.relay_folder(cx).is_some_and(|folder| ws_conversation::busy_elsewhere(&folder)))
      || (self.process.is_none() && self.permission_needed(cx).is_some())
      || self.conversation.open_branch().is_some_and(|branch| branch.aside);
    if let Some(number) = self.conversation.named_issue().filter(|_| due && !blocked) {
      self.conversation.ask_issue_check(tip);
      let short = tip.get(..8).unwrap_or(tip);
      self.send(trf("issueCheckRequest", &[&branch, &short, &number]), cx);
    }
    if self.conversation.issue_check != before {
      self.changed(cx);
    }
  }

  /// Takes in the answer to that question once it is there.
  pub fn read_issue_answer(&mut self, cx: &mut Context<Self>) -> bool {
    let read = self.conversation.answer_issue_check();
    if read {
      self.changed(cx);
    }
    read
  }

  /// Remembers the commit that brought the work to the base. Called before [`Chat::settle`], which reports the change.
  pub fn note_delivered(&mut self, commit: Option<String>) {
    self.conversation.delivered = commit;
  }

  /// The work is merged, or there was none: nothing waits any longer.
  pub fn settle(&mut self, cx: &mut Context<Self>) {
    self.conversation.settle();
    if !self.conversation.working {
      self.turn_parts = Default::default();
      self.unclear.clear();
    }
    self.changed(cx);
  }

  /// Takes in that its work was discarded; see [`Conversation::discard`].
  pub fn discard(&mut self, notice: String, branch_deleted: bool, cx: &mut Context<Self>) {
    self.conversation.discard(notice, branch_deleted);
    self.turn_parts = Default::default();
    self.unclear.clear();
    self.resolving = None;
    self.fixes = 0;
    self.stick_to_end();
    self.changed(cx);
  }

  /// Takes the conversation to another project; see [`Conversation::move_to`]. The running assistant works in the old folder, so
  /// it is ended, and what was counted or remembered about that folder goes.
  pub fn move_to_project(&mut self, project: PathBuf, notice: String, cx: &mut Context<Self>) {
    self.end_process();
    self.conversation.move_to(project, notice);
    self.turn_parts = Default::default();
    self.unclear.clear();
    self.resolving = None;
    self.fixes = 0;
    self.changed_lines = None;
    self.stick_to_end();
    self.changed(cx);
  }

  /// Remembers whether the work of the open branch is out of the folder.
  pub fn set_aside(&mut self, aside: bool, cx: &mut Context<Self>) {
    if let Some(branch) = self.conversation.branch.as_mut().filter(|branch| branch.aside != aside) {
      branch.aside = aside;
      self.changed(cx);
    }
  }

  /// Lets go of the files under `folder`, which were only there for a while.
  pub fn forget_files(&mut self, folder: &Path, cx: &mut Context<Self>) {
    self.conversation.forget_files(folder);
    self.unclear.retain(|file| !file.starts_with(folder));
    self.changed(cx);
  }

  /// Shows or hides that a move of its work waits for conflicts to be resolved.
  pub fn set_move_waits(&mut self, waits: bool, cx: &mut Context<Self>) {
    if self.move_waits != waits {
      self.move_waits = waits;
      cx.notify();
    }
  }

  /// Remembers the branch the work was committed to.
  pub fn set_branch(&mut self, branch: ws_conversation::WorkBranch, cx: &mut Context<Self>) {
    // Work that goes to another branch leaves the one that was there before behind.
    if self.conversation.branch_name.as_deref() != Some(branch.name.as_str()) {
      self.conversation.adopted_at = None;
    }
    self.conversation.branch = Some(branch);
    self.changed(cx);
  }

  /// Names the branch of its work as the user asked.
  pub fn name_branch(&mut self, name: &str, cx: &mut Context<Self>) {
    self.conversation.name_branch(name);
    self.changed(cx);
  }

  /// Keeps the conversation at the top of the sessions list, or lets it go back to its place by time.
  pub fn set_pinned(&mut self, pinned: bool, cx: &mut Context<Self>) {
    self.conversation.pinned = pinned;
    self.changed(cx);
  }

  /// Marks the conversation as done, or takes the mark back, as the user chose. No file or branch is touched.
  pub fn set_marked_done(&mut self, done: bool, cx: &mut Context<Self>) {
    self.conversation.marked_done = done;
    self.changed(cx);
  }

  /// Takes the status chosen in the title band: closed, or else done or not, which also reopens a closed conversation.
  pub(crate) fn choose_status(&mut self, choice: ws_conversation::Status, window: &mut Window, cx: &mut Context<Self>) {
    use ws_conversation::Status;
    let status = self.shown_status();
    if choice == Status::Closed {
      // It may have started working since the menu was opened.
      if status == Status::Done && self.later.is_empty() {
        self.conversation.closed = true;
        // Nothing that writes stays open.
        (self.replying, self.editing, self.commenting, self.selected, self.completion) = Default::default();
        self.focus(window, cx);
        self.changed(cx);
      }
    } else if std::mem::take(&mut self.conversation.closed) {
      self.focus(window, cx);
      self.changed(cx);
    } else {
      self.set_marked_done(choice == Status::Done, cx);
    }
  }

  /// Sets the conversation aside, or brings it back to the active list.
  pub fn set_archived(&mut self, archived: bool, cx: &mut Context<Self>) {
    self.conversation.set_archived(archived);
    self.changed(cx);
  }
}
