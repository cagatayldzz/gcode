//! An account is close to its 5-hour limit, or has used a limit up: the conversations it can no longer serve well are held, and
//! the user chooses between going on with it and moving them to another account, or to another assistant where there is no
//! other account.

use super::{
  system_alert::{chat_tag, notify_system},
  *,
};
use crate::{
  account_names,
  agent_accounts::Key,
  assistants::{enabled, Assistant},
  chat::Chat,
  strings::trf,
};
use std::time::{SystemTime, UNIX_EPOCH};

/// The share of the 5-hour limit from which the user is asked.
const WARN_AT: f64 = 0.9;

/// The share the usage has to fall under before the same account is warned about again, so that two readings which differ a
/// little around [`WARN_AT`] do not ask twice.
const WARN_AGAIN_UNDER: f64 = 0.85;

/// Tells the notification of one account apart from those of others.
struct LimitAlert;

/// Where the stopped conversations can move to.
struct Target {
  key: Key,
  label: String,
}

// Watching the chosen account and acting on the user's choice.
impl Workspace {
  /// Looks at the 5-hour usage of the chosen account and, once per filling up, stops its running conversations and asks.
  /// Called whenever a new figure arrives.
  pub(super) fn check_account_limit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(key) = self.global_account(cx) else { return };
    let used = self.known_usage(&key, cx).limits.five_hours.map(|limit| limit.used);
    let Some(used) = used.filter(|used| *used >= WARN_AT) else {
      // No figure means the window started over, or nothing is known yet.
      if used.is_none_or(|used| used < WARN_AGAIN_UNDER) {
        self.limit_warned.remove(&key);
      }
      return;
    };
    if !self.limit_warned.insert(key.clone()) {
      return;
    }
    // Only conversations on this account spend it; those on others run on.
    let stopped = self
      .chats
      .iter()
      .filter(|chat| {
        let conversation = &chat.read(cx).conversation;
        conversation.assistant == key.0 && conversation.account == key.1
      })
      .cloned()
      .collect::<Vec<_>>()
      .into_iter()
      .filter(|chat| chat.update(cx, |chat, cx| chat.pause_for_limit(cx)))
      .count();
    let percent = (used * 100.).round();
    let message = trf("limitAlertMessage", &[&self.account_title(&key, cx), &percent, &stopped]);
    // The warning is about the account, not one conversation, and comes once per filling up already.
    if !window.is_window_active() {
      notify_system(format!("limit/{}", account_slug(&key)), message.clone(), cx);
    }
    self.ask_about_limit(key, message.into(), "limitAlertContinue", window, cx);
  }

  /// A turn of `chat` ended on a used up limit: asks where its unfinished work goes on. Every such turn asks in the window, also
  /// after the user chose to stay at the warning; the conversations of one account share one question. The system is told only
  /// once until the limit starts over, so that each retry does not raise another banner.
  pub(super) fn tell_limit_reached(&mut self, chat: &Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    let conversation = &chat.read(cx).conversation;
    let key: Key = (conversation.assistant.clone(), conversation.account.clone());
    let tag = chat_tag(&conversation.id);
    let resets_at = conversation.limits.five_hours.map(|limit| limit.resets_at);
    let waiting = self
      .chats
      .iter()
      .filter(|chat| {
        let chat = chat.read(cx);
        chat.waits_for_limit() && chat.conversation.assistant == key.0 && chat.conversation.account == key.1
      })
      .count();
    let message = trf("limitAlertReached", &[&self.account_title(&key, cx), &waiting]);
    if !window.is_window_active() {
      let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
      if self.limit_quiet.announce(key.clone(), resets_at, now) {
        notify_system(tag, message.clone(), cx);
      }
    }
    self.ask_about_limit(key, message.into(), "limitAlertRetry", window, cx);
  }

  /// Shows the question about `key`, in place of an earlier one about it. `stay` labels the choice that moves nothing.
  fn ask_about_limit(&mut self, key: Key, message: SharedString, stay: &'static str, window: &mut Window, cx: &mut Context<Self>) {
    // The choices are shown with their names and figures.
    self.read_account_names(cx);
    self.refresh_usage(cx);
    let workspace = cx.entity();
    let id = SharedString::from(account_slug(&key));
    let notification = Notification::warning(message)
      .id1::<LimitAlert>(id)
      // It waits for an answer.
      .autohide(false)
      // Built each time it is drawn, as names and figures arrive after it is shown.
      .content(move |_, _, cx| {
        let targets = workspace.update(cx, |this, cx| this.limit_targets(&key, cx));
        limit_choices(&workspace, targets, stay, cx).into_any_element()
      });
    window.push_notification(notification, cx);
  }

  /// An account by the assistant's name and, where there are several, its own.
  fn account_title(&self, key: &Key, cx: &App) -> String {
    let preferences = &self.settings.read(cx).preferences.agents;
    let Some(assistant) = enabled(preferences).into_iter().find(|assistant| assistant.id == key.0) else { return key.0.clone() };
    let labels = account_names::labels(preferences, &assistant.id, cx);
    let several = labels.len() > 1;
    match labels.into_iter().find(|(id, _)| several && *id == key.1) {
      Some((_, label)) => format!("{} \u{b7} {label}", assistant.name),
      None => assistant.name,
    }
  }

  /// The accounts with room left to move to: the other accounts of the same assistant, and only when there is none, those of
  /// the other assistants that can hold a conversation.
  fn limit_targets(&self, full: &Key, cx: &App) -> Vec<Target> {
    let preferences = &self.settings.read(cx).preferences.agents;
    let talks = |assistant: &Assistant| {
      !assistant.chat.is_empty() && ws_conversation::provider(&assistant.id).and_then(|provider| provider.protocol()).is_some()
    };
    let (same, others): (Vec<Assistant>, Vec<Assistant>) = enabled(preferences).into_iter().partition(|assistant| assistant.id == full.0);
    let targets = |assistants: Vec<Assistant>| -> Vec<Target> {
      let accounts = assistants.into_iter().filter(talks).flat_map(|assistant| {
        account_names::labels(preferences, &assistant.id, cx).into_iter().map(move |(account, _)| (assistant.id.clone(), account))
      });
      accounts
        .filter(|key| key != full)
        .filter_map(|key| {
          let limits = self.known_usage(&key, cx).limits;
          let used = limits.five_hours.map(|limit| limit.used);
          if used.is_some_and(|used| used >= WARN_AT) || limits.week.is_some_and(|limit| limit.used >= 1.) {
            return None;
          }
          let title = self.account_title(&key, cx);
          let label = used.map_or_else(|| title.clone(), |used| format!("{title} ({}%)", (used * 100.).round()));
          Some(Target { key, label })
        })
        .collect()
    };
    let own = targets(same);
    if own.is_empty() {
      targets(others)
    } else {
      own
    }
  }

  /// Goes on with the stopped conversations, moving them to `target` first when one was chosen.
  fn go_on_after_limit(&mut self, target: Option<Key>, window: &mut Window, cx: &mut Context<Self>) {
    if let Some((agent, account)) = target {
      self.use_account(agent, account, window, cx);
    }
    for chat in self.chats.clone() {
      chat.update(cx, |chat, cx| chat.resume_after_limit(cx));
    }
  }
}

