//! The Mobile page: the switch for mobile access and, while it is on, the code a phone is paired with.

use super::{card, row, section, SettingsWindow};
use crate::remote::{renew_remote_pairing, set_remote_enabled, set_remote_terminals, RemoteAccess};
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
    page
      .child(section(tr("mobilePair"), card(&palette, vec![scan])))
      .child(section(tr("mobileTerminals"), self.phone_terminals(cx)))
      .child(section(tr("mobileFolders"), self.project_folders(cx)))
      .child(section(tr("mobilePreviews"), self.shared_servers(cx)))
  }

  /// The switch that lets paired phones type into terminals, which is off until it is used.
  fn phone_terminals(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let on = cx.try_global::<RemoteAccess>().is_some_and(RemoteAccess::terminals_allowed);
    let switch = Switch::new("mobile-terminals")
      .accessibility_label(tr("mobileTerminalsAllow"))
      .checked(on)
      .on_click(|value, _, cx| set_remote_terminals(*value, cx));
    card(&palette, vec![row(None, tr("mobileTerminalsAllow"), tr("mobileTerminalsHint"), switch, cx)])
  }

  /// The folders in which a paired phone may add projects. Without one, it can add none.
  fn project_folders(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let rows: Vec<Div> = crate::remote_projects::folders()
      .into_iter()
      .map(|folder| {
        let path = SharedString::from(folder.to_string_lossy().into_owned());
        let remove = Button::new(SharedString::from(format!("mobile-folder-remove-{path}")))
          .small()
          .ghost()
          .label(tr("commonRemove"))
          .on_click(move |_, _, cx| crate::remote_projects::set_folder(folder.clone(), false, cx));
        row(None, tr("commonFolder"), path, remove, cx)
      })
      .collect();
    let add = Button::new("mobile-folder-add").small().ghost().label(tr("mobileFoldersAdd")).on_click(|_, _, cx| {
      let picked = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: true, prompt: None });
      cx.spawn(async move |cx| {
        let Ok(Ok(Some(folders))) = picked.await else { return };
        cx.update(|cx| {
          for folder in folders {
            crate::remote_projects::set_folder(folder, true, cx);
          }
        });
      })
      .detach();
    });
    let empty = rows.is_empty();
    v_flex()
      .gap_2()
      .child(Label::new(tr("mobileFoldersHint")).text_size(FONT_SIZE_SM).text_color(palette.text_secondary))
      .children((!empty).then(|| card(&palette, rows)))
      .child(h_flex().child(add))
  }

  /// The local servers with a switch each. Only those switched on can be opened on the phone.
  fn shared_servers(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let rows: Vec<Div> = crate::remote_previews::listed(cx)
      .into_iter()
      .map(|server| {
        let (port, name) = (server.port, server.name.clone());
        let switch = Switch::new(("mobile-preview", u32::from(port)))
          .accessibility_label(trf("mobilePreviewShare", &[&port]))
          .checked(server.shared)
          .on_click(move |value, _, cx| crate::remote_previews::share(port, &name, *value, cx));
        row(None, tr("mobilePreviewServer"), format!("localhost:{port} · {}", server.name), switch, cx)
      })
      .collect();
    let look =
      Button::new("mobile-preview-look").small().ghost().label(tr("mobilePreviewLook")).on_click(|_, _, cx| crate::remote_previews::look(cx));
    let empty = rows.is_empty();
    v_flex()
      .gap_2()
      .child(Label::new(tr(if empty { "mobilePreviewNone" } else { "mobilePreviewHint" })).text_size(FONT_SIZE_SM).text_color(palette.text_secondary))
      .children((!empty).then(|| card(&palette, rows)))
      .child(h_flex().child(look))
  }
}
