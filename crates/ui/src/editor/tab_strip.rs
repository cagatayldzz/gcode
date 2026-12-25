//! The tab strip of an editor group and the breadcrumb under it.

use super::{BreadcrumbClicked, EditorPanel, EditorTabAction, FileLocation, FileLocationCommand, TabCommand};
use crate::components::strip;
use crate::menu::MenuOnRightClick as _;
use crate::strings::tr;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    menu::PopupMenuItem,
    ActiveTheme as _, Icon, IconName, Sizable as _,
  },
  *,
};
use std::{path::Path, path::PathBuf};

impl EditorPanel {
  /// The path of the open file under the tabs: its icon, the folders in a quiet color and the name set apart from them.
  pub(super) fn render_breadcrumb(&self, path: &Path, cx: &mut Context<Self>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let relative = self.root.as_deref().and_then(|root| path.strip_prefix(root).ok()).unwrap_or(path);
    // The part of the path above the shown steps, so each step knows the whole path it stands for.
    let mut shown = path.ancestors().nth(relative.components().count()).map(Path::to_path_buf).unwrap_or_default();
    let parts: Vec<_> = relative.components().collect();
    let last = parts.len().saturating_sub(1);
    let mut row = gpui_kit::component::h_flex()
      .id("breadcrumb")
      .flex_none()
      .h_6()
      // The icon stands under the icon of the first tab.
      .pl_3()
      .pr_4()
      .gap_1()
      .items_center()
      .overflow_hidden()
      .whitespace_nowrap()
      .text_size(crate::theme::FONT_SIZE_SM)
      .text_color(muted);
    row = row.child(crate::file_icons::render(path, cx));
    for (index, part) in parts.into_iter().enumerate() {
      shown.push(part);
      // The folders are parted by a small mark; a wider arrow leads to the file itself.
      if index == last && index > 0 {
        row = row.child(Icon::new(IconName::ChevronRight).size_3());
      } else if index > 0 {
        row = row.child(div().child("›"));
      }
      let target = shown.clone();
      let name = part.as_os_str().to_string_lossy().into_owned();
      let step = Button::new(SharedString::from(format!("breadcrumb:{}", target.display())))
        .ghost()
        .xsmall()
        .tooltip(tr("tabStripShowInExplorer"))
        .on_click(cx.listener(move |_, _, _, cx| cx.emit(BreadcrumbClicked(target.clone()))));
      row = row.child(if index == last {
        step.child(div().font_weight(FontWeight::SEMIBOLD).text_color(cx.theme().foreground).child(name))
      } else {
        step.child(div().text_color(muted).child(name))
      });
    }
    row
  }

