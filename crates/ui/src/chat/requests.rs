//! What waits for the user: permissions, the assistant's questions and its plan.

use super::*;
use crate::strings::{tr, trf};

impl Chat {
  /// Picks an option of a question; a question that takes one drops the earlier pick.
  pub(super) fn pick(&mut self, id: &str, question: usize, option: usize, several: bool, cx: &mut Context<Self>) {
    let pick = (id.to_string(), question, option);
    if !self.picks.remove(&pick) {
      if !several {
        self.picks.retain(|(request, asked, _)| request != id || *asked != question);
      }
      self.picks.insert(pick);
    }
    cx.notify();
  }

  /// Sends the answers to the questions of a request: the picked options, or `words` for a question without a pick.
  pub(super) fn send_answers(&mut self, id: &str, words: Option<&str>, cx: &mut Context<Self>) {
    let Some(at) = self.conversation.waiting.iter().position(|request| request.id == id) else { return };
    let answers: Vec<(String, String)> = questions_of(&self.conversation.waiting[at])
      .into_iter()
      .enumerate()
      .filter_map(|(asked, question)| {
        let picked: Vec<String> = question
          .options
          .into_iter()
          .enumerate()
          .filter(|(option, _)| self.picks.contains(&(id.to_string(), asked, *option)))
          .map(|(_, (label, _))| label)
          .collect();
        let answer = if picked.is_empty() { words.map(str::to_string) } else { Some(picked.join(", ")) };
        answer.map(|answer| (question.text, answer))
      })
      .collect();
    let request = self.conversation.waiting.remove(at);
    self.picks.retain(|(picked, ..)| picked != id);
    self.write(&self.protocol().answers_line(&request, &answers), cx);
    self.changed(cx);
  }

  /// Takes what was written as the answer to a waiting question, if there is one.
  pub(super) fn answer_in_words(&mut self, words: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
    let asked = self.conversation.waiting.iter().find(|request| request.tool == QUESTION_TOOL).map(|request| request.id.clone());
    let Some(id) = asked.filter(|_| !words.is_empty()) else { return false };
    self.send_answers(&id, Some(words), cx);
    // The answer takes the words only: what is attached keeps waiting, although its marks leave with the text.
    self.marked.clear();
    self.input.update(cx, |input, cx| input.set_value("", window, cx));
    true
  }

  /// Lets the assistant carry out its plan; the conversation leaves plan mode, so that a later message does not return to it.
  pub(super) fn approve_plan(&mut self, id: &str, cx: &mut Context<Self>) {
    if self.conversation.mode.as_deref() == Some("Plan") {
      self.conversation.mode = None;
    }
    self.answer(id, true, cx);
  }

  /// What waits for the user: a question with its options, a plan to approve, or a tool that asks for permission.
  pub(super) fn render_requests(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
    let waiting = self.conversation.waiting.iter();
    waiting
      .map(|request| match request.tool.as_str() {
        QUESTION_TOOL => self.render_question(request, cx),
        PLAN_TOOL => self.render_plan(request, cx),
        _ => self.render_permission(request, cx),
      })
      .collect()
  }

  /// The frame every request is shown in.
  pub(super) fn request_card(cx: &App) -> Div {
    v_flex().gap_2().p_3().rounded_md().border_1().border_color(colors(cx).border)
  }

  /// A tool waiting for permission: what it wants to run, and under a line the choice to refuse it, to allow the tool from now on
  /// in this conversation, or to allow it this once.
  pub(super) fn render_permission(&self, request: &Request, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let (allow, deny, always) = (request.id.clone(), request.id.clone(), request.id.clone());
    let tool = request.tool.as_str();
    // A command is shown whole, as it will run; other tools by their summary.
    let (icon, asks, wanted) = match tool {
      "Bash" => ("icons/terminal.svg", tr("requestsWantsToRunACommand"), request.input.get("command").and_then(|command| command.as_str())),
      "Edit" | "Write" | "NotebookEdit" => ("icons/file-pen-line.svg", tr("requestsWantsToChangeAFile"), None),
      "Read" => ("icons/file-text.svg", tr("requestsWantsToReadAFile"), None),
      "WebFetch" | "WebSearch" => ("icons/globe.svg", tr("requestsWantsToUseTheWeb"), None),
      _ => ("icons/shield.svg", tr("requestsWantsToUseATool"), None),
    };
    let wanted = wanted.unwrap_or(&request.summary).to_string();
    let name = self.assistant(cx).map_or_else(|| tr("requestsTheAssistant").to_string(), |assistant| assistant.name);
    v_flex()
      .rounded_md()
      .border_1()
      .border_color(palette.border)
      .overflow_hidden()
      .child(
        h_flex()
          .px_3()
          .pt_3()
          .gap_2p5()
          .items_center()
          .child(
            div()
              .size_8()
              .flex()
              .flex_none()
              .items_center()
              .justify_center()
              .rounded_md()
              .bg(cx.theme().warning.opacity(0.14))
              .child(Icon::empty().path(icon).size_4().text_color(cx.theme().warning)),
          )
          .child(
            v_flex()
              .min_w_0()
              .child(div().font_weight(FontWeight::SEMIBOLD).child(trf("requestsAllowTool", &[&tool])))
              .child(div().text_xs().text_color(muted).child(trf("requestsNameAsks", &[&name, &asks]))),
          ),
      )
      .child(
        div().p_3().child(
          div()
            .id(SharedString::from(format!("chat-wanted-{}", request.id)))
            .max_h(rems(10.))
            .overflow_y_scroll()
            .px_2p5()
            .py_2()
            .rounded_md()
            .bg(crate::theme::raised(palette.surface_alt, cx))
            .font_family(cx.theme().mono_font_family.clone())
            .text_size(FONT_SIZE_SM)
            .child(wanted),
        ),
      )
      .child(
        h_flex()
          .px_3()
          .py_2()
          .gap_2()
          .items_center()
          .border_t_1()
          .border_color(palette.border)
          .child(
            Button::new(SharedString::from(format!("chat-deny-{}", request.id)))
              .small()
              .ghost()
              .label(tr("requestsDeny"))
              .on_click(cx.listener(move |this, _, _, cx| this.answer(&deny, false, cx))),
          )
          .child(div().flex_1())
          .child(
            Button::new(SharedString::from(format!("chat-always-{}", request.id)))
              .small()
              .outline()
              .label(tr("requestsAlwaysAllow"))
              .tooltip(trf("requestsToolRunsWithoutAskingForThe", &[&tool]))
              .on_click(cx.listener(move |this, _, _, cx| this.allow_always(&always, cx))),
          )
          .child(
            Button::new(SharedString::from(format!("chat-allow-{}", request.id)))
              .small()
              .primary()
              .label(tr("requestsAllowOnce"))
              .on_click(cx.listener(move |this, _, _, cx| this.answer(&allow, true, cx))),
          ),
      )
      .into_any_element()
  }

