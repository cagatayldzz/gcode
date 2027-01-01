//! The message box: what is typed, attached and suggested.

use super::*;
use crate::attachment_marks::Kind;
use crate::model_card::OnAction;
use crate::strings::{tr, trf};
use gpui_kit::component::{input::InlineTokenHoverEvent, progress::ProgressCircle};

impl Chat {
  /// Puts a file or folder above the text, once, and types its mark where the cursor is.
  pub(crate) fn attach(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    if self.attachments.contains(&path) {
      return;
    }
    self.attachments.push(path.clone());
    crate::attachment_view::type_mark(&self.input, &path, self.attachments.len(), window, cx);
    cx.notify();
  }

  /// Takes a waiting attachment away with its mark; the marks after it are renumbered with their tiles.
  fn remove_attachment(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
    let Some(at) = self.attachments.iter().position(|known| known == path) else { return };
    self.attachments.remove(at);
    self.input.update(cx, |input, cx| {
      let text = crate::attachment_marks::removed(&input.value(), at + 1);
      crate::message_box::write(input, text, window, cx);
    });
    cx.notify();
  }

  /// Copies the selected words of the box with what their marks name. Without such a mark the field copies as usual.
  fn copy_from_box(&mut self, cx: &mut Context<Self>) -> bool {
    let input = self.input.read(cx);
    let value = input.value();
    let Some(item) = value.get(input.selected_range()).and_then(|words| crate::carried::copied(words, &self.attachments, &self.pasted)) else {
      return false;
    };
    cx.write_to_clipboard(item);
    cx.stop_propagation();
    true
  }

  /// The same, taking the words out of the box; an attachment goes with its mark.
  fn cut_from_box(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.copy_from_box(cx) {
      self.input.update(cx, |input, cx| input.replace("", window, cx));
    }
  }

  /// Puts a message that was sent back into the box, in front of what was written since.
  pub(crate) fn restore_to_box(&mut self, message: &str, window: &mut Window, cx: &mut Context<Self>) {
    let (mut attachments, words) = split_attachments(message, &self.conversation.folder);
    // Long pastes go back behind their marks, so that the box does not lay all of them out.
    let mut text = crate::pasted::folded(&words, &mut self.pasted);
    let written = self.input.read(cx).value().to_string();
    if !written.is_empty() {
      text = format!("{text}\n{}", crate::attachment_marks::shifted(&written, attachments.len()));
    }
    attachments.append(&mut self.attachments);
    self.attachments = attachments;
    self.input.update(cx, |input, cx| crate::message_box::write(input, text, window, cx));
    self.focus(window, cx);
    cx.notify();
  }

  /// Adds a line to the message being written.
  pub(crate) fn add_to_message(&mut self, line: &str, window: &mut Window, cx: &mut Context<Self>) {
    self.input.update(cx, |input, cx| {
      let text = crate::components::with_line(&input.value(), line);
      crate::message_box::write(input, text, window, cx);
    });
    cx.notify();
  }

  /// Takes what was dropped on the conversation: everything waits above the text in the order it came.
  pub(super) fn dropped(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
    // Pictures and videos wait as copies kept by the app: the dropped files may be temporary ones that are gone by the time the
    // message is read.
    let kept = crate::attachment_view::keep_media(paths.to_vec(), cx);
    cx.spawn_in(window, async move |this, cx| {
      let kept = kept.await;
      let _ = this.update_in(cx, |this, window, cx| {
        for path in kept {
          this.attach(path, window, cx);
        }
      });
    })
    .detach();
  }

  /// Attaches the pictures of a paste once their copies are written.
  fn paste_pictures(&mut self, pictures: crate::paste_image::Pasted, window: &mut Window, cx: &mut Context<Self>) {
    let kept = crate::paste_image::keep(pictures, cx);
    cx.spawn_in(window, async move |this, cx| {
      let kept = kept.await;
      let _ = this.update_in(cx, |this, window, cx| match kept {
        Ok(paths) => paths.into_iter().for_each(|path| this.attach(path, window, cx)),
        Err(error) => window.push_notification(crate::failure(error), cx),
      });
    })
    .detach();
  }