  /// The tab bar, drawn by the panel itself so the first tab sits at the edge of the pane.
  pub(super) fn render_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = crate::theme::colors(cx);
    let tabs = self.tabs.items.iter().enumerate().map(|(index, path)| {
      let panel = cx.entity().downgrade();
      let target = path.clone();
      let close_target = path.clone();
      let close_focus = self.focus_handle.clone();
      let focus = self.focus_handle.clone();
      let active = !self.report_active && index == self.tabs.active;
      // Unsaved edits are marked by the dot in the close control, not by the name.
      let dirty = self.is_dirty(path);
      // Files with the same name are told apart by their folders.
      let name = crate::labels::tab_name(path, self.tabs.items.iter().map(PathBuf::as_path));
      // Unsaved buffer edits keep their own dot. The name and letter reflect the file's Git status.
      let status = self.file_status.get(path).copied();
      let label = gpui_kit::component::h_flex()
        .gap_1()
        .when(self.tabs.preview.as_ref() == Some(path), |label| label.italic())
        .when(self.tabs.pinned.contains(path), |label| label.child(Icon::empty().path("icons/pin.svg").size_3()))
        .child(crate::file_icons::render(path, cx))
        .child(div().max_w_48().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(name.to_string()))
        .when_some(status, |label, kind| {
          label.text_color(crate::components::kind_color(kind, &palette)).child(div().text_size(crate::theme::FONT_SIZE_SM).child(kind.mark()))
        });
      let close = crate::components::tab_close(
        SharedString::from(format!("close-tab:{}", path.display())),
        dirty,
        active,
        move |_, window, cx| close_focus.dispatch_action(&EditorTabAction(TabCommand::Close, close_target.clone()), window, cx),
        cx,
      );
      self
        .editor_tab(SharedString::from(format!("editor-tab:{}", path.display())), label, active, close, cx)
        .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
          this.activate(index, cx);
          if event.click_count() >= 2 {
            this.keep_tab_open(index, cx);
          }
        }))
        .native_context_menu(
          move |menu, _, cx| {
            let Some(panel) = panel.upgrade() else { return menu };
            let panel = panel.read(cx);
            let Some(index) = panel.tabs.items.iter().position(|path| *path == target) else { return menu };
            let close = |label, command| {
              PopupMenuItem::new(label)
                .action(Box::new(EditorTabAction(command, target.clone())))
                .disabled(panel.matching_tabs(command, index).next().is_none() && !panel.closes_search_report(command))
            };
            let location = |label, command| PopupMenuItem::new(label).action(Box::new(FileLocation(command, target.clone())));
            let keep_open = PopupMenuItem::new(tr("tabStripKeepOpen"))
              .action(Box::new(EditorTabAction(TabCommand::KeepOpen, target.clone())))
              .disabled(panel.tabs.preview.as_ref() != Some(&target));
            let (pin_label, pin_command) =
              if panel.tabs.pinned.contains(&target) { (tr("commonUnpin"), TabCommand::Unpin) } else { (tr("commonPin"), TabCommand::Pin) };
            menu
              .action_context(focus.clone())
              .item(close(tr("commonClose"), TabCommand::Close))
              .item(close(tr("tabStripCloseOthers"), TabCommand::CloseOthers))
              .item(close(tr("tabStripCloseRight"), TabCommand::CloseToRight))
              .item(close(tr("tabStripCloseSaved"), TabCommand::CloseSaved))
              .item(close(tr("tabStripCloseAll"), TabCommand::CloseAll))
              .separator()
              .item(location(tr("commonCopyPath2"), FileLocationCommand::CopyPath))
              .item(location(tr("commonCopyRelativePath2"), FileLocationCommand::CopyRelativePath))
              .separator()
              .item(location(tr(crate::components::REVEAL_LABEL), FileLocationCommand::RevealInFinder))
              .item(location(tr("tabStripRevealExplorer"), FileLocationCommand::RevealInExplorer))
              .separator()
              .item(keep_open)
              .item(PopupMenuItem::new(pin_label).action(Box::new(EditorTabAction(pin_command, target.clone()))))
          },
          cx,
        )
    });
    let report = self.search_report.as_ref().map(|(title, _)| {
      let panel = cx.entity().downgrade();
      let close = crate::components::tab_close(
        "close-search-report",
        false,
        self.report_active,
        move |_, _, cx| {
          let _ = panel.update(cx, |this, cx| this.close_report(cx));
        },
        cx,
      );
      self.editor_tab("search-report-tab".into(), title.clone(), self.report_active, close, cx).on_click(cx.listener(|this, _, _, cx| {
        this.report_active = true;
        this.announce(cx);
      }))
    });
    // Scroll only the tab list so group controls remain available when many files are open.
    strip(cx)
      .when(!self.strip_line || self.tabs.items.is_empty(), |row| row.border_b_0())
      .child(
        gpui_kit::component::h_flex()
          .id("editor-tab-list")
          .flex_1()
          .min_w_0()
          .h_full()
          .gap_1()
          .items_center()
          .overflow_x_scroll()
          .children(tabs)
          .children(report)
          // The plus button of the pane ends the list of open files.
          .children(self.group_add.as_ref().map(|add| add())),
      )
      // The first group's buttons are in the window's title band; only the second group keeps its own, with its maximize button.
      .when(self.tab_preferences.is_some() && self.maximizing.is_some(), |bar| bar.child(self.tab_strip_actions()))
  }
}
