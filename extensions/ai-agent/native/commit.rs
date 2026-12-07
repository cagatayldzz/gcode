//! Workspace actions for the AI commit message generator.

use super::*;
use ws_commitgen::DEFAULT_INSTRUCTIONS;

// Keep the optional commit-generation actions with the extension that enables them.
impl Workspace {
  /// Contribute the generation control only while the extension is enabled.
  pub(super) fn agent_commit_control(&self, chosen: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
    if !crate::extensions::is_enabled(crate::agent_commands::EXTENSION_ID, cx) {
      return None;
    }
    let workspace = cx.entity();
    let palette = colors(cx);
    Some(
      div()
        .id("generate-message-area")
        .absolute()
        .right_1()
        .bottom_1()
        .child(
          Button::new("generate-message")
            .custom(ButtonCustomVariant::new(cx).color(palette.surface).foreground(cx.theme().primary).hover(palette.hover).active(palette.hover))
            .cursor_pointer()
            .small()
            .icon(Icon::empty().path("icons/sparkles.svg"))
            .loading(self.generating)
            .disabled(chosen == 0 || self.generating)
            .tooltip("Generate the summary and description with AI")
            .on_click(cx.listener(|this, _, window, cx| this.generate_commit_message(window, cx))),
        )
        // Right click: the settings of the generator, and switching the extension off or removing it.
        .context_menu(move |menu, _, _| {
          let (settings, disable, remove) = (workspace.clone(), workspace.clone(), workspace.clone());
          menu
            .item(
              PopupMenuItem::new("Settings")
                .icon(Icon::empty().path("icons/settings-2.svg"))
                .on_click(move |_, window, cx| settings.update(cx, |this, cx| this.open_commit_settings(window, cx))),
            )
            .separator()
            .item(
              PopupMenuItem::new("Disable")
                .icon(Icon::empty().path("icons/circle-slash.svg"))
                .on_click(move |_, window, cx| disable.update(cx, |this, cx| this.confirm_disable_ai_agent(window, cx))),
            )
            .item(
              PopupMenuItem::new("Remove")
                .icon(Icon::empty().path("icons/trash.svg"))
                .on_click(move |_, window, cx| remove.update(cx, |this, cx| this.confirm_remove_ai_agent(window, cx))),
            )
        })
        .into_any_element(),
    )
  }

  /// Opens the dialog for the commit message generator: the commit message settings and the commit instructions.
  pub(crate) fn open_commit_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let (config, instructions) = {
      let model = self.settings.read(cx);
      (model.commitgen.clone(), model.preferences.commit_instructions.clone())
    };
    let form = cx.new(|cx| CommitSettings::new(config, instructions, window, cx));
    self._dialog_subscription = Some(cx.subscribe_in(&form, window, |this, _, saved: &CommitSettingsSaved, window, cx| {
      if let Err(error) = saved.config.save(&ws_commitgen::config_path()) {
        window.push_notification(crate::failure(format!("Could not save the commit message settings: {error}")), cx);
        return;
      }
      let (config, instructions) = (saved.config.clone(), saved.instructions.clone());
      this.settings.update(cx, |model, cx| {
        model.commitgen = config;
        model.preferences.commit_instructions = instructions;
        cx.notify();
      });
      window.close_dialog(cx);
    }));
    window.open_dialog(cx, move |dialog, _, _| dialog.centered_modal().title("commit message settings").width(px(600.)).p_5().child(form.clone()));
  }

  /// Asks before removing the AI Agent extension from the commit box's menu.
  pub(super) fn confirm_remove_ai_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let panel = self.extensions_panel.clone();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let panel = panel.clone();
      alert
        .centered_modal()
        .title("Remove AI Agent?")
        .description("The AI view with Codex and Claude, and the AI commit messages, stop working until you install it again from Extensions.")
        .width(px(430.))
        .confirm()
        .ok_text("Remove")
        .ok_variant(ButtonVariant::Danger)
        .on_ok(move |_, window, cx| {
          panel.update(cx, |panel, cx| panel.uninstall(crate::agent_commands::EXTENSION_ID.to_string(), window, cx));
          true
        })
    });
  }

  /// Asks before disabling the AI Agent extension from the commit box's menu.
  pub(super) fn confirm_disable_ai_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let panel = self.extensions_panel.clone();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let panel = panel.clone();
      alert
        .centered_modal()
        .title("Disable AI Agent?")
        .description("The AI view with Codex and Claude, and the AI commit messages, are switched off. You can enable it again in Extensions.")
        .width(px(430.))
        .confirm()
        .ok_text("Disable")
        .on_ok(move |_, window, cx| {
          panel.update(cx, |panel, cx| panel.set_enabled(crate::agent_commands::EXTENSION_ID, false, window, cx));
          true
        })
    });
  }

  /// Capture the current patch and provider settings before requesting a message in the background.
  pub(super) fn generate_commit_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let (Some(root), Some(git)) = (self.projects.active.clone(), self.git.as_ref()) else { return };
    if self.generating {
      return;
    }
    if !crate::extensions::is_enabled(crate::agent_commands::EXTENSION_ID, cx) {
      window.push_notification(crate::failure("Install or enable the AI Agent extension to generate commit messages."), cx);
      return;
    }
    let files: Vec<PathBuf> = git.changes.iter().filter(|change| !self.excluded.contains(&change.path)).map(|change| change.path.clone()).collect();
    if files.is_empty() {
      window.push_notification(crate::failure("Choose at least one changed file to describe."), cx);
      return;
    }
    let (config, instructions) = {
      let model = self.settings.read(cx);
      (model.commitgen.clone(), model.preferences.commit_instructions.clone().unwrap_or_else(|| DEFAULT_INSTRUCTIONS.to_string()))
    };
    if config.needs_api_key() {
      window.push_notification(crate::failure("Add your API key to generate commit messages."), cx);
      self.open_commit_settings(window, cx);
      return;
    }
    self.generating = true;
    cx.notify();
    let work = cx.background_executor().spawn({
      let root = root.clone();
      async move {
        let count = files.len();
        let diff = ws_activity::timed(
          "ui",
          || format!("build the diff of {count} files for the commit message"),
          || ws_git::diff_files(&root, &files),
          |result| match result {
            Ok(diff) => format!("ok, {} KB", diff.len() / 1024),
            Err(error) => format!("failed: {error}"),
          },
        )?;
        ws_activity::timed(
          "ui",
          || "write the commit message".into(),
          || ws_commitgen::generate(&config, &instructions, &diff),
          |result| match result {
            Ok(message) => format!("ok: {}", message.summary),
            Err(error) => format!("failed: {error}"),
          },
        )
      }
    });
    cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.generating = false;
        // The user may have moved to another project while the message was being written.
        if this.projects.active.as_ref() == Some(&root) {
          match result {
            Ok(message) => {
              this.commit_summary.update(cx, |input, cx| input.set_value(message.summary, window, cx));
              this.commit_description.update(cx, |input, cx| input.set_value(message.description, window, cx));
            }
            Err(message) => window.push_notification(crate::failure(message), cx),
          }
        }
        cx.notify();
      });
    })
    .detach();
  }
}
