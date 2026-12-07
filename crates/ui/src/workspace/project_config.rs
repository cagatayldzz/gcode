//! What the config folder of the open project says (see `ws_storage::ProjectConfig`): editor settings, recommended extensions, and the
//! problems of its files. The commands of the folder are read when the scripts are listed, and the agent instructions when an agent
//! starts. Nothing in the folder runs by itself or approves anything.

use super::*;
use ws_storage::ProjectConfig;

/// How many times startup messages wait for the window's root layer before they are dropped.
const ROOT_WAIT_ATTEMPTS: u32 = 40;

/// The pause between two checks for the window's root layer.
const ROOT_WAIT_INTERVAL: Duration = Duration::from_millis(50);

impl Workspace {
  /// Reads the folder of the open project now (a few small files) and applies it. The window tells the user what is wrong with a file.
  pub(super) fn reload_project_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    let config = ProjectConfig::load(&root);
    self.apply_project_config(config.clone(), cx);
    if config.problems.is_empty() {
      return;
    }
    // On startup the Kit attaches its root layer (which owns the notifications) only after the workspace constructor returns, and a
    // deferred callback can still run before that. Pushing a notification without the layer panics, and the panic would unwind into the
    // platform's launch handler and abort the app. So wait until the layer exists, and give up quietly if it never does.
    cx.spawn_in(window, async move |this, cx| {
      for _ in 0..ROOT_WAIT_ATTEMPTS {
        let delivered = this.update_in(cx, |this, window, cx| {
          // The window was closed or the layer is not attached yet: try again on the next tick.
          if !matches!(window.root::<gpui_kit::base::Root>(), Some(Some(_))) {
            return false;
          }
          // A project switch or configuration update can supersede these messages before delivery.
          if this.projects.active.as_ref() == Some(&root) && this.project_config == config {
            this.announce_config_problems(&config, window, cx);
          }
          true
        });
        // A closed workspace ends the wait, and so does a delivered message.
        if delivered.unwrap_or(true) {
          return;
        }
        cx.background_executor().timer(ROOT_WAIT_INTERVAL).await;
      }
    })
    .detach();
  }

  /// Makes `config` what the window follows: the editors use its settings, the Extensions view marks what it recommends.
  pub(super) fn apply_project_config(&mut self, config: ProjectConfig, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    for panel in self.editor_panels() {
      panel.update(cx, |editor, cx| editor.set_config_overrides(root.clone(), config.editor, cx));
    }
    let recommended = config.recommended_extensions.clone();
    self.extensions_panel.update(cx, |panel, cx| panel.set_recommended(recommended, cx));
    if self.project_config != config {
      self.project_config = config;
      cx.notify();
    }
  }

  /// Show diagnostics from project configuration files that could not be fully applied.
  fn announce_config_problems(&self, config: &ProjectConfig, window: &mut Window, cx: &mut Context<Self>) {
    let Some(first) = config.problems.first() else { return };
    let more = config.problems.len() - 1;
    let folder = ws_storage::config_folder();
    let message = if more == 0 { format!("{folder}/{first}") } else { format!("{folder}/{first} (and {more} more)") };
    window.push_notification(crate::failure(message), cx);
  }
}
