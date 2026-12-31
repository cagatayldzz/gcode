//! Workspace actions for the AI commit message generator.

use super::commit_agent::{agent_choices, DRAFTS};
use super::*;
use crate::menu::MenuOnRightClick as _;
use crate::strings::{tr, trf};
use gpui_kit::component::dialog::DialogFooter;
use std::time::Duration;
use ws_commitgen::{Finding, Message};
use ws_process::CancelToken;

/// What the background work of a commit message request produced.
enum Written {
  /// The service wrote a message.
  Message(Message, bool),
  /// Likely credentials are in the diff, so nothing was sent; the user decides first.
  Review(Vec<Finding>),
}

/// How long a request runs behind the plain loader before the button offers to cancel it. Most requests finish sooner, and a cancel
/// button that flashes for a second is noise. Keep this behavior: the button shows only a loader until this time has passed.
const CANCEL_OFFER_DELAY: Duration = Duration::from_secs(10);

/// Owns the task and signals the blocking worker when the user leaves or cancels.
pub(super) struct CommitGeneration {
  cancelled: CancelToken,
  /// Set once the request has run longer than `CANCEL_OFFER_DELAY`; only then does the button turn into a cancel button.
  slow: bool,
  _task: Task<()>,
  /// Flips `slow`. It is owned here so a finished or cancelled request also stops its timer.
  _slow_timer: Task<()>,
}

// Signal the worker before the task stops awaiting its result.
impl Drop for CommitGeneration {
  /// Prevent the worker from sending more requests after the owner drops the job.
  fn drop(&mut self) {
    self.cancelled.cancel();
  }
}

/// How many findings the review lists before summarizing the rest.
const REVIEW_LIST_LIMIT: usize = 8;

// The AI commit message generator is part of the app; it is not an extension.
impl Workspace {
  /// The sparkle button of the commit box, with the generator's settings in its right-click menu.
  pub(super) fn commit_generate_control(&self, chosen: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
    let workspace = cx.entity();
    // A running request shows a loader. The same button offers cancellation only once the request is slow.
    let generating = self.commit_generation.is_some();
    let cancellable = self.commit_generation.as_ref().is_some_and(|generation| generation.slow);
    let label = if cancellable {
      tr("commitBoxCancelAi")
    } else if generating {
      tr("commitBoxWritingCommit")
    } else {
      tr("commitBoxGenerateCommit")
    };
    Some(
      div()
        .id("generate-message-area")
        .absolute()
        .right_1()
        // Centered by the box's own edges: a fixed distance from the top leaves unequal room over and under the button.
        .top_0()
        .bottom_0()
        .flex()
        .items_center()
        .child(
          Button::new("generate-message")
            .ghost()
            .cursor_pointer()
            .small()
            .icon(Icon::empty().path(if cancellable { "icons/x.svg" } else { "icons/sparkles.svg" }))
            .loading(generating && !cancellable)
            .accessibility_label(label)
            .disabled(chosen == 0 && !generating)
            .tooltip(label)
            .on_click(cx.listener(|this, _, window, cx| {
              // Before the delay passes a click does nothing: the loader is not a button. Afterwards it cancels the request.
              match this.commit_generation.as_ref().map(|generation| generation.slow) {
                Some(true) => {
                  this.commit_generation = None;
                  cx.notify();
                }
                Some(false) => {}
                None => this.generate_commit_message(window, cx),
              }
            })),
        )
        // Right click: a draft without AI, a new message in place of the kept one, and the settings of the generator.
        .native_context_menu(
          move |menu, _, _| {
            let (local, again, settings) = (workspace.clone(), workspace.clone(), workspace.clone());
            menu
              .item(
                PopupMenuItem::new(tr("commitBoxDraftWithoutAi"))
                  .icon(Icon::empty().path("icons/file.svg"))
                  .on_click(move |_, window, cx| local.update(cx, |this, cx| this.write_commit_message(false, true, window, cx))),
              )
              .item(PopupMenuItem::new(tr("commitBoxWriteAgain")).icon(Icon::empty().path("icons/sparkles.svg")).on_click(move |_, window, cx| {
                again.update(cx, |this, cx| {
                  // The same changes are answered from what was kept until the user asks for another message.
                  DRAFTS.clear();
                  this.generate_commit_message(window, cx);
                })
              }))
              .item(
                PopupMenuItem::new(tr("commonSettings2"))
                  .icon(Icon::empty().path("icons/settings-2.svg"))
                  .on_click(move |_, window, cx| settings.update(cx, |this, cx| this.open_commit_settings(window, cx))),
              )
          },
          cx,
        )
        .into_any_element(),
    )
  }

