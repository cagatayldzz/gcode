//! The card of the session: the model, how full the context is and what the plan allows.

use super::*;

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
      .child(div().flex_1().min_w_0().child(Progress::new(id).value(percent as f32).color(tint)))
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

  /// The pill at the right of the header: how full the context is, opening to the card about the session.
  pub(super) fn render_session(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let (used, window) = (self.conversation.context_used, self.conversation.context_window);
    let limits = self.conversation.limits;
    // The context is the figure shown; before it is known, the usage of the account stands in.
    let percent = match (window, limits.week.or(limits.five_hours)) {
      (0, None) => None,
      (0, Some(limit)) => Some((limit.used * 100.).round() as u64),
      _ => Some((used.saturating_mul(100) / window).min(100)),
    };
    let muted = cx.theme().muted_foreground;
    let arrow = if self.summary_open { "icons/chevron-up.svg" } else { "icons/chevron-down.svg" };
    let trigger = Button::new("chat-context-button").ghost().h_6().rounded_md().px_2().cursor_pointer().child(
      h_flex()
        .gap_2()
        .items_center()
        // Before anything is known the figure is left out, but the button stays: it still opens the details.
        .children(percent.map(|percent| {
          h_flex()
            .gap_1p5()
            .items_center()
            .child(div().w_8().child(Progress::new("chat-context-bar").value(percent as f32).color(Self::meter_tint(percent, cx))))
            .child(div().text_size(FONT_SIZE_SM).font_weight(FontWeight::SEMIBOLD).child(format!("{percent}%")))
        }))
        .when(percent.is_none(), |row| row.child(Icon::empty().path("icons/monitor.svg").size_4().text_color(muted)))
        .child(Icon::empty().path(arrow).size_3p5().text_color(muted)),
    );
    // The figure opens and closes the thread details at the right, which hold the session and the context.
    Some(
      trigger
        .selected(self.summary_open)
        .tooltip("Toggle thread details")
        .on_click(cx.listener(|this, _, _, cx| {
          this.summary_open = !this.summary_open;
          cx.notify();
        }))
        .into_any_element(),
    )
  }

  /// Who the conversation is with and on which branch, the room left in the context and the account's usage windows.
  pub(crate) fn render_session_card(&self, cx: &mut Context<Self>) -> Div {
    let muted = cx.theme().muted_foreground;
    let mono = cx.theme().mono_font_family.clone();
    let (used, window) = (self.conversation.context_used, self.conversation.context_window);
    let limits = self.conversation.limits;
    let name = self.assistant(cx).map_or_else(|| "Assistant".to_string(), |assistant| assistant.name);
    // The assistant's own logo, in its accent color; a generic mark when it has none.
    let logo = self.assistant(cx).and_then(|assistant| assistant.icon).unwrap_or_else(|| "icons/sparkles.svg".to_string());
    let spark = || Icon::empty().path(logo.clone()).size_4().flex_none().text_color(cx.theme().warning);
    let model = self.conversation.reported_model.as_str();
    // Who answers, with which model; how much of the context is taken stands at the right.
    let head = h_flex()
      .gap_2()
      .items_center()
      .child(spark())
      .child(div().flex_none().font_weight(FontWeight::SEMIBOLD).child(name))
      .child(div().flex_1().min_w_0().truncate().text_size(FONT_SIZE_SM).text_color(muted).child(model_name(model)))
      .when(window > 0, |row| {
        row.child(div().flex_none().font_family(mono.clone()).text_xs().text_color(muted).child(format!(
          "{} / {}",
          thousands(used),
          thousands(window)
        )))
      });
    let context = (window > 0).then(|| {
      let percent = (used.saturating_mul(100) / window).min(100);
      let detail = format!("{} tokens left", thousands(window.saturating_sub(used)));
      Self::meter("context-used", "Context", percent, Self::meter_tint(percent, cx), detail, cx)
    });
    let usage =
      [("usage-five-hours", "5 hours", limits.five_hours), ("usage-week", "Week", limits.week)].into_iter().filter_map(|(id, title, limit)| {
        let limit = limit?;
        let percent = (limit.used * 100.).round() as u64;
        Some(Self::meter(id, title, percent, Self::meter_tint(percent, cx), remaining(limit.resets_at), cx))
      });
    v_flex().w_full().px_3().py_2p5().gap_1p5().child(head).children(context).children(usage)
  }
}
