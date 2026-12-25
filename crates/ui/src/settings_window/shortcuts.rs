//! The Keyboard shortcuts page: every command that has a key, with the key the keymap gives it now, narrowed by a search field.

use super::{card, plain_row};
use crate::strings::tr;
use crate::{command_catalog, theme::colors};
use gpui_kit::{
  component::{h_flex, input::InputState, kbd::Kbd, v_flex, ActiveTheme as _, Icon},
  *,
};

/// The page's own search field and list.
pub(crate) struct ShortcutList {
  search: Entity<InputState>,
  _search: Subscription,
}

impl ShortcutList {
  /// An empty search, so every shortcut is listed.
  pub(super) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
    let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr("commonSearchCommands")));
    let _search = cx.observe(&search, |_, _, cx| cx.notify());
    Self { search, _search }
  }
}

impl Render for ShortcutList {
  /// The field over the commands, each with its keys at the right.
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let query = self.search.read(cx).value().trim().to_lowercase();
    let rows: Vec<Div> = command_catalog::catalog()
      .into_iter()
      .filter(|spec| query.is_empty() || spec.title.to_lowercase().contains(&query) || tr(spec.title).to_lowercase().contains(&query))
      .filter_map(|spec| {
        // The binding added last wins, which is the user's own when there is one.
        let binding = window.bindings_for_action(spec.action.as_ref()).pop()?;
        let keys: Vec<Kbd> = binding.keystrokes().iter().map(|stroke| Kbd::new(stroke.inner().clone())).collect();
        Some(plain_row(None, tr(spec.title), h_flex().gap_1().children(keys), cx))
      })
      .collect();
    let list = if rows.is_empty() {
      div().py_6().text_center().text_color(cx.theme().muted_foreground).child(tr("commonNoCommandMatches")).into_any_element()
    } else {
      card(&palette, rows).into_any_element()
    };
    v_flex().gap_3().child(crate::components::soft_input(&self.search, cx).prefix(Icon::empty().path("icons/search.svg"))).child(list)
  }
}