  /// Asks for files or a folder and attaches what is chosen.
  pub(super) fn pick_attachments(&mut self, directories: bool, window: &mut Window, cx: &mut Context<Self>) {
    let chosen = cx.prompt_for_paths(PathPromptOptions { files: !directories, directories, multiple: true, prompt: Some(tr("commonAttach").into()) });
    cx.spawn_in(window, async move |this, cx| {
      let Ok(Ok(Some(paths))) = chosen.await else { return };
      // Chosen files wait like dropped ones.
      let _ = this.update_in(cx, |this, window, cx| this.dropped(&paths, window, cx));
    })
    .detach();
  }

  /// Opens or closes the list for the word under the cursor, and starts the scan of the project the first time `@` is typed.
  pub(super) fn refresh_completion(&mut self, cx: &mut Context<Self>) {
    let (text, cursor) = {
      let input = self.input.read(cx);
      (input.value(), input.cursor())
    };
    let Some(trigger) = completion::trigger(&text, cursor) else {
      // The next `#` asks again, as projects may have been added or removed by then.
      self.projects = None;
      self.completion = None;
      cx.notify();
      return;
    };
    if trigger.kind == completion::Kind::File && self.files.is_empty() && self._scan.is_none() {
      // The scan reads the disk, so it runs off the interface thread.
      let root = self.conversation.folder.clone();
      self._scan = Some(cx.spawn(async move |this, cx| {
        let files = cx.background_spawn(async move { completion::scan_files(&root) }).await;
        let _ = this.update(cx, |this, cx| {
          this.files = files;
          this.refresh_completion(cx);
        });
      }));
    }
    if trigger.kind == completion::Kind::Skill && self.skills.is_none() && self._skills_load.is_none() {
      // Skills are read from disk too, so typing `$` never waits for them.
      let folder = self.conversation.folder.clone();
      self._skills_load = Some(cx.spawn(async move |this, cx| {
        let skills = cx.background_spawn(async move { completion::load_skills(&folder) }).await;
        let _ = this.update(cx, |this, cx| {
          this.skills = Some(skills);
          this.refresh_completion(cx);
        });
      }));
    }
    if trigger.kind == completion::Kind::Project && self.projects.is_none() {
      // The list opens when the answer comes back through `set_projects`.
      cx.emit(ChatEvent::NeedProjects);
    }
    let projects = self.projects.as_deref().unwrap_or(&[]);
    let entries = completion::entries(&trigger, &self.files, self.skills.as_deref().unwrap_or(&[]), &self.commands, projects);
    // The commands are the assistant's own, so it is started to tell them when `/` is typed before the first message.
    if trigger.kind == completion::Kind::Command && self.commands.is_empty() && self.process.is_none()
      // A program that names its session first lists no commands, and an unused session could not be resumed.
      && !self.protocol().waits_for_session()
    {
      cx.emit(ChatEvent::Connect);
    }
    self.completion_scroll.scroll_to_item(0);
    self.completion = (!entries.is_empty()).then_some(Completion { trigger, entries, active: 0 });
    cx.notify();
  }

  /// Takes the projects that can be named and shows the list they were asked for.
  pub(crate) fn set_projects(&mut self, projects: Vec<(PathBuf, String)>, cx: &mut Context<Self>) {
    self.projects = Some(projects);
    self.refresh_completion(cx);
  }

  /// Moves the row the keys are on, stopping at the ends.
  pub(super) fn move_completion(&mut self, step: isize, cx: &mut Context<Self>) {
    if let Some(menu) = &mut self.completion {
      menu.active = menu.active.saturating_add_signed(step).min(menu.entries.len() - 1);
      self.completion_scroll.scroll_to_item(menu.active);
      cx.notify();
    }
  }

  /// Takes a row of the list: a file becomes a chip; a skill, command or project replaces the word typed.
  pub(super) fn choose_completion(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
    let Some(menu) = self.completion.take() else { return };
    let Some(entry) = menu.entries.get(index).cloned() else { return };
    let (text, cursor) = {
      let input = self.input.read(cx);
      (input.value().to_string(), input.cursor().min(input.value().len()))
    };
    let (before, after) = (&text[..menu.trigger.start.min(cursor)], &text[cursor..]);
    // A file takes the place of the word typed as an attachment, whose mark goes where the cursor was.
    let replacement = if entry.path.is_some() { String::new() } else { entry.insert.clone() };
    let cursor = before.len() + replacement.len();
    let text = format!("{before}{replacement}{after}");
    self.input.update(cx, |input, cx| {
      input.set_value(text, window, cx);
      input.set_selected_range(cursor..cursor, cx);
    });
    if let Some(path) = &entry.path {
      self.attach(self.conversation.folder.join(path), window, cx);
    }
    cx.notify();
  }

