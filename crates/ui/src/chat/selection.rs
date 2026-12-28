//! What can be done with text selected in an answer: a bar with *Cite* at the pointer, then a card for an optional comment. The
//! quotes wait above the message box and go with the next message.

use super::{cite::Cite, Chat};
use crate::strings::tr;
use crate::theme::{colors, FONT_SIZE_SM};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Escape, Textarea},
    v_flex, ActiveTheme as _, Icon, IconName, Sizable as _,
  },
  prelude::*,
  *,
};

/// The comment being written for a quote.
pub(super) struct Commenting {
  quote: String,
  /// Where the card is shown, in the window.
  at: Point<Pixels>,
  /// The waiting quote being changed; `None` adds a new one.
  editing: Option<usize>,
}

impl Chat {
  /// Opens the comment card for `quote`, with the keyboard in it.
  fn comment_on(&mut self, quote: String, at: Point<Pixels>, editing: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
    let written = editing.and_then(|index| self.cites.get(index)).map(|cite| cite.comment.clone()).unwrap_or_default();
    self.selected = None;
    self.commenting = Some(Commenting { quote, at, editing });
    self.comment.update(cx, |input, cx| crate::message_box::write(input, written, window, cx));
    // The field is made on the next frame, so the focus is asked for after it.
    let input = self.comment.clone();
    window.defer(cx, move |window, cx| input.read(cx).focus_handle(cx).focus(window, cx));
    cx.notify();
  }

  /// Puts the quote with its comment above the message box.
  pub(super) fn save_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(commenting) = self.commenting.take() else { return };
    let cite = Cite { quote: commenting.quote, comment: self.comment.read(cx).value().trim().to_string() };
    match commenting.editing.and_then(|index| self.cites.get_mut(index)) {
      Some(known) => *known = cite,
      None => self.cites.push(cite),
    }
    self.focus(window, cx);
    cx.notify();
  }

  /// Saves the comment and sends the message at once.
  pub(super) fn send_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.save_comment(window, cx);
    self.submit(window, cx);
  }

  /// The bar beside a finished selection, or the comment card once *Cite* was chosen.
  pub(super) fn render_selection(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    // A quote goes into a message, which a closed conversation does not take.
    if self.conversation.closed {
      return None;
    }
    let palette = colors(cx);
    let surface = Hsla { a: 1., ..cx.theme().background };
    let card = || v_flex().occlude().mt_3().rounded_md().border_1().border_color(palette.border).bg(surface).shadow_lg();
    let (at, content) = if let Some(commenting) = &self.commenting {
      let content = card()
        .w_80()
        .p_2()
        .gap_2()
        .capture_action(cx.listener(|this, _: &Escape, window, cx| {
          this.commenting = None;
          this.focus(window, cx);
          cx.stop_propagation();
          cx.notify();
        }))
        .child(Textarea::new(&self.comment).h(rems(4.)).appearance(false))
        .child(
          h_flex()
            .justify_end()
            .gap_1p5()
            .child(Button::new("cite-cancel").ghost().small().label(tr("commonCancel")).on_click(cx.listener(|this, _, window, cx| {
              this.commenting = None;
              this.focus(window, cx);
              cx.notify();
            })))
            .child(
              Button::new("cite-save")
                .primary()
                .small()
                .label(tr("selectionSave"))
                .on_click(cx.listener(|this, _, window, cx| this.save_comment(window, cx))),
            )
            .child(
              Button::new("cite-send")
                .outline()
                .small()
                .label(tr("selectionSend"))
                .on_click(cx.listener(|this, _, window, cx| this.send_comment(window, cx))),
            ),
        );
      (commenting.at, content)
    } else {
      let (quote, at) = self.selected.clone()?;
      let cite = h_flex()
        .id("chat-cite")
        .h_7()
        .px_2p5()
        .gap_1p5()
        .items_center()
        .rounded_md()
        .cursor_pointer()
        .hover(|row| row.bg(palette.hover))
        .child(Icon::empty().path("icons/quote.svg").size_3p5())
        .child(tr("selectionCite"))
        // On the press: by the release the selection, and with it this bar, may be gone.
        .on_mouse_down(
          MouseButton::Left,
          cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            window.prevent_default();
            this.comment_on(quote.clone(), at, None, window, cx);
          }),
        );
      (at, card().p_0p5().text_size(FONT_SIZE_SM).child(cite))
    };
    Some(deferred(anchored().position(at).snap_to_window().child(content)).with_priority(3).into_any_element())
  }

  /// The quotes waiting above the message box, each as its underlined words with a pencil for the comment and a cross.
  pub(super) fn render_cites(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
    let link = cx.theme().link;
    self
      .cites
      .iter()
      .enumerate()
      .map(|(index, cite)| {
        let quote = cite.quote.clone();
        let words = cite.quote.split_whitespace().collect::<Vec<_>>().join(" ");
        h_flex()
          .id(("chat-cite-chip", index))
          .h_8()
          .gap_1()
          .items_center()
          .child(Icon::empty().path("icons/quote.svg").size_3p5().flex_none().text_color(link))
          .child(div().max_w_64().truncate().text_color(link).underline().child(words))
          .child(
            Button::new(("chat-cite-edit", index))
              .ghost()
              .xsmall()
              .icon(Icon::empty().path("icons/pencil.svg"))
              .tooltip(tr("commonEditComment"))
              .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.comment_on(quote.clone(), event.position(), Some(index), window, cx);
              })),
          )
          .child(Button::new(("chat-cite-remove", index)).ghost().xsmall().icon(IconName::Close).tooltip(tr("commonRemove")).on_click(cx.listener(
            move |this, _, _, cx| {
              this.cites.remove(index);
              cx.notify();
            },
          )))
          .into_any_element()
      })
      .collect()
  }
}
