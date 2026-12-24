//! The right click menu of a picture, the same wherever one is shown.

use crate::menu::{Menu, MenuOnRightClick as _};
use crate::strings::tr;
use gpui_kit::{component::menu::PopupMenuItem, *};
use std::rc::Rc;

/// What can be done with a picture.
#[derive(Clone, Copy)]
pub(crate) enum ImageCommand {
  /// Put the picture itself on the clipboard.
  Copy,
  /// Save a copy of the file where the user chooses.
  Download,
  /// Open the file in an editor tab.
  OpenTab,
  /// Put it above the message being written.
  AddToChat,
}

/// Carries out a chosen command; the view that shows the picture knows which file it is and whom to ask.
pub(crate) type RunImageCommand = Rc<dyn Fn(ImageCommand, &mut Window, &mut App)>;

/// Gives `element`, which shows a picture, its menu. `attachable` is false where the picture already waits in a message.
pub(crate) fn with_image_menu<E>(element: E, attachable: bool, run: RunImageCommand, cx: &App) -> AnyElement
where
  E: InteractiveElement + ParentElement + Styled + IntoElement + 'static,
{
  element.native_context_menu(
    move |menu: Menu, _, _| {
      let row = |label: &'static str, command| {
        let run = run.clone();
        PopupMenuItem::new(tr(label)).on_click(move |_, window, cx| run(command, window, cx))
      };
      let menu = menu
        .item(row("Copy Image", ImageCommand::Copy))
        .item(row("Download a Copy", ImageCommand::Download))
        .item(row("Open Image in New Tab", ImageCommand::OpenTab));
      match attachable {
        true => menu.item(row("Attach to chat", ImageCommand::AddToChat)),
        false => menu,
      }
    },
    cx,
  )
}
