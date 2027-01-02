//! The cards under an answer for the files it hands over, each to open, download or find in its folder.

use super::*;
use crate::attachment_marks::Kind;
use crate::components::size_label;
use crate::reply_files::{deliverable, mentioned, Deliverable};
use crate::strings::tr;
use gpui_kit::component::attachment::{Attachment, AttachmentActions, AttachmentContent, AttachmentDescription, AttachmentMedia, AttachmentTitle};

/// The files of one answer that are on disk, with their sizes.
struct ReplyFiles {
  found: Vec<(PathBuf, u64)>,
  /// Looks the files up; dropped with the state when the answer leaves the screen.
  _read: Task<()>,
}

// Finding the files of an answer and drawing their cards.
impl Chat {
  /// The cards for the files named by the replies among the entries `start..end`; `None` while there is none to show.
  pub(super) fn render_reply_files(&self, start: usize, end: usize, replied: u64, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
    // The replies are read and the disk is asked once for as long as the answer stays in sight, never on every frame. A file
    // made or removed meanwhile is seen when the answer is scrolled to again.
    let key = SharedString::from(format!("chat-files-{}-{start}-{end}-{replied}", self.conversation.id));
    let state = window.use_keyed_state(key, cx, |_, cx| {
      let (text, folder) = (self.replies(start, end), self.conversation.folder.clone());
      let read = cx.spawn(async move |this, cx| {
        // A reply may be long and a disk slow, so both happen off the interface thread.
        let found = cx
          .background_executor()
          .spawn(async move {
            mentioned(&text, &folder)
              .into_iter()
              .filter_map(|path| path.metadata().ok().filter(|details| details.is_file()).map(|details| (path, details.len())))
              .collect::<Vec<_>>()
          })
          .await;
        let _ = this.update(cx, |this: &mut ReplyFiles, cx| {
          this.found = found;
          cx.notify();
        });
      });
      ReplyFiles { found: Vec::new(), _read: read }
    });
    let cards: Vec<_> = state.read(cx).found.clone().into_iter().map(|(path, size)| self.render_reply_file(start, path, size, cx)).collect();
    (!cards.is_empty()).then(|| v_flex().gap_2().items_start().children(cards).into_any_element())
  }

  /// One card: a preview, the name, the kind and size, and the buttons.
  fn render_reply_file(&self, start: usize, path: PathBuf, size: u64, cx: &mut Context<Self>) -> AnyElement {
    let id = SharedString::from(format!("chat-file-{start}-{}", path.display()));
    let kind = Kind::drawn(&path);
    // The Kit draws a picture from its source; videos and other files bring their own drawing.
    let media = match kind {
      Kind::Image => AttachmentMedia::new().src(path.clone()),
      _ => AttachmentMedia::new().child(crate::attachment_view::Preview::new(path.clone())),
    };
    let extension = path.extension().and_then(|extension| extension.to_str()).unwrap_or_default().to_uppercase();
    let content = AttachmentContent::new()
      .title(AttachmentTitle::new(crate::attachment_view::display_name(&path)))
      .description(AttachmentDescription::new(format!("{extension} · {}", size_label(size))));
    let (saved, revealed) = (path.clone(), path.clone());
    let actions = AttachmentActions::new()
      .child(
        Button::new(SharedString::from(format!("{id}-download")))
          .ghost()
          .small()
          .icon(Icon::empty().path("icons/download.svg"))
          .tooltip(tr("commonDownloadACopy"))
          .on_click(move |_, window, cx| crate::download::save_copy(saved.clone(), "editorSaveSaveCopyFailed", window, cx)),
      )
      .child(
        Button::new(SharedString::from(format!("{id}-reveal")))
          .ghost()
          .small()
          .icon(Icon::empty().path("icons/folder-open.svg"))
          .tooltip(tr("commonRevealInFinder"))
          .on_click(move |_, _, cx| cx.reveal_path(&revealed)),
      );
    let open = self.open_attachment(path.clone(), cx);
    let opened = path.clone();
    let card = Attachment::new().id(id.clone()).w_full().media(media).content(content).actions(actions).tooltip(path.display().to_string()).on_click(
      move |event, window, cx| match deliverable(&opened) {
        Some(Deliverable::Media) => open(event, window, cx),
        Some(Deliverable::Document) => cx.open_with_system(&opened),
        _ => cx.reveal_path(&opened),
      },
    );
    // The card is no element that can be found, so it has a holder, which also bounds its width.
    div().id(id).test_support().w_full().max_w(rems(32.)).cursor_pointer().child(card).into_any_element()
  }
}
