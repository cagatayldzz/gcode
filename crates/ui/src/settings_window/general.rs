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
    let language = card(
      &palette,
      vec![row(
        tr("Language"),
        tr("The language of the interface. Texts without a translation stay English; a few change only after a restart."),
        self.language_control(cx),
        &palette,
      )],
    );
    let notifications = card(
      &palette,
      vec![self.switch_row(
        "command-finished-notice",
        tr("Command finished notice"),
        tr("Show a notification when a command that ran for more than 10 seconds finishes while you are looking elsewhere."),
        preferences.command_finished_notice,
        |preferences, value| preferences.command_finished_notice = value,
        cx,
      )],
    );
    let conversations = card(
      &palette,
      vec![self.switch_row(
        "archive-done-chats",
        tr("Archive finished conversations"),
        tr("Archive a conversation whose status is Done after an hour without activity. Pinned conversations and the one on screen stay."),
        preferences.archive_done_chats,
        |preferences, value| preferences.archive_done_chats = value,
        cx,
      )],
    );
    v_flex()
      .gap_8()
      .child(section(tr("Language"), language))
      .child(section(tr("Notifications"), notifications))
      .child(section(tr("Conversations"), conversations))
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
          tr("Shell integration"),
          tr("Record where commands start and how they end in new zsh and bash terminals."),
          preferences.shell_integration,
          |preferences, value| preferences.shell_integration = value,
          cx,
        ),
        self.switch_row(
          "persistent-terminals",
          tr("Keep commands running"),
          tr("Commands in new terminals go on while the app is closed or restarts, and are shown again when you return. macOS only."),
          preferences.persistent_terminals,
          |preferences, value| preferences.persistent_terminals = value,
          cx,
        ),
      ],
    );
    let history = card(
      &palette,
      vec![row(tr("Terminal history"), tr("Lines each new terminal keeps to scroll back to."), self.scrollback_control(cx), &palette)],
    );
    v_flex().gap_8().child(section("Shell", shell)).child(section(tr("History"), history))
  }

  /// Build the saving and minimap settings of the editor.
  pub(super) fn editor(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);
    let files = card(
      &palette,
      vec![self.switch_row(
        "auto-save",
        tr("Auto Save"),
        tr("Save edited files after a short pause in typing."),
        preferences.auto_save,
        |preferences, value| preferences.auto_save = value,
        cx,
      )],
    );
    let display = card(
      &palette,
      vec![self.switch_row(
        "minimap",
        tr("Minimap"),
        tr("Show the overview of the file at the right edge of the editor."),
        !preferences.hide_minimap,
        |preferences, value| preferences.hide_minimap = !value,
        cx,
      )],
    );
    v_flex().gap_8().child(section(tr("Files"), files)).child(section(tr("Display"), display))
  }

  /// Build the committing settings: the check of a message and what follows an assistant's turn.
  pub(super) fn commits(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);
    let messages = card(
      &palette,
      vec![self.switch_row(
        "conventional-commits",
        tr("Conventional Commits"),
        tr("Refuse a commit whose subject is not type(scope): description."),
        preferences.conventional_commits,
        |preferences, value| preferences.conventional_commits = value,
        cx,
      )],
    );
    let turns = card(
      &palette,
      vec![self.switch_row(
        "branch-after-turn",
        tr("Commit each turn to its branch"),
        tr("When an assistant finishes a turn, commit the files it changed to the conversation's own branch. From a file that other conversations change too, only its own lines are taken. With an API key the changes are sent to your commit message service; without one the message names the changed files. Changes that may hold a secret or cannot be told apart wait for your review. Nothing is merged or pushed unless the next switch is on."),
        preferences.branch_after_turn,
        |preferences, value| preferences.branch_after_turn = value,
        cx,
      ),
      self.switch_row(
        "merge-after-turn",
        tr("Merge each turn by itself"),
        tr("After that commit, push the branch, open its pull request and merge it without asking or waiting for checks, then bring the checked-out base forward. Files shared with other conversations are merged along. You are asked only about a possible secret, or conflicts the assistant could not fix. Needs the switch above."),
        preferences.merge_after_turn,
        |preferences, value| preferences.merge_after_turn = value,
        cx,
      )],
    );
    v_flex().gap_8().child(section(tr("Messages"), messages)).child(section(tr("After each turn"), turns))
  }
}
