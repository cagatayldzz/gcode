//! Drawing the conversation: its list of turns, the scroll to the end and the frame around them.

use super::*;

/// How many frames the scroll to the end takes.
pub(super) const GLIDE_STEPS: u32 = 18;

impl Chat {
  /// The strips that say what is wrong with where the work starts or goes, each with what fixes it.
  pub(super) fn render_base_state(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
    let mut strips = Vec::new();
    let conversation = &self.conversation;
    let in_request = conversation.board_status() == ws_conversation::Status::PullRequest;
    if let Some(branch) = conversation.open_branch().filter(|_| self.conflicted && in_request && !conversation.working) {
      let fix = Button::new("chat-fix-conflicts").label(tr("commonFix")).on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::FixConflicts)));
      strips.push(crate::components::repository_notice(trf("viewPullRequest", &[&branch.base]), fix, cx));
    }
    if self.move_waits && !conversation.working {
      let review = Button::new("chat-review-move").label(tr("commonReview")).on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::ReviewMove)));
      strips.push(crate::components::repository_notice(tr("viewWorkWaitsMoved").to_string(), review, cx));
    }
    // Work on a branch of its own has started already, from where it started.
    if let Some(behind) = self.behind.as_ref().filter(|_| conversation.open_branch().is_none() && !conversation.working) {
      let base = behind.base.clone();
      let update = Button::new("chat-update-base")
        .label(tr("commonUpdate"))
        .on_click(cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::UpdateBase(base.clone()))));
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

  /// One item of the list: a block of a turn, or after the last one the requests and notes that wait on the user.
  fn render_list_item(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
    let Some(row) = self.rows.get(ix) else { return Empty.into_any_element() };
    let column = || v_flex().flex_none().w_full().max_w(rems(48.)).px_6();
    let previous = ix.checked_sub(1).and_then(|before| self.rows.get(before));
    let shown = if row.part == rows::Part::Waiting {
      let mut requests = self.render_requests(cx);
      requests.extend(self.render_edit_queue(cx));
      requests.extend(self.render_stall(cx));
      // Work that was cut off is taken up from here.
      requests.extend(self.resume_card.clone().filter(|_| self.conversation.stopped_short()).map(IntoElement::into_any_element));
      // Without requests it is only the room under the last turn.
      match requests.is_empty() {
        true => column().pt_3(),
        false => column().pt_5().pb_2().gap_3().children(requests),
      }
    } else {
      match self.render_row(row, window, cx) {
        // The first block of a turn stands apart from the turn before; lines of the work stand close to each other.
        Some(block) => column()
          .map(|column| match previous {
            None => column.pt_3(),
            Some(previous) if previous.start != row.start => column.pt_6(),
            Some(previous) if (previous.is_line() || matches!(previous.part, rows::Part::Work { .. })) && row.is_line() => column.pt_1(),
            Some(_) => column.pt_4(),
          })
          .child(block),
        None => column(),
      }
    };
    v_flex().w_full().items_center().child(shown).into_any_element()
  }
}

impl Render for Chat {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    self.sync_list(cx);
    // Read before the rows are built, which only look at what was read.
    self.solved_numbers();
    let column = || v_flex().flex_none().w_full().max_w(rems(48.)).px_6();
    let at_end = self.distance_to_end() < rems(2.).to_pixels(FONT_SIZE);
    let to_end = (!at_end && !self.list.is_following_tail()).then(|| {
      Button::new("chat-scroll-end")
        .cursor_pointer()
        .size_8()
        .rounded_full()
        .outline()
        .icon(Icon::empty().path("icons/chevron-down.svg"))
        .tooltip(tr("viewScrollToEnd"))
        .accessibility_label(tr("viewScrollToEnd"))
        .on_click(cx.listener(|this, _, _, cx| this.glide_to_end(cx)))
    });
    // The button stands over the messages, so it has a solid ground of its own: the window's surface may be see-through.
    let to_end = to_end.map(|button| div().rounded_full().shadow_md().bg(crate::theme::modal_fill().unwrap_or(cx.theme().popover)).child(button));
    // The messages end where the message box begins: they never show through or below it, on a see-through window too. Only the
    // button back to the end stands over them.
    let messages = div()
      .relative()
      .flex_1()
      .min_h_0()
      .child(
        div()
          .id("chat-messages")
          .size_full()
          .child(list(self.list.clone(), cx.processor(|this, ix: usize, window, cx| this.render_list_item(ix, window, cx))).size_full().pt_2()),
      )
      .child(self.measure_outline_room(cx))
      .children(self.render_outline(cx))
      .children(to_end.map(|button| h_flex().absolute().bottom_2().left_0().right_0().justify_center().child(button)));
    let conversation = v_flex().flex_1().min_w_0().h_full().child(messages).child(
      v_flex()
        .flex_none()
        .items_center()
        .gap_2()
        .pt_2()
        .pb_6()
        .children(self.render_base_state(cx).into_iter().map(|strip| column().child(strip)))
        .child(column().child(self.render_box(window, cx))),
    );
    // The header runs over the whole width.
    v_flex()
      .id("chat-view")
      .size_full()
      .bg(crate::theme::surface(cx.theme().background, cx))
      // Pictures dropped on the conversation wait above the text; other files become mentions.
      .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| this.dropped(paths.paths(), window, cx)))
      // In a panel the page names the conversation itself; the header's controls act on the window's conversation.
      .children((!self.embedded).then(|| self.render_header(cx)))
      .child(
        h_flex()
          .relative()
          .flex_1()
          .min_h_0()
          .child(conversation)
          // The scrollbar over the right edge of the view: shown while the messages scroll,
          // faded out when they rest.
          .child(div().absolute().inset_0().child(
            Scrollbar::new(&self.list).id("chat-scrollbar").axis(ScrollbarAxis::Vertical).mode(ScrollbarMode::Scrolling).viewport_from_layout(),
          )),
      )
      .children(self.render_selection(cx))
  }
}
