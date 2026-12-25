//! The Privacy, Advanced, Computer use and AppSnap pages.

use super::{card, plain_row, row, section, Page, SettingsWindow};
use crate::strings::{tr, trf};
use crate::theme::{colors, FONT_SIZE_SM};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    label::Label,
    v_flex, Sizable as _,
  },
  *,
};

/// The panes of System Settings that controlling the desktop and picturing windows need, with the id of each button.
const PERMISSIONS: [(&str, &str, &str); 2] = [
  ("open-accessibility", "systemAccessibility", "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"),
  ("open-screen-recording", "systemScreenRecording", "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"),
];

impl SettingsWindow {
  /// A button that goes to another page of Settings.
  fn page_link(&self, id: &'static str, page: Page, cx: &mut Context<Self>) -> Button {
    Button::new(id).small().outline().label(tr("commonOpen")).on_click(cx.listener(move |this, _, _, cx| this.select(page, cx)))
  }

  /// The rows that open the system's permission panes.
  fn permission_rows(&self, panes: &[(&'static str, &'static str, &'static str)], cx: &App) -> Vec<Div> {
    let palette = colors(cx);
    panes
      .iter()
      .map(|&(id, title, address)| {
        let button = Button::new(id).small().outline().label(tr("systemOpenSettings")).on_click(move |_, _, cx| cx.open_url(address));
        plain_row(tr(title), button, &palette)
      })
      .collect()
  }

  /// Build the page about controlling the desktop. Assistants cannot do it yet, and the page says so.
  pub(super) fn computer_use(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let state = div().p_4().child(Label::new(tr("computerNotYet")).text_size(FONT_SIZE_SM).text_color(palette.text_secondary));
    v_flex()
      .gap_8()
      .child(card(&palette, vec![state]))
      .child(section(tr("systemPermissions"), card(&palette, self.permission_rows(&PERMISSIONS, cx))))
  }

  /// Build the page that pictures a window of another application for a conversation.
  pub(super) fn app_snap(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let workspace = self.workspace.clone();
    let capture = Button::new("capture-window")
      .small()
      .primary()
      .label(tr("appSnapCapture"))
      .on_click(move |_, window, cx| workspace.update(cx, |workspace, cx| workspace.capture_window(window, cx)));
    v_flex()
      .gap_8()
      .child(card(&palette, vec![row(tr("appSnapWindow"), tr("appSnapHint"), capture, &palette)]))
      .child(section(tr("systemPermissions"), card(&palette, self.permission_rows(&PERMISSIONS[1..], cx))))
  }

  /// Build the page about what leaves the computer and what assistants inherit.
  pub(super) fn privacy(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);
    let network = card(
      &palette,
      vec![
        plain_row(tr("privacyAnalytics"), Label::new(tr("privacyNoneCollected")).text_color(palette.text_secondary), &palette),
        self.switch_row(
          "privacy-check-updates",
          tr("settingsCheckUpdates"),
          tr("privacyUpdatesHint"),
          preferences.check_updates,
          |preferences, value| preferences.check_updates = value,
          cx,
        ),
      ],
    );
    let inherited = preferences.agent_environment.iter().map(|name| {
      let (store, removed) = (self.store.clone(), name.clone());
      let button =
        Button::new(SharedString::from(format!("environment-remove-{name}"))).small().ghost().label(tr("commonRemove")).on_click(move |_, _, cx| {
          let removed = removed.clone();
          store.update(cx, |preferences| preferences.agent_environment.retain(|name| *name != removed))
        });
      div().flex().px_4().py_2().items_center().justify_between().child(Label::new(name.clone())).child(button)
    });
    let mut environment: Vec<Div> = inherited.collect();
    if environment.is_empty() {
      environment.push(div().p_4().child(Label::new(tr("privacyNoVariables")).text_color(palette.text_secondary)));
    }
    let access = card(
      &palette,
      vec![
        row(tr("privacyTrust"), tr("settingsProjectsTrust"), self.page_link("privacy-trust", Page::Trust, cx), &palette),
        row(tr("commonSecrets"), tr("settingsPasswordsKeys"), self.page_link("privacy-secrets", Page::Secrets, cx), &palette),
      ],
    );
    v_flex()
      .gap_8()
      .child(section(tr("privacyNetwork"), network))
      .child(section(tr("privacyInherited"), card(&palette, environment)))
      .child(section(tr("privacyAccess"), access))
  }

  /// Build the page of the choices that are rarely needed.
  pub(super) fn advanced(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);
    let behavior = card(
      &palette,
      vec![self.switch_row(
        "confirm-quit",
        tr("advancedConfirmQuit"),
        tr("advancedConfirmQuitHint"),
        preferences.confirm_quit,
        |preferences, value| preferences.confirm_quit = value,
        cx,
      )],
    );
    let data = ws_storage::data_dir();
    let folder = data.clone();
    let tools = card(
      &palette,
      vec![
        row(
          tr("settingsDataFolder"),
          trf("advancedDataHint", &[&crate::components::display_path(&data)]),
          Button::new("advanced-data").small().outline().label(tr("commonRevealInFinder")).on_click(move |_, _, cx| cx.reveal_path(&folder)),
          &palette,
        ),
        row(
          tr("advancedWelcome"),
          tr("advancedWelcomeHint"),
          Button::new("advanced-welcome")
            .small()
            .outline()
            .label(tr("commonOpen"))
            .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::ShowWelcome), cx)),
          &palette,
        ),
      ],
    );
    v_flex().gap_8().child(section(tr("advancedBehavior"), behavior)).child(section(tr("advancedTools"), tools))
  }
}
