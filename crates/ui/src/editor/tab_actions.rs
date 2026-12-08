//! Shared editor-group commands and the searchable list of open tabs.

use super::*;
use crate::{
  settings::{SettingsModel, Store},
  CloseAllEditorTabs, CloseSavedEditorTabs, ShowOpenedEditors,
};
use gpui_kit::component::{
  command::{Command, CommandItem, CommandState},
  h_flex,
  label::Label,
  menu::{DropdownMenu as _, PopupMenuItem},
};

actions!(
  app,
  [
    // Toggle the profile's temporary editor tabs.
    TogglePreviewEditors,
  ]
);

/// The width of the open editor picker.
const OPENED_EDITORS_WIDTH: Pixels = px(520.);

impl EditorPanel {
  /// Draw the compact pill used for file and report tabs in an editor group.
  pub(super) fn compact_tab(&self, id: SharedString, label: impl IntoElement, active: bool, close: impl IntoElement, cx: &App) -> Stateful<Div> {
    let palette = crate::theme::colors(cx);
    h_flex()
      .id(id)
      .group("editor-tab")
      .flex_none()
      .h_7()
      .gap_1()
      .px_2()
      .items_center()
      .rounded_md()
      .border_1()
      .border_color(cx.theme().transparent)
      .text_size(crate::theme::FONT_SIZE_SM)
      .text_color(palette.text_secondary)
      .cursor_pointer()
      .hover(|tab| tab.bg(palette.hover))
      .when(active, |tab| tab.bg(palette.hover).border_color(palette.control_border).text_color(palette.text))
      .child(label)
      .child(div().flex_none().when(!active, |button| button.opacity(0.).group_hover("editor-tab", |button| button.opacity(1.))).child(close))
  }

  /// Use the same tab preference in both editor groups of the profile.
  pub(crate) fn set_tab_preferences(&mut self, settings: Entity<SettingsModel>) {
    self.tab_preferences = Some(Store(settings));
  }

  /// Keep the default preview behavior for standalone, unconfigured editor panels.
  pub(super) fn preview_editors_enabled(&self, cx: &App) -> bool {
    self.tab_preferences.as_ref().is_none_or(|store| store.0.read(cx).preferences.preview_editors)
  }

  /// Change the profile preference without closing the current preview.
  pub(super) fn toggle_preview_editors(&mut self, _: &TogglePreviewEditors, _: &mut Window, cx: &mut Context<Self>) {
    if let Some(store) = &self.tab_preferences {
      store.update(cx, |preferences| preferences.preview_editors = !preferences.preview_editors);
    }
  }

  /// Keep the current preview as a regular tab when previews are disabled.
  pub(crate) fn keep_preview_when_disabled(&mut self, cx: &mut Context<Self>) {
    if self.tabs.preview.take().is_some() {
      cx.notify();
    }
  }

  /// Apply the existing close rules to a group or a tab context menu.
  pub(super) fn close_matching_tabs(&mut self, command: TabCommand, index: usize) {
    let closing: Vec<_> = self.matching_tabs(command, index).rev().collect();
    for index in closing {
      self.remove_tab(index);
    }
    if self.closes_search_report(command) {
      self.search_report = None;
      self.report_active = false;
    }
    self.tabs.close_order.reset();
  }

  /// Close all eligible tabs in this group.
  pub(super) fn close_all_editor_tabs(&mut self, _: &CloseAllEditorTabs, _: &mut Window, cx: &mut Context<Self>) {
    self.close_matching_tabs(TabCommand::CloseAll, self.tabs.active);
    self.announce(cx);
  }

  /// Close saved tabs while keeping dirty and pinned tabs open.
  pub(super) fn close_saved_editor_tabs(&mut self, _: &CloseSavedEditorTabs, _: &mut Window, cx: &mut Context<Self>) {
    self.close_matching_tabs(TabCommand::CloseSaved, self.tabs.active);
    self.announce(cx);
  }

