//! The design canvas as one of the views of the panel at the right, and in a window of its own.

use super::*;
use crate::design_view::{DesignEvent, DesignView};
use std::path::PathBuf;

impl Workspace {
  /// Hears what a canvas in the panel asks of the window.
  pub(super) fn design_heard(&mut self, design: &Entity<DesignView>, event: &DesignEvent, window: &mut Window, cx: &mut Context<Self>) {
    match event {
      DesignEvent::Ask(words) => self.add_to_open_message(words, window, cx),
      DesignEvent::Enlarge => {
        let (root, file) = (design.read(cx).root().to_path_buf(), design.read(cx).file().map(std::path::Path::to_path_buf));
        self.open_design_window(root, file, window, cx);
      }
    }
  }

  /// Shows a design in a window of its own; both places follow the file, so that a change in one shows in the other.
  fn open_design_window(&mut self, root: PathBuf, file: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
    let options = WindowOptions {
      window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1200.), px(850.)), cx))),
      window_min_size: Some(size(px(480.), px(360.))),
      titlebar: Some(TitlebarOptions { traffic_light_position: Some(point(px(18.), px(12.))), ..gpui_kit::component::TitleBar::title_bar_options() }),
      ..gpui_kit::component::TitleBar::window_options()
    };
    let (workspace, main) = (cx.entity().downgrade(), window.window_handle());
    gpui_kit::open_window(options, cx, move |window, cx| {
      let view = cx.new(|cx| {
        let mut view = DesignView::new(root, window, cx);
        view.own_window = true;
        if let Some(file) = file {
          view.open(file, window, cx);
        }
        view
      });
      cx.subscribe(&view, move |_, event: &DesignEvent, cx| {
        let DesignEvent::Ask(words) = event else { return };
        let (words, workspace) = (words.clone(), workspace.clone());
        // The message is in the main window, which comes forward with the words in it.
        let _ = main.update(cx, |_, window, cx| {
          window.activate_window();
          let _ = workspace.update(cx, |this, cx| this.add_to_open_message(&words, window, cx));
        });
      })
      .detach();
      view.focus_handle(cx).focus(window, cx);
      view
    })
    .detach();
  }
}
