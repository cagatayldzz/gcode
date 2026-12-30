//! The session of a conversation: its model, and the assistant and account it goes on with.

use super::*;
use crate::account_names;
use crate::assistants::{chosen, default_mode, enabled, Assistant};
use crate::strings::trf;
use ws_storage::AgentPreferences;

/// An assistant by name, with the account where it has more than one to be told apart.
fn selection_name(preferences: &AgentPreferences, assistant: &Assistant, account: &Option<String>, cx: &App) -> String {
  let labels = account_names::labels(preferences, &assistant.id, cx);
  let several = labels.len() > 1;
  match labels.into_iter().find(|(id, _)| several && id == account) {
    Some((_, label)) => format!("{} \u{b7} {label}", assistant.name),
    None => assistant.name.clone(),
  }
}

/// A count of tokens in thousands, without an empty decimal.
pub(super) fn thousands(tokens: u64) -> String {
  let text = format!("{:.1}", tokens as f64 / 1000.);
  format!("{}k", text.strip_suffix(".0").unwrap_or(&text))
}

impl Chat {
  /// The model button of the box, with the card that changes the model, its reasoning and its permissions.
  pub(super) fn model_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let options = self.options(cx)?;
    let (chat, opened) = (cx.entity(), cx.weak_entity());
    Some(options_button(
      "chat-model",
      options,
      self.options_open,
      move |open, _, cx| {
        let _ = opened.update(cx, |this, cx| {
          this.options_open = open;
          this.card = CardView::default();
          cx.notify();
        });
      },
      move |_, cx| {
        let on_action: OnAction = {
          let chat = chat.clone();
          Rc::new(move |action, _, cx| chat.update(cx, |this, cx| this.card_action(action, cx)))
        };
        chat.update(cx, |this, cx| this.options(cx).map_or_else(div, |options| options_card(&options, on_action, cx)))
      },
      cx,
    ))
  }

  /// What the card of the model offers, and what the next message will go with: every assistant that can hold a conversation, so
  /// that the work can be handed to another one, also while a turn runs.
  pub(super) fn options(&self, cx: &App) -> Option<Options> {
    // Before a move to another assistant the box already offers what that one takes, starting from its defaults.
    let next = self.next_selection(cx).map(|(next, _)| next).filter(|next| next.id != self.conversation.assistant);
    let moving = next.is_some();
    let own = self.assistant(cx).map(|own| own.as_ref().clone());
    let assistant = next.or_else(|| own.clone())?;
    let preferences = &self.settings.read(cx).preferences.agents;
    // What was picked and waits shows as chosen.
    let model = match self.picked.model.as_ref().filter(|(agent, _)| *agent == assistant.id) {
      Some((_, name)) => name.clone(),
      None => self.conversation.model.clone().filter(|_| !moving),
    };
    let effort = self.picked.effort.clone().unwrap_or_else(|| self.conversation.effort.clone().filter(|_| !moving));
    let mode = self.picked.mode.clone().unwrap_or_else(|| match moving {
      true => default_mode(&assistant, preferences).map(|at| assistant.modes[at].name.clone()),
      false => self.conversation.mode.clone(),
    });
    let talks = |one: &Assistant| {
      preferences.chat
        && !one.chat.is_empty()
        && ws_conversation::provider(&one.id).and_then(|provider| provider.protocol()).is_some()
        && !self.assistants_off.contains(&one.id)
    };
    // The conversation's own stays in the list also when it is no longer offered for new ones.
    let mut listed: Vec<Assistant> = enabled(preferences).into_iter().filter(talks).collect();
    for one in own.into_iter().chain([assistant.clone()]) {
      if !listed.iter().any(|listed| listed.id == one.id) {
        listed.push(one);
      }
    }
    Some(Options {
      current: assistant.id.clone(),
      // The saved name as the list writes it, so that its row is the checked one.
      model: model.map(|name| named(&assistant.models, &name).map_or_else(|| name.clone(), |at| assistant.models[at].name.clone())),
      effort,
      mode,
      // The reported name is of the model that answered, which says nothing about another choice.
      reported: if moving || self.picked.model.is_some() { String::new() } else { model_name(&self.conversation.reported_model) },
      favorites: preferences.favorites.clone(),
      search: self.model_search.clone(),
      view: self.card.clone(),
      can_add: false,
      efforts: assistant.efforts,
      modes: assistant.modes,
      agents: listed.into_iter().map(|one| AgentModels { id: one.id, name: one.name, icon: one.icon, models: one.models }).collect(),
    })
  }

  /// Where the next message goes when that is not where the conversation is: the assistant and account chosen for the app, as long
  /// as they can hold a conversation in this project. A running turn stays where it is until it ends; this tells where what follows goes.
  pub(crate) fn next_selection(&self, cx: &App) -> Option<(Assistant, Option<String>)> {
    let preferences = &self.settings.read(cx).preferences.agents;
    // One held with an assistant this build does not know stays as it is, and starting it says what is wrong.
    if !preferences.chat || self.assistant(cx).is_none() {
      return None;
    }
    let (assistant, account) = chosen(preferences)?;
    // One started on its own assistant stays there until the user chooses something else for the app.
    if self.conversation.kept_from.as_ref().is_some_and(|(id, own)| *id == assistant.id && *own == account) {
      return None;
    }
    let talks = !assistant.chat.is_empty() && ws_conversation::provider(&assistant.id).and_then(|provider| provider.protocol()).is_some();
    let there = assistant.id == self.conversation.assistant && account == self.conversation.account;
    (talks && !there && !self.assistants_off.contains(&assistant.id)).then_some((assistant, account))
  }

  /// Moves the conversation to the assistant and account chosen for the app, when it is on others. Only something the user does
  /// calls this: what the app sends by itself stays where the conversation is.
  pub(crate) fn adopt_selection(&mut self, cx: &mut Context<Self>) {
    // A running turn is never moved.
    if self.conversation.working {
      return;
    }
    let Some((assistant, account)) = self.next_selection(cx) else { return };
    let preferences = &self.settings.read(cx).preferences.agents;
    let mode = default_mode(&assistant, preferences).map(|at| assistant.modes[at].name.clone());
    let notice = trf("sessionContinuedOn", &[&selection_name(preferences, &assistant, &account, cx)]);
    // The running process belongs to the old one, and so do the commands it listed.
    self.end_process();
    self._idle = None;
    self.commands.clear();
    self.conversation.hand_to(&assistant.id, account, mode, notice);
    // It follows the app's choice from here on.
    self.conversation.kept_from = None;
    self.changed(cx);
  }

  /// Lets a conversation that kept its own assistant and account follow the app's choice with its next message.
  pub(crate) fn release_choice(&mut self, cx: &mut Context<Self>) {
    if self.conversation.kept_from.take().is_some() {
      self.changed(cx);
    }
  }

  /// The mark under the message box that says the next message goes elsewhere, shown only when that changes. The words are in its
  /// tooltip, so that the row stays short.
  pub(super) fn continues_on(&self, cx: &App) -> Option<AnyElement> {
    let (assistant, account) = self.next_selection(cx)?;
    let text =
      SharedString::from(trf("sessionContinuesOn", &[&selection_name(&self.settings.read(cx).preferences.agents, &assistant, &account, cx)]));
    Some(
      div()
        .id("chat-continues")
        .test_support()
        // The icon alone says nothing to assistive technology, so the words are also its value.
        .aria_value(text.clone())
        .flex_none()
        .child(Icon::new(IconName::ArrowRight).size_4().text_color(cx.theme().muted_foreground))
        .tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
        .into_any_element(),
    )
  }
}