  /// Opens the dialog for the commit message generator: the commit message settings and the commit instructions.
  pub(crate) fn open_commit_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let (mut config, instructions) = {
      let model = self.settings.read(cx);
      (model.commitgen.clone(), model.preferences.commit_instructions.clone())
    };
    // The form shows the saved key, so it is read from the credential store now, when the user asks for the settings.
    config.resolve_api_key(&commit_key_store(cx));
    let (agents, agent) = agent_choices(&config, &self.settings.read(cx).preferences.agents);
    let form = cx.new(|cx| CommitSettings::new(config, instructions, agents, agent, window, cx));
    self._dialog_subscription = Some(cx.subscribe_in(&form, window, |this, _, saved: &CommitSettingsSaved, window, cx| {
      // The key goes to the credential store; `commit.json` keeps only a reference to it.
      let mut saved_config = saved.config.clone();
      if let Err(error) = saved_config.save(&ws_commitgen::config_path(), &commit_key_store(cx)) {
        window.push_notification(crate::failure(trf("commitBoxSaveCommitFailed", &[&error])), cx);
        return;
      }
      let (config, instructions) = (saved_config, saved.instructions.clone());
      this.settings.update(cx, |model, cx| {
        model.commitgen = config;
        model.preferences.commit_instructions = instructions;
        cx.notify();
      });
      window.close_dialog(cx);
    }));
    window.open_dialog(cx, move |dialog, _, _| dialog.centered_modal().title(tr("commitBoxCommitMessage")).p_5().child(form.clone()));
  }

  /// Capture the current patch and provider settings before requesting a message in the background.
  pub(super) fn generate_commit_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.write_commit_message(false, false, window, cx);
  }

  /// Requests a message for the chosen files. The diff is scanned for likely credentials first; unless the user already reviewed
  /// the findings (`reviewed`), a diff with findings is not sent and the review dialog opens instead. A `local` draft is made
  /// from the diff on this computer, so it needs no key and no review.
  fn write_commit_message(&mut self, reviewed: bool, local: bool, window: &mut Window, cx: &mut Context<Self>) {
    let (Some(root), Some(git)) = (self.projects.active.clone(), self.git.as_ref()) else { return };
    if self.commit_generation.is_some() {
      return;
    }
    let files: Vec<PathBuf> = git.changes.iter().filter(|change| !self.excluded.contains(&change.path)).map(|change| change.path.clone()).collect();
    if files.is_empty() {
      window.push_notification(crate::failure(tr("commitBoxChooseLeast")), cx);
      return;
    }
    let store = commit_key_store(cx);
    let generator = self.commit_generator(&root, cx);
    let one_line = self.settings.read(cx).commitgen.one_line;
    if !local && generator.needs_api_key() {
      window.push_notification(crate::failure(tr("commitBoxAddApiKey")), cx);
      self.open_commit_settings(window, cx);
      return;
    }
    // The completion task owns the worker, and both share the cancellation signal.
    let cancelled = CancelToken::default();
    let work = cx.background_executor().spawn({
      let root = root.clone();
      let cancelled = cancelled.clone();
      async move {
        let count = files.len();
        let diff = ws_activity::timed(
          "ui",
          || format!("build the diff of {count} files for the commit message"),
          || ws_git::diff_files(&root, &files),
          |result| match result {
            Ok(diff) => format!("ok, {} KB", diff.len() / 1024),
            Err(error) => format!("failed: {error}"),
          },
        )?;
        if local {
          let message = ws_commitgen::local_draft(&diff, one_line).ok_or("There are no changes to describe.")?;
          return Ok(Written::Message(message, false));
        }
        // Nothing leaves the machine before the user has seen what looks like a credential in it.
        if !reviewed {
          let findings = ws_commitgen::scan_diff(&diff);
          if !findings.is_empty() {
            return Ok(Written::Review(findings));
          }
        }
        ws_activity::timed(
          "ui",
          || "write the commit message".into(),
          || generator.generate(&store, &diff, &cancelled),
          |result| match result {
            Ok((message, _)) => format!("ok: {}", message.summary),
            Err(error) => format!("failed: {error}"),
          },
        )
        .map(|(message, truncated)| Written::Message(message, truncated))
      }
    });
    let task = cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.commit_generation = None;
        // The user may have moved to another project while the message was being written.
        if this.projects.active.as_ref() == Some(&root) {
          match result {
            Ok(Written::Message(message, truncated)) => {
              this.set_commit_message(&message.summary, &message.description, window, cx);
              // Explain when the generated message only reflects part of the patch.
              if truncated {
                window.push_notification(Notification::info(tr("commitBoxSomeChanges")), cx);
              }
            }
            Ok(Written::Review(findings)) => this.review_commit_findings(findings, window, cx),
            Err(message) => window.push_notification(crate::failure(message), cx),
          }
        }
        cx.notify();
      });
    });
    // After the delay the loader gives way to the cancel button.
    let slow_timer = cx.spawn(async move |this, cx| {
      cx.background_executor().timer(CANCEL_OFFER_DELAY).await;
      let _ = this.update(cx, |this, cx| {
        if let Some(generation) = this.commit_generation.as_mut() {
          generation.slow = true;
          cx.notify();
        }
      });
    });
    self.commit_generation = Some(CommitGeneration { cancelled, slow: false, _task: task, _slow_timer: slow_timer });
    cx.notify();
  }
}

