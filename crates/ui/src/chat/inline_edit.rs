//! Changing a sent message where it stands: its words in a field, with *Cancel* and *Send* under them.

use super::*;
use crate::strings::tr;

/// The message that is being changed. Sending it adds it to the conversation as a new one; what was said stays.
pub(super) struct Editing {
  /// The position of the message among the items.
  at: usize,
  pub(super) input: Entity<TextareaState>,
  /// What was attached to the message and is still to go with it, in the order of its marks.
  attachments: Vec<PathBuf>,
  /// Which attachments had their mark in the field at its last change; one that loses its mark is taken away.
  marked: Vec<PathBuf>,
  /// Sends on Enter.
  _input: Subscription,
  /// Takes attachments away with their marks.
  _marks: Subscription,
}

impl Chat {
  /// Opens the message at `at` for changes; a change that was open elsewhere is dropped.
  pub(super) fn start_edit(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
    let Some(Item::User { text, .. }) = self.conversation.items.get(at) else { return };
    let (attachments, words) = split_attachments(text, &self.conversation.folder);
    // Long pastes go behind their marks, as in the box.
    let words = crate::pasted::folded(&words, &mut self.pasted);
    let input = cx.new(|cx| {
      let (fewest, most) = crate::message_box::MESSAGE_LINES;
      let mut input = TextareaState::new(window, cx).auto_grow(fewest, most).submit_on_enter(true);
      crate::message_box::write(&mut input, words, window, cx);
      input
    });
    let subscription = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
      // Shift+Enter only adds a line break.
      if matches!(event, InputEvent::PressEnter { shift: false, .. }) {
        this.send_edit(window, cx);
      }
    });
    let marks = cx.observe_in(&input, window, |this, input, window, cx| {
      let Some(editing) = &mut this.editing else { return };
      let count = editing.attachments.len();
      crate::attachment_view::drop_deleted(&input, &mut editing.attachments, &mut editing.marked, window, cx);
      if editing.attachments.len() != count {
        cx.notify();
      }
      crate::attachment_view::sync_tokens(&input, &editing.attachments, cx);
    });
    let marked = crate::attachment_marks::marked_among(&input.read(cx).value(), &attachments);
    crate::attachment_view::sync_tokens(&input, &attachments, cx);
    input.read(cx).focus_handle(cx).focus(window, cx);
    // The box is taller than the message, which must not push it out of sight.
    self.list.pause_following_tail();
    self.editing = Some(Editing { at, input, attachments, marked, _input: subscription, _marks: marks });
    cx.notify();
  }

  /// Puts the message back as it was.
  fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.editing = None;
    self.focus(window, cx);
    cx.notify();
  }

  /// Sends the changed message as a new one; while a turn runs it waits its turn, like one written in the box.
  pub(super) fn send_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(editing) = &self.editing else { return };
    let words = crate::pasted::expanded(editing.input.read(cx).value().trim(), &self.pasted);
    if words.is_empty() && editing.attachments.is_empty() {
      return;
    }
    // The change stays open while the turn belongs to another running app.
    if self.works_elsewhere() {
      cx.emit(ChatEvent::Elsewhere(String::new()));
      return;
    }
    let attachments = editing.attachments.clone();
    if self.ask_large(&words, true, window, cx) {
      return;
    }
    let message = with_attachments(words, &attachments, &self.conversation.folder);
    let message = crate::message_box::file_long_pastes(message, &self.pasted, window, cx);
    self.editing = None;
    self.focus(window, cx);
    self.stick_to_end();
    self.deliver(message, cx);
  }

  /// Takes an attachment away from the message being changed, with its mark.
  fn remove_edited(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
    let Some(editing) = &mut self.editing else { return };
    let Some(at) = editing.attachments.iter().position(|known| known == path) else { return };
    editing.attachments.remove(at);
    editing.input.update(cx, |input, cx| {
      let text = crate::attachment_marks::removed(&input.value(), at + 1);
      crate::message_box::write(input, text, window, cx);
    });
    cx.notify();
  }

  /// The box that stands for the message at `at` while it is being changed.
  pub(super) fn render_edit(&self, at: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
    let editing = self.editing.as_ref().filter(|editing| editing.at == at)?;
    let tiles: Vec<_> = editing
      .attachments
      .iter()
      .enumerate()
      .map(|(index, path)| {
        let removed = path.clone();
        crate::attachment_view::tile(
          "chat-edit",
          path,
          Some(index + 1),
          Some(Rc::new(cx.listener(move |this, _, window, cx| this.remove_edited(&removed, window, cx)))),
          Some(self.open_attachment(path.clone(), cx)),
        )
      })
      .collect();
    let cancel = Button::new("chat-edit-cancel")
      .outline()
      .small()
      .label(tr("commonCancel"))
      .on_click(cx.listener(|this, _, window, cx| this.cancel_edit(window, cx)));
    let send =
      Button::new("chat-edit-send").primary().small().label(tr("commonSend")).on_click(cx.listener(|this, _, window, cx| this.send_edit(window, cx)));
    Some(
      v_flex()
        .id("chat-editing")
        .test_support()
        .w_full()
        .p_3()
        .gap_2()
        .rounded_md()
        .bg(cx.theme().muted)
        // Escape gives up the change, before it can reach anything that stops the assistant.
        .capture_action(cx.listener(|this, _: &Escape, window, cx| {
          this.cancel_edit(window, cx);
          cx.stop_propagation();
        }))
        .when(!tiles.is_empty(), |column| column.child(h_flex().gap_2().flex_wrap().children(tiles)))
        .child(Textarea::new(&editing.input).appearance(false))
        .child(h_flex().gap_2().justify_end().child(cancel).child(send))
        .into_any_element(),
    )
  }
}
