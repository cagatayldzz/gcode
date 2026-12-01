//! Resolves file-level EditorConfig indentation and project defaults.

use ec4rs::property::IndentStyle;
use std::path::Path;
use ws_storage::ProjectEditorSettings;

// GPUI Kit allocates one space per column when inserting a soft tab.
const MAX_TAB_WIDTH: usize = 32;

/// Stores the file-specific indentation overrides resolved from EditorConfig.
#[derive(Default)]
pub(super) struct FileIndentation {
  width: Option<usize>,
  hard_tabs: Option<bool>,
}

impl FileIndentation {
  /// Look up EditorConfig options for the path.
  pub(super) fn read(path: &Path) -> Self {
    let Ok(mut config) = ec4rs::properties_of(path) else { return Self::default() };
    config.use_fallbacks();
    let width = |key| config.get_raw_for_key(key).into_str().parse::<usize>().ok().filter(|width| (1..=MAX_TAB_WIDTH).contains(width));
    let style = config.get::<IndentStyle>().ok();
    let hard_tabs = style.map(|style| matches!(style, IndentStyle::Tabs));
    let width =
      if hard_tabs == Some(true) { width("tab_width").or_else(|| width("indent_size")) } else { width("indent_size").or_else(|| width("tab_width")) };
    Self { width, hard_tabs }
  }

  /// Merge file overrides into the project's editor defaults.
  pub(super) fn apply(&self, mut settings: ProjectEditorSettings) -> ProjectEditorSettings {
    settings.tab_size = self.width.unwrap_or(settings.tab_size);
    settings.hard_tabs = self.hard_tabs.unwrap_or(settings.hard_tabs);
    settings
  }
}
