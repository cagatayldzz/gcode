//! The messages for new conversations that were not sent yet. Each is listed beside the conversations as a draft from its first letter
//! on, and is kept on disk until it starts a conversation, is emptied or is deleted.

use super::activity::{Session, Target};
use super::side_panel::SideOwner;
use super::*;
use crate::activity_state::{age, SessionState};
use crate::assistants::{configured, configured_one, named, Choice};
use crate::strings::tr;
use std::time::Duration;
use ws_conversation::{load_drafts, remove, save_draft, Status, ThreadDraft};

/// How long typing pauses before a draft is written to its file.
const SAVE_AFTER: Duration = Duration::from_millis(400);

/// Where drafts are saved.
fn drafts_dir() -> PathBuf {
  ws_storage::data_dir().join("drafts")
}

/// Brings the file of the draft `id` up to date: written from `draft`, or removed when there is none any more.
fn write_draft(id: &str, draft: Option<&ThreadDraft>) -> Result<(), String> {
  match draft {
    Some(draft) => save_draft(&drafts_dir(), draft),
    None => remove(&drafts_dir(), id),
  }
}

// Keeping, listing, opening and deleting drafts.
impl Workspace {
  /// Reads the saved drafts in the background and lists them.
  pub(super) fn load_thread_drafts(&mut self, cx: &mut Context<Self>) {
    let work = cx.background_executor().spawn(async { load_drafts(&drafts_dir()) });
    cx.spawn(async move |this, cx| {
      let saved = work.await;
      let _ = this.update(cx, |this, cx| {
        // Added to whatever was typed while this was reading, never put in its place.
        this.thread_drafts.extend(saved);
        crate::startup::mark("drafts");
        cx.notify();
      });
    })
    .detach();
  }

  /// Brings the draft of the message being written up to date: made with the first letter, dropped when nothing is left. Called after
  /// every change, so it does nothing when the draft already says the same.
  pub(super) fn keep_draft(&mut self, cx: &mut Context<Self>) {
    let Some(composer) = &self.composer else { return };
    let mut written = ThreadDraft {
      project: composer.project.clone(),
      text: self.composer_input.read(cx).value().to_string(),
      attachments: self.composer_attachments.clone(),
      pasted: self.composer_pasted.clone(),
      context: self.composer_context.clone(),
      assistant: composer.assistant.clone(),
      account: composer.account.clone().map(Option::unwrap_or_default),
      ..ThreadDraft::default()
    };
    let known = composer.draft.clone();
    if written.is_empty() {
      if let Some(id) = known {
        if let Some(composer) = &mut self.composer {
          composer.draft = None;
        }
        // The box is still on screen, so its panel stays with it.
        self.move_side(&SideOwner::Draft(Some(id.clone())), SideOwner::Draft(None));
        self.forget_draft(&id, cx);
      }
      return;
    }
    // The choices are kept by name: their places in the lists change with the installed programs.
    let agents = &self.settings.read(cx).preferences.agents;
    if let Some(assistant) = configured(agents).into_iter().find(|assistant| assistant.id == composer.assistant) {
      let name = |choices: &[Choice], at: Option<usize>| at.and_then(|at| choices.get(at)).map(|choice| choice.name.clone());
      written.model = name(&assistant.models, composer.model);
      written.mode = name(&assistant.modes, composer.mode);
      written.effort = name(&assistant.efforts, composer.effort);
    }
    let at = match known.and_then(|id| self.thread_drafts.iter().position(|draft| draft.id == id)) {
      Some(at) => at,
      None => {
        self.thread_drafts.push(ThreadDraft::new());
        self.thread_drafts.len() - 1
      }
    };
    let draft = &mut self.thread_drafts[at];
    let id = draft.id.clone();
    if !draft.revise(written) {
      return;
    }
    if let Some(composer) = &mut self.composer {
      composer.draft = Some(id.clone());
    }
    // The first words name the draft; a panel opened before them comes along.
    if self.composer.as_ref().is_some_and(|composer| composer.draft.as_ref() == Some(&id))
      && !self.side_panels.contains_key(&SideOwner::Draft(Some(id.clone())))
    {
      self.move_side(&SideOwner::Draft(None), SideOwner::Draft(Some(id.clone())));
    }
    self.save_draft_soon(id, cx);
    cx.notify();
  }

  /// Takes a draft off the list and deletes its file.
  pub(super) fn forget_draft(&mut self, id: &str, cx: &mut Context<Self>) {
    self.thread_drafts.retain(|draft| draft.id != id);
    self.drop_side(&SideOwner::Draft(Some(id.to_string())), cx);
    self.save_draft_soon(id.to_string(), cx);
    cx.notify();
  }

  /// Marks a draft's file as out of date. One task writes and deletes the files in turn, so that a deleted one is never written again
  /// by a save that was still under way.
  fn save_draft_soon(&mut self, id: String, cx: &mut Context<Self>) {
    self.unsaved_drafts.insert(id);
    if self.draft_writer.is_some() {
      return;
    }
    self.draft_writer = Some(cx.spawn(async move |this, cx| loop {
      cx.background_executor().timer(SAVE_AFTER).await;
      let next = this.update(cx, |this, _| {
        let waiting: Vec<(String, Option<ThreadDraft>)> = std::mem::take(&mut this.unsaved_drafts)
          .into_iter()
          .map(|id| {
            let draft = this.thread_drafts.iter().find(|draft| draft.id == id).cloned();
            (id, draft)
          })
          .collect();
        // Cleared in the same step that finds nothing left, so that the next change starts a new round.
        if waiting.is_empty() {
          this.draft_writer = None;
        }
        waiting
      });
      let Ok(waiting) = next else { return };
      if waiting.is_empty() {
        return;
      }
      let written = cx.background_executor().spawn(async move { waiting.iter().try_for_each(|(id, draft)| write_draft(id, draft.as_ref())) }).await;
      if let Err(error) = written {
        let _ = this.update(cx, |_, cx| crate::failures::save_failed(tr("draftsTheDraft"), error, cx));
      }
    }));
  }

