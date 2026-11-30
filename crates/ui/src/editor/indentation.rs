use ec4rs::property::IndentStyle;
use std::path::Path;
use ws_storage::ProjectEditorSettings;

// GPUI Kit allocates one space per column when inserting a soft tab.
const MAX_TAB_WIDTH: usize = 32;

#[derive(Default)]
pub(super) struct FileIndentation {
  width: Option<usize>,
  hard_tabs: Option<bool>,
}

impl FileIndentation {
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

  pub(super) fn apply(&self, mut settings: ProjectEditorSettings) -> ProjectEditorSettings {
    settings.tab_size = self.width.unwrap_or(settings.tab_size);
    settings.hard_tabs = self.hard_tabs.unwrap_or(settings.hard_tabs);
    settings
  }
}