  /// The questions of the assistant, each with its options; an answer of one's own is written in the message box.
  pub(super) fn render_question(&self, request: &Request, cx: &mut Context<Self>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let questions = questions_of(request);
    let answered = (0..questions.len()).all(|asked| self.picks.iter().any(|(id, question, _)| id == &request.id && *question == asked));
    let (send, skip) = (request.id.clone(), request.id.clone());
    let blocks = questions.into_iter().enumerate().map(|(asked, question)| {
      let several = question.several;
      let options = question.options.into_iter().enumerate().map(|(option, (label, description))| {
        let picked = self.picks.contains(&(request.id.clone(), asked, option));
        let id = request.id.clone();
        Button::new(SharedString::from(format!("chat-option-{}-{asked}-{option}", request.id)))
          .outline()
          .h_auto()
          .w_full()
          .py_1p5()
          .selected(picked)
          .child(
            v_flex()
              .w_full()
              .items_start()
              .child(Label::new(label).font_weight(FontWeight::MEDIUM))
              .child(div().text_xs().text_color(muted).child(description)),
          )
          .on_click(cx.listener(move |this, _, _, cx| this.pick(&id, asked, option, several, cx)))
      });
      v_flex().gap_1p5().child(Label::new(question.text).font_weight(FontWeight::SEMIBOLD)).children(options)
    });
    Self::request_card(cx)
      .gap_3()
      .children(blocks)
      .child(
        h_flex()
          .gap_2()
          .items_center()
          .child(div().flex_1().text_xs().text_color(muted).child(tr("requestsOrWriteYourOwnAnswerBelow")))
          .child(
            Button::new(SharedString::from(format!("chat-skip-{}", request.id)))
              .small()
              .outline()
              .label(tr("commonSkip"))
              .on_click(cx.listener(move |this, _, _, cx| this.answer(&skip, false, cx))),
          )
          .child(
            Button::new(SharedString::from(format!("chat-answer-{}", request.id)))
              .small()
              .primary()
              .label(tr("requestsAnswer"))
              .disabled(!answered)
              .on_click(cx.listener(move |this, _, _, cx| this.send_answers(&send, None, cx))),
          ),
      )
      .into_any_element()
  }

  /// The plan the assistant wrote in plan mode, to approve or to send back.
  pub(super) fn render_plan(&self, request: &Request, cx: &mut Context<Self>) -> AnyElement {
    let plan = request.input.get("plan").and_then(|plan| plan.as_str()).unwrap_or_default().to_string();
    let (approve, keep) = (request.id.clone(), request.id.clone());
    Self::request_card(cx)
      .child(Label::new(tr("requestsReadyToCode")).font_weight(FontWeight::SEMIBOLD))
      .child(div().child(plan))
      .child(
        h_flex()
          .gap_2()
          .justify_end()
          .child(
            Button::new(SharedString::from(format!("chat-plan-keep-{}", request.id)))
              .small()
              .outline()
              .label(tr("requestsKeepPlanning"))
              .on_click(cx.listener(move |this, _, _, cx| this.answer(&keep, false, cx))),
          )
          .child(
            Button::new(SharedString::from(format!("chat-plan-approve-{}", request.id)))
              .small()
              .primary()
              .label(tr("requestsApprovePlan"))
              .on_click(cx.listener(move |this, _, _, cx| this.approve_plan(&approve, cx))),
          ),
      )
      .into_any_element()
  }
}
