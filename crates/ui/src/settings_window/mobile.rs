//! The Mobile page: the switch for mobile access and, while it is on, the code a phone is paired with.

use super::{card, row, section, SettingsWindow};
use crate::remote::{renew_remote_pairing, set_remote_enabled, RemoteAccess};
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
  /// Build the page that lets the mobile app follow and continue conversations.
  pub(super) fn mobile(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let remote = cx.try_global::<RemoteAccess>();
    let on = remote.is_some_and(RemoteAccess::enabled);
    let error = remote.and_then(RemoteAccess::error).cloned();
    let pairing = remote.and_then(RemoteAccess::pairing).map(|pairing| (pairing.link.clone(), pairing.code.clone()));
    let switch =
      Switch::new("mobile-access").accessibility_label(tr("mobileAccess")).checked(on).on_click(|value, _, cx| set_remote_enabled(*value, cx));
    let description = error.unwrap_or_else(|| trf("mobileAccessHint", &[&ws_product::NAME]).into());
    let access = card(&palette, vec![row("icons/smartphone.svg", tr("mobileAccess"), description, switch, cx)]);
    let page = v_flex().gap_8().child(access);
    let Some((link, code)) = pairing else { return page };
    let copied = link.clone();
    let copy = Button::new("mobile-copy-link")
      .small()
      .outline()
      .label(tr("viewCopyLink"))
      .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copied.to_string())));
    let renew = Button::new("mobile-renew").small().ghost().label(tr("mobileRenew")).on_click(|_, _, cx| renew_remote_pairing(cx));
    let scan = v_flex()
      .gap_3()
      .p_4()
      .items_center()
      .child(img(code).size_64())
      .child(Label::new(tr("mobileScan")).text_size(FONT_SIZE_SM).text_color(palette.text_secondary))
      .child(h_flex().gap_2().child(copy).child(renew));
    page.child(section(tr("mobilePair"), card(&palette, vec![scan])))
  }
}
