//! The Insert Snippet command: the snippets of the open file's language in a dialog, inserted at the cursor as one undoable edit.

use super::*;
use crate::strings::{tr, trf};
use crate::{editor::EditorPanel, theme::FONT_SIZE_SM};

impl Workspace {
  /// Where this profile's own snippets are kept.
  pub(crate) fn remote_snippets_file(&self, cx: &App) -> std::path::PathBuf {
    self.settings.read(cx).profile.preferences_path().with_file_name("snippets.json")
  }

  /// Offer the snippets for the focused file and insert the chosen one.
  pub(crate) fn insert_snippet(&mut self, _: &crate::InsertSnippet, window: &mut Window, cx: &mut Context<Self>) {
    let editor = self.focused_editor(window, cx);
    let Some(language) = editor.read(cx).snippet_language() else {
      window.push_notification(Notification::info(tr("snippetsOpenTextFile")), cx);
      return;
    };
    let file = self.settings.read(cx).profile.preferences_path().with_file_name("snippets.json");
    let snippets = match ws_index::snippets::snippets_for(language, &file) {
      Ok(snippets) if snippets.is_empty() => {
        window.push_notification(Notification::info(trf("snippetsNoSnippets", &[&file.display()])), cx);
        return;
      }
      Ok(snippets) => snippets,
      Err(message) => {
        window.push_notification(crate::failure(message), cx);
        return;
      }
    };
    let editor = editor.downgrade();
    window.open_dialog(cx, move |dialog, _, cx| {
      let muted = cx.theme().muted_foreground;
      let rows = snippets.iter().map(|snippet| {
        let (editor, body) = (editor.clone(), snippet.body.clone());
        Button::new(SharedString::from(format!("snippet-{}", snippet.name)))
          .ghost()
          .w_full()
          .justify_start()
          .child(
            h_flex()
              .gap_2()
              .child(Label::new(snippet.name.clone()))
              .child(Label::new(snippet.body.lines().next().unwrap_or_default().to_owned()).text_size(FONT_SIZE_SM).text_color(muted)),
          )
          .on_click(move |_, window, cx| {
            window.close_dialog(cx);
            let (editor, body) = (editor.clone(), body.clone());
            // After the dialog has given the keyboard back to the editor.
            window.defer(cx, move |window, cx| {
              let _ = editor.update(cx, |editor: &mut EditorPanel, cx| editor.insert_snippet_text(&body, window, cx));
            });
          })
      });
      dialog
        .text_size(crate::theme::FONT_SIZE)
        .centered_modal()
        .title(tr("snippetsInsertSnippet"))
        .p_5()
        .child(v_flex().id("snippets").max_h_96().overflow_y_scroll().children(rows))
    });
  }
}

impl EditorPanel {
  /// The language of the editable file in front, as snippets name it.
  pub(crate) fn snippet_language(&self) -> Option<&'static str> {
    self.active_file().filter(|path| self.contains_buffer(path)).map(crate::editor::language_for)
  }

  /// Insert a snippet body over the selection, indented like the line it goes on, and select its first placeholder.
  pub(crate) fn insert_snippet_text(&mut self, body: &str, window: &mut Window, cx: &mut Context<Self>) {
    let Some(path) = self.active_file().map(std::path::Path::to_path_buf) else { return };
    let preferences = self.editor_preferences(&path);
    let Some(state) = self.buffer_state(&path) else { return };
    state.update(cx, |state, cx| {
      if !state.is_editable() {
        return;
      }
      let text = state.text().to_string();
      let selection = state.selected_range();
      let line_start = text[..selection.start].rfind('\n').map_or(0, |found| found + 1);
      let indent: String = text[line_start..selection.start].chars().take_while(|character| matches!(character, ' ' | '\t')).collect();
      let unit = if preferences.hard_tabs { "\t".to_owned() } else { " ".repeat(preferences.tab_size) };
      let (snippet, select) = ws_index::snippets::expand(body, &indent, &unit);
      state.replace(snippet, window, cx);
      state.set_selected_range(selection.start + select.start..selection.start + select.end, cx);
      state.focus_handle(cx).focus(window, cx);
    });
  }
}