  /// Place the split shortcut and overflow menu at the end of the tab strip.
  pub(super) fn tab_strip_actions(&self, cx: &Context<Self>) -> impl IntoElement {
    let panel = cx.weak_entity();
    let focus = self.focus_handle.clone();
    let menu_focus = focus.clone();
    h_flex()
      .flex_none()
      .gap_1()
      .px_2()
      .items_center()
      .child(
        Button::new("split-editor-from-tabs")
          .ghost()
          .xsmall()
          .icon(Icon::empty().path("icons/columns-2.svg").size_4())
          .tooltip("Toggle Split Editor")
          .on_click(move |_, window, cx| focus.dispatch_action(&crate::ToggleEditorSplit, window, cx)),
      )
      .child(
        Button::new("editor-tab-options")
          .ghost()
          .xsmall()
          .icon(Icon::empty().path("icons/ellipsis.svg").size_4())
          .tooltip("Editor Actions")
          .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, cx| {
            let Some(panel) = panel.upgrade() else { return menu };
            let editor = panel.read(cx);
            menu
              .accessibility_label("Editor Actions")
              .action_context(menu_focus.clone())
              .menu("Show Opened Editors", Box::new(ShowOpenedEditors))
              .separator()
              .item(
                PopupMenuItem::new("Close All")
                  .action(Box::new(CloseAllEditorTabs))
                  .disabled(editor.matching_tabs(TabCommand::CloseAll, editor.tabs.active).next().is_none() && editor.search_report.is_none()),
              )
              .item(
                PopupMenuItem::new("Close Saved")
                  .action(Box::new(CloseSavedEditorTabs))
                  .disabled(editor.matching_tabs(TabCommand::CloseSaved, editor.tabs.active).next().is_none()),
              )
              .separator()
              .item(PopupMenuItem::new("Enable Preview Editors").checked(editor.preview_editors_enabled(cx)).action(Box::new(TogglePreviewEditors)))
          }),
      )
  }

  /// Show this group's open editors, including unsaved files, in a Kit command picker.
  pub(super) fn show_opened_editors(&mut self, _: &ShowOpenedEditors, window: &mut Window, cx: &mut Context<Self>) {
    let panel = cx.entity();
    let state = cx.new(|cx| CommandState::new(window, cx));
    let picker = cx.new(|cx: &mut Context<OpenedEditors>| {
      let changes = cx.observe(&panel, |_, _, cx| cx.notify());
      OpenedEditors { panel: panel.downgrade(), state: state.clone(), _changes: changes }
    });
    window.open_dialog(cx, move |dialog, _, _| dialog.title("Opened Editors").width(OPENED_EDITORS_WIDTH).p_3().child(picker.clone()));
    window.defer(cx, move |window, cx| state.update(cx, |state, cx| state.focus(window, cx)));
  }
}

/// Own the search input and follow tab changes while the picker is open.
struct OpenedEditors {
  panel: WeakEntity<EditorPanel>,
  state: Entity<CommandState>,
  _changes: Subscription,
}

impl Render for OpenedEditors {
  /// List open file tabs by recent use, and include the search report when open.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let Some(panel) = self.panel.upgrade() else { return gpui_kit::Empty.into_any_element() };
    let editor = panel.read(cx);
    let mut paths = editor.tabs.items.clone();
    paths.sort_by_key(|path| std::cmp::Reverse(editor.recent.iter().position(|recent| recent == path)));
    let mut targets: Vec<_> = paths.iter().cloned().map(Some).collect();
    let rows = paths.iter().map(|path| {
      let name = display_name(path);
      let dirty = editor.is_dirty(path);
      let detail = path.parent().map(crate::components::display_path).unwrap_or_default();
      let target = path.clone();
      let panel = self.panel.clone();
      CommandItem::new().label(name.clone()).keywords([detail.clone()]).child(move |_, cx| {
        let close_target = target.clone();
        let panel = panel.clone();
        h_flex()
          .w_full()
          .gap_2()
          .items_center()
          .child(crate::file_icons::render(&target, cx))
          .child(Label::new(name.clone()).whitespace_nowrap())
          .child(
            Label::new(detail.clone())
              .flex_1()
              .min_w_0()
              .text_ellipsis()
              .whitespace_nowrap()
              .overflow_hidden()
              .text_color(cx.theme().muted_foreground),
          )
          .when(dirty, |row| row.child(Label::new("•").text_color(cx.theme().muted_foreground)))
          .child(
            Button::new(SharedString::from(format!("opened-editor-close:{}", target.display())))
              .ghost()
              .xsmall()
              .icon(IconName::Close)
              .tooltip("Close Editor")
              .on_click(move |_, _, cx| {
                cx.stop_propagation();
                let _ = panel.update(cx, |editor, cx| {
                  if let Some(index) = editor.tabs.items.iter().position(|path| *path == close_target) {
                    editor.close_tab(index, cx);
                  }
                });
              }),
          )
      })
    });
    let mut picker = Command::new(&self.state)
      .bordered(false)
      .max_h(rems(18.))
      .placeholder("Filter opened editors")
      .empty(|_, _, cx| Label::new("No matching open editors.").text_color(cx.theme().muted_foreground).p_2())
      .items(rows);
    if let Some((title, _)) = &editor.search_report {
      targets.push(None);
      picker = picker.item(CommandItem::new().label(title.clone()));
    }
    let panel = self.panel.clone();
    picker
      .on_confirm(move |index, window, cx| {
        let Some(target) = targets.get(index.row).cloned() else { return };
        window.close_dialog(cx);
        // Focus the chosen document after the dialog restores the previous focus.
        let panel = panel.clone();
        window.defer(cx, move |window, cx| {
          let _ = panel.update(cx, |editor, cx| {
            if let Some(path) = target {
              if let Some(index) = editor.tabs.items.iter().position(|open| *open == path) {
                editor.activate(index, cx);
              }
            } else if editor.search_report.is_some() {
              editor.report_active = true;
              editor.announce(cx);
            }
            editor.focus_document(window, cx);
          });
        });
      })
      .into_any_element()
  }
}
