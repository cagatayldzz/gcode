//! What the config folder of the open project says (see `ws_storage::ProjectConfig`): editor settings, recommended extensions, and the
//! problems of its files. The commands of the folder are read when the scripts are listed, and the agent instructions when an agent
//! starts. Nothing in the folder runs by itself or approves anything.

use super::*;
use ws_storage::ProjectConfig;

impl Workspace {
  /// Reads the folder of the open project now (a few small files) and applies it. The window tells the user what is wrong with a file.
  pub(super) fn reload_project_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let config = self.projects.active.as_deref().map(ProjectConfig::load).unwrap_or_default();
    let announce = !config.problems.is_empty();
    self.apply_project_config(config.clone(), cx);
    if announce {
      self.announce_config_problems(&config, window, cx);
    }
    self.recommend_extensions(&config, window, cx);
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

  /// Tells the user, once for a project that is opened, about a recommended extension they do not have. It is only a suggestion.
  fn recommend_extensions(&mut self, config: &ProjectConfig, window: &mut Window, cx: &mut Context<Self>) {
    let missing: Vec<&String> = config.recommended_extensions.iter().filter(|id| !extensions::is_installed(id, cx)).collect();
    if missing.is_empty() || !self.projects.active.clone().is_some_and(|root| self.recommended_told.insert(root)) {
      return;
    }
    let names = missing.iter().map(|id| id.as_str()).collect::<Vec<_>>().join(", ");
    let workspace = cx.entity().downgrade();
    window.push_notification(
      Notification::info(format!("This project recommends the {names} extension{}.", if missing.len() == 1 { "" } else { "s" }))
        .id::<ProjectConfig>()
        .action(move |_, _, _| {
          let workspace = workspace.clone();
          Button::new("show-recommended-extensions").small().label("View").on_click(move |_, _, cx| {
            let _ = workspace.update(cx, |this, cx| {
              this.sidebar_tab = SidebarTab::Extensions;
              this.extensions_panel.update(cx, |panel, cx| panel.ensure_loaded(cx));
              cx.notify();
            });
          })
        }),
      cx,
    );
  }
}
