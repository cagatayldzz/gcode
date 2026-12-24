//! Commands that navigate to a line, reference, or symbol in the workspace.

use super::*;
use crate::strings::tr;
use gpui_kit::component::input::{InputEvent, InputState, Position};

impl Workspace {
  /// Ask for a one-based line and optional column in the focused text document.
  pub(super) fn go_to_line(&mut self, _: &crate::GoToLine, window: &mut Window, cx: &mut Context<Self>) {
    let editor = self.focused_editor(window, cx);
    let Some(path) = editor.read(cx).active_file().filter(|path| editor.read(cx).contains_buffer(path)).map(Path::to_path_buf) else {
      window.push_notification(Notification::info(tr("navigationOpenATextFileToGo")), cx);
      return;
    };
    let input = cx.new(|cx| InputState::new(window, cx).placeholder(tr("navigationLineOrLineColumn")));
    self._dialog_subscription = Some(cx.subscribe_in(&input, window, move |_, input, event: &InputEvent, window, cx| {
      if !matches!(event, InputEvent::PressEnter { .. }) {
        return;
      }
      let value = input.read(cx).value();
      let (line, column) = value.trim().split_once(':').unwrap_or((&value, "1"));
      let coordinate = |part: &str| part.trim().parse::<u32>().ok()?.checked_sub(1);
      let Some((line, column)) = coordinate(line).zip(coordinate(column)) else {
        window.push_notification(Notification::info(tr("navigationEnterAPositiveLineNumberOptionally")), cx);
        return;
      };
      window.close_dialog(cx);
      editor.update(cx, |editor, cx| {
        editor.reveal_position(&path, line as usize, column as usize, window, cx);
        editor.focus_document(window, cx);
      });
    }));
    let field = input.clone();
    window.open_dialog(cx, move |dialog, _, cx| {
      dialog
        .text_size(crate::theme::FONT_SIZE)
        .title(tr("commonGoToLine"))
        .width(crate::components::PICKER_WIDTH)
        .p_3()
        .child(crate::components::soft_input(&field, cx))
    });
    let focus = input.read(cx).focus_handle(cx);
    window.defer(cx, move |window, cx| focus.focus(window, cx));
  }

  /// Request symbol references from the active document's approved server.
  pub(super) fn find_references(&mut self, _: &crate::FindReferences, window: &mut Window, cx: &mut Context<Self>) {
    let editor = self.focused_editor(window, cx);
    let request = editor.read(cx).request_references(cx);
    let (path, request) = match request {
      Ok(request) => request,
      Err(message) => {
        window.push_notification(Notification::info(message), cx);
        return;
      }
    };
    let root = self.projects.active.clone();
    // A new request replaces the previous task, and results from a different document are discarded.
    self.references_task = Some(cx.spawn_in(window, async move |this, cx| {
      let result = request.await;
      let _ = this.update_in(cx, |this, window, cx| {
        if this.projects.active != root || editor.read(cx).active_file() != Some(path.as_path()) {
          return;
        }
        match result {
          Ok(locations) if locations.is_empty() => window.push_notification(Notification::info(tr("navigationNoReferencesFound")), cx),
          Ok(locations) => {
            let targets = locations
              .into_iter()
              .map(|location| {
                let label = format!("{}:{}:{}", display_path(&location.path), location.line + 1, location.column + 1);
                let start = Position::new(location.line, location.column);
                let end = Position::new(location.end_line, location.end_column);
                (SharedString::from(label), OpenLocation { path: location.path, start, end })
              })
              .collect();
            this.open_location_picker(tr("navigationReferences"), targets, window, cx);
          }
          Err(message) => window.push_notification(crate::failure(message), cx),
        };
      });
    }));
  }

  /// Open the current file's symbol outline and navigate to the selected entry.
  pub(super) fn show_outline(&mut self, _: &crate::ShowOutline, window: &mut Window, cx: &mut Context<Self>) {
    let editor = self.focused_editor(window, cx);
    let editor = editor.read(cx);
    let Some(path) = editor.active_file() else { return };
    let targets: Vec<_> = editor
      .active_symbols()
      .iter()
      .map(|symbol| {
        let label = format!("{}{} · {}", "  ".repeat(symbol.depth.min(10)), symbol.name, symbol.row + 1);
        let start = Position::new(symbol.row as u32, 0);
        (SharedString::from(label), OpenLocation { path: path.to_owned(), start, end: start })
      })
      .collect();
    if targets.is_empty() {
      window.push_notification(Notification::info(tr("navigationNoSymbolsHaveBeenIndexedIn")), cx);
    } else {
      self.open_location_picker(tr("commonOutline"), targets, window, cx);
    }
  }

  /// Display navigable reference locations using the shared editor reveal path.
  pub(super) fn open_location_picker(
    &self,
    title: &'static str,
    targets: Vec<(SharedString, OpenLocation)>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let workspace = cx.entity();
    window.open_dialog(cx, move |dialog, _, _| {
      let rows = targets.iter().map(|(label, location)| {
        let workspace = workspace.clone();
        let location = OpenLocation { path: location.path.clone(), start: location.start, end: location.end };
        let id = SharedString::from(format!("{}:{}:{}", location.path.display(), location.start.line, location.start.character));
        Button::new(id).ghost().label(label.clone()).on_click(move |_, window, cx| {
          window.close_dialog(cx);
          workspace.update(cx, |this, cx| this.open_definition(&location, window, cx));
        })
      });
      dialog
        .text_size(crate::theme::FONT_SIZE)
        .title(title)
        .width(crate::components::PICKER_WIDTH)
        .p_3()
        .child(v_flex().max_h_80().children(rows).overflow_y_scrollbar())
    });
  }
}

// Where a click on the path above the text leads.
impl Workspace {
  /// Show the clicked file or folder of the open project in the Explorer, opening the folders above it.
  pub(super) fn show_breadcrumb_step(&mut self, path: PathBuf, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone().filter(|_| self.root_of(&path).is_some()) else { return };
    self.sidebar_tab = SidebarTab::Explorer;
    self.close_project_search(cx);
    self.show_explorer_entry(&root, path, ScrollStrategy::Center, cx);
    cx.notify();
  }
}