/// An account as one piece of text, for the identity of what is shown about it.
fn account_slug(key: &Key) -> String {
  format!("{}/{}", key.0, key.1.as_deref().unwrap_or_default())
}

/// The buttons of the question: one for each account to move to, and one to stay.
fn limit_choices(workspace: &Entity<Workspace>, targets: Vec<Target>, stay: &str, cx: &mut Context<Notification>) -> Div {
  let mut buttons = Vec::new();
  for target in targets {
    let id = SharedString::from(format!("limit-switch-{}-{}", target.key.0, target.key.1.as_deref().unwrap_or("builtin")));
    let button = Button::new(id).small().primary().label(trf("limitAlertSwitch", &[&target.label]));
    buttons.push((button, Some(target.key)));
  }
  buttons.push((Button::new("limit-continue").small().outline().label(tr(stay)), None));
  let buttons: Vec<Button> = buttons
    .into_iter()
    .map(|(button, target)| {
      let workspace = workspace.clone();
      // Choosing answers the warning, so it goes away with the choice.
      button.cursor_pointer().on_click(cx.listener(move |note, _, window, cx| {
        workspace.update(cx, |this, cx| this.go_on_after_limit(target.clone(), window, cx));
        note.dismiss(window, cx);
      }))
    })
    .collect();
  v_flex().pt_2().gap_1().children(buttons)
}
