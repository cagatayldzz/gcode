//! Drawing the conversation: its list of turns, the scroll to the end and the frame around them.

use super::*;

/// How many frames the scroll to the end takes.
const GLIDE_STEPS: u32 = 18;

impl Chat {
  /// The strips that say what is wrong with where the work starts or goes, each with what fixes it.
  pub(super) fn render_base_state(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
    let mut strips = Vec::new();
    let conversation = &self.conversation;
    let in_request = conversation.board_status() == ws_conversation::Status::PullRequest;
    if let Some(branch) = conversation.open_branch().filter(|_| self.conflicted && in_request && !conversation.working) {
      let fix = Button::new("chat-fix-conflicts").label(tr("Fix")).on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::FixConflicts)));
      strips.push(crate::components::repository_notice(trf("This pull request conflicts with {}.", &[&branch.base]), fix, cx));
    }
    if self.move_waits && !conversation.working {
      let review = Button::new("chat-review-move").label(tr("Review")).on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::ReviewMove)));
      strips.push(crate::components::repository_notice(tr("Work waits to be moved until its conflicts are resolved.").to_string(), review, cx));
    }
    // Work on a branch of its own has started already, from where it started.
    if let Some(behind) = self.behind.as_ref().filter(|_| conversation.open_branch().is_none() && !conversation.working) {
      let base = behind.base.clone();
      let update =
        Button::new("chat-update-base").label(tr("Update")).on_click(cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::UpdateBase(base.clone()))));
      strips.push(crate::components::repository_notice(crate::components::behind_text(behind), update, cx));
    }
    strips
  }

  /// How far the view is above the end of the list.
  fn distance_to_end(&self) -> Pixels {
    self.list.max_offset_for_scrollbar().y + self.list.scroll_px_offset_for_scrollbar().y
  }

  /// Scrolls to the end over a few frames, fast at first and slowing as it arrives, and then follows the end again.
  fn glide_to_end(&mut self, cx: &mut Context<Self>) {
    self.glide = Some(cx.spawn(async move |this, cx| {
      for step in 1..=GLIDE_STEPS {
        cx.background_executor().timer(std::time::Duration::from_millis(16)).await;
        let kept = this.update(cx, |this, cx| {
          // A cubic ease out: this step's share of what is left. The end is read each frame, since the list may grow while it scrolls.
          let left = |step: u32| (1. - step as f32 / GLIDE_STEPS as f32).powi(3);
          this.list.scroll_by(this.distance_to_end() * (1. - left(step) / left(step - 1)));
          if step == GLIDE_STEPS {
            this.stick_to_end();
          }
          cx.notify();
        });
        if kept.is_err() {
          return;
        }
      }
    }));
  }

  /// Where each turn starts: at the first item and at every message of the user.
  fn turn_starts(&self) -> Vec<usize> {
    let items = &self.conversation.items;
    (0..items.len()).filter(|&at| at == 0 || matches!(items[at], Item::User { .. })).collect()
  }

  /// Gives the list an item for each turn and one for what waits on the user, keeping what it knows about those that stay.
  fn sync_list(&mut self, turns: usize) {
    let (old, new) = (self.list.item_count(), turns + 1);
    if old == new {
      return;
    }
    let kept = old.min(new).saturating_sub(1);
    self.list.splice(kept..old, new - kept);
    // The turn that was the last one changes its look once another follows; its place in the view stays.
    self.list.remeasure_items(kept.saturating_sub(1)..kept);
  }

  /// One item of the list: a turn, or after the last one the requests and notes that wait on the user.
  fn render_list_item(&mut self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
    let column = || v_flex().flex_none().w_full().max_w(rems(48.)).px_6();
    let starts = self.turn_starts();
    let shown = match starts.get(ix) {
      Some(&start) => {
        let end = starts.get(ix + 1).copied().unwrap_or(self.conversation.items.len());
        let turn = self.render_turn(start, &self.conversation.items[start..end], ix + 1 == starts.len(), cx);
        column().py_3().gap_4().children(turn)
      }
      None => {
        let mut requests = self.render_requests(cx);
        requests.extend(self.render_edit_queue(cx));
        requests.extend(self.render_stall(cx));
        column().when(!requests.is_empty(), |column| column.py_2().gap_3().children(requests))
      }
    };
    v_flex().w_full().items_center().child(shown).into_any_element()
  }
}

