//! The command palette (⇧⌘P): runs a command of the menus or opens a project from one searchable list.

use super::Workspace;
use crate::{
  command_palette::{CommandChosen, CommandPalette, FavoriteToggled, PaletteCommand},
  OpenCommandPalette,
};
use gpui_kit::{component::WindowExt as _, *};

impl Workspace {
  /// Attach the command and project list to the active workspace when opening the palette.
  pub fn open_command_palette(&mut self, _: &OpenCommandPalette, window: &mut Window, cx: &mut Context<Self>) {
    let projects = self.projects.projects.iter().map(|project| (project.path.clone(), project.name())).collect();
    let open = self.projects.active.clone();
    let locale = crate::strings::Locale::from_tag(&self.settings.read(cx).preferences.locale);
    let favorites = self.settings.read(cx).preferences.favorite_commands.clone();
    let palette = cx.new(|cx| CommandPalette::new(projects, open.as_deref(), favorites, locale, window, cx));
    self._dialog_subscription = Some(cx.subscribe_in(&palette, window, |_, _, chosen: &CommandChosen, window, cx| {
      window.close_dialog(cx);
      let command = chosen.0.clone();
      // The dialog has gone and the focus is back in the window when the command runs, as if its key had been pressed.
      let workspace = cx.entity();
      window.defer(cx, move |window, cx| match command {
        // An action runs at once and its handler updates the workspace, so it is dispatched outside any update of the workspace:
        // inside one the app would abort.
        PaletteCommand::Action(action) => {
          let focus = workspace.read(cx).focus_handle.clone();
          focus.dispatch_action(action.as_ref(), window, cx);
        }
        PaletteCommand::Project(path) => workspace.update(cx, |this, cx| this.open_listed_project(path, window, cx)),
      });
    }));
    self._favorite_subscription = Some(cx.subscribe(&palette, |this, _, toggled: &FavoriteToggled, cx| {
      let FavoriteToggled(title, starred) = toggled;
      crate::settings::Store(this.settings.clone()).update(cx, |preferences| {
        preferences.favorite_commands.retain(|favorite| favorite != title);
        if *starred {
          preferences.favorite_commands.push((*title).to_owned());
        }
      });
    }));
    let shown = palette.clone();
    window.open_dialog(cx, move |dialog, _, _| {
      dialog
        .text_size(crate::theme::FONT_SIZE)
        .text_size(crate::theme::FONT_SIZE)
        .close_button(false)
        .width(crate::components::PICKER_WIDTH)
        .p_0()
        .overflow_hidden()
        .child(shown.clone())
    });
    window.defer(cx, move |window, cx| palette.update(cx, |palette, cx| palette.focus(window, cx)));
  }
}
