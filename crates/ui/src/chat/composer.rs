//! The message box: what is typed, attached and suggested, and the pictures that wait to be sent.

use super::*;

impl Chat {
  /// Puts a picture above the text, once, and types its mark where the cursor is.
  pub(crate) fn attach_picture(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    if self.images.contains(&path) {
      return;
    }
    self.images.push(path);
    let number = self.images.len();
    self.input.update(cx, |input, cx| {
      let value = input.value();
      let before = value.get(..input.cursor()).unwrap_or(&value);
      let typed = crate::image_marks::insertion(before, number);
      input.insert(typed, window, cx);
    });
    cx.notify();
  }

  /// Takes a waiting picture away with its mark; the marks after it are renumbered with their thumbnails.
  fn remove_picture(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
    let Some(at) = self.images.iter().position(|image| image == path) else { return };
    self.images.remove(at);
    self.input.update(cx, |input, cx| {
      let text = crate::image_marks::removed(&input.value(), at + 1);
      input.set_value(text, window, cx);
    });
    cx.notify();
  }

  /// Puts a message that was sent back into the box, in front of what was written since.
  pub(crate) fn restore_to_box(&mut self, message: &str, window: &mut Window, cx: &mut Context<Self>) {
    let folder = self.conversation.folder.clone();
    let (mut pictures, _) = split_pictures(message, &folder);
    // Only the mentions of the pictures are cut out; the rest stays as it was written, its spacing too.
    let mut text = pictures.iter().fold(message.to_string(), |text, path| text.replace(&mention_of(path, &folder), "")).trim_end().to_string();
    // Long pastes go back behind their marks, so that the box does not lay all of them out.
    text = crate::pasted::folded(&text, &mut self.pasted);
    let written = self.input.read(cx).value().to_string();
    if !written.is_empty() {
      text = format!("{text}\n{}", crate::image_marks::shifted(&written, pictures.len()));
    }
    pictures.append(&mut self.images);
    self.images = pictures;
    self.input.update(cx, |input, cx| input.set_value(text, window, cx));
    self.focus(window, cx);
    cx.notify();
  }

  /// Adds a line to the message being written.
  pub(crate) fn add_to_message(&mut self, line: &str, window: &mut Window, cx: &mut Context<Self>) {
    self.input.update(cx, |input, cx| {
      let text = crate::components::with_line(&input.value(), line);
      input.set_value(text, window, cx);
    });
    cx.notify();
  }

  /// Takes what was dropped on the conversation: pictures wait as thumbnails, other files and folders become chips.
  pub(super) fn dropped(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
    let mut pictures = Vec::new();
    for path in paths {
      if is_picture(path) {
        pictures.push(path.clone());
      } else {
        self.attach(path.clone());
      }
    }
    // The pictures wait as copies kept by the app: the dropped files may be temporary ones that are gone by the time the message is read.
    if !pictures.is_empty() {
      let kept = crate::message_box::keep_pictures(pictures, cx);
      cx.spawn_in(window, async move |this, cx| {
        let kept = kept.await;
        let _ = this.update_in(cx, |this, window, cx| {
          for path in kept {
            this.attach_picture(path, window, cx);
          }
        });
      })
      .detach();
    }
    cx.notify();
  }

  /// Adds a file or folder to the chips above the text, once.
  pub(super) fn attach(&mut self, path: PathBuf) {
    if self.attachments.iter().all(|(known, _)| known != &path) {
      let directory = path.is_dir();
      self.attachments.push((path, directory));
    }
  }