impl Render for Chat {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    self.sync_list(self.turn_starts().len());
    let column = || v_flex().flex_none().w_full().max_w(rems(48.)).px_6();
    // In a narrow view the details give way to the messages; the user's choice to show them stays.
    let summary = (self.summary_open(cx) && self.card_room.fits(window.rem_size())).then(|| self.render_summary(cx));
    // The messages run under the message box, which floats over them on a see-through card; room is left at their end so that the
    // last one can be read.
    // The box grows with its text and pictures, so the room follows its height as it was last drawn, with a gap above and below.
    let room = rems(11.).to_pixels(window.rem_size()).max(self.box_height.get() + rems(3.5).to_pixels(window.rem_size()));
    let (drawn, view) = (self.box_height.clone(), cx.entity().downgrade());
    let message_box = column().child(self.render_box(window, cx)).on_children_prepainted(move |bounds, window, cx| {
      let Some(height) = bounds.first().map(|bounds| bounds.size.height) else { return };
      // Drawn once more with the new room; the same height again asks for nothing.
      if drawn.replace(height) != height {
        let view = view.clone();
        window.defer(cx, move |_, cx| {
          let _ = view.update(cx, |_, cx| cx.notify());
        });
      }
    });
    let at_end = self.distance_to_end() < rems(2.).to_pixels(FONT_SIZE);
    let to_end = (!at_end && !self.list.is_following_tail()).then(|| {
      Button::new("chat-scroll-end")
        .cursor_pointer()
        .small()
        .rounded_md()
        .outline()
        .icon(Icon::empty().path("icons/chevron-down.svg"))
        .label(tr("Scroll to end"))
        .on_click(cx.listener(|this, _, _, cx| this.glide_to_end(cx)))
    });
    // The button stands over the messages, so it has a solid ground of its own: the window's surface may be see-through.
    let to_end = to_end.map(|button| div().rounded_md().shadow_md().bg(crate::theme::modal_fill().unwrap_or(cx.theme().popover)).child(button));
    let conversation = v_flex().flex_1().min_w_0().h_full().child(
      div()
        .relative()
        .flex_1()
        .min_h_0()
        .child(
          div()
            .id("chat-messages")
            .size_full()
            .child(list(self.list.clone(), cx.processor(|this, ix: usize, _, cx| this.render_list_item(ix, cx))).size_full().pt_2().pb(room)),
        )
        .child(
          v_flex()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .items_center()
            .gap_2()
            .pb_6()
            .children(to_end)
            .children(self.render_base_state(cx).into_iter().map(|strip| column().child(strip)))
            .child(message_box),
        ),
    );
    // The header runs over the whole width; the details are a column beside the messages, under the header's button.
    v_flex()
      .id("chat-view")
      .size_full()
      .bg(crate::theme::surface(cx.theme().background, cx))
      // Pictures dropped on the conversation wait above the text; other files become mentions.
      .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| this.dropped(paths.paths(), window, cx)))
      .child(self.render_header(cx))
      .child(
        h_flex()
          .relative()
          .flex_1()
          .min_h_0()
          .on_children_prepainted({
            let (room, view) = (self.card_room.clone(), cx.entity().downgrade());
            move |bounds, window, cx| {
              if let Some(row) = bounds.first() {
                room.measured(row.size.width, &view, window, cx);
              }
            }
          })
          .child(h_flex().flex_1().min_w_0().h_full().child(conversation).children(summary))
          // The scrollbar over the right edge of the view, beyond the details when they are open: shown while the messages scroll,
          // faded out when they rest.
          .child(div().absolute().inset_0().child(
            Scrollbar::new(&self.list).id("chat-scrollbar").axis(ScrollbarAxis::Vertical).mode(ScrollbarMode::Scrolling).viewport_from_layout(),
          )),
      )
      .children(self.render_selection(cx))
  }
}