  /// Writes at once what still waits, for when the app quits.
  pub(super) fn flush_drafts(&mut self, cx: &mut Context<Self>) {
    for id in std::mem::take(&mut self.unsaved_drafts) {
      if let Err(error) = write_draft(&id, self.thread_drafts.iter().find(|draft| draft.id == id)) {
        crate::failures::save_failed(tr("draftsTheDraft"), error, cx);
      }
    }
  }

  /// Empties the message box of a new conversation. The caller has let go of its draft, which would be emptied with it.
  pub(super) fn empty_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.composer_attachments.clear();
    self.composer_pasted.clear();
    self.composer_context = None;
    self.composer_input.update(cx, |input, cx| input.set_value("", window, cx));
  }

  /// Leaves the message being written in the list as a draft and empties the box for another one.
  pub(super) fn set_draft_aside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(composer) = &mut self.composer {
      composer.draft = None;
      self.empty_composer(window, cx);
    }
  }

  /// Goes on with a draft: its message, attachments and choices come back into the window of a new conversation.
  pub(super) fn open_draft(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
    let Some(draft) = self.thread_drafts.iter().find(|draft| draft.id == id).cloned() else { return };
    // The draft may be the one already in the box, whose cursor then stays where it was left.
    let left_at = self.composer.as_ref().filter(|composer| composer.draft.as_deref() == Some(id)).map(|_| self.composer_input.read(cx).cursor());
    // Another message being written stays as its own draft.
    self.set_draft_aside(window, cx);
    self.open_composer(draft.project.clone(), window, cx);
    let agents = self.settings.read(cx).preferences.agents.clone();
    let assistant = crate::assistants::enabled(&agents).into_iter().find(|assistant| assistant.id == draft.assistant);
    let Some(composer) = &mut self.composer else { return };
    composer.draft = Some(draft.id);
    // An assistant that was switched off since leaves the defaults the window opened with.
    if let Some(assistant) = assistant {
      let place = |choices: &[Choice], name: Option<String>| name.and_then(|name| named(choices, &name));
      composer.model = place(&assistant.models, draft.model);
      composer.mode = place(&assistant.modes, draft.mode);
      composer.effort = place(&assistant.efforts, draft.effort);
      composer.account = draft.account.map(|account| (!account.is_empty()).then_some(account));
      composer.assistant = assistant.id;
    }
    self.composer_attachments = draft.attachments;
    // Before the text, which holds their marks: changing it saves the draft again.
    self.composer_pasted = draft.pasted;
    self.composer_context = draft.context;
    self.composer_input.update(cx, |input, cx| {
      crate::message_box::write(input, draft.text, window, cx);
      if let Some(cursor) = left_at {
        input.set_selected_range(cursor..cursor, cx);
      }
    });
    cx.notify();
  }

  /// Goes back to the draft that was being written when another page took its place. With none, or once it was sent or deleted,
  /// the window of a new conversation opens empty.
  pub(super) fn resume_or_start_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    match self.left_draft.take().filter(|id| self.thread_drafts.iter().any(|draft| &draft.id == id)) {
      Some(id) => self.open_draft(&id, window, cx),
      None => {
        self.show_new_thread(window, cx);
      }
    }
  }

  /// Adds the drafts to the sessions the thread column lists.
  pub(super) fn list_drafts(&self, sessions: &mut Vec<Session>, cx: &App) {
    if self.thread_drafts.is_empty() {
      return;
    }
    let agents = &self.settings.read(cx).preferences.agents;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.as_secs());
    sessions.extend(self.thread_drafts.iter().map(|draft| {
      let project = self.projects.projects.iter().find(|entry| entry.path == draft.project);
      let assistant = configured_one(agents, &draft.assistant);
      let idle = now.saturating_sub(draft.updated);
      Session {
        root: draft.project.clone(),
        target: Target::Draft(draft.id.clone()),
        project: project.map(Project::name).unwrap_or_default().into(),
        title: draft.title().into(),
        program: assistant.map_or_else(|| draft.assistant.clone(), |assistant| assistant.program.clone()).into(),
        state: SessionState::Idle,
        status: Status::Draft,
        assistant: draft.assistant.clone(),
        conflicted: false,
        awaits: false,
        archived: false,
        pinned: false,
        age: age(Duration::from_secs(idle)),
        started: draft.started(),
      }
    }));
  }

  /// Asks before deleting a draft, whose words are kept nowhere else.
  pub(super) fn confirm_remove_draft(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
    let workspace = cx.entity();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (workspace, id) = (workspace.clone(), id.clone());
      alert
        .centered_modal()
        .title(tr("draftsDeleteThisDraft"))
        .description(tr("draftsMessageNotSent"))
        .confirm()
        .ok_text(tr("commonDelete"))
        .ok_variant(ButtonVariant::Danger)
        .on_ok(move |_, window, cx| {
          workspace.update(cx, |this, cx| {
            // The one on screen leaves an empty box behind.
            if this.composer.as_ref().is_some_and(|composer| composer.draft.as_ref() == Some(&id)) {
              this.set_draft_aside(window, cx);
            }
            this.forget_draft(&id, cx);
          });
          true
        })
    });
  }
}
