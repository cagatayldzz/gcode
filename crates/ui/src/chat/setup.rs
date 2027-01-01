//! Building the view of a conversation and wiring what it listens to.

use super::*;

/// How far above and below the view messages are built, so that scrolling does not show them appearing.
const OVERDRAW: Pixels = px(800.);

/// The height a block of a turn is taken to have before it has been built.
const ROW_HEIGHT_GUESS: Pixels = px(80.);

impl Chat {
  /// Shows `conversation`, saved under `store`.
  pub fn new(conversation: Conversation, store: PathBuf, settings: Entity<SettingsModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
    // Enter sends the message and Shift+Enter starts a new line, as in other chats.
    let input = cx.new(|cx| {
      let (fewest, most) = crate::message_box::MESSAGE_LINES;
      TextareaState::new(window, cx).auto_grow(fewest, most).placeholder(tr("commonAskAnythingFiles")).submit_on_enter(true)
    });
    let subscription = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
      // Shift+Enter only adds a line break, so it must not send. While the completion list is open, Enter takes a row instead.
      if matches!(event, InputEvent::PressEnter { shift: false, .. }) && this.completion.is_none() {
        this.submit(window, cx);
      } else if matches!(event, InputEvent::Change) {
        // Typing a marker opens the list; anything else closes it.
        this.refresh_completion(cx);
        this.measure_preview(cx);
      }
    });
    // The marks of the box follow from its text, typed or put in by the app; observing covers both.
    let token_subscription = cx.observe_in(&input, window, |this, input, window, cx| {
      let count = this.attachments.len();
      crate::attachment_view::drop_deleted(&input, &mut this.attachments, &mut this.marked, window, cx);
      // The tiles are drawn by the conversation, which has to hear that one is gone.
      if this.attachments.len() != count {
        cx.notify();
      }
      crate::attachment_view::sync_tokens(&input, &this.attachments, cx);
      this.keep_unsent(cx);
    });
    let model_search = cx.new(|cx| InputState::new(window, cx).placeholder(tr("commonSearchModels")));
    let search_subscription = cx.subscribe(&model_search, |_, _, event: &InputEvent, cx| {
      if matches!(event, InputEvent::Change) {
        cx.notify();
      }
    });
    let comment = cx.new(|cx| TextareaState::new(window, cx).placeholder(tr("setupAddOptional")).submit_on_enter(true));
    // Enter keeps the quote for later, ⌘Enter sends it at once.
    let comment_subscription = cx.subscribe_in(&comment, window, |this, _, event: &InputEvent, window, cx| match event {
      InputEvent::PressEnter { shift: false, secondary: true } => this.send_comment(window, cx),
      InputEvent::PressEnter { shift: false, .. } => this.save_comment(window, cx),
      _ => {}
    });
    // Follows its end until the user scrolls away from it. The height is a guess for items not measured yet, which the scrollbar
    // is sized by until they are.
    let list = ListState::new(0, ListAlignment::Top, OVERDRAW).with_uniform_item_height(ROW_HEIGHT_GUESS);
    list.set_follow_mode(FollowMode::Tail);
    let chat = cx.entity().downgrade();
    list.set_scroll_handler(move |_, _, cx| {
      let _ = chat.update(cx, |chat, cx| {
        // The user's own scrolling wins over the glide to the end, and a bar left at the pointer would no longer be beside its text.
        chat.glide = None;
        chat.selected = None;
        cx.notify();
      });
    });
    // What was used before counts from the start, also for the limits of the others in its workflow.
    cx.defer_in(window, |this: &mut Self, _, cx| {
      this.pending = this.conversation.pending_additions();
      this.record_spending(cx);
    });
    // Replies, quotes and attachments change with the view and not with the text.
    cx.observe_self(|this, cx| this.keep_unsent(cx)).detach();
    // What was typed just before the view or the app goes is saved too.
    cx.on_release(|this, _| {
      this.flush_unsent();
      this.flush_save();
    })
    .detach();
    cx.on_app_quit(|this, _| {
      this.flush_unsent();
      this.flush_save();
      async {}
    })
    .detach();
    let unclear = conversation.loose_files();
    // Beside the folder of the conversations, so that every window and app of this data takes turns in one line.
    let edits = EditLocks::new(store.with_file_name("edits"), conversation.id.clone());
    let mut chat = Self {
      edits,
      blocked: Vec::new(),
      conversation,
      store,
      settings,
      assistants_off: Vec::new(),
      header_actions: None,
      usage_meter: None,
      resume_card: None,
      solved_numbers: None,
      embedded: false,
      process: None,
      relay: None,
      position: 0,
      saved: Instant::now(),
      queued: Vec::new(),
      background: Vec::new(),
      background_elsewhere: Vec::new(),
      had_background: false,
      ready: false,
      turn: None,
      checkpoint: None,
      input,
      pasted: Vec::new(),
      list,
      rows: Default::default(),
      saves: Default::default(),
      visited: 0,
      glide: None,
      open_turns: HashSet::new(),
      open_messages: HashMap::new(),
      open_thoughts: HashSet::new(),
      outline: Default::default(),
      heard: Instant::now(),
      stall_told: false,
      limit_paused: false,
      confirmed_large: None,
      allowed_over: false,
      reserved: 0,
      pending: Default::default(),
      referenced: 0,
      previewing: None,
      stale: false,
      naming: None,
      recheck: None,
      _stopping: None,
      _idle: None,
      preparing: None,
      connecting: None,
      asked: None,
      measuring: None,
      _ticking: None,
      shown: false,
      pace: Default::default(),
      _frame: None,
      project: None,
      commands: Vec::new(),
      later: Default::default(),
      stop: Stop::No,
      picks: HashSet::new(),
      program_version: 0,
      options_open: false,
      picked: Default::default(),
      card: CardView::default(),
      model_search,
      editing: None,
      replying: None,
      selected: None,
      commenting: None,
      comment,
      _comment: comment_subscription,
      _tokens: token_subscription,
      cites: Vec::new(),
      whole_message: None,
      message_focus: cx.focus_handle(),
      changed_lines: None,
      copied: None,
      copied_reset: None,
      attachments: Vec::new(),
      marked: Vec::new(),
      hovered_mark: None,
      completion: None,
      projects: None,
      files: Vec::new(),
      skills: None,
      _scan: None,
      _skills_load: None,
      completion_scroll: ScrollHandle::new(),
      behind: None,
      checked_out: None,
      conflicted: false,
      resolving: None,
      move_waits: false,
      fixes: 0,
      generation: 0,
      turn_parts: Default::default(),
      unclear,
      _reading: None,
      _input: subscription,
      _model_search: search_subscription,
      _unsent: None,
    };
    chat.restore_unsent(window, cx);
    chat
  }
}
