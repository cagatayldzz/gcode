//! Shared editor-group commands and the searchable list of open tabs.

use super::*;
use crate::strings::tr;
use crate::{
  settings::{SettingsModel, Store},
  CloseAllEditorTabs, CloseSavedEditorTabs, ShowOpenedEditors,
};
use gpui_kit::component::{
  command::{Command, CommandItem, CommandState},
  h_flex,
  label::Label,
  Selectable as _,
};

actions!(
  app,
  [
    // Toggle the profile's temporary editor tabs.
    TogglePreviewEditors,
  ]
);

impl EditorPanel {
  /// Fit file and report tabs flush into the strip; the close control keeps its space even when its icon is hidden.
  pub(super) fn editor_tab(&self, id: SharedString, label: impl IntoElement, active: bool, close: impl IntoElement, cx: &App) -> Stateful<Div> {
    crate::components::strip_tab(id, label, active, close, cx).flex_none()
  }

  /// Use the same tab preference in both editor groups of the profile.
  pub(crate) fn set_tab_preferences(&mut self, settings: Entity<SettingsModel>) {
    self.tab_preferences = Some(Store(settings));
  }

  /// Whether the headers of the enclosing blocks stay in sight: an experiment, off until the profile turns it on.
  pub(super) fn sticky_scroll_enabled(&self, cx: &App) -> bool {
    self.tab_preferences.as_ref().is_some_and(|store| store.0.read(cx).preferences.experiment_enabled(ws_storage::Experiment::StickyScroll))
  }

  /// Keep the default preview behavior for standalone, unconfigured editor panels.
  pub(super) fn preview_editors_enabled(&self, cx: &App) -> bool {
    self.tab_preferences.as_ref().is_none_or(|store| store.0.read(cx).preferences.preview_editors)
  }

  /// Whether the minimap is hidden by the profile.
  pub(super) fn minimap_hidden(&self, cx: &App) -> bool {
    self.tab_preferences.as_ref().is_some_and(|store| store.0.read(cx).preferences.hide_minimap)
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

  /// The second group's end of the tab strip: only the button that gives it the whole area.
  pub(crate) fn tab_strip_actions(&self) -> impl IntoElement {
    let first = self.maximizes_first;
    h_flex()
      .flex_none()
      .px_1()
      .items_center()
      // Pressing the button twice quickly only toggles it twice.
      .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
      .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
      // The second group of a split can take the whole area, which closes the first group's column.
      .children(self.maximizing.map(|maximized| {
        Button::new("split-maximize")
          .ghost()
          .small()
          .size_7()
          .rounded_md()
          .icon(Icon::empty().path(if maximized { "icons/minimize-2.svg" } else { "icons/maximize-2.svg" }))
          .tooltip(if maximized { tr("tabActionsRestorePanelE") } else { tr("tabActionsMaximizePanelE") })
          .accessibility_label(if maximized { tr("tabActionsRestoreThePanel") } else { tr("tabActionsMaximizeThePanel") })
          .on_click(move |_, window, cx| {
            if first {
              window.dispatch_action(Box::new(crate::ToggleFirstMaximize), cx)
            } else {
              window.dispatch_action(Box::new(crate::ToggleSplitMaximize), cx)
            }
          })
      }))
  }

  /// The layout buttons at the right of the window's title band: the bottom terminal and the split editor.
  // The commands are sent from the window, not from this group's own focus: while the terminals or the devices take the second group's
  // place the group is not drawn, and a focus that is not on screen reaches nothing.
  pub(crate) fn layout_buttons(&self) -> impl IntoElement {
    h_flex()
      .flex_none()
      .gap_0p5()
      .px_1()
      .items_center()
      // The band zooms the window on a double click: it stops here, so pressing a button twice quickly only toggles it twice.
      .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
      .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
      .child(
        Button::new("terminal-drawer-from-tabs")
          .ghost()
          .small()
          .size_7()
          .rounded_md()
          .icon(Icon::empty().path("icons/panel-bottom.svg"))
          .selected(self.bottom_terminal)
          .tooltip(tr("commonToggleBottomTerminal"))
          .on_click(move |_, window, cx| window.dispatch_action(Box::new(crate::ToggleBottomTerminal), cx)),
      )
      .child(
        Button::new("split-editor-from-tabs")
          .ghost()
          .small()
          .size_7()
          .rounded_md()
          .icon(Icon::empty().path("icons/columns-2.svg"))
          .tooltip(tr("commonToggleSplitEditor"))
          .on_click(move |_, window, cx| window.dispatch_action(Box::new(crate::ToggleEditorSplit), cx)),
      )
  }

  /// The empty second group: a short list of what can open in it, in place of the message about files.
  pub(super) fn render_surfaces(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let surface = |id, title, about, icon, action: Box<dyn Action>| {
      let focus = self.focus_handle.clone();
      crate::components::Surface { id, title, about, icon, open: Box::new(move |window, cx| focus.dispatch_action(action.as_ref(), window, cx)) }
    };
    let mut surfaces =
      vec![surface("surface-terminal", "Terminal", tr("tabActionsAShellInThisProject"), "icons/terminal.svg", Box::new(crate::ShowTerminalPane))];
    surfaces.push(surface(
      "surface-browser",
      tr("commonBrowser"),
      tr("commonAPageSuchAsYourLocal"),
      "icons/globe.svg",
      Box::new(crate::ShowBrowserPane),
    ));
    if self.surfaces.unwrap_or(false) {
      surfaces.push(surface(
        "surface-device",
        tr("commonDevice"),
        tr("commonASimulatorOrAnEmulator"),
        "icons/smartphone.svg",
        Box::new(crate::ShowSimulatorPane),
      ));
    }
    crate::components::surface_picker(surfaces, cx)
  }

  /// Show this group's open editors, including unsaved files, in a Kit command picker.
  pub(super) fn show_opened_editors(&mut self, _: &ShowOpenedEditors, window: &mut Window, cx: &mut Context<Self>) {
    let panel = cx.entity();
    let state = cx.new(|cx| CommandState::new(window, cx));
    let picker = cx.new(|cx: &mut Context<OpenedEditors>| {
      let changes = cx.observe(&panel, |_, _, cx| cx.notify());
      OpenedEditors { panel: panel.downgrade(), state: state.clone(), _changes: changes }
    });
    window.open_dialog(cx, move |dialog, _, _| {
      dialog
        .text_size(crate::theme::FONT_SIZE)
        .title(tr("tabActionsOpenedEditors"))
        .width(crate::components::PICKER_WIDTH)
        .p_3()
        .child(picker.clone())
    });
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
              .tooltip(tr("tabActionsCloseEditor"))
              .on_click(move |_, window, cx| {
                cx.stop_propagation();
                let _ = panel.update(cx, |editor, cx| {
                  if let Some(index) = editor.tabs.items.iter().position(|path| *path == close_target) {
                    editor.close_tab(index, window, cx);
                  }
                });
              }),
          )
      })
    });
    let mut picker = Command::new(&self.state)
      .bordered(false)
      .max_h(rems(18.))
      .placeholder(tr("tabActionsFilterOpenedEditors"))
      .empty(|_, _, cx| Label::new(tr("tabActionsNoMatchingOpenEditors")).text_color(cx.theme().muted_foreground).p_2())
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
