//! Workspace actions for the AI commit message generator.

use super::*;
use ws_commitgen::DEFAULT_INSTRUCTIONS;

// The AI commit message generator is part of the app; it is not an extension.
impl Workspace {
  /// The sparkle button of the commit box, with the generator's settings in its right-click menu.
  pub(super) fn commit_generate_control(&self, chosen: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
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
        // Right click: the settings of the generator.
        .context_menu(move |menu, _, _| {
          let settings = workspace.clone();
          menu.item(
            PopupMenuItem::new("Settings")
              .icon(Icon::empty().path("icons/settings-2.svg"))
              .on_click(move |_, window, cx| settings.update(cx, |this, cx| this.open_commit_settings(window, cx))),
          )
        })
        .into_any_element(),
    )
  }

  /// Opens the dialog for the commit message generator: the commit message settings and the commit instructions.
  pub(crate) fn open_commit_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let (mut config, instructions) = {
      let model = self.settings.read(cx);
      (model.commitgen.clone(), model.preferences.commit_instructions.clone())
    };
    // The form shows the saved key, so it is read from the credential store now, when the user asks for the settings.
    config.resolve_api_key(&commit_key_store(cx));
    let form = cx.new(|cx| CommitSettings::new(config, instructions, window, cx));
    self._dialog_subscription = Some(cx.subscribe_in(&form, window, |this, _, saved: &CommitSettingsSaved, window, cx| {
      // The key goes to the credential store; `commit.json` keeps only a reference to it.
      let mut saved_config = saved.config.clone();
      if let Err(error) = saved_config.save(&ws_commitgen::config_path(), &commit_key_store(cx)) {
        window.push_notification(crate::failure(format!("Could not save the commit message settings: {error}")), cx);
        return;
      }
      let (config, instructions) = (saved_config, saved.instructions.clone());
      this.settings.update(cx, |model, cx| {
        model.commitgen = config;
        model.preferences.commit_instructions = instructions;
        cx.notify();
      });
      window.close_dialog(cx);
    }));
    window.open_dialog(cx, move |dialog, _, _| dialog.centered_modal().title("commit message settings").width(px(600.)).p_5().child(form.clone()));
  }

  /// Capture the current patch and provider settings before requesting a message in the background.
  pub(super) fn generate_commit_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let (Some(root), Some(git)) = (self.projects.active.clone(), self.git.as_ref()) else { return };
    if self.generating {
      return;
    }
    let files: Vec<PathBuf> = git.changes.iter().filter(|change| !self.excluded.contains(&change.path)).map(|change| change.path.clone()).collect();
    if files.is_empty() {
      window.push_notification(crate::failure("Choose at least one changed file to describe."), cx);
      return;
    }
    let store = commit_key_store(cx);
    let (mut config, instructions) = {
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
        // Reading the key starts a system program, so it happens here, off the interface thread.
        config.resolve_api_key(&store);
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

/// Where the commit message API key is kept: the system credential store, in its own namespace while a simulator is active so a
/// simulated run never reads or replaces the user's key.
pub(crate) fn commit_key_store(cx: &App) -> ws_hosting::KeychainStore {
  ws_hosting::KeychainStore::new(ws_simulations::is_active(cx).then(|| format!("simulator:{}", ws_storage::data_dir().display())))
}
