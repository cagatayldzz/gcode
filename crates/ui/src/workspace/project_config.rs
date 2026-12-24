//! What the config folder of the open project says (see `ws_storage::ProjectConfig`): editor settings, recommended extensions, and the
//! problems of its files. The commands of the folder are read when the scripts are listed, and the agent instructions when an agent
//! starts. Nothing in the folder runs by itself or approves anything.

use super::*;
use crate::strings::trf;
use ws_storage::ProjectConfig;

impl Workspace {
  /// Reads the folder of the open project now (a few small files) and applies it. The window tells the user what is wrong with a file.
  pub(super) fn reload_project_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    let config = ProjectConfig::load(&root);
    self.apply_project_config(config.clone(), cx);
    if config.problems.is_empty() {
      return;
    }
    // On startup the notification layer is not there yet, so the message waits for it.
    self.when_window_ready(window, cx, move |this, window, cx| {
      // A project switch or configuration update can supersede these messages before delivery.
      if this.projects.active.as_ref() == Some(&root) && this.project_config == config {
        this.announce_config_problems(&config, window, cx);
      }
    });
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
    let message = if more == 0 { format!("{folder}/{first}") } else { trf("projectConfigFolderFirstAndMoreMore", &[&folder, &first, &more]) };
    window.push_notification(crate::failure(message), cx);
  }
}