  /// The list above the box: files with their icon and folder, skills with what they do, commands with their name.
  pub(super) fn render_completion(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let menu = self.completion.as_ref()?;
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let rows = menu.entries.iter().enumerate().map(|(index, entry)| {
      let selected = index == menu.active;
      let lead = match (&entry.path, menu.trigger.kind) {
        (Some(path), _) => Some(crate::file_icons::render(path, cx).into_any_element()),
        (_, completion::Kind::Project) => Some(Icon::empty().path("icons/folder.svg").size_4().into_any_element()),
        _ => None,
      };
      let full = entry.detail.clone();
      let skill = menu.trigger.kind == completion::Kind::Skill;
      h_flex()
        .id(("chat-completion", index))
        .flex_none()
        .h_8()
        .px_2()
        .gap_2()
        .items_center()
        .rounded_md()
        .cursor_pointer()
        .when(selected, |row| row.bg(palette.hover))
        .hover(|row| row.bg(palette.hover))
        .children(lead)
        .child(Label::new(entry.label.clone()).text_sm().font_weight(FontWeight::MEDIUM).flex_none())
        .child(div().flex_1().min_w_0().truncate().text_xs().text_color(muted).child(entry.detail.clone()))
        .when(skill, |row| {
          row
            .child(
              h_flex()
                .flex_none()
                .gap_1()
                .items_center()
                .text_xs()
                .text_color(muted)
                .child(Icon::empty().path("icons/user.svg").size_3())
                .child(entry.group),
            )
            .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx))
        })
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |this, _, window, cx| this.choose_completion(index, window, cx)))
    });
    Some(
      div()
        .absolute()
        .bottom(relative(1.))
        // Inset both sides so the list sits inside the box's top corners.
        .left_3()
        .right_3()
        .rounded_t_xl()
        .border_1()
        .border_b_0()
        .border_color(palette.border)
        // Solid: the theme's own background is see-through, and the messages must not show through the list.
        .bg(Hsla { a: 1., ..cx.theme().background })
        .child(v_flex().id("chat-completion-list").max_h(rems(18.)).overflow_y_scroll().track_scroll(&self.completion_scroll).p_1().children(rows))
        .child(
          div().absolute().inset_0().child(
            Scrollbar::new(&self.completion_scroll)
              .id("chat-completion-scrollbar")
              .axis(ScrollbarAxis::Vertical)
              .mode(ScrollbarMode::Scrolling)
              .viewport_from_layout(),
          ),
        )
        .into_any_element(),
    )
  }

  /// The tiles above the text: a cross takes one away, and a click shows what it holds.
  pub(super) fn render_attachments(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    if self.attachments.is_empty() && self.cites.is_empty() {
      return None;
    }
    let tiles: Vec<_> = self
      .attachments
      .iter()
      .enumerate()
      .map(|(at, path)| {
        let removed = path.clone();
        let tile = crate::attachment_view::tile(
          "chat",
          path,
          Some(at + 1),
          Some(Rc::new(cx.listener(move |this, _, window, cx| this.remove_attachment(&removed, window, cx)))),
          Some(self.open_attachment(path.clone(), cx)),
        );
        let holder = div().id(SharedString::from(format!("chat-attachment-menu-{}", path.display()))).child(tile);
        self.with_picture_menu(holder, path, false, cx)
      })
      .collect();
    let cites = self.render_cites(cx);
    Some(h_flex().gap_2().flex_wrap().items_center().pb_1().children(cites).children(tiles).into_any_element())
  }

  /// What a click on an attachment does: a picture shows large and a video plays here, a folder opens in the system, a file in the app.
  pub(super) fn open_attachment(&self, path: PathBuf, cx: &mut Context<Self>) -> crate::attachment_view::TileAction {
    Rc::new(cx.listener(move |_, _, _, cx| match Kind::of(&path) {
      Kind::Image => cx.emit(ChatEvent::ShowImage(path.clone())),
      Kind::Video => cx.emit(ChatEvent::ShowVideo(path.clone())),
      Kind::File => cx.emit(ChatEvent::Open(path.clone())),
      Kind::Folder => cx.reveal_path(&path),
    }))
  }

  /// Gives `element`, which shows the attachment at `path`, the menu of a picture; other kinds stay as they are.
  pub(super) fn with_picture_menu<E>(&self, element: E, path: &Path, attachable: bool, cx: &mut Context<Self>) -> AnyElement
  where
    E: InteractiveElement + ParentElement + Styled + IntoElement + 'static,
  {
    if Kind::of(path) != Kind::Image {
      return element.into_any_element();
    }
    let (chat, path) = (cx.weak_entity(), path.to_path_buf());
    let run: crate::image_menu::RunImageCommand = Rc::new(move |command, _, cx| {
      let _ = chat.update(cx, |_, cx| cx.emit(ChatEvent::Image(command, path.clone())));
    });
    crate::image_menu::with_image_menu(element, attachable, run, cx)
  }

  /// The branch checked out where the conversation works.
  pub(crate) fn branch(folder: &Path) -> Option<SharedString> {
    ws_git::folder_branch(folder).map(SharedString::from)
  }

  /// The message box: the field, the paperclip, the model and the send button; above it the answer being replied to.
  pub(super) fn render_box(&self, window: &Window, cx: &mut Context<Self>) -> Div {
    let written = !self.input.read(cx).value().trim().is_empty() || !self.attachments.is_empty();
    // Red to stop the agent while it works; otherwise gray while there is nothing to send and blue once there is.
    let send = if self.conversation.working && !written {
      crate::message_box::stop_button("chat-stop", cx.listener(|this, _, _, cx| this.stop(cx)), cx)
    } else {
      // Quoted selections are sent also without words of one's own, so they make the button usable too.
      let usable = written || !self.cites.is_empty();
      crate::message_box::send_button("chat-send", written, usable, tr("commonSend"), cx.listener(|this, _, window, cx| this.submit(window, cx)), cx)
    };
    // The chat is told what to attach through its handle, so that the files become chips and not text.
    let chat = cx.entity().downgrade();
    let options = self.options(cx);
    let add = crate::message_box::plus_button(
      "chat-attach",
      move |directories, window, cx| {
        let _ = chat.update(cx, |chat, cx| chat.pick_attachments(directories, window, cx));
      },
      cx,
    );
    let permissions = options.filter(|options| !options.modes.is_empty()).map(|options| {
      let chat = cx.entity();
      let on_action: OnAction = Rc::new(move |action, _, cx| chat.update(cx, |chat, cx| chat.card_action(action, cx)));
      crate::model_card::permissions_button("chat-permissions", options, on_action, cx)
    });
    let left = h_flex().flex_wrap().gap_1p5().items_center().child(add).children(self.model_button(cx)).children(permissions);
    let pasting = cx.entity().downgrade();
    let on_paste = move |clipboard: &ClipboardItem, window: &mut Window, cx: &mut App| {
      let folded = pasting.update(cx, |chat, cx| {
        // Copied from a message box, with its attachments.
        if let Some(words) = crate::carried::received(clipboard, &mut chat.attachments, &mut chat.pasted) {
          chat.input.update(cx, |input, cx| input.replace(words, window, cx));
          cx.notify();
          return true;
        }
        if let Some(pictures) = crate::paste_image::pictures(clipboard) {
          chat.paste_pictures(pictures, window, cx);
          return true;
        }
        crate::message_box::fold_paste(clipboard, &chat.input, &mut chat.pasted, window, cx)
      });
      folded.unwrap_or(false)
    };
    let hovering = cx.entity().downgrade();
    let on_mark_hover = move |event: &InlineTokenHoverEvent, _: &mut Window, cx: &mut App| {
      let _ = hovering.update(cx, |chat, cx| {
        chat.hovered_mark = crate::attachment_view::hovered_after(&chat.hovered_mark, event);
        cx.notify();
      });
    };
    // What waits to be sent once the assistant is done, each of which can be taken back. The messages go one at a time from the top,
    // each after the turn before it, so none can cut in ahead. While no turn runs, the queue did not go on by itself, and the top
    // message can be sent from here to set it going again.
    let held = !self.conversation.working;
    // What still runs beside the conversation stands above everything else on the box.
    let background = self.render_background(cx);
    let later = self.later.iter().enumerate().map(|(at, message)| {
      let cancel = Button::new(("chat-unqueue", at)).tooltip(tr("composerRemoveQueue")).on_click(cx.listener(move |this, _, _, cx| {
        if at < this.later.len() {
          this.later.remove(at);
        }
        cx.notify();
      }));
      let send = (held && at == 0).then(|| {
        Button::new(("chat-send-held", at))
          .ghost()
          .xsmall()
          .label(tr("commonSend"))
          .on_click(cx.listener(move |this, _, _, cx| this.send_held(at, cx)))
      });
      // Only the uppermost strip is rounded, so that the stack reads as one piece with the box.
      box_strip(
        "icons/clock.svg",
        if held { tr("composerHeld") } else { tr("commonQueued") },
        message,
        send,
        cancel,
        at == 0 && background.is_empty(),
        cx,
      )
    });
    let later: Vec<_> = later.collect();
    // The answer the next message replies to, in a strip that sits on the top edge of the box.
    let reply = self.replying.as_deref().map(|text| {
      let cancel = Button::new("chat-reply-cancel").tooltip(tr("composerCancelReply")).on_click(cx.listener(|this, _, _, cx| {
        this.replying = None;
        cx.notify();
      }));
      box_strip("icons/reply.svg", tr("composerReplyingTo"), text, None, cancel, later.is_empty() && background.is_empty(), cx)
    });
    // See-through, so that the messages show under it.
    v_flex()
      .relative()
      .w_full()
      // While the list is open, the keys move in it and a row is taken with Enter; otherwise they reach the field as always.
      .capture_action(cx.listener(|this, _: &Copy, _, cx| {
        this.copy_from_box(cx);
      }))
      .capture_action(cx.listener(|this, _: &Cut, window, cx| this.cut_from_box(window, cx)))
      .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
        if this.completion.is_some() {
          this.move_completion(-1, cx);
          cx.stop_propagation();
        }
      }))
      .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
        if this.completion.is_some() {
          this.move_completion(1, cx);
          cx.stop_propagation();
        }
      }))
      .capture_action(cx.listener(|this, _: &Enter, window, cx| {
        if let Some(active) = this.completion.as_ref().map(|menu| menu.active) {
          this.choose_completion(active, window, cx);
          cx.stop_propagation();
        }
      }))
      .capture_action(cx.listener(|this, _: &Escape, _, cx| {
        if this.completion.take().is_some() {
          cx.notify();
          cx.stop_propagation();
        } else if this.conversation.working && !this.options_open {
          // As in the terminal, Escape stops what the assistant is doing. While the card of the model is open, the key is left to
          // the card, so that it only closes it.
          this.stop(cx);
          cx.stop_propagation();
        }
      }))
      .children(crate::attachment_view::hover_card(&self.hovered_mark, &self.input, cx))
      .children(self.render_completion(cx))
      .children(background)
      .children(later)
      .children(reply)
      .children(self.render_preview(cx))
      .child(
        message_card_with(self.render_attachments(cx), &self.input, left, send, on_paste, on_mark_hover, window, cx)
          // The theme's own background is see-through, so the box is filled with the same color made solid: the messages must not show
          // through it.
          .bg(Hsla { a: 1., ..cx.theme().background }),
      )
      .child(self.render_box_places(cx))
  }

  /// The row under the box: a folder other than the project's, the branch, the account's limits, where the next message goes when that changes, and how
  /// much of the model's context is taken.
  fn render_box_places(&self, cx: &mut Context<Self>) -> Div {
    let muted = cx.theme().muted_foreground;
    let place = |icon: &'static str, words: SharedString| {
      h_flex().gap_1p5().min_w_0().items_center().child(Icon::empty().path(icon).size_3p5().flex_none()).child(div().truncate().child(words))
    };
    // The project's own folder goes without saying; only work somewhere else names its folder.
    let folder = (self.conversation.folder != self.conversation.project)
      .then(|| self.conversation.folder.file_name().map(|name| SharedString::from(name.to_string_lossy().into_owned())))
      .flatten();
    let branch = self.conversation.own_branch().map(|name| SharedString::from(name.to_owned())).or_else(|| self.checked_out.clone());
    // Outside a repository there is no branch for the work, whatever name was kept.
    let branch = branch.filter(|_| self.checked_out.is_some());
    // A branch of its own is shown after the one it goes on from: where its commits are merged, or before the first commit the one
    // checked out. When both are the same, one name says it.
    let base = self.conversation.branch.as_ref().map(|work| work.base.as_str()).or(self.checked_out.as_deref());
    let branch = branch.map(|name| match base.filter(|base| *base != name.as_ref()) {
      Some(base) => SharedString::from(format!("{base} \u{2192} {name}")),
      None => name,
    });
    // A line parts the limits from the branch. It is the edge of the meter's holder, so that an empty meter draws none.
    // The meter tells of the account of the window's conversation, which one in a panel is not.
    let meter = self.usage_meter.clone().filter(|_| !self.embedded).map(|meter| {
      let parted = branch.is_some();
      div().when(parted, |holder| holder.pl_3().border_l_1().border_color(colors(cx).border)).child(meter)
    });
    let (used, window) = (self.conversation.context_used, self.conversation.context_window);
    let context = (window > 0).then(|| {
      let percent = (used.saturating_mul(100) / window).min(100);
      let detail = SharedString::from(trf("composerContextUsed", &[&percent, &super::session::thousands(used), &super::session::thousands(window)]));
      div()
        .id("chat-context-ring")
        .test_support()
        .flex_none()
        .child(ProgressCircle::new("chat-context").value(percent as f32).size_4())
        .tooltip(move |window, cx| Tooltip::new(detail.clone()).build(window, cx))
    });
    h_flex()
      .w_full()
      .px_2()
      .pt_1p5()
      .gap_3()
      .items_center()
      .text_size(crate::theme::FONT_SIZE_SM)
      .text_color(muted)
      .children(folder.map(|folder| place("icons/folder.svg", folder)))
      .children(branch.map(|branch| place("icons/git-branch.svg", branch)))
      // Placed by the window, which knows the account and its limits.
      .children(meter)
      // The issue the conversation was started from, which its first message names.
      .children(
        self
          .conversation
          .items
          .iter()
          .find_map(|item| match item {
            ws_conversation::Item::User { text, .. } => Some(text),
            _ => None,
          })
          .and_then(|text| crate::components::issue_place(text)),
      )
      .child(div().flex_1())
      // At the right end, under the send button, so that the words take no room inside the box.
      .children(self.continues_on(cx))
      .children(self.render_spent(cx))
      .children(context)
  }
}

