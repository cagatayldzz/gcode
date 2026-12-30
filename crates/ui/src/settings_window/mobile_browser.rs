//! The card of the Mobile page that shares browser tabs with paired phones.

use super::{card, row, SettingsWindow};
use crate::strings::{tr, trf};
use crate::theme::{colors, FONT_SIZE_SM};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    label::Label,
    switch::Switch,
    v_flex, Sizable as _,
  },
  *,
};

impl SettingsWindow {
  /// The open browser tabs with a switch each. Only those switched on can be seen and used on the phone.
  pub(super) fn shared_tabs(&self, cx: &App) -> Div {
    let palette = colors(cx);
    let rows: Vec<Div> = crate::remote_browser::listed(cx)
      .into_iter()
      .map(|tab| {
        let id = tab.id.clone();
        let switch = Switch::new(SharedString::from(format!("mobile-tab-{id}")))
          .accessibility_label(trf("mobileBrowserShare", &[&tab.title]))
          .checked(tab.shared)
          .on_click(move |value, _, cx| crate::remote_browser::share(&id, *value, cx));
        row(None, tr("commonBrowser"), format!("{} · {}", tab.title, tab.url), switch, cx)
      })
      .collect();
    // Deferred, since the window that holds this page is among those whose tabs are read.
    let look =
      Button::new("mobile-tab-look").small().ghost().label(tr("mobilePreviewLook")).on_click(|_, _, cx| cx.defer(crate::remote_browser::look));
    let empty = rows.is_empty();
    v_flex()
      .gap_2()
      .child(Label::new(tr("mobileBrowserHint")).text_size(FONT_SIZE_SM).text_color(palette.text_secondary))
      .children(empty.then(|| Label::new(tr("mobileBrowserNone")).text_size(FONT_SIZE_SM).text_color(palette.text_secondary)))
      .children((!empty).then(|| card(&palette, rows)))
      .child(h_flex().child(look))
  }
}
