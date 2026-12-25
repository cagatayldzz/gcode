//! The card of the session: the model and how full the context is.

use super::*;
use crate::account_names;
use crate::components::icon_tile;
use crate::strings::{tr, trf};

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

  /// What the card of the model offers and what the conversation has chosen in it.
  pub(super) fn options(&self, cx: &App) -> Option<Options> {
    let assistant = self.assistant(cx)?;
    Some(Options {
      current: assistant.id.clone(),
      // The saved name as the list writes it, so that its row is the checked one.
      model: self
        .conversation
        .model
        .as_ref()
        .map(|name| named(&assistant.models, name).map_or_else(|| name.clone(), |at| assistant.models[at].name.clone())),
      effort: self.conversation.effort.clone(),
      mode: self.conversation.mode.clone(),
      reported: model_name(&self.conversation.reported_model),
      locked: self.conversation.working,
      favorites: self.settings.read(cx).preferences.agents.favorites.clone(),
      search: self.model_search.clone(),
      view: self.card.clone(),
      can_add: false,
      efforts: assistant.efforts,
      modes: assistant.modes,
      agents: vec![AgentModels { id: assistant.id, name: assistant.name, icon: assistant.icon, models: assistant.models }],
    })
  }

  /// One line of the session card: what is measured, how full it is and the figure; the rest is told under the pointer.
  pub(super) fn meter(id: &'static str, title: &'static str, percent: u64, tint: Hsla, detail: String, cx: &App) -> Stateful<Div> {
    let muted = cx.theme().muted_foreground;
    h_flex()
      .id(SharedString::from(format!("{id}-row")))
      .gap_2()
      .items_center()
      .text_size(FONT_SIZE_SM)
      .child(div().w_16().flex_none().text_color(muted).child(title))
      .child(div().flex_1().min_w_0().child(Progress::new(id).value(percent as f32).color(tint).xsmall()))
      .child(h_flex().w_9().flex_none().justify_end().child(format!("{percent}%")))
      .tooltip(move |window, cx| Tooltip::new(detail.clone()).build(window, cx))
  }

  /// The color of a meter, which warms up as the room runs out.
  pub(super) fn meter_tint(percent: u64, cx: &App) -> Hsla {
    match percent {
      90.. => cx.theme().danger,
      70.. => cx.theme().warning,
      _ => cx.theme().primary,
    }
  }

  /// The account the conversation runs on, when its assistant has more than one to be told apart.
  fn account_label(&self, cx: &App) -> Option<SharedString> {
    let agents = &self.settings.read(cx).preferences.agents;
    let labels = account_names::labels(agents, &self.conversation.assistant, cx);
    let several = labels.len() > 1;
    labels.into_iter().find(|(id, _)| several && *id == self.conversation.account).map(|(_, label)| label.into())
  }

  /// Who the conversation is with, on which account and model, and the room left in the context.
  pub(crate) fn render_session_card(&self, cx: &mut Context<Self>) -> Div {
    let muted = cx.theme().muted_foreground;
    let (used, window) = (self.conversation.context_used, self.conversation.context_window);
    let name = self.assistant(cx).map_or_else(|| tr("sessionAssistant").to_string(), |assistant| assistant.name);
    // The assistant's own logo, in its accent color; a generic mark when it has none.
    let logo = self.assistant(cx).and_then(|assistant| assistant.icon).unwrap_or_else(|| "icons/sparkles.svg".to_string());
    let model = self.conversation.reported_model.as_str();
    // Who answers, and under the name which model and how much of its context is taken.
    let taken = (window > 0).then(|| trf("commonOf", &[&thousands(used), &thousands(window)]));
    let under: Vec<String> = [Some(model_name(model)).filter(|model| !model.is_empty()), taken].into_iter().flatten().collect();
    let tint = cx.theme().warning;
    let head = h_flex().gap_2p5().items_center().child(icon_tile(logo, Some(tint), &colors(cx))).child(
      v_flex()
        .min_w_0()
        .child(
          h_flex()
            .gap_1p5()
            .child(div().flex_none().font_weight(FontWeight::SEMIBOLD).child(name))
            // The row over the list of conversations shows the global choice, so this is where the account of this one is told.
            .children(self.account_label(cx).map(|account| {
              // A plain element is seen by the headless tests only when it says so.
              div()
                .id("session-account")
                .test_support()
                .aria_value(account.clone())
                .min_w_0()
                .truncate()
                .text_size(FONT_SIZE_SM)
                .text_color(muted)
                .child(account)
            })),
        )
        .child(div().truncate().text_size(FONT_SIZE_SM).text_color(muted).child(under.join(" · "))),
    );
    let context = (window > 0).then(|| {
      let percent = (used.saturating_mul(100) / window).min(100);
      let detail = trf("sessionTokensLeft", &[&thousands(window.saturating_sub(used))]);
      Self::meter("context-used", tr("sessionContext"), percent, Self::meter_tint(percent, cx), detail, cx)
    });
    v_flex().w_full().p_3().gap_2().child(head).children(context)
  }
}