  /// Asks for files or a folder and attaches what is chosen.
  pub(super) fn pick_attachments(&mut self, directories: bool, window: &mut Window, cx: &mut Context<Self>) {
    let chosen = cx.prompt_for_paths(PathPromptOptions { files: !directories, directories, multiple: true, prompt: Some("Attach".into()) });
    cx.spawn_in(window, async move |this, cx| {
      let Ok(Ok(Some(paths))) = chosen.await else { return };
      // Chosen pictures wait as thumbnails too, like dropped ones.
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
    if trigger.kind == completion::Kind::Skill && self.skills.is_none() {
      self.skills = Some(completion::load_skills(&self.conversation.folder));
    }
    let entries = completion::entries(&trigger, &self.files, self.skills.as_deref().unwrap_or(&[]), &self.commands);
    // The commands are the assistant's own, so it is started to tell them when `/` is typed before the first message.
    if trigger.kind == completion::Kind::Command && self.commands.is_empty() && self.process.is_none() {
      cx.emit(ChatEvent::Connect);
    }
    self.completion_scroll.scroll_to_item(0);
    self.completion = (!entries.is_empty()).then_some(Completion { trigger, entries, active: 0 });
    cx.notify();
  }

  /// Moves the row the keys are on, stopping at the ends.
  pub(super) fn move_completion(&mut self, step: isize, cx: &mut Context<Self>) {
    if let Some(menu) = &mut self.completion {
      menu.active = menu.active.saturating_add_signed(step).min(menu.entries.len() - 1);
      self.completion_scroll.scroll_to_item(menu.active);
      cx.notify();
    }
  }

  /// Takes a row of the list: a file becomes a chip, a skill or command replaces the word typed.
  pub(super) fn choose_completion(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
    let Some(menu) = self.completion.take() else { return };
    let Some(entry) = menu.entries.get(index).cloned() else { return };
    let (text, cursor) = {
      let input = self.input.read(cx);
      (input.value().to_string(), input.cursor().min(input.value().len()))
    };
    let (before, after) = (&text[..menu.trigger.start.min(cursor)], &text[cursor..]);
    let replacement = match &entry.path {
      Some(path) => {
        self.attach(self.conversation.folder.join(path));
        String::new()
      }
      None => entry.insert.clone(),
    };
    let text = format!("{before}{replacement}{after}");
    self.input.update(cx, |input, cx| input.set_value(text, window, cx));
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
        // As wide as the box, on its top edge, with no line where they meet.
        .left_0()
        .right_0()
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

  /// The thumbnails above the text: a cross takes one away, and a click shows it large.
  pub(super) fn render_images(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    if self.images.is_empty() && self.attachments.is_empty() && self.cites.is_empty() {
      return None;
    }
    let palette = colors(cx);
    let link = cx.theme().link;
    // A file or folder is a chip with its name as a link; the whole path shows when the pointer rests on it.
    let chips: Vec<AnyElement> = self
      .attachments
      .iter()
      .map(|(path, directory)| {
        let removed = path.clone();
        let full = SharedString::from(path.display().to_string());
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let lead = if *directory {
          Icon::empty().path("icons/folder.svg").size_4().text_color(cx.theme().muted_foreground).into_any_element()
        } else {
          crate::file_icons::render(path, cx).into_any_element()
        };
        h_flex()
          .id(SharedString::from(format!("chat-attachment-{}", path.display())))
          .h_8()
          .pl_2()
          .pr_1()
          .gap_1p5()
          .items_center()
          .rounded_md()
          .border_1()
          .border_color(palette.border)
          .child(lead)
          .child(div().text_sm().text_color(link).underline().child(name))
          .child(
            Button::new(SharedString::from(format!("chat-attachment-remove-{}", removed.display())))
              .ghost()
              .xsmall()
              .rounded_md()
              .icon(IconName::Close)
              .tooltip("Remove")
              .on_click(cx.listener(move |this, _, _, cx| {
                this.attachments.retain(|(path, _)| path != &removed);
                cx.notify();
              })),
          )
          .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx))
          .into_any_element()
      })
      .collect();
    let thumbs = self.images.iter().enumerate().map(|(at, path)| {
      let (shown, removed) = (path.clone(), path.clone());
      crate::message_box::picture_tile(
        "chat",
        path,
        at + 1,
        cx.listener(move |this, _, window, cx| this.remove_picture(&removed, window, cx)),
        // A click shows the picture large.
        Some(Rc::new(cx.listener(move |this, _, _, cx| {
          this.preview = Some(shown.clone());
          cx.notify();
        }))),
        cx,
      )
    });
    // Collected first: drawing the quotes needs the context the thumbnails still borrow.
    let thumbs: Vec<_> = thumbs.collect();
    let cites = self.render_cites(cx);
    Some(h_flex().gap_2().flex_wrap().items_center().pb_1().children(cites).children(thumbs).children(chips).into_any_element())
  }

  /// The branch checked out where the conversation works.
  pub(crate) fn branch(folder: &Path) -> Option<SharedString> {
    // The `HEAD` file answers without opening the repository, which is too slow for drawing.
    let git = folder.join(".git");
    let folder = match std::fs::read_to_string(&git) {
      Ok(pointer) => PathBuf::from(pointer.strip_prefix("gitdir:")?.trim()),
      Err(_) => git,
    };
    let head = std::fs::read_to_string(folder.join("HEAD")).ok()?;
    head.trim().strip_prefix("ref: refs/heads/").map(|branch| SharedString::from(branch.to_string()))
  }

  /// The message box: the field, the paperclip, the model and the send button; above it the answer being replied to.
  pub(super) fn render_box(&self, window: &Window, cx: &mut Context<Self>) -> Div {
    let written = !self.input.read(cx).value().trim().is_empty() || !self.images.is_empty() || !self.attachments.is_empty();
    // Red to stop the agent while it works; otherwise gray while there is nothing to send and blue once there is.
    let send = if self.conversation.working && !written {
      crate::message_box::stop_button("chat-stop", cx.listener(|this, _, _, cx| this.stop(cx)), cx)
    } else {
      crate::message_box::send_button("chat-send", written, "Send", cx.listener(|this, _, window, cx| this.submit(window, cx)), cx)
    };
    // The chat is told what to attach through its handle, so that the files become chips and not text.
    let chat = cx.entity().downgrade();
    let attach = attach_button(
      "chat-attach",
      move |directories, window, cx| {
        let _ = chat.update(cx, |chat, cx| chat.pick_attachments(directories, window, cx));
      },
      cx,
    );
    let pasting = cx.entity().downgrade();
    let on_paste = move |clipboard: &ClipboardItem, window: &mut Window, cx: &mut App| {
      let folded = pasting.update(cx, |chat, cx| crate::message_box::fold_paste(clipboard, &chat.input, &mut chat.pasted, window, cx));
      folded.unwrap_or(false)
    };
    // What waits to be sent once the assistant is done, each of which can be taken back.
    let later = self.later.iter().enumerate().map(|(at, message)| {
      let cancel = Button::new(("chat-unqueue", at)).on_click(cx.listener(move |this, _, _, cx| {
        if at < this.later.len() {
          this.later.remove(at);
        }
        cx.notify();
      }));
      // Only the uppermost strip is rounded, so that the stack reads as one piece with the box.
      box_strip("icons/clock.svg", "Queued", message, cancel, at == 0, cx)
    });
    let later: Vec<_> = later.collect();
    // The answer the next message replies to, in a strip that sits on the top edge of the box.
    let reply = self.replying.as_deref().map(|text| {
      let cancel = Button::new("chat-reply-cancel").on_click(cx.listener(|this, _, _, cx| {
        this.replying = None;
        cx.notify();
      }));
      box_strip("icons/reply.svg", "Replying to", text, cancel, later.is_empty(), cx)
    });
    let send = h_flex().gap_1().items_center().child(send);
    // See-through, so that the messages show under it.
    v_flex()
      .relative()
      .w_full()
      // While the list is open, the keys move in it and a row is taken with Enter; otherwise they reach the field as always.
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
        } else if this.conversation.working {
          // As in the terminal, Escape stops what the assistant is doing.
          this.stop(cx);
          cx.stop_propagation();
        }
      }))
      .children(self.render_completion(cx))
      .children(later)
      .children(reply)
      .child(
        message_card_with(
          self.render_images(cx),
          &self.input,
          attach,
          h_flex().gap_1().items_center().children(self.model_button(cx)).child(send),
          on_paste,
          window,
          cx,
        )
        // The theme's own background is see-through, so the box is filled with the same color made solid: the messages must not show
        // through it.
        .bg(Hsla { a: 1., ..cx.theme().background }),
      )
  }
}

/// One strip on the top edge of the message box: its icon and title, the text on one line, and the button that takes it away.
/// `top` rounds the corners of the strip that has no other strip above it.
fn box_strip(icon: &'static str, title: &'static str, text: &str, cancel: Button, top: bool, cx: &App) -> Div {
  let muted = cx.theme().muted_foreground;
  let preview = text.split_whitespace().collect::<Vec<_>>().join(" ");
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
    .child(Icon::empty().path(icon).size_3p5().flex_none())
    .child(Label::new(title).font_weight(FontWeight::SEMIBOLD).text_color(cx.theme().foreground))
    .child(div().flex_1().min_w_0().truncate().child(preview))
    .child(cancel.ghost().xsmall().icon(Icon::new(IconName::Close).text_color(muted)))
}
