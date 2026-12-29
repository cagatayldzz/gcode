//! The card under a turn that was cut off: every connected account to take the work up with, and a question before it starts.

use super::*;
use crate::{
  account_names,
  agent_accounts::Key,
  assistants::enabled,
  chat::Chat,
  strings::{tr, trf},
};

/// The share of a limit from which its figure is shown as a warning.
const NEARLY_FULL: f64 = 0.9;

/// The card of one conversation. A view of its own, as the window knows the accounts and their limits.
pub(super) struct ResumeCard {
  pub(super) workspace: WeakEntity<Workspace>,
  pub(super) chat: WeakEntity<Chat>,
}

/// One account the work can go on with.
struct Choice {
  key: Key,
  icon: SharedString,
  title: SharedString,
  /// What is taken of its limits; empty while the assistant has not said.
  figures: SharedString,
  nearly_full: bool,
  /// Whether the conversation is on it now.
  current: bool,
}

// What the card asks the window for.
impl Workspace {
  /// Asks for the names and limits of every account, which the card shows.
  pub(super) fn read_account_figures(&mut self, cx: &mut Context<Self>) {
    self.read_account_names(cx);
    self.refresh_usage(cx);
  }

  /// Every account of every assistant that can hold the conversation.
  fn resume_choices(&self, chat: &Chat, cx: &App) -> Vec<Choice> {
    let preferences = &self.settings.read(cx).preferences.agents;
    let held = (&chat.conversation.assistant, &chat.conversation.account);
    let talking = enabled(preferences).into_iter().filter(|assistant| {
      !assistant.chat.is_empty()
        && ws_conversation::provider(&assistant.id).and_then(|provider| provider.protocol()).is_some()
        && !chat.assistants_off.contains(&assistant.id)
    });
    talking
      .flat_map(|assistant| {
        let labels = account_names::labels(preferences, &assistant.id, cx);
        let several = labels.len() > 1;
        let icon: SharedString = assistant.icon.clone().unwrap_or_else(|| "icons/sparkles.svg".to_string()).into();
        labels.into_iter().map(move |(account, label)| {
          let key: Key = (assistant.id.clone(), account);
          let limits = self.known_usage(&key, cx).limits;
          let windows = [("5h", limits.five_hours), ("1w", limits.week)];
          let figures = windows
            .iter()
            .filter_map(|(name, limit)| limit.map(|limit| format!("{name} {}%", (limit.used * 100.).round())))
            .collect::<Vec<_>>()
            .join(" \u{b7} ");
          Choice {
            current: (&key.0, &key.1) == held,
            icon: icon.clone(),
            title: if several { format!("{} \u{b7} {label}", assistant.name).into() } else { assistant.name.clone().into() },
            figures: figures.into(),
            nearly_full: windows.iter().any(|(_, limit)| limit.is_some_and(|limit| limit.used >= NEARLY_FULL)),
            key,
          }
        })
      })
      .collect()
  }

  /// Asks before the work goes on with `key`, since it spends that account's limit.
  fn ask_resume(&mut self, chat: WeakEntity<Chat>, key: Key, title: SharedString, window: &mut Window, cx: &mut Context<Self>) {
    let workspace = cx.weak_entity();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (workspace, chat, key) = (workspace.clone(), chat.clone(), key.clone());
      alert
        .centered_modal()
        .title(trf("resumeConfirmTitle", &[&title]))
        .description(tr("resumeConfirm"))
        .confirm()
        .ok_text(tr("commonContinue"))
        .on_ok(move |_, window, cx| {
          let (chat, key) = (chat.clone(), key.clone());
          let _ = workspace.update(cx, |this, cx| {
            // The choice is made first, so that the conversation moves to it before its next message.
            this.use_account(key.0, key.1, window, cx);
            let _ = chat.update(cx, |chat, cx| chat.resume_stopped(cx));
          });
          true
        })
    });
  }
}

impl Render for ResumeCard {
  /// The list of accounts; nothing once the window or the conversation is gone.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let (Some(workspace), Some(chat)) = (self.workspace.upgrade(), self.chat.upgrade()) else { return div() };
    let choices = workspace.read(cx).resume_choices(chat.read(cx), cx);
    let muted = cx.theme().muted_foreground;
    let warning = cx.theme().danger;
    let rows = choices.into_iter().map(|choice| {
      let id = SharedString::from(format!("resume-{}-{}", choice.key.0, choice.key.1.as_deref().unwrap_or("builtin")));
      let line = h_flex()
        .w_full()
        .gap_2()
        .items_center()
        .child(Icon::empty().path(choice.icon).size_4().flex_none())
        .child(div().min_w_0().truncate().child(choice.title.clone()))
        .children(choice.current.then(|| div().flex_none().text_color(muted).child(tr("resumeCurrent"))))
        .child(div().flex_1())
        .child(div().flex_none().text_color(if choice.nearly_full { warning } else { muted }).child(choice.figures));
      let (workspace, chat, key, title) = (self.workspace.clone(), self.chat.clone(), choice.key, choice.title);
      Button::new(id).outline().w_full().cursor_pointer().accessibility_label(title.clone()).child(line).on_click(move |_, window, cx| {
        let _ = workspace.update(cx, |this, cx| this.ask_resume(chat.clone(), key.clone(), title.clone(), window, cx));
      })
    });
    v_flex()
      .w_full()
      .gap_2()
      .p_3()
      .rounded_lg()
      .border_1()
      .border_color(crate::theme::colors(cx).border)
      .child(div().text_color(muted).child(tr("resumeTitle")))
      .children(rows)
  }
}
