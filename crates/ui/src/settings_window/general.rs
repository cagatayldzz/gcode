//! The General page (language and notifications), the Editor page (saving and what is shown beside the text), the Terminal page and
//! the Commits page, each as titled cards of rows.

use super::look::Mark;
use super::{card, row, section, SettingsWindow};
use crate::components::choice_menu;
use crate::strings::tr;
use crate::theme::colors;
use gpui_kit::{
  component::{switch::Switch, v_flex},
  *,
};
use std::rc::Rc;
use ws_storage::{KeepAwake, Preferences};

impl SettingsWindow {
  /// A row with a switch that reads and writes one preference.
  pub(super) fn switch_row(
    &self,
    mark: Mark,
    id: &'static str,
    title: &'static str,
    description: &'static str,
    on: bool,
    set: fn(&mut Preferences, bool),
    cx: &App,
  ) -> Div {
    let store = self.store.clone();
    let switch = Switch::new(id).accessibility_label(title).checked(on).on_click(move |value, _, cx| {
      let value = *value;
      store.update(cx, move |preferences| set(preferences, value))
    });
    row(mark, title, description, switch, cx)
  }

  /// The choice of when the computer is kept awake.
  fn keep_awake_control(&self, current: KeepAwake) -> impl IntoElement {
    let choices = [KeepAwake::On, KeepAwake::Agent, KeepAwake::Off];
    let labels = vec![tr("extensionsOn").into(), tr("toolStepsAgent").into(), tr("commonOff").into()];
    let chosen = choices.iter().position(|choice| *choice == current).unwrap_or(0);
    let store = self.store.clone();
    let pick = Rc::new(move |position: usize, cx: &mut App| {
      store.update(cx, |preferences| preferences.keep_awake = choices[position]);
      // Deferred: the windows are asked what they want, this one among them.
      cx.defer(crate::keep_awake::refresh);
    });
    choice_menu("keep-awake", labels, chosen, pick)
  }

  /// Build the profile's general preferences controls.
  pub(super) fn general(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);
    let language =
      card(&palette, vec![row("icons/languages.svg", tr("commonLanguage"), tr("generalLanguageInterface"), self.language_control(cx), cx)]);
    let notifications = card(
      &palette,
      vec![self.switch_row(
        "icons/bell.svg",
        "command-finished-notice",
        tr("generalCommandFinished"),
        tr("generalShowNotification"),
        preferences.command_finished_notice,
        |preferences, value| preferences.command_finished_notice = value,
        cx,
      )],
    );
    let power = crate::keep_awake::SUPPORTED.then(|| {
      let state = if crate::keep_awake::active(cx) { tr("generalAwakeNow") } else { tr("generalAwakeIdle") };
      let control = self.keep_awake_control(preferences.keep_awake);
      let described = format!("{} {state}", tr("generalKeepAwakeHint"));
      let awake = row("icons/coffee.svg", tr("generalKeepAwake"), described, control, cx);
      section(tr("generalPower"), card(&palette, vec![awake]))
    });
    v_flex()
      .gap_8()
      // Updates come first: "Check for Updates" opens this page and its answer has to be in sight.
      .child(section(tr("generalUpdates"), self.updates_card(cx)))
      .child(section(tr("commonLanguage"), language))
      .child(section(tr("commonNotifications"), notifications))
      .children(power)
      .child(section(tr("advancedBehavior"), self.behavior_card(cx)))
      .child(section(tr("advancedTools"), self.tools_card(cx)))
      .children(self.project_links(cx))
  }

  /// Build the settings of new terminals: what their shell records and how much they keep.
  pub(super) fn terminal(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);
    let shell = card(
      &palette,
      vec![
        self.switch_row(
          "icons/square-terminal.svg",
          "shell-integration",
          tr("generalShellIntegration"),
          tr("generalRecordWhere"),
          preferences.shell_integration,
          |preferences, value| preferences.shell_integration = value,
          cx,
        ),
        self.switch_row(
          "icons/infinity.svg",
          "persistent-terminals",
          tr("generalKeepCommands"),
          tr("generalCommandsNew"),
          preferences.persistent_terminals,
          |preferences, value| preferences.persistent_terminals = value,
          cx,
        ),
      ],
    );
    let history =
      card(&palette, vec![row("icons/history.svg", tr("generalTerminalHistory"), tr("generalLinesEachNew"), self.scrollback_control(cx), cx)]);
    v_flex().gap_8().child(section("Shell", shell)).child(section(tr("commonHistory"), history))
  }

  /// Build the saving settings of the editor.
  pub(super) fn editor(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);
    let files = card(
      &palette,
      vec![self.switch_row(
        "icons/save.svg",
        "auto-save",
        tr("generalAutoSave"),
        tr("generalSaveEditedFiles"),
        preferences.auto_save,
        |preferences, value| preferences.auto_save = value,
        cx,
      )],
    );
    v_flex().gap_8().child(section(tr("commonFiles2"), files))
  }

  /// Build the committing settings: the check of a message and what follows an assistant's turn.
  pub(super) fn commits(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);
    let messages = card(
      &palette,
      vec![self.switch_row(
        "icons/check-check.svg",
        "conventional-commits",
        tr("commonConventionalCommits"),
        tr("generalRefuseCommit"),
        preferences.conventional_commits,
        |preferences, value| preferences.conventional_commits = value,
        cx,
      )],
    );
    let turns = card(
      &palette,
      vec![
        self.switch_row(
          "icons/git-branch.svg",
          "branch-after-turn",
          tr("generalCommitEachTurn"),
          tr("generalWhenAssistant"),
          preferences.branch_after_turn,
          |preferences, value| preferences.branch_after_turn = value,
          cx,
        ),
        self.switch_row(
          "icons/git-merge.svg",
          "merge-after-turn",
          tr("generalMergeEachTurn"),
          tr("generalAfterCommitPush"),
          preferences.merge_after_turn,
          |preferences, value| preferences.merge_after_turn = value,
          cx,
        ),
      ],
    );
    let issues = card(
      &palette,
      vec![
        self.switch_row(
          "icons/circle-dot.svg",
          "verify-issues",
          tr("generalVerifyIssue"),
          tr("generalVerifyIssueHint"),
          preferences.verify_issues,
          |preferences, value| preferences.verify_issues = value,
          cx,
        ),
        self.switch_row(
          "icons/circle-dot.svg",
          "comment-on-issues",
          tr("generalCommentIssue"),
          tr("generalWhenWork"),
          preferences.comment_on_issues,
          |preferences, value| preferences.comment_on_issues = value,
          cx,
        ),
      ],
    );
    v_flex()
      .gap_8()
      .child(section(tr("generalMessages"), messages))
      .child(section(tr("generalAfterEachTurn"), turns))
      .child(section(tr("commonIssues"), issues))
  }
}