/// One strip on the top edge of the message box: its icon and title, the text on one line, what else can be done with it, and the
/// button that takes it away. `top` rounds the corners of the strip that has no other strip above it.
pub(crate) fn box_strip(icon: &'static str, title: &'static str, text: &str, action: Option<Button>, cancel: Button, top: bool, cx: &App) -> Div {
  let muted = cx.theme().muted_foreground;
  let mark = Icon::empty().path(icon).size_3p5().flex_none();
  strip_frame(mark, title, text, top, cx).children(action).child(cancel.ghost().xsmall().icon(Icon::new(IconName::Close).text_color(muted)))
}

/// The frame of such a strip, with any mark in front and nothing after the text.
pub(super) fn strip_frame(mark: impl IntoElement, title: &'static str, text: &str, top: bool, cx: &App) -> Div {
  let muted = cx.theme().muted_foreground;
  let preview = crate::project_marks::readable(text).split_whitespace().collect::<Vec<_>>().join(" ");
  h_flex()
    .mx_3()
    .px_3()
    .h_8()
    .gap_2()
    .items_center()
    .when(top, |strip| strip.rounded_t_xl())
    .border_1()
    .border_b_0()
    .border_color(colors(cx).border)
    // Solid, so that the messages do not show through the strip.
    .bg(Hsla { a: 1., ..cx.theme().background })
    .text_xs()
    .text_color(muted)
    .child(mark)
    .child(Label::new(title).font_weight(FontWeight::SEMIBOLD).text_color(cx.theme().foreground))
    .child(div().flex_1().min_w_0().truncate().child(preview))
}
