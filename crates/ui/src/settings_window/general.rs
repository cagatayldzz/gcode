//! The cards of the General page (language, notifications and power), the Editor page, the Terminal page and the Commits page.

use super::look::Mark;
use super::{card, row, SettingsWindow};
use crate::components::choice_menu;
use crate::strings::tr;
use crate::theme::colors;
use gpui_kit::{
  component::{button::Button, switch::Switch, Sizable as _},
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

  /// The choice of the interface language.
  pub(super) fn language_card(&self, cx: &App) -> Div {
    let palette = colors(cx);
    card(&palette, vec![row("icons/languages.svg", tr("commonLanguage"), tr("generalLanguageInterface"), self.language_control(cx), cx)])
  }

  /// The choices about notifications.
  pub(super) fn notifications_card(&self, cx: &App) -> Div {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);
    card(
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
    )
  }

  /// The features that are still being tried out.
  pub(super) fn experimental_card(&self, cx: &App) -> Div {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);
    card(
      &palette,
      vec![self.switch_row(
        "icons/inbox.svg",
        "notification-center",
        tr("feedTitle"),
        tr("feedSettingHint"),
        preferences.notification_center,
        |preferences, value| preferences.notification_center = value,
        cx,
      )],
    )
  }

  /// When the computer is kept awake, and whether it is right now.
  pub(super) fn power_card(&self, cx: &App) -> Div {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);
    let state = if crate::keep_awake::active(cx) { tr("generalAwakeNow") } else { tr("generalAwakeIdle") };
    let control = self.keep_awake_control(preferences.keep_awake);
    let described = format!("{} {state}", tr("generalKeepAwakeHint"));
    card(&palette, vec![row("icons/coffee.svg", tr("generalKeepAwake"), described, control, cx)])
  }

  /// What the shell of a new terminal records and whether its commands outlive the window.
  pub(super) fn shell_card(&self, cx: &App) -> Div {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);
    card(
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
    )
  }

  /// How much history new terminals keep.
  pub(super) fn history_card(&self, cx: &App) -> Div {
    let palette = colors(cx);
    card(&palette, vec![row("icons/rotate-ccw-clock.svg", tr("generalTerminalHistory"), tr("generalLinesEachNew"), self.scrollback_control(cx), cx)])
  }

  /// How the editor opens and saves files.
  pub(super) fn files_card(&self, cx: &App) -> Div {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);
    card(
      &palette,
      vec![
        self.switch_row(
          "icons/eye.svg",
          "preview-editors",
          tr("generalPreviewTabs"),
          tr("generalPreviewTabsHint"),
          preferences.preview_editors,
          |preferences, value| preferences.preview_editors = value,
          cx,
        ),
        self.switch_row(
          "icons/save.svg",
          "auto-save",
          tr("generalAutoSave"),
          tr("generalSaveEditedFiles"),
          preferences.auto_save,
          |preferences, value| preferences.auto_save = value,
          cx,
        ),
      ],
    )
  }

  /// Who writes a commit message and how it is checked.
  pub(super) fn messages_card(&self, cx: &App) -> Div {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);
    // An agent brings its own model, so the button names the agent then.
    let settings = self.store.0.read(cx);
    let writer = crate::workspace::commit_agent::agent_name(&settings.commitgen, &settings.preferences.agents)
      .unwrap_or_else(|| settings.commitgen.model.clone());
    let workspace = self.workspace.clone();
    let change = Button::new("commit-model")
      .small()
      .outline()
      .label(writer)
      .on_click(move |_, window, cx| workspace.update(cx, |workspace, cx| workspace.open_commit_settings(window, cx)));
    card(
      &palette,
      vec![
        row("icons/git-commit-horizontal.svg", tr("generalCommitModel"), tr("generalCommitModelHint"), change, cx),
        self.switch_row(
          "icons/check-check.svg",
          "conventional-commits",
          tr("commonConventionalCommits"),
          tr("generalRefuseCommit"),
          preferences.conventional_commits,
          |preferences, value| preferences.conventional_commits = value,
          cx,
        ),
      ],
    )
  }

  /// What follows each turn of an assistant.
  pub(super) fn turns_card(&self, cx: &App) -> Div {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);
    card(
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
    )
  }

  /// What assistants do with issues.
  pub(super) fn issues_card(&self, cx: &App) -> Div {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);
    card(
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
    )
  }
}