impl Workspace {
  /// Shows what looks like a credential in the diff (the kind and the place, never the value) and lets the user cancel, leave those
  /// files out of the request, or send the diff with the values hidden.
  fn review_commit_findings(&mut self, findings: Vec<Finding>, window: &mut Window, cx: &mut Context<Self>) {
    let place = |finding: &Finding| match (&finding.file, finding.line) {
      (Some(file), 0) => file.clone(),
      (Some(file), line) => format!("{file}:{line}"),
      (None, _) => tr("commitBoxTheDiff").to_owned(),
    };
    // One row per finding: what it looks like, and where (the kind and the place only, never the value).
    let mut rows: Vec<(SharedString, SharedString)> = findings
      .iter()
      .take(REVIEW_LIST_LIMIT)
      .map(|finding| (SharedString::from(capitalized(finding.kind)), SharedString::from(place(finding))))
      .collect();
    if findings.len() > REVIEW_LIST_LIMIT {
      rows.push((SharedString::from(trf("commitBoxAndMore", &[&(findings.len() - REVIEW_LIST_LIMIT)])), SharedString::default()));
    }
    let (muted, border) = (cx.theme().muted_foreground, cx.theme().border);
    // The files to leave out: every file that has a finding, once.
    let mut files: Vec<PathBuf> = Vec::new();
    for file in findings.iter().filter_map(|finding| finding.file.as_ref()) {
      let file = PathBuf::from(file);
      if !files.contains(&file) {
        files.push(file);
      }
    }
    let workspace = cx.entity();
    window.open_alert_dialog(cx, move |alert, _, _| {
      // Each finding is a block with the kind on top and the file below it, so a long path wraps under its own heading.
      let list =
        v_flex().id("commit-findings").max_h_64().overflow_y_scrollbar().gap_2().p_2().border_1().border_color(border).rounded_md().children(
          rows.iter().map(|(kind, place)| {
            v_flex()
              .gap_0p5()
              .child(Label::new(kind.clone()).text_sm().font_weight(FontWeight::SEMIBOLD))
              .when(!place.is_empty(), |row| row.child(Label::new(place.clone()).text_xs().text_color(muted)))
          }),
        );
      let (send, leave_out, files) = (workspace.clone(), workspace.clone(), files.clone());
      alert
        .text_size(crate::theme::FONT_SIZE)
        .centered_modal()
        .title(tr("commitBoxPossibleCredentials"))
        .description(SharedString::from(tr("commitBoxChangesBelow")))
        .child(list)
        .footer(
          DialogFooter::new()
            .child(Button::new("commit-review-cancel").label(tr("commonCancel")).on_click(|_, window, cx| window.close_dialog(cx)))
            .child(Button::new("commit-review-leave-out").label(tr("commitBoxLeaveFilesOut")).on_click(move |_, window, cx| {
              window.close_dialog(cx);
              let files = files.clone();
              leave_out.update(cx, |this, cx| {
                this.excluded.extend(files);
                cx.notify();
                this.write_commit_message(false, false, window, cx);
              });
            }))
            .child(Button::new("commit-review-send").primary().label(tr("commitBoxSendValues")).on_click(move |_, window, cx| {
              window.close_dialog(cx);
              send.update(cx, |this, cx| this.write_commit_message(true, false, window, cx));
            })),
        )
    });
  }
}

/// The text with its first letter in upper case, for the heading of a finding.
fn capitalized(text: &str) -> String {
  let mut chars = text.chars();
  chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

/// Where the commit message API key is kept: the system credential store, in its own namespace while a simulator is active so a
/// simulated run never reads or replaces the user's key.
pub(crate) fn commit_key_store(cx: &App) -> ws_hosting::KeychainStore {
  ws_hosting::KeychainStore::new(ws_simulations::is_active(cx).then(|| format!("simulator:{}", ws_storage::data_dir().display())))
}
