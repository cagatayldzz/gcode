//! The General page (language and notifications), the Editor page (saving and what is shown beside the text), the Terminal page and
//! the Commits page, each as titled cards of rows.

use super::{card, row, section, SettingsWindow};
use crate::strings::tr;
use crate::theme::colors;
use gpui_kit::{
  component::{switch::Switch, v_flex},
  *,
};
use ws_storage::Preferences;

impl SettingsWindow {
  /// A row with a switch that reads and writes one preference.
  fn switch_row(&self, id: &'static str, title: &'static str, description: &'static str, on: bool, set: fn(&mut Preferences, bool), cx: &App) -> Div {
    let store = self.store.clone();
    let switch = Switch::new(id).accessibility_label(title).checked(on).on_click(move |value, _, cx| {
      let value = *value;
      store.update(cx, move |preferences| set(preferences, value))
    });
    row(title, description, switch, &colors(cx))
  }

  /// Build the profile's general preferences controls.
  pub(super) fn general(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);
    let language = card(&palette, vec![row(tr("commonLanguage"), tr("generalTheLanguageOfTheInterfaceTexts"), self.language_control(cx), &palette)]);
    let notifications = card(
      &palette,
      vec![self.switch_row(
        "command-finished-notice",
        tr("generalCommandFinishedNotice"),
        tr("generalShowANotificationWhenACommand"),
        preferences.command_finished_notice,
        |preferences, value| preferences.command_finished_notice = value,
        cx,
      )],
    );
    let conversations = card(
      &palette,
      vec![self.switch_row(
        "archive-done-chats",
        tr("generalArchiveFinishedConversations"),
        tr("generalArchiveAConversationWhoseStatusIs"),
        preferences.archive_done_chats,
        |preferences, value| preferences.archive_done_chats = value,
        cx,
      )],
    );
    v_flex()
      .gap_8()
      .child(section(tr("commonLanguage"), language))
      .child(section(tr("commonNotifications"), notifications))
      .child(section(tr("generalConversations"), conversations))
  }

  /// Build the settings of new terminals: what their shell records and how much they keep.
  pub(super) fn terminal(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);
    let shell = card(
      &palette,
      vec![
        self.switch_row(
          "shell-integration",
          tr("generalShellIntegration"),
          tr("generalRecordWhereCommandsStartAndHow"),
          preferences.shell_integration,
          |preferences, value| preferences.shell_integration = value,
          cx,
        ),
        self.switch_row(
          "persistent-terminals",
          tr("generalKeepCommandsRunning"),
          tr("generalCommandsInNewTerminalsGoOn"),
          preferences.persistent_terminals,
          |preferences, value| preferences.persistent_terminals = value,
          cx,
        ),
      ],
    );
    let history =
      card(&palette, vec![row(tr("generalTerminalHistory"), tr("generalLinesEachNewTerminalKeepsTo"), self.scrollback_control(cx), &palette)]);
    v_flex().gap_8().child(section("Shell", shell)).child(section(tr("commonHistory"), history))
  }

  /// Build the saving and minimap settings of the editor.
  pub(super) fn editor(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);
    let files = card(
      &palette,
      vec![self.switch_row(
        "auto-save",
        tr("generalAutoSave"),
        tr("generalSaveEditedFilesAfterAShort"),
        preferences.auto_save,
        |preferences, value| preferences.auto_save = value,
        cx,
      )],
    );
    let display = card(
      &palette,
      vec![self.switch_row(
        "minimap",
        tr("generalMinimap"),
        tr("generalShowTheOverviewOfTheFile"),
        !preferences.hide_minimap,
        |preferences, value| preferences.hide_minimap = !value,
        cx,
      )],
    );
    v_flex().gap_8().child(section(tr("commonFiles2"), files)).child(section(tr("generalDisplay"), display))
  }

  /// Build the committing settings: the check of a message and what follows an assistant's turn.
  pub(super) fn commits(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);
    let messages = card(
      &palette,
      vec![self.switch_row(
        "conventional-commits",
        tr("commonConventionalCommits"),
        tr("generalRefuseACommitWhoseSubjectIs"),
        preferences.conventional_commits,
        |preferences, value| preferences.conventional_commits = value,
        cx,
      )],
    );
    let turns = card(
      &palette,
      vec![
        self.switch_row(
          "branch-after-turn",
          tr("generalCommitEachTurnToItsBranch"),
          tr("generalWhenAnAssistantFinishesATurn"),
          preferences.branch_after_turn,
          |preferences, value| preferences.branch_after_turn = value,
          cx,
        ),
        self.switch_row(
          "merge-after-turn",
          tr("generalMergeEachTurnByItself"),
          tr("generalAfterThatCommitPushTheBranch"),
          preferences.merge_after_turn,
          |preferences, value| preferences.merge_after_turn = value,
          cx,
        ),
      ],
    );
    v_flex().gap_8().child(section(tr("generalMessages"), messages)).child(section(tr("generalAfterEachTurn"), turns))
  }
}
